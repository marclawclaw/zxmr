//! The module's calls, apart from Logos: what each call does, and what it is
//! allowed to hold while it does it (`glue.rs` only maps the contract onto
//! this, and implements [`Backends`] with the generated module clients).
//!
//! **No call blocks another** (module/README.md, "Calls never block each
//! other"):
//!
//! * The module runs its calls concurrently (`concurrency: "multi"` in
//!   `metadata.json`): a call that waits for LEZ, the Monero node or the wallet
//!   waits on its own thread.
//! * What takes long runs as a job ([`crate::jobs`]): a send, a proof, a
//!   forged header. The call answers at once with the job, `job_status` reads
//!   it, and one thread sends in order, so two sends never race a nonce.
//! * Locks guard state, never work. Each of `config`, `check`, `deploys` and
//!   `records` is locked to copy or store a value, and released before LEZ,
//!   a module or the disk's big files are asked for anything: `ensure_check`
//!   reads the program's header with no lock held, a deploy makes its
//!   accounts before it takes the lock to record them.
//! * `lez_core` serves one call at a time, and nothing else while it uploads a
//!   program. While one upload runs, a read of LEZ fails at once, saying so
//!   ([`Guarded`]), instead of waiting for the upload's end, and
//!   `deploy_status` answers from the module's own record.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};
use zxmr_core::{DepositTerms, Instruction};
use zxmr_program_types::tokens::TokenPrograms;

use crate::jobs::{JobId, Jobs, Progress};
use crate::verify::{self, MarketCheck, ProgramCheck};
use crate::wallet::{self, ReceivedOutput, THIS_MODULE};
use crate::{
    curate,
    deploy::{self, Program},
    forge::{NodeBlock, RelaySetup},
    roles::{self, Role},
    view, Chain, Config, Evidence, Kind, Lez, Payment, Result, Wallet, Zxmr,
};
use zxmr_core::monero::Hash;

/// What the calls need from the outside, each a call to another module.
pub trait Backends: Send + Sync + 'static {
    type C: Chain;
    type W: Wallet;
    type L: Lez;
    /// Monero's chain (`monero_attestation_module`).
    fn chain(&self) -> Self::C;
    /// The wallet: with `password`, or, without, through the backend's
    /// automation.
    fn wallet(&self, password: Option<String>) -> Self::W;
    /// LEZ (`lez_core`).
    fn lez(&self) -> Self::L;
    /// `monero_attestation_module`'s `method`, with no arguments, its answer unwrapped.
    fn attestation_call(&self, method: &str) -> Result<Value>;
    /// The same with `args` (a JSON array), for the calls that take some:
    /// `relayer`, `attestation`, `configure`.
    fn attestation_request(&self, _method: &str, _args: Value) -> Result<Value> {
        Err("this module has no attestation module to ask".into())
    }
    /// The grants this module has in `monero_wallet_backend`, if it has automation.
    fn automation_grants(&self) -> Result<Vec<wallet::Grant>>;
}

// ---------------------------------------------------------------------------
// What a job says it is doing, and what a read of LEZ does during an upload.

/// A chain client that tells its job what it is asking for.
pub struct Said<T> {
    pub inner: T,
    pub progress: Progress,
}

impl<C: Chain> Chain for Said<C> {
    fn evidence(&self, txid: &str) -> Result<Evidence> {
        self.progress.say("Asking the Monero node for the transaction's proof");
        self.inner.evidence(txid)
    }

    fn relay_setup(&self) -> Result<RelaySetup> {
        self.progress.say("Asking the attestation module how it is set up");
        self.inner.relay_setup()
    }

    fn node_height(&self) -> Result<u64> {
        self.progress.say("Asking the Monero node for its height");
        self.inner.node_height()
    }

    fn node_block(&self, height: u64) -> Result<NodeBlock> {
        self.progress.say("Asking the Monero node for a block");
        self.inner.node_block(height)
    }
}

impl<W: Wallet> Wallet for Said<W> {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        self.progress.say("Asking the Monero wallet for the transaction's key");
        self.inner.tx_key(txid)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        self.progress.say("Asking the Monero wallet what it received");
        self.inner.received_outputs()
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        self.progress.say("Asking the Monero wallet to sign the key images");
        self.inner.signed_key_images()
    }

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        self.progress.say("Asking the Monero wallet to sign");
        self.inner.sign_with_spend_key(address, message)
    }

    fn view_secret(&self) -> Result<Hash> {
        self.progress.say("Asking the Monero wallet for the view key");
        self.inner.view_secret()
    }
}

/// LEZ as the calls see it: sends are refused while the zXMR program has not
/// passed its check (`refuse`), a send tells its job it is waiting for the
/// block, and a read fails at once while `lez_core` uploads a program (`busy`),
/// which is all it does until the upload is over.
pub struct Guarded<L> {
    pub inner: L,
    pub refuse: Option<String>,
    pub busy: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub progress: Progress,
}

impl<L: Lez> Guarded<L> {
    fn refused(&self) -> Result<()> {
        match &self.refuse {
            Some(why) => Err(format!("refused: {why}")),
            None => Ok(()),
        }
    }

    fn free(&self) -> Result<()> {
        match (self.busy)() {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }
}

impl<L: Lez> Lez for Guarded<L> {
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value> {
        self.refused()?;
        self.free()?;
        self.progress.say("Sending to LEZ: the wallet checks the transaction, then it waits to be included in a block");
        let sent = self.inner.send(accounts, root, signers, message, actor_programs)?;
        self.progress.included(sent["tx_hash"].as_str().unwrap_or_default(), sent["block_id"].as_u64());
        Ok(sent)
    }

    fn account(&self, id: &str) -> Result<Value> {
        self.free()?;
        self.inner.account(id)
    }

    fn native_balance(&self, id: &str) -> Result<u128> {
        self.free()?;
        self.inner.native_balance(id)
    }

    fn new_account(&self) -> Result<String> {
        self.free()?;
        self.inner.new_account()
    }

    fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
        self.refused()?;
        self.free()?;
        self.progress.say("Paying from the account: sent to LEZ, then waiting to be included in a block");
        self.inner.transfer(from, to, amount)
    }

    fn persist(&self) -> Result<()> {
        self.free()?;
        self.inner.persist()
    }

    fn upload(&self, header: &str, segments: &[String], binary: &[u8], payer: &str) -> Result<()> {
        self.inner.upload(header, segments, binary, payer)
    }

    fn now_ms(&self) -> Result<u64> {
        self.inner.now_ms()
    }
}

/// What LEZ's answers to a send come to (glue's `landed` asks them): `included(hash)` is whether a block
/// took the transaction in, `transaction(hash)` its record.
pub fn judge(
    r: &str,
    included: impl FnOnce(&str) -> Result<bool>,
    transaction: impl FnOnce(&str) -> Result<String>,
) -> Result<Value> {
    let mut sent: Value = serde_json::from_str(r).map_err(|e| format!("lez_core: bad reply {r:?}: {e}"))?;
    let hash = match (sent["success"].as_bool(), sent["tx_hash"].as_str()) {
        (Some(true), Some(hash)) if !hash.is_empty() => hash.to_owned(),
        _ => return Err(format!("Refused by LEZ, nothing was sent: {}", sent["error"].as_str().unwrap_or(r))),
    };
    // Wait for its block: the next message's dry run must see what this
    // one wrote, and its nonce.
    if !included(&hash)? {
        return Err(format!(
            "Sent, but not included in a LEZ block in time (transaction {hash}). It may still be included: check before sending it again."
        ));
    }
    let tx: Value = serde_json::from_str(&transaction(&hash)?).unwrap_or(Value::Null);
    let block = tx["block_id"].as_u64().or_else(|| tx["block_id"].as_str().and_then(|b| b.parse().ok()));
    if tx["receipt"]["success"].as_bool() == Some(false) {
        let at = block.map_or_else(|| "a LEZ block".to_owned(), |b| format!("LEZ block {b}"));
        return Err(format!("Failed: included in {at}, but the program refused it there ({hash}): {}", tx["receipt"]));
    }
    if let (Some(b), Some(o)) = (block, sent.as_object_mut()) {
        o.insert("block_id".to_owned(), b.into());
    }
    Ok(sent)
}

// ---------------------------------------------------------------------------
// State.

/// The deploys: each program's accounts (`deploy.json`) and the upload that
/// is running, if any.
#[derive(Default)]
pub struct DeployState {
    records: deploy::Records,
    running: Option<Program>,
    path: Option<PathBuf>,
    /// The last status read from LEZ: `lez_core` serves nothing else while
    /// it uploads a program, so a status asked for then is this one, with
    /// the upload marked.
    last: Option<Value>,
}

impl DeployState {
    fn save(&self) {
        if let Some(path) = &self.path {
            let json = serde_json::to_string_pretty(&self.records).expect("serializable");
            if let Err(e) = std::fs::write(path, json) {
                eprintln!("zxmr_module: cannot save {}: {e}", path.display());
            }
        }
    }
}

/// The records the curator's calls work on: those `records` last read. A
/// send drops them (`generation` moves on), and a read that began before it
/// is not kept.
#[derive(Default)]
struct RecordsCache {
    generation: u64,
    records: Option<Arc<curate::model::Records>>,
}

struct Shared {
    config: Mutex<Config>,
    path: Mutex<Option<PathBuf>>,
    /// The zXMR program's check, for the config it was made under.
    check: Mutex<Option<ProgramCheck>>,
    deploys: Mutex<DeployState>,
    records: Mutex<RecordsCache>,
    jobs: Jobs,
    /// The oracle's worker runs.
    worker: AtomicBool,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    /// Why LEZ is not read now, while a program uploads.
    fn uploading(&self) -> Option<String> {
        let d = locked(&self.deploys);
        let busy = d.running?;
        let since = d.records.get(busy.name()).map_or(0, |r| now_ms().saturating_sub(r.started_ms));
        Some(format!(
            "lez_busy: LEZ Core is uploading the {} program ({} so far) and answers nothing else until it is done",
            busy.name(),
            crate::jobs::lasted(since)
        ))
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// How often the oracle's worker looks at the feeds it keeps fresh. Prices
/// are re-posted at half of `max_price_age` (an hour by default), so this is
/// fine-grained enough.
pub const ORACLE_TICK: std::time::Duration = std::time::Duration::from_secs(15);

pub fn ok(result: Value) -> String {
    json!({ "ok": true, "result": result }).to_string()
}

pub fn err(msg: impl std::fmt::Display) -> String {
    json!({ "ok": false, "error": msg.to_string() }).to_string()
}

fn reply<T: serde::Serialize>(r: Result<T>) -> String {
    match r.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

pub fn reply_value(r: Result<Value>) -> String {
    match r {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

fn opt(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

/// The program the config names, and the image id it must have and where that comes from.
type Known = (Option<String>, Option<(String, &'static str)>);

/// The module's logic over the zXMR program for a call.
pub type Z<B> = Zxmr<Said<<B as Backends>::C>, Said<<B as Backends>::W>, Guarded<<B as Backends>::L>>;

/// The module's calls. Cheap to clone: jobs and the worker hold their own.
pub struct Service<B: Backends> {
    b: Arc<B>,
    s: Arc<Shared>,
}

impl<B: Backends> Clone for Service<B> {
    fn clone(&self) -> Self {
        Service { b: Arc::clone(&self.b), s: Arc::clone(&self.s) }
    }
}

impl<B: Backends> Service<B> {
    pub fn new(backends: B) -> Self {
        Service {
            b: Arc::new(backends),
            s: Arc::new(Shared {
                config: Mutex::new(Config::default()),
                path: Mutex::new(None),
                check: Mutex::new(None),
                deploys: Mutex::new(DeployState::default()),
                records: Mutex::new(RecordsCache::default()),
                jobs: Jobs::new(),
                worker: AtomicBool::new(false),
            }),
        }
    }

    /// The module is loaded: read what it kept in `dir`, check the program
    /// (in the background, LEZ may be slow to answer) and start the oracle's worker.
    pub fn start(&self, dir: PathBuf) {
        let path = dir.join("zxmr.json");
        let config: Config =
            std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        *locked(&self.s.config) = config.clone();
        *locked(&self.s.path) = Some(path);
        let deploys = dir.join("deploy.json");
        {
            let mut d = locked(&self.s.deploys);
            if let Some(r) = std::fs::read_to_string(&deploys).ok().and_then(|s| serde_json::from_str(&s).ok()) {
                d.records = r;
            }
            d.path = Some(deploys);
        }
        // Testnet only: the oracle posts prices by itself while `oracle.auto` is on.
        if config.oracle.auto {
            eprintln!(
                "zxmr_module: account {} posts prices by itself (oracle.auto): a hot account, for a testnet only",
                config.account_hex(Role::Oracle)
            );
        }
        // The program's check, once LEZ answers (again on each call until it does).
        let svc = self.clone();
        std::thread::spawn(move || {
            svc.ensure_check(&svc.config());
        });
        if !self.s.worker.swap(true, Ordering::SeqCst) {
            let svc = self.clone();
            std::thread::spawn(move || {
                // What the last tick said, so that a standing problem is said once.
                let mut said = String::new();
                loop {
                    std::thread::sleep(ORACLE_TICK);
                    svc.oracle_tick(&mut said);
                }
            });
        }
    }

    fn config(&self) -> Config {
        locked(&self.s.config).clone()
    }

    /// Whether any job waits or runs.
    pub fn busy(&self) -> bool {
        self.s.jobs.busy()
    }

    // -- the zXMR program's check ---------------------------------------------

    /// The zXMR program's check: the kept one if it is for `config` and
    /// settled, else a new one, made with no lock held (it reads LEZ). None
    /// without a program configured.
    fn ensure_check(&self, config: &Config) -> Option<ProgramCheck> {
        if config.program_id.is_empty() {
            return None;
        }
        let program = crate::hash(&config.program_id).ok()?;
        let kept = locked(&self.s.check).clone();
        let lez = Guarded { inner: self.b.lez(), refuse: None, busy: self.busy_check(), progress: Progress::none() };
        let c = match verify::kept_or_new(kept.as_ref(), &lez, &program, config) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("zxmr_module: program check: {e}");
                return None;
            }
        };
        if kept.as_ref() != Some(&c) {
            if !c.settled() {
                eprintln!("zxmr_module: program not checked yet: {}", c.reason);
            } else if c.ok {
                eprintln!(
                    "zxmr_module: program {} verified: image id {} ({}), immutable {}{}",
                    c.program,
                    c.expected,
                    c.expected_from,
                    c.immutable.unwrap_or(false),
                    if c.allow_mutable { " (allowMutable: a devnet)" } else { "" }
                );
            } else {
                eprintln!("zxmr_module: program refused: {}", c.reason);
            }
        }
        *locked(&self.s.check) = Some(c.clone());
        Some(c)
    }

    fn busy_check(&self) -> Arc<dyn Fn() -> Option<String> + Send + Sync> {
        let s = Arc::clone(&self.s);
        Arc::new(move || s.uploading())
    }

    fn lez_for(&self, refuse: Option<String>, progress: &Progress) -> Guarded<B::L> {
        Guarded { inner: self.b.lez(), refuse, busy: self.busy_check(), progress: progress.clone() }
    }

    /// The module's logic on the current config, with the price-feed program
    /// filled in from this module's deploy when the config names none. It
    /// refuses every send until the zXMR program has passed its check.
    fn zxmr(&self, password: Option<String>, progress: &Progress) -> Z<B> {
        let mut config = self.config();
        let refuse = match (config.program_id.is_empty(), self.ensure_check(&config)) {
            (true, _) => None,
            (false, Some(c)) if c.ok => None,
            (false, Some(c)) => Some(c.reason),
            (false, None) => Some("the zXMR program is not checked yet".into()),
        };
        if config.feed_program.is_empty() {
            if let Some(a) = deploy::account_of(&locked(&self.s.deploys).records, Program::Feed) {
                config.feed_program = hex::encode(a);
            }
        }
        Zxmr {
            chain: Said { inner: self.b.chain(), progress: progress.clone() },
            wallet: Said { inner: self.b.wallet(password), progress: progress.clone() },
            lez: self.lez_for(refuse, progress),
            config,
        }
    }

    /// A read: its own client, nothing to tell.
    fn reader(&self) -> Z<B> {
        self.zxmr(None, &Progress::none())
    }

    // -- config -------------------------------------------------------------------

    /// Keep the config: on disk, and for the calls that follow.
    fn keep_config(&self, config: Config) -> Result<()> {
        let mut held = locked(&self.s.config);
        if let Some(path) = locked(&self.s.path).as_ref() {
            std::fs::write(path, serde_json::to_string_pretty(&config).expect("serializable"))
                .map_err(|e| format!("cannot save the config: {e}"))?;
        }
        *held = config;
        Ok(())
    }

    pub fn configure(&self, config_json: String) -> String {
        let mut config: Config = match serde_json::from_str(&config_json) {
            Ok(c) => c,
            Err(e) => return err(format!("bad config: {e}")),
        };
        if let Err(e) = config.address_network().and(config.check_accounts()).and(config.oracle.check()) {
            return err(e);
        }
        let named = |key: &str| serde_json::from_str::<Value>(&config_json).is_ok_and(|v| v.get(key).is_some());
        let before = self.config();
        // A config that does not mention the oracle or the roles' accounts leaves them as they are.
        if !named("oracle") {
            config.oracle = before.oracle.clone();
        }
        if !named("accounts") {
            config.accounts = before.accounts.clone();
        }
        // The oracle's account is not swapped under the feeds it keeps fresh, by any route.
        if config.account_hex(Role::Oracle) != before.account_hex(Role::Oracle) {
            if let Some(why) = roles::oracle_refusal(&before) {
                return err(why);
            }
        }
        if let Err(e) = self.keep_config(config.clone()) {
            return err(e);
        }
        reply(Ok(self.ensure_check(&config)))
    }

    pub fn get_config(&self) -> String {
        reply(Ok(self.config()))
    }

    // -- reads ----------------------------------------------------------------------

    /// `value` as the module writes records ([`view`]).
    fn json<T: serde::Serialize + ?Sized>(&self, config: &Config, value: &T) -> Result<Value> {
        view::to_json(value, config.address_network().ok())
    }

    fn view_reply<T: serde::Serialize>(&self, config: &Config, r: Result<T>) -> String {
        reply_value(r.and_then(|v| self.json(config, &v)))
    }

    /// Each market against the attestation module's verified attestation.
    fn market_checks(&self, verified: &Value) -> Result<Vec<MarketCheck>> {
        let markets = self.reader().list_kind(Kind::Market)?.market;
        Ok(markets
            .iter()
            .map(|m| verify::check_market(m.id, &m.source.program, &m.source.image_id, verified))
            .collect())
    }

    pub fn verification(&self) -> String {
        let run = || -> Result<Value> {
            let config = self.config();
            let program = self.ensure_check(&config);
            let (attestation, error) = match self.b.attestation_call("program_check") {
                Ok(v) => (v, None),
                Err(e) => (Value::Null, Some(e)),
            };
            let markets = if config.program_id.is_empty() { Vec::new() } else { self.market_checks(&attestation)? };
            let mut v = json!({ "program": program, "attestation": attestation, "markets": markets });
            if let Some(e) = error {
                v["attestationError"] = Value::String(e);
            }
            Ok(v)
        };
        reply_value(run())
    }

    pub fn wallet_support(&self) -> String {
        ok(json!({
            "viewKey": true,
            "txKey": true,
            "receivedOutputs": true,
            "signedKeyImages": true,
            "signWithSpendKey": true,
            // Without the password, through monero_wallet_backend's automation
            // when it has it (wallet_automation).
            "backendAutomation": true,
        }))
    }

    pub fn wallet_automation(&self) -> String {
        let status = match self.b.automation_grants() {
            Ok(grants) => grants,
            Err(e) => {
                return ok(json!({
                    "available": false, "module": THIS_MODULE, "grants": [], "wallet": null, "error": e,
                }))
            }
        };
        let mine: Vec<&wallet::Grant> = wallet::grants_for(&status, THIS_MODULE);
        let (chosen, error) = match wallet::duty_wallet(&status, THIS_MODULE) {
            Ok(w) => (Value::String(w), Value::Null),
            Err(e) => (Value::Null, Value::String(e)),
        };
        ok(json!({ "available": true, "module": THIS_MODULE, "grants": mine, "wallet": chosen, "error": error }))
    }

    pub fn reserve_message(&self, market: u64) -> String {
        reply(self.reader().reserve_text(market))
    }

    pub fn attestation_choice(&self, program: String, image_id: String, exposure_cap: String) -> String {
        let run = || {
            let program = crate::hash(&program).map_err(|e| format!("program: {e}"))?;
            let image_id = crate::hash(&image_id).map_err(|e| format!("image id: {e}"))?;
            let cap = match opt(&exposure_cap) {
                Some(c) => Some(c.parse::<u128>().map_err(|e| format!("exposure cap: {e}"))?),
                None => None,
            };
            self.reader().attestation_choice(&program, image_id, cap)
        };
        reply(run())
    }

    pub fn encode(&self, instruction_json: String) -> String {
        let ix = self.instruction(&instruction_json);
        reply(ix.and_then(|ix| borsh::to_vec(&ix).map(hex::encode).map_err(|e| e.to_string())))
    }

    fn instruction(&self, json: &str) -> Result<Instruction> {
        crate::instruction_from_json(json, self.config().address_network()?)
    }

    pub fn state(&self) -> String {
        let config = self.config();
        self.view_reply(&config, self.reader().root().map(|r| r.head))
    }

    fn get_record(&self, config: &Config, kind: &str, id: u64) -> Result<Value> {
        let z = self.reader();
        let records = match Kind::parse(kind)? {
            Kind::Market => self.json(config, &z.list(&[id], |p, id| p.bridge.market(id).cloned())?)?,
            Kind::Vault => self.json(config, &z.list(&[id], |p, id| p.bridge.vault(id).cloned())?)?,
            Kind::Deposit => self.json(config, &z.list(&[id], |p, id| p.bridge.deposit(id).cloned())?)?,
            Kind::Redemption => self.json(config, &z.list(&[id], |p, id| p.bridge.redemption(id).cloned())?)?,
            Kind::Handover => self.json(config, &z.list(&[id], |p, id| p.bridge.handover(id).cloned())?)?,
        };
        Ok(records.get(0).cloned().unwrap_or(Value::Null))
    }

    pub fn get(&self, kind: String, id: u64) -> String {
        reply_value(self.get_record(&self.config(), &kind, id))
    }

    pub fn list(&self, kind: String) -> String {
        let run = || {
            let kind = Kind::parse(&kind)?;
            let all = self.json(&self.config(), &self.reader().list_kind(kind)?)?;
            Ok(all[kind.name()].clone())
        };
        reply_value(run())
    }

    pub fn records(&self) -> String {
        let run = || -> Result<Value> {
            let config = self.config();
            let generation = locked(&self.s.records).generation;
            let json = self.json(&config, &self.reader().records()?)?;
            // What the view shows is what the curator's calls work on.
            if let Ok(records) = curate::model::Records::from_json(&json) {
                self.keep_records(generation, records);
            }
            Ok(json)
        };
        reply_value(run())
    }

    /// Keep `records` for the curator's calls, unless something was sent since
    /// `generation` (they predate it).
    fn keep_records(&self, generation: u64, records: curate::model::Records) {
        let mut slot = locked(&self.s.records);
        if slot.generation == generation {
            slot.records = Some(Arc::new(records));
        }
    }

    /// What was sent changes the records: the next curator's call reads them.
    fn forget_records(&self) {
        let mut slot = locked(&self.s.records);
        slot.generation += 1;
        slot.records = None;
    }

    /// The records the curator's calls work on: those `records` last read, or
    /// read now (with no lock held).
    fn curate_records(&self) -> Result<Arc<curate::model::Records>> {
        let (generation, kept) = {
            let slot = locked(&self.s.records);
            (slot.generation, slot.records.clone())
        };
        if let Some(r) = kept {
            return Ok(r);
        }
        let config = self.config();
        let read = Arc::new(curate::model::Records::from_json(&self.json(&config, &self.reader().records()?)?)?);
        let mut slot = locked(&self.s.records);
        if slot.generation == generation {
            slot.records = Some(Arc::clone(&read));
        }
        Ok(read)
    }

    pub fn token(&self, market: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::hash(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            self.reader().token(market, holder)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn collateral(&self, market: u64, index: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::hash(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            let index = u16::try_from(index).map_err(|_| format!("no collateral {index}"))?;
            self.reader().collateral(market, index, holder)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn oracle_status(&self) -> String {
        self.view_reply(&self.config(), self.reader().oracle_status())
    }

    pub fn token_info(&self, token: String) -> String {
        let run = || self.reader().token_info(crate::oracle::parse_asset(&token)?);
        self.view_reply(&self.config(), run())
    }

    pub fn feed_check(&self, feed: String, token: String) -> String {
        let run = || {
            let feed = crate::hash(&feed).map_err(|e| format!("feed: {e}"))?;
            self.reader().feed_check(&feed, &crate::oracle::parse_asset(&token)?)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn forge_status(&self) -> String {
        let z = self.reader();
        ok(crate::forge::status(&z.chain, &self.lez_for(None, &Progress::none()), &z.config))
    }

    // -- the curator's logic ------------------------------------------------------

    /// The parameters' labels and the wizard's constants, for the network the
    /// module is set to: a test network's market starts with a timelock of
    /// 10 minutes, typed in minutes; mainnet's keeps 72 hours, in days.
    pub fn curate_meta(&self) -> String {
        ok(curate::meta(curate::params::is_test(&self.config().network)))
    }

    /// The context a call of `role`'s pages takes with its question: what
    /// the client knows, and the account of that role, which is the module's
    /// own: the account a page shows and the one an action signs as are one.
    fn env_as(&self, env_json: &str, role: Role) -> Result<curate::model::Env> {
        let mut env = curate::model::Env::from_json(env_json)?;
        env.account = self.config().account_hex(role);
        Ok(env)
    }

    pub fn curate_view(&self, market: u64, env_json: String) -> String {
        let run = || -> Result<Value> {
            let env = self.env_as(&env_json, Role::Curator)?;
            let records = self.curate_records()?;
            curate::view(&records, market, &env)
        };
        reply_value(run())
    }

    pub fn curate_plan(&self, action: String, market: u64, args_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let args: Value = if args_json.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&args_json).map_err(|e| format!("args: {e}"))?
            };
            let env = self.env_as(&env_json, Role::Curator)?;
            let records = self.curate_records()?;
            Ok(curate::plan(&records, &action, market, &args, &env))
        };
        reply_value(run())
    }

    pub fn curate_wizard(&self, request_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let request: Value = serde_json::from_str(&request_json).map_err(|e| format!("request: {e}"))?;
            curate::wizard(&request, &self.env_as(&env_json, Role::Curator)?)
        };
        reply_value(run())
    }

    // -- the operator's logic -----------------------------------------------------

    pub fn operate_view(&self, request_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let request: Value = if request_json.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&request_json).map_err(|e| format!("request: {e}"))?
            };
            let env = self.env_as(&env_json, Role::Operator)?;
            let records = self.curate_records()?;
            crate::operate::view(&records, &request, &env)
        };
        reply_value(run())
    }

    // -- the accounts of the roles --------------------------------------------------

    /// What each role acts as: `{ curator, operator, oracle, user }`, each
    /// `{ account (hex, "" for none), source (chosen | shared | none) }`
    /// ([`roles`]). The relayer's is `monero_attestation_module`'s `account`.
    pub fn role_accounts(&self) -> String {
        ok(self.config().roles_json())
    }

    fn attestation_read(&self, method: &str, args: Value) -> Result<Value> {
        self.b.attestation_request(method, args)
    }

    /// What the relayer's account holds in `monero_attestation_module`, and its
    /// config. Every read must answer: a stake that cannot be seen is not
    /// taken for none.
    fn relayer_state(&self) -> Result<(Value, roles::RelayerHolds)> {
        let config = self.attestation_read("get_config", json!([]))?;
        let configured = config["attestation"].as_str().is_some_and(|a| !roles::is_none(a));
        let null = Value::Null;
        let (attestation, relayer, push, disputes) = if configured {
            let attestation = self.attestation_read("attestation", json!([""]))?;
            let fraud = roles::RelayerHolds::read(&config, &attestation, &null, &null, &null).fraud_proof;
            let relayer = if fraud { self.attestation_read("relayer", json!(["", ""]))? } else { null.clone() };
            let push = self.attestation_read("push_status", json!([]))?;
            let disputes = if fraud { self.attestation_read("disputes", json!([]))? } else { null.clone() };
            (attestation, relayer, push, disputes)
        } else {
            (null.clone(), null.clone(), self.attestation_read("push_status", json!([])).unwrap_or(null.clone()), null)
        };
        let holds = roles::RelayerHolds::read(&config, &attestation, &relayer, &push, &disputes);
        Ok((config, holds))
    }

    /// What changing `role`'s account to `to` would do, before it happens:
    /// `{ role, from, to, ok, refusal, warnings }`. `role` is `curator`,
    /// `operator`, `oracle`, `user` or `relayer`.
    fn change_for(&self, role: &str, to: &str) -> Result<roles::Change> {
        if role == roles::RELAYER {
            // What it holds that cannot be read is not taken for nothing: the change is refused, with why.
            let (config, holds) = match self.relayer_state() {
                Ok(read) => read,
                Err(e) => {
                    return Ok(roles::Change {
                        role: roles::RELAYER.to_owned(),
                        to: to.trim().to_ascii_lowercase(),
                        refusal: format!(
                            "The relayer's stake, headers and disputes could not be read, so its account is not changed: {e}"
                        ),
                        ..roles::Change::default()
                    })
                }
            };
            return Ok(roles::check_relayer_change(config["account"].as_str().unwrap_or(""), to, &holds));
        }
        let role = Role::parse(role)?;
        let config = self.config();
        // A transaction being sent refuses the change at once, without waiting on LEZ for the records.
        let sending = self.s.jobs.busy();
        let held = (|| -> Option<roles::Holdings> {
            let account = config.account_hex(role);
            if sending || account.is_empty() {
                return None;
            }
            let records = self.json(&config, &self.reader().records().ok()?).ok()?;
            Some(roles::holdings(&records, &account))
        })();
        Ok(roles::check_change(&config, role, to, sending, held))
    }

    pub fn account_change(&self, role: String, account: String) -> String {
        reply(self.change_for(&role, &account))
    }

    /// Act as `account` in `role` from now on, if the change is allowed
    /// (`account_change`): the role's account in this module's config, the
    /// rest kept; for the relayer, `monero_attestation_module`'s own `account`
    /// through its `configure`, the rest of its config kept. Answers with the
    /// change.
    pub fn choose_account(&self, role: String, account: String) -> String {
        let run = || -> Result<Value> {
            let change = self.change_for(&role, &account)?;
            if !change.ok {
                return Err(change.refusal);
            }
            if role == roles::RELAYER {
                let mut att = self.attestation_read("get_config", json!([]))?;
                att["account"] = Value::String(change.to.clone());
                self.attestation_read("configure", json!([att.to_string()]))?;
            } else {
                let role = Role::parse(&role)?;
                let mut config = self.config();
                config.accounts.set(role, change.to.clone());
                self.keep_config(config.clone())?;
                self.ensure_check(&config);
            }
            Ok(json!({ "change": change, "roles": self.config().roles_json() }))
        };
        reply_value(run())
    }

    // -- the oracle ---------------------------------------------------------------

    /// Keep a feed fresh (`keep`) or not, save the config (with the feed
    /// program it used, for the worker), and answer with the oracle's status.
    fn oracle_keep(&self, feed: &str, keep: bool, price: Option<u128>) -> Result<crate::oracle::OracleStatus> {
        let feed = crate::hash(feed).map_err(|e| format!("feed: {e}"))?;
        let z = self.reader();
        let oracle = z.oracle_keep_fresh(&feed, keep, price)?;
        self.keep_config(Config { oracle, feed_program: z.config.feed_program.clone(), ..self.config() })?;
        self.reader().oracle_status()
    }

    pub fn oracle_keep_fresh(&self, feed: String, price: String) -> String {
        let price = opt(price.trim()).map(|p| p.parse::<u128>().map_err(|e| format!("price: {e}"))).transpose();
        let r = price.and_then(|price| self.oracle_keep(&feed, true, price));
        self.view_reply(&self.config(), r)
    }

    pub fn oracle_stop_keeping(&self, feed: String) -> String {
        let r = self.oracle_keep(&feed, false, None);
        self.view_reply(&self.config(), r)
    }

    /// One look of the oracle's worker: while `oracle.auto` is on, queue the
    /// posts of the feeds that are due, as a job of the module's own (so that
    /// it sends in turn with the others). Reading what is due happens here,
    /// not in the queue. `said` is what the last tick said, so that a standing
    /// problem is said once.
    pub fn oracle_tick(&self, said: &mut String) {
        if !self.config().oracle.auto {
            said.clear();
            return;
        }
        let line = match self.reader().oracle_due() {
            Ok(due) if due.is_empty() => String::new(),
            Ok(_) => {
                let svc = self.clone();
                self.s.jobs.submit_unique("oracle", "Posting the price feeds", move |p| {
                    p.say("Reading the feeds");
                    let posted = svc.zxmr(None, p).oracle_refresh()?;
                    for q in &posted {
                        match &q.error {
                            None => eprintln!("zxmr_module: oracle posted {} to {}", q.price, hex::encode(q.feed)),
                            Some(e) => eprintln!("zxmr_module: oracle: {}: {e}", hex::encode(q.feed)),
                        }
                    }
                    svc.forget_records();
                    Ok(Value::Null)
                });
                String::new()
            }
            Err(e) => {
                let line = format!("oracle: {e}");
                if line != *said {
                    eprintln!("zxmr_module: {line}");
                }
                line
            }
        };
        *said = line;
    }

    // -- deploys ----------------------------------------------------------------------

    /// The program the config names for `program`, and which image id it must
    /// have.
    fn known(&self, config: &Config, program: Program, records: &deploy::Records) -> Result<Known> {
        Ok(match program {
            Program::Zxmr => {
                let (want, from) = verify::expected(config)?;
                (Some(config.program_id.clone()).filter(|p| !p.is_empty()), Some((hex::encode(want), from)))
            }
            Program::Attestation => {
                let configured = self
                    .b
                    .attestation_call("get_config")
                    .ok()
                    .and_then(|c| c["attestation"].as_str().map(str::to_owned))
                    .filter(|a| !a.is_empty());
                // The module's check says which image id it expects, for the
                // attestation it is pointed at.
                let expected = self.b.attestation_call("program_check").ok().and_then(|c| {
                    let same = c["program"]
                        .as_str()
                        .zip(configured.as_deref())
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
                    let id = c["expected"].as_str()?;
                    let from = if c["expectedFrom"] == "override" { "override" } else { "shipped" };
                    same.then(|| (id.to_owned(), from))
                });
                let configured = configured.or_else(|| records.get("attestation").map(|r| r.header.clone()));
                (configured, expected)
            }
            Program::Feed => {
                let (want, from) = verify::feed_expected(config)?;
                let configured = Some(config.feed_program.clone())
                    .filter(|p| !p.is_empty())
                    .or_else(|| records.get("feed").map(|r| r.header.clone()));
                (configured, Some((hex::encode(want), from)))
            }
            Program::Token | Program::Ata => {
                // The bridge names its token programs once it is initialized.
                let named = self
                    .reader()
                    .root()
                    .ok()
                    .map(|r| hex::encode(if program == Program::Token { r.tokens.token } else { r.tokens.ata }));
                (named, None)
            }
        })
    }

    /// Whether `program`'s root account holds state, for the two programs
    /// that have one.
    fn is_initialized(&self, program: Program, account: Option<&str>) -> Option<bool> {
        let id = crate::hash(account?).ok()?;
        match program {
            Program::Zxmr | Program::Attestation => {
                let a = self.b.lez().account(&hex::encode(zxmr_program_types::state_account(&id))).ok()?;
                let state = a["actor_states"]
                    .as_array()?
                    .iter()
                    .find(|s| s["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&hex::encode(id))));
                Some(state.is_some_and(|s| s["data"].as_str().is_some_and(|d| !d.is_empty())))
            }
            Program::Token | Program::Ata | Program::Feed => None,
        }
    }

    fn deploy_status_json(&self) -> Result<Value> {
        {
            let d = locked(&self.s.deploys);
            if let Some(busy) = d.running {
                return Ok(deploy::while_uploading(d.last.as_ref(), busy, &d.records, now_ms()));
            }
        }
        let status = self.read_deploy_status()?;
        locked(&self.s.deploys).last = Some(status.clone());
        Ok(status)
    }

    fn read_deploy_status(&self) -> Result<Value> {
        let config = self.config();
        let lez = self.b.lez();
        let ready = deploy::readiness(&config, &lez);
        let (records, running) = {
            let d = locked(&self.s.deploys);
            (d.records.clone(), d.running)
        };
        let now = now_ms();
        let mut programs = Vec::new();
        for program in Program::ALL {
            let (configured, expected) = self.known(&config, program, &records)?;
            let record = records.get(program.name());
            let known = deploy::Known {
                program,
                initialized: None,
                configured,
                expected,
                allow_mutable: config.allow_mutable && program == Program::Zxmr,
                running: running == Some(program),
                record,
            };
            let mut s = deploy::status(&lez, &known, now);
            let initialized = self.is_initialized(program, s["program"].as_str());
            s["initialized"] = initialized.map_or(Value::Null, Value::Bool);
            programs.push(s);
        }
        Ok(json!({
            "ready": ready,
            "account": config.account_hex(Role::Curator),
            "role": Role::Curator.name(),
            "programs": programs
        }))
    }

    pub fn deploy_status(&self) -> String {
        reply_value(self.deploy_status_json())
    }

    /// Make a program's accounts and upload it in the background. The
    /// accounts are made with no lock held, the upload is reserved first so
    /// that a second one is refused meanwhile.
    fn start_deploy(&self, program: &str, path: &str) -> Result<Value> {
        let program = Program::parse(program)?;
        let config = self.config();
        let records = {
            let mut d = locked(&self.s.deploys);
            if let Some(busy) = d.running {
                return Err(format!("{} is being deployed: one at a time", busy.name()));
            }
            d.running = Some(program);
            d.records.clone()
        };
        let release = |why: String| {
            locked(&self.s.deploys).running = None;
            why
        };
        let lez = self.b.lez();
        let ready = deploy::readiness(&config, &lez);
        if !ready.ok {
            return Err(release(ready.reason));
        }
        let (record, binary) = deploy::prepare(&lez, program, path, &records, now_ms()).map_err(release)?;
        {
            let mut d = locked(&self.s.deploys);
            d.records.insert(program.name().to_owned(), record.clone());
            d.save();
        }
        let summary = json!({ "program": program.name(), "header": record.header, "segments": record.segments.len() });
        let svc = self.clone();
        let payer = config.account_hex(Role::Curator);
        std::thread::spawn(move || {
            eprintln!(
                "zxmr_module: deploying {} at {} in {} segments",
                program.name(),
                record.header,
                record.segments.len()
            );
            let outcome = svc.b.lez().upload(&record.header, &record.segments, &binary, &payer);
            match &outcome {
                Ok(()) => eprintln!("zxmr_module: deployed {} at {}", program.name(), record.header),
                Err(e) => eprintln!("zxmr_module: deploying {} failed: {e}", program.name()),
            }
            let finished = deploy::finished(record, outcome, now_ms());
            let mut d = locked(&svc.s.deploys);
            d.records.insert(program.name().to_owned(), finished);
            d.running = None;
            d.save();
        });
        Ok(summary)
    }

    pub fn deploy(&self, program: String, path: String) -> String {
        reply_value(self.start_deploy(&program, &path))
    }

    // -- jobs: the calls that send -------------------------------------------------

    /// Queue `work` as a job and answer with it at once (`job_status`'s
    /// shape). The records the curator's calls hold are dropped when it ends,
    /// as a send changes them.
    fn job(
        &self,
        kind: &'static str,
        label: &str,
        work: impl FnOnce(&Service<B>, &Progress) -> Result<Value> + Send + 'static,
    ) -> String {
        let svc = self.clone();
        let id = self.s.jobs.submit(kind, label, move |p| {
            p.say("Reading the program's state from LEZ");
            let done = work(&svc, p);
            svc.forget_records();
            done
        });
        reply_value(self.s.jobs.status(id))
    }

    /// A job that builds one instruction (wallet and chain asked for what it
    /// needs) and submits it.
    fn send_job(
        &self,
        kind: &'static str,
        label: &str,
        wallet_password: &str,
        build: impl FnOnce(&Z<B>) -> Result<Instruction> + Send + 'static,
    ) -> String {
        let password = opt(wallet_password).map(str::to_owned);
        self.job(kind, label, move |s, p| {
            let z = s.zxmr(password, p);
            let ix = build(&z)?;
            to_value(z.submit(&ix))
        })
    }

    pub fn job_status(&self, job: JobId) -> String {
        reply_value(self.s.jobs.status(job))
    }

    pub fn submit(&self, instruction_json: String) -> String {
        let ix = match self.instruction(&instruction_json) {
            Ok(ix) => ix,
            Err(e) => return err(e),
        };
        let op = serde_json::from_str::<Value>(&instruction_json)
            .ok()
            .and_then(|v| v["op"].as_str().map(|o| o.replace('_', " ")));
        let label = op.map_or_else(|| "Sending an instruction to LEZ".to_owned(), |o| format!("Sending {o} to LEZ"));
        self.send_job("submit", &label, "", move |_| Ok(ix))
    }

    pub fn register_vault(
        &self,
        market: u64,
        collateral_index: u64,
        reserve: String,
        collateral: String,
        terms_json: String,
        wallet_password: String,
    ) -> String {
        let args = (|| -> Result<(u16, u128, DepositTerms)> {
            let index = u16::try_from(collateral_index).map_err(|_| "collateral index out of range")?;
            let collateral: u128 = collateral.parse().map_err(|e| format!("collateral: {e}"))?;
            let terms: DepositTerms = serde_json::from_str(&terms_json).map_err(|e| format!("terms: {e}"))?;
            Ok((index, collateral, terms))
        })();
        match args {
            Err(e) => err(e),
            Ok((index, collateral, terms)) => {
                self.send_job("register_vault", "Opening a vault", &wallet_password, move |z| {
                    z.register_vault(market, index, &reserve, collateral, terms)
                })
            }
        }
    }

    pub fn prove_deposit(
        &self,
        deposit: u64,
        txid: String,
        reserve: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        self.send_job("prove_deposit", "Proving a deposit's payment", &wallet_password, move |z| {
            z.prove_deposit(deposit, &txid, &reserve, opt(&tx_key))
        })
    }

    pub fn register_deposit_key_image(&self, deposit: u64, wallet_password: String) -> String {
        self.send_job("register_deposit_key_image", "Registering a deposit's key image", &wallet_password, move |z| {
            z.register_deposit_key_image(deposit)
        })
    }

    pub fn register_handover_key_image(&self, handover: u64, wallet_password: String) -> String {
        self.send_job("register_handover_key_image", "Registering a handover's key image", &wallet_password, move |z| {
            z.register_handover_key_image(handover)
        })
    }

    pub fn report_spend(&self, vault: u64, txid: String) -> String {
        self.send_job("report_spend", "Reporting a spend of a vault's reserve", "", move |z| {
            z.report_spend(vault, &txid)
        })
    }

    pub fn justify_spend(
        &self,
        vault: u64,
        txid: String,
        payments_json: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        let payments: Vec<Payment> = match serde_json::from_str(&payments_json) {
            Ok(p) => p,
            Err(e) => return err(format!("payments: {e}")),
        };
        let password = opt(&wallet_password).map(str::to_owned);
        self.job("justify_spend", "Justifying a spend of a vault's reserve", move |s, p| {
            let z = s.zxmr(password, p);
            let steps = z.justify_spend(vault, &txid, &payments, opt(&tx_key))?;
            let n = steps.len();
            let mut returned = Vec::with_capacity(n);
            for (i, ix) in steps.iter().enumerate() {
                p.stage(&format!("Transaction {} of {n}", i + 1));
                returned.push(z.submit(ix).map_err(|e| format!("step {i}: {e}"))?);
            }
            to_value(Ok(returned))
        })
    }

    pub fn initialize(&self, token: String, ata: String) -> String {
        let tokens = (|| -> Result<TokenPrograms> {
            let from = |given: &str, program: Program| -> Result<[u8; 32]> {
                match opt(given) {
                    Some(h) => crate::hash(h).map_err(|e| format!("{}: {e}", program.name())),
                    None => deploy::account_of(&locked(&self.s.deploys).records, program)
                        .ok_or_else(|| format!("no {} program is deployed here: give its id", program.name())),
                }
            };
            Ok(TokenPrograms { token: from(&token, Program::Token)?, ata: from(&ata, Program::Ata)? })
        })();
        match tokens {
            Err(e) => err(e),
            Ok(tokens) => self.job("initialize", "Starting the bridge", move |s, p| {
                s.zxmr(None, p).initialize(tokens)?;
                Ok(Value::Null)
            }),
        }
    }

    pub fn create_token(&self, market: u64) -> String {
        self.job("create_token", "Creating a market's token", move |s, p| s.zxmr(None, p).create_token(market))
    }

    pub fn feed_create(&self, quote: String) -> String {
        let quote = match crate::oracle::parse_asset(&quote) {
            Ok(q) => q,
            Err(e) => return err(e),
        };
        self.job("feed_create", "Creating a price feed", move |s, p| {
            let config = s.config();
            let feed = s.zxmr(None, p).feed_create(quote)?;
            s.json(&config, &feed)
        })
    }

    pub fn feed_post(&self, feed: String, price: String) -> String {
        let args = (|| -> Result<([u8; 32], u128)> {
            let feed = crate::hash(&feed).map_err(|e| format!("feed: {e}"))?;
            let price: u128 = price.trim().parse().map_err(|e| format!("price: {e}"))?;
            Ok((feed, price))
        })();
        match args {
            Err(e) => err(e),
            Ok((feed, price)) => self.job("feed_post", "Posting a price", move |s, p| {
                let config = s.config();
                let posted = s.zxmr(None, p).feed_post(&feed, price)?;
                s.json(&config, &posted)
            }),
        }
    }

    pub fn forge_header(&self) -> String {
        // As before it was a job: a second click while one is pushed is refused, not queued behind it.
        if self.s.jobs.has("forge_header") {
            return err("a false header is being pushed already: wait for it");
        }
        self.job("forge_header", "Pushing a false header", move |s, p| {
            let z = s.zxmr(None, p);
            // Not the zXMR program's: the false header goes to the attestation.
            let lez = s.lez_for(None, p);
            crate::forge::forge(&z.chain, &lez, &z.config, &|step| p.stage(step))
        })
    }
}

fn to_value<T: serde::Serialize>(r: Result<T>) -> Result<Value> {
    r.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_send_is_judged_by_the_states_it_went_through() {
        let sent = r#"{"success":true,"tx_hash":"ab12"}"#;
        let in_block = |_: &str| Ok(true);
        let tx = |_: &str| Ok(r#"{"block_id":1234,"receipt":{"success":true}}"#.to_owned());
        // Included: the block's id is added.
        let ok = judge(sent, in_block, tx).unwrap();
        assert_eq!(ok["block_id"], 1234);
        assert_eq!(ok["tx_hash"], "ab12");
        // A block id LEZ gives as text is read too.
        let text = |_: &str| Ok(r#"{"block_id":"77","receipt":{"success":true}}"#.to_owned());
        assert_eq!(judge(sent, in_block, text).unwrap()["block_id"], 77);
        // No block id known: still included.
        let none = |_: &str| Ok("{}".to_owned());
        assert!(judge(sent, in_block, none).unwrap().get("block_id").is_none());
        // Refused: nothing was sent.
        let refused = judge(r#"{"success":false,"error":"nonce too low"}"#, in_block, tx).unwrap_err();
        assert_eq!(refused, "Refused by LEZ, nothing was sent: nonce too low");
        // Sent but not in a block in time.
        let late = judge(sent, |_| Ok(false), tx).unwrap_err();
        assert!(late.starts_with("Sent, but not included in a LEZ block in time (transaction ab12)."), "{late}");
        // Failed in a block.
        let bad = |_: &str| Ok(r#"{"block_id":9,"receipt":{"success":false}}"#.to_owned());
        let failed = judge(sent, in_block, bad).unwrap_err();
        assert!(
            failed.starts_with("Failed: included in LEZ block 9, but the program refused it there (ab12)"),
            "{failed}"
        );
        // LEZ not answering is its own error.
        assert_eq!(judge(sent, |_| Err("lez_core: timeout".into()), tx).unwrap_err(), "lez_core: timeout");
    }
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{mpsc, Condvar};
    use std::time::{Duration, Instant};

    use super::*;

    /// A door the mock LEZ's calls wait at while it is shut: a slow LEZ.
    struct Gate {
        open: Mutex<bool>,
        changed: Condvar,
        /// How many calls reached it.
        reached: AtomicUsize,
    }

    impl Gate {
        fn new() -> Arc<Gate> {
            Arc::new(Gate { open: Mutex::new(true), changed: Condvar::new(), reached: AtomicUsize::new(0) })
        }

        fn shut(&self) {
            self.reached.store(0, Ordering::SeqCst);
            *locked(&self.open) = false;
        }

        fn open(&self) {
            *locked(&self.open) = true;
            self.changed.notify_all();
        }

        fn pass(&self) {
            self.reached.fetch_add(1, Ordering::SeqCst);
            let mut open = locked(&self.open);
            while !*open {
                open = self.changed.wait(open).unwrap();
            }
        }

        /// Wait until `n` calls are held at the door.
        fn until_reached(&self, n: usize) {
            let start = Instant::now();
            while self.reached.load(Ordering::SeqCst) < n {
                assert!(start.elapsed() < Duration::from_secs(10), "no call reached the gate");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// LEZ as a slow service: its reads, its account making and its upload
    /// each wait at their own door.
    struct World {
        reads: Arc<Gate>,
        accounts: Arc<Gate>,
        upload: Arc<Gate>,
        made: AtomicUsize,
        /// What `monero_attestation_module` answers by method; an unlisted one fails.
        att: Mutex<BTreeMap<String, Value>>,
        /// The configs sent to its `configure`.
        configured: Mutex<Vec<Value>>,
    }

    struct SlowLez(Arc<World>);

    impl Lez for SlowLez {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("mock: nothing is sent".into())
        }
        fn account(&self, _: &str) -> Result<Value> {
            self.0.reads.pass();
            Ok(Value::Null)
        }
        fn native_balance(&self, _: &str) -> Result<u128> {
            Ok(1_000_000)
        }
        fn new_account(&self) -> Result<String> {
            self.0.accounts.pass();
            Ok(hex::encode([u8::try_from(self.0.made.fetch_add(1, Ordering::SeqCst) + 1).unwrap(); 32]))
        }
        fn upload(&self, _: &str, _: &[String], _: &[u8], _: &str) -> Result<()> {
            self.0.upload.pass();
            Ok(())
        }
    }

    struct NoChain;
    impl Chain for NoChain {
        fn evidence(&self, _: &str) -> Result<Evidence> {
            Err("mock: no node".into())
        }
    }

    struct NoWallet;
    impl Wallet for NoWallet {
        fn tx_key(&self, _: &str) -> Result<Vec<u8>> {
            Err("mock: no wallet".into())
        }
        fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
            Err("mock: no wallet".into())
        }
        fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
            Err("mock: no wallet".into())
        }
        fn sign_with_spend_key(&self, _: &str, _: &str) -> Result<String> {
            Err("mock: no wallet".into())
        }
        fn view_secret(&self) -> Result<Hash> {
            Err("mock: no wallet".into())
        }
    }

    struct Mock(Arc<World>);

    impl Backends for Mock {
        type C = NoChain;
        type W = NoWallet;
        type L = SlowLez;
        fn chain(&self) -> NoChain {
            NoChain
        }
        fn wallet(&self, _: Option<String>) -> NoWallet {
            NoWallet
        }
        fn lez(&self) -> SlowLez {
            SlowLez(Arc::clone(&self.0))
        }
        fn attestation_call(&self, _: &str) -> Result<Value> {
            Err("mock: no attestation module".into())
        }
        fn attestation_request(&self, method: &str, args: Value) -> Result<Value> {
            if method == "configure" {
                let config: Value = serde_json::from_str(args[0].as_str().unwrap()).unwrap();
                locked(&self.0.att).insert("get_config".into(), config.clone());
                locked(&self.0.configured).push(config);
                return Ok(Value::Null);
            }
            locked(&self.0.att).get(method).cloned().ok_or_else(|| format!("mock: {method} fails"))
        }
        fn automation_grants(&self) -> Result<Vec<wallet::Grant>> {
            Err("mock: no backend".into())
        }
    }

    fn setup() -> (Service<Mock>, Arc<World>) {
        let world = Arc::new(World {
            reads: Gate::new(),
            accounts: Gate::new(),
            upload: Gate::new(),
            made: 0.into(),
            att: Mutex::new(BTreeMap::new()),
            configured: Mutex::new(Vec::new()),
        });
        let svc = Service::new(Mock(Arc::clone(&world)));
        let config = json!({
            "network": "regtest",
            "programId": hex::encode([0x11; 32]),
            "account": hex::encode([0x22; 32]),
            "allowMutable": true,
        });
        let r: Value = serde_json::from_str(&svc.configure(config.to_string())).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        (svc, world)
    }

    /// `f` on its own thread: its answer, or a failure if it takes longer than a second.
    fn within_a_second<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|_| panic!("{what} waited for another call"))
    }

    fn parsed(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    /// The calls that need nothing from LEZ answer at once, whatever else runs.
    fn the_other_calls_answer(svc: &Service<Mock>) {
        let s = svc.clone();
        let (config, support, encoded, unknown) = within_a_second("a call that reads nothing", move || {
            (
                s.get_config(),
                s.wallet_support(),
                s.encode(r#"{"op":"execute","market":1,"change":1}"#.into()),
                s.job_status(999),
            )
        });
        assert_eq!(parsed(&config)["result"]["network"], "regtest");
        assert_eq!(parsed(&support)["ok"], true);
        assert_eq!(parsed(&encoded)["ok"], true);
        assert_eq!(parsed(&unknown)["ok"], false);
        // And no lock a call needs is held by whoever is waiting.
        assert!(svc.s.config.try_lock().is_ok());
        assert!(svc.s.check.try_lock().is_ok());
        assert!(svc.s.deploys.try_lock().is_ok());
        assert!(svc.s.records.try_lock().is_ok());
    }

    #[test]
    fn a_read_that_waits_for_lez_holds_up_no_other_call() {
        let (svc, world) = setup();
        world.reads.shut();
        let reading = {
            let s = svc.clone();
            std::thread::spawn(move || s.records())
        };
        world.reads.until_reached(1);
        the_other_calls_answer(&svc);
        // A second read waits at LEZ too; the two do not wait for each other's lock.
        let second = {
            let s = svc.clone();
            std::thread::spawn(move || s.state())
        };
        world.reads.until_reached(2);
        the_other_calls_answer(&svc);
        world.reads.open();
        for r in [reading.join().unwrap(), second.join().unwrap()] {
            assert_eq!(parsed(&r)["ok"], false, "the mock LEZ holds no program: {r}");
        }
    }

    #[test]
    fn the_programs_check_reads_lez_with_no_lock_held() {
        let (svc, world) = setup();
        world.reads.shut();
        let config = svc.config();
        let checking = {
            let s = svc.clone();
            std::thread::spawn(move || s.ensure_check(&config))
        };
        world.reads.until_reached(1);
        assert!(svc.s.check.try_lock().is_ok(), "the check's lock is held while LEZ is read");
        the_other_calls_answer(&svc);
        world.reads.open();
        let c = checking.join().unwrap().expect("a check");
        assert_eq!(c.code, "unreadable");
    }

    #[test]
    fn a_send_is_a_job_and_nothing_waits_for_it() {
        let (svc, world) = setup();
        world.reads.shut();
        let ix = r#"{"op":"execute","market":1,"change":1}"#;
        let asked = Instant::now();
        let first = parsed(&svc.submit(ix.into()));
        assert!(asked.elapsed() < Duration::from_secs(1));
        assert_eq!(first["ok"], true, "{first}");
        let job = first["result"]["job"].as_u64().unwrap();
        assert_eq!(first["result"]["kind"], "submit");
        assert_eq!(first["result"]["label"], "Sending execute to LEZ");
        // It runs: reading the program from a LEZ that does not answer.
        world.reads.until_reached(1);
        let running = parsed(&svc.job_status(job))["result"].clone();
        assert_eq!(running["state"], "running");
        assert!(
            running["text"]
                .as_str()
                .unwrap()
                .starts_with("Sending execute to LEZ: Reading the program's state from LEZ ("),
            "{running}"
        );
        // A second send waits behind it and says so.
        let second = parsed(&svc.submit(ix.into()))["result"].clone();
        assert_eq!(second["state"], "queued");
        assert_eq!(second["text"], "Sending execute to LEZ: waiting for 1 other job");
        the_other_calls_answer(&svc);
        // A bad instruction fails at once and makes no job.
        let bad = parsed(&svc.submit(r#"{"op":"nonsense"}"#.into()));
        assert_eq!(bad["ok"], false);
        world.reads.open();
        let start = Instant::now();
        while svc.busy() {
            assert!(start.elapsed() < Duration::from_secs(10), "the jobs never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        for id in [job, job + 1] {
            let s = parsed(&svc.job_status(id))["result"].clone();
            assert_eq!(s["state"], "failed", "the mock LEZ holds no program: {s}");
            assert!(s["error"].as_str().unwrap().contains("wallet_closed"), "{s}");
        }
    }

    #[test]
    fn a_send_makes_the_curators_records_be_read_again_and_a_read_before_it_is_not_kept() {
        let (svc, _world) = setup();
        let generation = locked(&svc.s.records).generation;
        let records = || curate::model::Records::from_json(&json!({})).unwrap();
        svc.keep_records(generation, records());
        assert!(locked(&svc.s.records).records.is_some());
        svc.forget_records();
        assert!(locked(&svc.s.records).records.is_none());
        // A read that began before the send is out of date once it ends.
        svc.keep_records(generation, records());
        assert!(locked(&svc.s.records).records.is_none());
        svc.keep_records(generation + 1, records());
        assert!(locked(&svc.s.records).records.is_some());
    }

    /// A RISC Zero binary whose user ELF is `user` bytes (deploy.rs's tests').
    fn binary(user: usize) -> Vec<u8> {
        let mut b = b"R0BF".to_vec();
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&(user as u32).to_le_bytes());
        b.extend(std::iter::repeat_n(1u8, user));
        b.extend_from_slice(&[2; 100]);
        b
    }

    fn program_file(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("zxmr-service-{}-{name}", std::process::id()));
        std::fs::write(&path, binary(10)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn making_a_deploys_accounts_holds_no_lock() {
        let (svc, world) = setup();
        let path = program_file("accounts.bin");
        world.accounts.shut();
        let deploying = {
            let s = svc.clone();
            std::thread::spawn(move || s.deploy("token".into(), path))
        };
        world.accounts.until_reached(1);
        the_other_calls_answer(&svc);
        // The status answers, with the upload reserved; a second deploy is refused.
        let s = svc.clone();
        let status = within_a_second("deploy_status", move || s.deploy_status());
        assert_eq!(parsed(&status)["result"]["busy"], "token");
        let again = parsed(&svc.deploy("ata".into(), program_file("again.bin")));
        assert!(again["error"].as_str().unwrap().contains("token is being deployed"), "{again}");
        world.accounts.open();
        assert_eq!(parsed(&deploying.join().unwrap())["ok"], true);
    }

    #[test]
    fn while_a_program_uploads_reads_answer_and_lez_reads_fail_at_once() {
        let (svc, world) = setup();
        world.upload.shut();
        let started = parsed(&svc.deploy("token".into(), program_file("upload.bin")));
        assert_eq!(started["ok"], true, "{started}");
        world.upload.until_reached(1);
        // lez_core answers nothing else now: a read of LEZ would wait for the upload's end.
        world.reads.shut();
        the_other_calls_answer(&svc);
        let s = svc.clone();
        let (state, status, job) =
            within_a_second("a read while an upload runs", move || (s.state(), s.deploy_status(), s.create_token(1)));
        let state = parsed(&state);
        assert_eq!(state["ok"], false);
        assert!(
            state["error"].as_str().unwrap().starts_with("lez_busy: LEZ Core is uploading the token program"),
            "{state}"
        );
        let status = parsed(&status)["result"].clone();
        assert_eq!(status["busy"], "token");
        let token = status["programs"].as_array().unwrap().iter().find(|p| p["name"] == "token").unwrap().clone();
        assert_eq!(token["state"], "deploying");
        // A send waits behind the upload as a job, which fails at once.
        let job = parsed(&job)["result"]["job"].as_u64().unwrap();
        let start = Instant::now();
        while svc.s.jobs.busy() {
            assert!(start.elapsed() < Duration::from_secs(5), "the job waited for the upload");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(parsed(&svc.job_status(job))["result"]["error"].as_str().unwrap().contains("lez_busy"));
        // The upload ends: LEZ is read again.
        world.upload.open();
        let start = Instant::now();
        while locked(&svc.s.deploys).running.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5), "the upload never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        world.reads.open();
        assert!(!parsed(&svc.state())["error"].as_str().unwrap().contains("lez_busy"));
    }

    #[test]
    fn a_second_false_header_is_refused_while_one_is_pushed() {
        let (svc, _world) = setup();
        let (release, gate) = mpsc::channel::<()>();
        let id = svc.s.jobs.submit("forge_header", "Pushing a false header", move |_| {
            gate.recv().map_err(|e| e.to_string())?;
            Ok(Value::Null)
        });
        let again = parsed(&svc.forge_header());
        assert_eq!(again["error"], "a false header is being pushed already: wait for it");
        release.send(()).unwrap();
        let start = Instant::now();
        while svc.s.jobs.status(id).unwrap()["state"] != "done" {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        // Once it is over, another may be pushed (here it fails at once: the mock has no attestation).
        assert_eq!(parsed(&svc.forge_header())["ok"], true);
    }

    #[test]
    fn the_oracle_queues_nothing_while_it_is_off() {
        let (svc, _world) = setup();
        let mut said = "an old problem".to_owned();
        svc.oracle_tick(&mut said);
        assert_eq!(said, "");
        assert!(!svc.busy());
    }

    const A: u8 = 0x22;
    const B: u8 = 0xb2;
    const C: u8 = 0xc3;

    fn roles(svc: &Service<Mock>) -> Value {
        parsed(&svc.role_accounts())["result"].clone()
    }

    fn who(n: u8) -> String {
        hex::encode([n; 32])
    }

    #[test]
    fn a_config_with_one_account_leaves_every_role_on_it() {
        let (svc, _world) = setup();
        let r = roles(&svc);
        for role in ["curator", "operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": who(A), "source": "shared" }), "{role}");
        }
        // The stored config is what it was: no accounts of any role.
        let c = parsed(&svc.get_config())["result"].clone();
        assert_eq!(c["account"], who(A));
        assert_eq!(c["accounts"], json!({ "curator": "", "operator": "", "oracle": "", "user": "" }));
    }

    #[test]
    fn a_role_chooses_its_account_and_the_others_keep_theirs() {
        let (svc, _world) = setup();
        let chosen = parsed(&svc.choose_account("curator".into(), who(B)));
        assert_eq!(chosen["ok"], true, "{chosen}");
        assert_eq!(chosen["result"]["change"]["ok"], true);
        assert_eq!(chosen["result"]["roles"]["curator"], json!({ "account": who(B), "source": "chosen" }));
        let r = roles(&svc);
        assert_eq!(r["curator"], json!({ "account": who(B), "source": "chosen" }));
        for role in ["operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": who(A), "source": "shared" }), "{role}");
        }
        // The user's own, and the oracle's.
        svc.choose_account("user".into(), who(C));
        svc.choose_account("oracle".into(), who(C));
        let r = roles(&svc);
        assert_eq!(
            (r["user"]["account"].as_str(), r["oracle"]["account"].as_str()),
            (Some(who(C).as_str()), Some(who(C).as_str()))
        );
        assert_eq!(r["operator"]["account"], who(A));
        // The old account is left as it was: a market opened under it is still its.
        assert_eq!(parsed(&svc.get_config())["result"]["account"], who(A));
        // A config sent without `accounts` (the sidebar's old save, e2e's) leaves them.
        let again = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(again.to_string()))["ok"], true);
        assert_eq!(roles(&svc)["curator"]["account"], who(B));
        // One that names them sets them, and an empty one takes the role back to the old account.
        let named =
            json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "accounts": { "curator": "" } });
        assert_eq!(parsed(&svc.configure(named.to_string()))["ok"], true);
        assert_eq!(roles(&svc)["curator"], json!({ "account": who(A), "source": "shared" }));
    }

    #[test]
    fn a_role_with_no_account_at_all_waits_for_a_choice() {
        let (svc, _world) = setup();
        let config = json!({ "network": "regtest", "programId": who(0x11), "account": "0".repeat(64) });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        let r = roles(&svc);
        for role in ["curator", "operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": "", "source": "none" }), "{role}");
        }
        // The first choice asks nothing; the others stay as they were.
        let c = parsed(&svc.choose_account("oracle".into(), who(B)));
        assert_eq!(c["ok"], true, "{c}");
        assert_eq!(c["result"]["change"]["warnings"], json!([]));
        assert_eq!(roles(&svc)["oracle"]["source"], "chosen");
        assert_eq!(roles(&svc)["curator"]["source"], "none");
        // Not an account, or an unknown role.
        for (role, to) in
            [("curator", ""), ("curator", "zz"), ("curator", "0".repeat(64).as_str()), ("boss", who(B).as_str())]
        {
            assert_eq!(parsed(&svc.choose_account(role.into(), to.into()))["ok"], false, "{role} {to}");
        }
        assert_eq!(roles(&svc)["curator"]["source"], "none");
    }

    #[test]
    fn an_account_that_is_not_one_is_not_stored() {
        let (svc, _world) = setup();
        let bad =
            json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "accounts": { "user": "12" } });
        let r = parsed(&svc.configure(bad.to_string()));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().starts_with("user account"), "{r}");
        assert_eq!(roles(&svc)["user"]["account"], who(A));
    }

    #[test]
    fn an_oracle_account_whose_price_is_kept_fresh_is_not_changed_by_any_route() {
        let (svc, _world) = setup();
        let feed = who(0x77);
        let keep = json!({
            "network": "regtest", "programId": who(0x11), "account": who(A),
            "accounts": { "oracle": who(B) },
            "oracle": { "auto": true, "prices": { feed.clone(): "5" } },
        });
        assert_eq!(parsed(&svc.configure(keep.to_string()))["ok"], true);
        let c = parsed(&svc.choose_account("oracle".into(), who(C)));
        assert_eq!(c["ok"], false);
        let why = c["error"].as_str().unwrap();
        assert!(why.starts_with("Your node keeps 1 price feed fresh as b2b2b2"), "{why}");
        assert_eq!(roles(&svc)["oracle"]["account"], who(B));
        // The settings' own save cannot swap it either.
        let swap = json!({
            "network": "regtest", "programId": who(0x11), "account": who(A),
            "accounts": { "oracle": who(C) },
            "oracle": { "auto": true, "prices": { feed.clone(): "5" } },
        });
        let r = parsed(&svc.configure(swap.to_string()));
        assert_eq!(r["ok"], false);
        assert_eq!(roles(&svc)["oracle"]["account"], who(B));
        // The curator's account is not the oracle's business.
        assert_eq!(parsed(&svc.choose_account("curator".into(), who(C)))["ok"], true);
        // Once nothing is kept fresh it changes.
        let stop = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "oracle": {} });
        assert_eq!(parsed(&svc.configure(stop.to_string()))["ok"], true);
        assert_eq!(parsed(&svc.choose_account("oracle".into(), who(C)))["ok"], true);
        assert_eq!(roles(&svc)["oracle"]["account"], who(C));
    }

    #[test]
    fn nothing_changes_while_a_transaction_is_sent_as_the_account() {
        let (svc, world) = setup();
        world.reads.shut();
        let first = parsed(&svc.submit(r#"{"op":"execute","market":1,"change":1}"#.into()));
        assert_eq!(first["ok"], true);
        world.reads.until_reached(1);
        let c = parsed(&svc.account_change("user".into(), who(B)));
        assert_eq!(c["result"]["ok"], false);
        assert!(c["result"]["refusal"].as_str().unwrap().starts_with("A transaction is being sent"), "{c}");
        assert_eq!(parsed(&svc.choose_account("user".into(), who(B)))["ok"], false);
        world.reads.open();
        let start = Instant::now();
        while svc.busy() {
            assert!(start.elapsed() < Duration::from_secs(10), "the jobs never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(parsed(&svc.choose_account("user".into(), who(B)))["ok"], true);
    }

    fn attestation(world: &World, account: &str, extra: Value, relayer: Value, push: Value, disputes: Value) {
        let mut config =
            json!({ "attestation": who(0x6b), "account": account, "autoRelay": false, "autoDefend": false });
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            config[k] = v;
        }
        let mut att = locked(&world.att);
        att.insert("get_config".into(), config);
        att.insert("attestation".into(), json!({ "config": { "pow": { "FraudProof": { "stake": "1" } } } }));
        att.insert("relayer".into(), relayer);
        att.insert("push_status".into(), push);
        att.insert("disputes".into(), disputes);
    }

    #[test]
    fn the_relayers_account_is_the_attestation_modules_and_is_kept_while_it_holds_a_stake() {
        let (svc, world) = setup();
        // The relayer's own account is not in this module's roles: it is read from the attestation module.
        attestation(
            &world,
            &who(A),
            json!({}),
            json!({ "staked": true, "pending": 0 }),
            json!({ "running": false }),
            json!([]),
        );
        let c = parsed(&svc.account_change("relayer".into(), who(B)))["result"].clone();
        assert_eq!(c["ok"], false, "{c}");
        assert!(c["refusal"].as_str().unwrap().contains("has a stake on the attestation"), "{c}");
        assert_eq!(parsed(&svc.choose_account("relayer".into(), who(B)))["ok"], false);
        assert!(locked(&world.configured).is_empty(), "nothing was written");

        // Pending headers, a running push, an open dispute, each automation.
        for (config, relayer, push, disputes, said) in [
            (
                json!({}),
                json!({ "staked": false, "pending": 2 }),
                json!({}),
                json!([]),
                "2 headers pushed are still in the challenge window",
            ),
            (
                json!({}),
                json!({ "staked": false }),
                json!({ "running": true }),
                json!([]),
                "A push of headers is running",
            ),
            (json!({}), json!({ "staked": false }), json!({}), json!([{ "outcome": "open" }]), "1 dispute of"),
            (
                json!({ "autoRelay": true }),
                json!({ "staked": false }),
                json!({}),
                json!([]),
                "pushes headers by itself",
            ),
            (
                json!({ "autoDefend": true }),
                json!({ "staked": false }),
                json!({}),
                json!([]),
                "answers disputes by itself",
            ),
        ] {
            attestation(&world, &who(A), config, relayer, push, disputes);
            let c = parsed(&svc.account_change("relayer".into(), who(B)))["result"].clone();
            assert_eq!(c["ok"], false, "{said}: {c}");
            assert!(c["refusal"].as_str().unwrap().contains(said), "{said}: {c}");
        }

        // Nothing held: it changes, through the attestation module's configure, its other settings kept.
        attestation(
            &world,
            &who(A),
            json!({ "network": "regtest", "autoRelay": false, "refreshSecs": 7 }),
            json!({ "staked": false, "pending": 0 }),
            json!({ "running": false }),
            json!([]),
        );
        let c = parsed(&svc.choose_account("relayer".into(), who(B)));
        assert_eq!(c["ok"], true, "{c}");
        let sent = locked(&world.configured).clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["account"], who(B));
        assert_eq!(sent[0]["attestation"], who(0x6b));
        assert_eq!(sent[0]["refreshSecs"], 7);
        assert_eq!(sent[0]["network"], "regtest");
        // This module's roles are untouched.
        assert_eq!(roles(&svc)["curator"]["account"], who(A));
    }

    #[test]
    fn what_the_relayer_holds_that_cannot_be_read_is_not_taken_for_nothing() {
        let (svc, world) = setup();
        // No attestation module at all.
        let c = parsed(&svc.account_change("relayer".into(), who(B)))["result"].clone();
        assert_eq!(c["ok"], false);
        assert!(c["refusal"].as_str().unwrap().contains("could not be read"), "{c}");
        // Its config reads but its stake does not.
        attestation(&world, &who(A), json!({}), json!({}), json!({}), json!([]));
        locked(&world.att).remove("relayer");
        let c = parsed(&svc.account_change("relayer".into(), who(B)))["result"].clone();
        assert_eq!(c["ok"], false, "{c}");
        assert!(locked(&world.configured).is_empty());
    }

    #[test]
    fn the_curator_account_is_the_one_a_curate_call_acts_as_whatever_the_client_says() {
        let (svc, _world) = setup();
        svc.choose_account("curator".into(), who(B));
        svc.choose_account("operator".into(), who(C));
        let env = |account: &str| json!({ "now": 1, "account": account, "network": "regtest" }).to_string();
        // The environment's account is the role's, not the client's.
        assert_eq!(svc.env_as(&env(&who(0x99)), Role::Curator).unwrap().account, who(B));
        assert_eq!(svc.env_as(&env(&who(0x99)), Role::Operator).unwrap().account, who(C));
        assert_eq!(svc.env_as(&env(""), Role::User).unwrap().account, who(A));
    }
}
