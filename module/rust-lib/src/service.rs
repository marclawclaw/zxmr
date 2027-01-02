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

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};
use zxmr_core::{DepositTerms, Instruction, RequestId};
use zxmr_program_types::tokens::TokenPrograms;

use crate::jobs::{JobId, Jobs, Progress, Tx};
use crate::verify::{self, MarketCheck, ProgramCheck};
use crate::wallet::{self, ReceivedOutput, THIS_MODULE};
use crate::{
    curate,
    deploy::{self, Program},
    forge::{NodeBlock, RelaySetup},
    private::PrivateSend,
    roles::{self, Role},
    sends::{self, Journal, Request},
    signer,
    spending::{self, Cost, FeeState},
    unsent::{self, Payer, Unsent, REFUSED},
    view, wallet_refused_with, Chain, Config, Evidence, Kind, Lez, Payment, Result, Wallet, Zxmr,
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
    /// The grants this module has in `phi_monero_wallet_backend` (and those that ended, if it lists them), if
    /// it has automation.
    fn automation_grants(&self) -> Result<wallet::Automation>;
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
    /// Since when `lez_core` makes a proof (ms), 0 while it makes none: all it does until the proof is over.
    pub proving: Arc<AtomicU64>,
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

impl<L: Lez> Guarded<L> {
    /// The error of a send `payer` signs, for the person: a refusal in words ([`Unsent`]). One that leaves open
    /// whether LEZ took the transaction stays as it is, and the job is told.
    fn worded(&self, error: String, payer: &str, reverts: impl FnOnce() -> Option<String>) -> String {
        if error.starts_with(REFUSED) {
            let reverts = if unsent::would_fail(&error) { reverts() } else { None };
            let payer = Payer { account: payer, balance: self.inner.native_balance(payer).ok() };
            return Unsent::refused(&error, &payer, reverts.as_deref()).to_string();
        }
        if Unsent::read(&error).is_none() && !error.starts_with(FAILED) {
            self.progress.unsure();
        }
        error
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
        signer::check(
            &self.inner,
            accounts.iter().zip(&signers).filter(|(_, signs)| **signs).map(|(a, _)| a.as_str()),
        )?;
        // The wallet has the first signer pay.
        let payer = accounts.iter().zip(&signers).find(|(_, signs)| **signs).map(|(a, _)| a.clone());
        let sent = self
            .inner
            .send(accounts.clone(), root, signers.clone(), message.clone(), actor_programs.clone())
            .map_err(|e| {
                self.worded(e, payer.as_deref().unwrap_or_default(), || {
                    self.inner.revert_reason(&accounts, root, &signers, &message, &actor_programs)
                })
            })?;
        self.progress.included(Tx {
            hash: sent["tx_hash"].as_str().unwrap_or_default().to_owned(),
            block: sent["block_id"].as_u64(),
            cost: spending::cost(&sent),
        });
        Ok(sent)
    }

    fn send_private(&self, tx: &PrivateSend) -> Result<Value> {
        self.refused()?;
        self.free()?;
        let sender = hex::encode(tx.sender()?);
        if !self.inner.private_accounts()?.contains(&sender) {
            return Err(format!(
                "Nothing was sent: your LEZ wallet does not hold the private account {}. Unlock the wallet that does \
                 (the LEZ App), then try again.",
                crate::account_short(&sender)
            ));
        }
        self.progress.say(PROVING);
        self.proving.store(now_ms(), Ordering::SeqCst);
        let sent = self.inner.send_private(tx);
        self.proving.store(0, Ordering::SeqCst);
        let sent = sent.map_err(|e| {
            if e.starts_with(REFUSED) {
                let payer = Payer { account: &sender, balance: self.inner.private_balance(&sender).ok() };
                Unsent::refused(&e, &payer, None).to_string()
            } else {
                self.worded(e, &sender, || None)
            }
        })?;
        self.progress.included(Tx {
            hash: sent["tx_hash"].as_str().unwrap_or_default().to_owned(),
            block: sent["block_id"].as_u64(),
            cost: spending::cost(&sent),
        });
        Ok(sent)
    }

    fn private_accounts(&self) -> Result<Vec<String>> {
        self.free()?;
        self.inner.private_accounts()
    }

    fn private_account(&self, id: &str) -> Result<Value> {
        self.free()?;
        self.inner.private_account(id)
    }

    fn private_balance(&self, id: &str) -> Result<u128> {
        self.free()?;
        self.inner.private_balance(id)
    }

    fn account(&self, id: &str) -> Result<Value> {
        self.free()?;
        self.inner.account(id)
    }

    fn native_balance(&self, id: &str) -> Result<u128> {
        self.free()?;
        self.inner.native_balance(id)
    }

    fn fee_state(&self) -> Result<FeeState> {
        self.free()?;
        self.inner.fee_state()
    }

    fn holds_key(&self, id: &str) -> Result<bool> {
        self.free()?;
        self.inner.holds_key(id)
    }

    fn own_accounts(&self) -> Result<Vec<String>> {
        self.free()?;
        self.inner.own_accounts()
    }

    fn new_account(&self) -> Result<String> {
        self.free()?;
        self.inner.new_account()
    }

    fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
        self.refused()?;
        self.free()?;
        self.progress.say("Paying from the account: sent to LEZ, then waiting to be included in a block");
        signer::check(&self.inner, [from])?;
        self.inner.transfer(from, to, amount).map_err(|e| self.worded(e, from, || None))
    }

    fn persist(&self) -> Result<()> {
        self.free()?;
        self.inner.persist()
    }

    fn trying_again(&self, why: &str) {
        self.progress.say(why);
    }

    fn upload(&self, header: &str, segments: &[String], binary: &[u8], payer: &str) -> Result<()> {
        self.inner.upload(header, segments, binary, payer)
    }

    fn now_ms(&self) -> Result<u64> {
        self.inner.now_ms()
    }
}

/// What a job says while a private account's transaction is made.
const PROVING: &str = "Your LEZ wallet is proving this on your computer, which takes minutes. Keep the app open. The \
                       wallet does nothing else meanwhile.";

/// How the error of a transaction that a block took in and the program refused there starts.
const FAILED: &str = "Failed: included in ";

/// What LEZ's answers to a send come to (glue's `landed` asks them): `included(hash)` is whether a block
/// took the transaction in, `transaction(hash)` its record. What it returns is the reply with the block
/// (`block_id`) and what LEZ charged ([`spending::note`]), when the record says.
pub fn judge(
    r: &str,
    included: impl FnOnce(&str) -> Result<bool>,
    transaction: impl FnOnce(&str) -> Result<String>,
) -> Result<Value> {
    let mut sent: Value = serde_json::from_str(r).map_err(|e| format!("lez_core: bad reply {r:?}: {e}"))?;
    let hash = match (sent["success"].as_bool(), sent["tx_hash"].as_str()) {
        (Some(true), Some(hash)) if !hash.is_empty() => hash.to_owned(),
        _ => {
            let why = sent["error"].as_str().unwrap_or(r);
            // The wallet has one code for a request or an answer lost on the way, and for what the sequencer refused.
            return Err(if wallet_refused_with(why, "8") {
                format!("LEZ refused it, or the connection failed while sending: it may have the transaction ({why})")
            } else {
                format!("{REFUSED}{why}")
            });
        }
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
    let charged = spending::charged(&tx);
    if tx["receipt"]["success"].as_bool() == Some(false) {
        let mut at = block.map_or_else(|| "a LEZ block".to_owned(), |b| format!("LEZ block {b}"));
        // LEZ charges for it all the same.
        if let Some(fee) = charged {
            at += &format!(", fee {}", Cost { fee, at_most: false }.text());
        }
        return Err(format!("{FAILED}{at}, but the program refused it there ({hash}): {}", tx["receipt"]));
    }
    if let (Some(b), Some(o)) = (block, sent.as_object_mut()) {
        o.insert("block_id".to_owned(), b.into());
    }
    if let Some(fee) = charged {
        spending::note(&mut sent, fee);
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
    /// Why the saved config could not be read, in words, until the person saves one: nothing is signed
    /// meanwhile, and the file is kept.
    problem: Mutex<Option<String>>,
    /// The feeds the oracle's own posts failed for, by feed (hex), until one succeeds.
    feed_errors: Mutex<BTreeMap<String, Failure>>,
    /// The posts the oracle made on its own since the module started, by feed (hex).
    auto_posts: Mutex<BTreeMap<String, AutoPosts>>,
    /// The deposits whose key image the module could not register on its own, until it can or they
    /// no longer wait for one.
    key_image_errors: Mutex<BTreeMap<RequestId, Failure>>,
    /// What the worker's last look for key images came to.
    key_image_look: Mutex<KeyImageLook>,
    /// The zXMR program's check, for the config it was made under.
    check: Mutex<Option<ProgramCheck>>,
    deploys: Mutex<DeployState>,
    records: Mutex<RecordsCache>,
    /// What this node sent of the markets' tokens (`sends.json`).
    sends: Mutex<Journal>,
    jobs: Jobs,
    /// [`Guarded::proving`].
    proving: Arc<AtomicU64>,
    /// The worker of the oracle and the key images runs.
    worker: AtomicBool,
    /// Until when the oracle queues nothing ([`Service::step_aside`]).
    aside: Mutex<Option<std::time::Instant>>,
}

/// A send of the module's own that failed (a feed's post, a deposit's key image): what it said, how many in
/// a row, when, and the time before which it is not tried again.
#[derive(Clone, Debug)]
struct Failure {
    message: String,
    failures: u32,
    at: u64,
    next: u64,
}

/// A feed's own posts: how many, when the last was made, and what they cost, while that is known of
/// each.
#[derive(Clone, Copy, Debug)]
struct AutoPosts {
    count: u64,
    last: u64,
    cost: Option<Cost>,
}

/// The worker's look for deposits whose key image is due: on which program, which ids it need not read again
/// ([`Zxmr::key_images_due`]), and why the last one failed.
#[derive(Default)]
struct KeyImageLook {
    program: String,
    closed: BTreeSet<RequestId>,
    error: Option<String>,
}

/// The longest wait before a deposit's key image is tried again: its deadline is minutes away on a devnet,
/// and what usually fails (the wallet has not seen the payment yet, LEZ is busy) passes soon.
const KEY_IMAGE_RETRY_MS: u64 = 60_000;

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The saved config, or the default with the reason, in words, it was not read: a file that is
/// missing is a module never configured; one that cannot be read or does not parse is kept, never
/// taken for the default (it holds the roles' accounts).
fn read_saved_config(path: &std::path::Path) -> (Config, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(unreadable(path, &e.to_string()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), None),
        Err(e) => (Config::default(), Some(unreadable(path, &e.to_string()))),
    }
}

/// Where an unreadable file is kept: `.unreadable`, `.unreadable.1`, ... so that none overwrites another.
pub(crate) fn spare_name(path: &std::path::Path) -> PathBuf {
    let name = path.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned());
    (0u32..)
        .map(|n| {
            path.with_file_name(if n == 0 { format!("{name}.unreadable") } else { format!("{name}.unreadable.{n}") })
        })
        .find(|k| !k.exists())
        .expect("a free name")
}

fn unreadable(path: &std::path::Path, why: &str) -> String {
    format!(
        "The saved settings ({}) could not be read: {why}. The file is kept as it is. Nothing is signed or sent until you save the settings again (Settings); the accounts chosen for the roles are in that file.",
        path.display()
    )
}

/// Write `text` to `path` whole: to a file beside it, synced, then renamed over it, so a crash leaves
/// the old file or the new one.
pub(crate) fn write_atomically(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("json.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

impl Shared {
    /// Why LEZ is not read now, while the wallet makes a proof.
    fn proving(&self) -> Option<String> {
        let since = match self.proving.load(Ordering::SeqCst) {
            0 => return None,
            since => now_ms().saturating_sub(since),
        };
        Some(format!(
            "lez_busy: your LEZ wallet is proving a private transaction ({} so far) and answers nothing else until it is done",
            crate::jobs::lasted(since)
        ))
    }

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

/// The longest one [`Service::step_aside`] holds: an app that is gone cannot stop the oracle.
pub const MAX_ASIDE: std::time::Duration = std::time::Duration::from_secs(30);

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

/// The instruction's JSON without its `as` key, and the role that names (none when absent).
fn split_role(json: &str) -> Result<(String, Option<crate::roles::Role>)> {
    let Ok(mut v) = serde_json::from_str::<Value>(json) else { return Ok((json.to_owned(), None)) };
    let Some(obj) = v.as_object_mut() else { return Ok((json.to_owned(), None)) };
    let Some(asked) = obj.remove("as") else { return Ok((json.to_owned(), None)) };
    let name = asked.as_str().ok_or("as: a role name (curator, operator, oracle or user)")?;
    let role = crate::roles::Role::parse(name)?;
    Ok((v.to_string(), Some(role)))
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
    /// The config a job was submitted under: it signs as the accounts it was asked for, whatever is
    /// configured by the time it runs ([`Service::pinned`]).
    pinned: Option<Arc<Config>>,
}

impl<B: Backends> Clone for Service<B> {
    fn clone(&self) -> Self {
        Service { b: Arc::clone(&self.b), s: Arc::clone(&self.s), pinned: self.pinned.clone() }
    }
}

impl<B: Backends> Service<B> {
    pub fn new(backends: B) -> Self {
        Service {
            b: Arc::new(backends),
            pinned: None,
            s: Arc::new(Shared {
                config: Mutex::new(Config::default()),
                path: Mutex::new(None),
                problem: Mutex::new(None),
                feed_errors: Mutex::new(BTreeMap::new()),
                auto_posts: Mutex::new(BTreeMap::new()),
                key_image_errors: Mutex::new(BTreeMap::new()),
                key_image_look: Mutex::new(KeyImageLook::default()),
                check: Mutex::new(None),
                deploys: Mutex::new(DeployState::default()),
                records: Mutex::new(RecordsCache::default()),
                sends: Mutex::new(Journal::default()),
                jobs: Jobs::new(),
                proving: Arc::default(),
                worker: AtomicBool::new(false),
                aside: Mutex::new(None),
            }),
        }
    }

    /// The module is loaded: read what it kept in `dir`, check the program
    /// (in the background, LEZ may be slow to answer) and start the worker that
    /// posts the oracle's prices and registers the key images.
    pub fn start(&self, dir: PathBuf) {
        let path = dir.join("zxmr.json");
        let (config, problem) = read_saved_config(&path);
        if let Some(p) = &problem {
            eprintln!("zxmr_module: {p}");
        }
        *locked(&self.s.problem) = problem;
        crate::timefmt::apply(&config.time_zone);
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
        *locked(&self.s.sends) = Journal::open(dir.join("sends.json"));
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
                    // A price waits for a person; a key image has a deadline and does not.
                    if !svc.stands_aside() {
                        svc.oracle_tick(&mut said);
                    }
                    svc.key_image_tick();
                }
            });
        }
    }

    /// A person waits for LEZ's wallet, which serves one call at a time: the oracle posts
    /// nothing on its own for `ms` milliseconds (at most [`MAX_ASIDE`]; 0 ends it now). What the person asks for
    /// is queued as ever.
    pub fn step_aside(&self, ms: u64) -> String {
        let time = std::time::Duration::from_millis(ms).min(MAX_ASIDE);
        *locked(&self.s.aside) = (!time.is_zero()).then(|| std::time::Instant::now() + time);
        reply(Ok(json!({ "asideMs": time.as_millis() as u64 })))
    }

    fn stands_aside(&self) -> bool {
        locked(&self.s.aside).is_some_and(|until| std::time::Instant::now() < until)
    }

    fn config(&self) -> Config {
        match &self.pinned {
            Some(c) => Config::clone(c),
            None => locked(&self.s.config).clone(),
        }
    }

    /// This service, signing as the config it has now whatever is configured later: for a job, which
    /// is taken under the config's lock (`job`) so that a change of an account and a job's start are
    /// ordered.
    fn pinned(&self, config: &Config) -> Service<B> {
        Service { pinned: Some(Arc::new(config.clone())), ..self.clone() }
    }

    /// Why nothing is signed because of the saved config, if so.
    pub fn config_problem(&self) -> Option<String> {
        locked(&self.s.problem).clone()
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
        let program = crate::account_id(&config.program_id).ok()?;
        let kept = locked(&self.s.check).clone();
        let lez = self.lez_for(None, &Progress::none());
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
        Arc::new(move || s.uploading().or_else(|| s.proving()))
    }

    fn lez_for(&self, refuse: Option<String>, progress: &Progress) -> Guarded<B::L> {
        Guarded {
            inner: self.b.lez(),
            refuse,
            busy: self.busy_check(),
            progress: progress.clone(),
            proving: Arc::clone(&self.s.proving),
        }
    }

    /// The module's logic on the current config, with the price-feed program
    /// filled in from this module's deploy when the config names none. It
    /// refuses every send until the zXMR program has passed its check.
    fn zxmr(&self, password: Option<String>, progress: &Progress) -> Z<B> {
        let mut config = self.config();
        let refuse = match (config.program_id.is_empty(), self.ensure_check(&config)) {
            _ if self.config_problem().is_some() => self.config_problem(),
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

    /// Change the config under its lock: `f` is given the config now and whether a job waits or runs
    /// (a job starts under the same lock, `job`, so it is either counted here or signs as what this
    /// stores), and answers the config to keep, which is written to disk (whole, then renamed over the
    /// old one) before anything calls it the config. A file that could not be read is kept beside it
    /// (`zxmr.json.unreadable`, or `.unreadable.1`, ... when that one is taken) before the write that replaces
    /// it; only a save of the settings (`repair`: `configure`) does, and ends the refusal to sign: any other change is
    /// refused while the file is unreadable.
    fn update_config(&self, repair: bool, f: impl FnOnce(&Config, bool) -> Result<Config>) -> Result<Config> {
        let mut held = locked(&self.s.config);
        // Only a save of the settings (`repair`) ends the refusal to sign: a change made on top of the
        // default that stands in for an unreadable file would write that default over it.
        if !repair {
            if let Some(problem) = locked(&self.s.problem).clone() {
                return Err(format!("Not changed. {problem}"));
            }
        }
        let config = f(&held, self.s.jobs.busy())?;
        if let Some(path) = locked(&self.s.path).as_ref() {
            if locked(&self.s.problem).is_some() {
                let kept = spare_name(path);
                if path.exists() {
                    std::fs::copy(path, &kept)
                        .map_err(|e| format!("cannot keep the unreadable config as {}: {e}", kept.display()))?;
                }
            }
            write_atomically(path, &serde_json::to_string_pretty(&config).expect("serializable"))
                .map_err(|e| format!("cannot save the config: {e}"))?;
        }
        crate::timefmt::apply(&config.time_zone);
        *held = config.clone();
        *locked(&self.s.problem) = None;
        Ok(config)
    }

    /// Store the config. The roles' accounts are not replaced by it: `accounts` names the roles it
    /// changes and the others keep theirs, and a change of the account any role acts as goes through
    /// the checks of `choose_account` (a transaction being sent, the oracle's feeds, an account of the
    /// LEZ wallet's own, what it leaves behind: a change that leaves something behind is made with
    /// `choose_account`, which asks the person first).
    pub fn configure(&self, config_json: String) -> String {
        let mut config: Config = match serde_json::from_str(&config_json) {
            Ok(c) => c,
            Err(e) => return err(format!("bad config: {e}")),
        };
        // A program or state account may be written as its address (base58) or as hex: it is kept as hex. (What is
        // neither is left as it is: the calls that use it say so.)
        for field in [&mut config.program_id, &mut config.state_account, &mut config.feed_program] {
            if let Ok(hex) = crate::address::hex_of(field) {
                *field = hex;
            }
        }
        if let Err(e) = config.address_network().and(config.check_accounts()).and(config.oracle.check()) {
            return err(e);
        }
        // The time zone is stored as one spelling, or refused in words.
        match crate::timefmt::canonical(&config.time_zone) {
            Ok(zone) => config.time_zone = zone,
            Err(e) => return err(e),
        }
        let named = serde_json::from_str::<Value>(&config_json).unwrap_or(Value::Null);
        let before = self.config();
        // The roles the document names are the ones it sets: the others keep their account.
        let sets: Vec<Role> = Role::ALL.into_iter().filter(|r| named["accounts"].get(r.name()).is_some()).collect();
        let mut merged = before.accounts.clone();
        for role in &sets {
            merged.set(*role, config.accounts.get(*role).to_owned());
        }
        config.accounts = merged;
        // A config that does not mention the oracle leaves it as it is.
        if named.get("oracle").is_none() {
            config.oracle = before.oracle.clone();
        }
        // So does one that does not mention the time zone.
        if named.get("timeZone").is_none() {
            config.time_zone = before.time_zone.clone();
        }
        // What the wallet said of each role's account is `choose_account`'s, never a document's.
        config.account_choices = before.account_choices.clone();
        // Each role whose account would change is checked as a choice of it is, before anything is stored
        // (the reads of LEZ are made with no lock held; the busy check is made again under the lock).
        let mut moved = Vec::new();
        for role in Role::ALL {
            let (from, to) = (before.account_hex(role), config.account_hex(role));
            if from == to {
                continue;
            }
            {
                let checked = if roles::is_none(&to) {
                    self.change_with(role.name(), &to, None, true)
                } else {
                    self.change_for(role.name(), &to, None)
                };
                let verb = if roles::is_none(&to) { "clear" } else { "change" };
                match checked {
                    Ok(c) if !c.ok => return err(c.refusal),
                    Ok(c) if !c.warnings.is_empty() => {
                        return err(format!(
                            "Not saved: it would {verb} the {} role's account, and that leaves things behind. Choose the {} role's account instead, which asks first. {}",
                            role.name(),
                            role.name(),
                            c.warnings.join(" ")
                        ))
                    }
                    Ok(_) => {}
                    Err(e) => return err(e),
                }
            }
            moved.push(role);
        }
        let stored = self.update_config(true, |held, busy| {
            // What was read above may be out of date: the accounts now are what the change was checked against,
            // and nothing is sent as the account that goes.
            if held.account != before.account
                || Role::ALL.iter().any(|r| held.account_hex(*r) != before.account_hex(*r))
            {
                return Err("The settings changed while this was being checked: save again.".to_owned());
            }
            if !moved.is_empty() && busy {
                return Err(
                    "A transaction is being sent as the account now: wait for it to end, then change it.".to_owned()
                );
            }
            if moved.contains(&Role::Oracle) {
                if let Some(why) = roles::oracle_refusal(held) {
                    return Err(why);
                }
            }
            // What the document does not say stays as it is NOW (under the lock, not as read before: a change
            // made meanwhile, a feed kept fresh, is not lost).
            let mut config = config;
            let mut accounts = held.accounts.clone();
            for role in &sets {
                accounts.set(*role, config.accounts.get(*role).to_owned());
            }
            config.accounts = accounts;
            config.account_choices = held.account_choices.clone();
            if named.get("oracle").is_none() {
                config.oracle = held.oracle.clone();
            }
            if named.get("timeZone").is_none() {
                config.time_zone = held.time_zone.clone();
            }
            Ok(config)
        });
        match stored {
            Ok(config) => reply(Ok(self.ensure_check(&config))),
            Err(e) => err(e),
        }
    }

    /// The stored config, and `localTimeZone`: the name of the machine's own time zone, which "Local" means
    /// (Settings shows it; it is not stored).
    pub fn get_config(&self) -> String {
        let mut config = serde_json::to_value(self.config()).unwrap_or(Value::Null);
        config["localTimeZone"] = Value::String(crate::timefmt::local_name());
        crate::address::decorate(&mut config);
        ok(config)
    }

    // -- reads ----------------------------------------------------------------------

    /// `value` as the module writes records ([`view`]).
    ///
    /// Each LEZ account or program id in it has its base58 address beside it ([`crate::address::decorate`]), for the
    /// views to show; the hex stays, as the calls take it.
    fn json<T: serde::Serialize + ?Sized>(&self, config: &Config, value: &T) -> Result<Value> {
        let mut json = view::to_json(value, config.address_network().ok())?;
        crate::address::decorate(&mut json);
        Ok(json)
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
            let mut v = json!({
                "program": program, "attestation": attestation, "markets": markets,
                // The saved settings could be read (`ok`), or why not: nothing is signed until they are saved again.
                "config": { "ok": self.config_problem().is_none(), "problem": self.config_problem() },
            });
            if let Some(e) = error {
                v["attestationError"] = Value::String(e);
            }
            crate::address::decorate(&mut v);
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
            // Without the password, through phi_monero_wallet_backend's automation
            // when it has it (wallet_automation).
            "backendAutomation": true,
        }))
    }

    pub fn wallet_automation(&self) -> String {
        self.wallet_automation_at(now_ms() / 1000)
    }

    /// `wallet_automation` with the clock passed in (Unix seconds).
    pub fn wallet_automation_at(&self, now: u64) -> String {
        let status = match self.b.automation_grants() {
            Ok(status) => status,
            Err(e) => {
                return ok(json!({
                    "available": false, "module": THIS_MODULE, "grants": [], "expired": [], "wallet": null,
                    "error": e, "expiry": wallet::expiry(&[], &[], THIS_MODULE, now),
                }))
            }
        };
        let mine: Vec<&wallet::Grant> = wallet::grants_for(&status.grants, THIS_MODULE);
        // Each grant with how its end reads.
        let grants: Vec<Value> = mine
            .iter()
            .map(|g| {
                let mut v = serde_json::to_value(g).unwrap_or(Value::Null);
                v["until"] = Value::String(wallet::until_text(g.expires_at, now));
                v
            })
            .collect();
        let expired: Vec<&wallet::ExpiredGrant> = status.expired.iter().filter(|e| e.module == THIS_MODULE).collect();
        let (chosen, error) = match wallet::duty_wallet(&status.grants, THIS_MODULE) {
            Ok(w) => (Value::String(w), Value::Null),
            Err(e) => (Value::Null, Value::String(e)),
        };
        // The key images the module's worker could not register yet, by deposit.
        let key_images: Vec<Value> = locked(&self.s.key_image_errors)
            .iter()
            .map(|(deposit, f)| json!({ "deposit": deposit, "error": f.message, "failures": f.failures }))
            .collect();
        ok(json!({
            "available": true, "module": THIS_MODULE, "grants": grants, "expired": expired, "wallet": chosen,
            "keyImageErrors": key_images, "keyImagesError": locked(&self.s.key_image_look).error.clone(), "error": error, "expiry": wallet::expiry(&status.grants, &status.expired, THIS_MODULE, now),
        }))
    }

    pub fn reserve_message(&self, market: u64) -> String {
        reply(self.reader().reserve_text(market))
    }

    pub fn attestation_choice(&self, program: String, image_id: String, exposure_cap: String) -> String {
        let run = || {
            let program = crate::account_id(&program).map_err(|e| format!("program: {e}"))?;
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
            let holder = opt(&holder).map(|h| crate::account_id(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            self.reader().token(market, holder)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn private_holdings(&self) -> String {
        self.view_reply(&self.config(), self.reader().private_holdings())
    }

    pub fn collateral(&self, market: u64, index: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::account_id(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            let index = u16::try_from(index).map_err(|_| format!("no collateral {index}"))?;
            self.reader().collateral(market, index, holder)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn oracle_status(&self) -> String {
        let status = self.reader().oracle_status().map(|mut status| {
            self.annotate_feeds(&mut status);
            status
        });
        self.view_reply(&self.config(), status)
    }

    /// Say, on each feed, what its last post failed with, if the module's own post did, and what the module
    /// posted of it on its own.
    fn annotate_feeds(&self, status: &mut crate::oracle::OracleStatus) {
        let errors = locked(&self.s.feed_errors).clone();
        let posts = locked(&self.s.auto_posts).clone();
        let now = now_ms();
        for f in &mut status.feeds {
            f.error = errors.get(&hex::encode(f.account)).map(|e| {
                crate::oracle::FeedError::new(e.message.clone(), e.failures, e.at, e.next.saturating_sub(now))
            });
            f.auto_posted = posts
                .get(&hex::encode(f.account))
                .map(|p| crate::oracle::AutoPosted::new(p.count, p.last, p.cost, now));
        }
    }

    pub fn token_info(&self, token: String) -> String {
        let run = || self.reader().token_info(crate::oracle::parse_asset(&token)?);
        self.view_reply(&self.config(), run())
    }

    pub fn feed_check(&self, feed: String, token: String) -> String {
        let run = || {
            // `<account>`, of the configured price-feed program, or
            // `<account>:<program>`, of any program.
            let (account, program) = match feed.split_once(':') {
                Some((a, p)) => (a, Some(crate::account_id(p).map_err(|e| format!("feed program: {e}"))?)),
                None => (feed.as_str(), None),
            };
            let feed = crate::account_id(account).map_err(|e| format!("feed: {e}"))?;
            self.reader().feed_check_at(program, &feed, &crate::oracle::parse_asset(&token)?)
        };
        self.view_reply(&self.config(), run())
    }

    pub fn forge_status(&self) -> String {
        let z = self.reader();
        let mut status = crate::forge::status(&z.chain, &self.lez_for(None, &Progress::none()), &z.config);
        crate::address::decorate(&mut status);
        ok(status)
    }

    // -- the curator's logic ------------------------------------------------------

    /// The parameters' labels and the wizard's constants, for the network the
    /// module is set to: the form's starting values are the network's
    /// (`curate::params::FORM_START`), each time in the unit of its value.
    pub fn curate_meta(&self) -> String {
        ok(curate::meta(curate::params::Net::of(&self.config().network)))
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
            let env = self.env_as(&env_json, Role::Curator)?;
            // The attestations the markets name are read from the records the module last read; none
            // yet (no bridge set up) is none known.
            let records = self.curate_records().unwrap_or_default();
            curate::wizard(&request, &env, &records)
        };
        reply_value(run())
    }

    /// The id a text names: `{ text, ok, hex, address, short, name, error }` ([`crate::address::answer`]).
    pub fn address_of(&self, text: String, _env_json: String) -> String {
        ok(crate::address::answer(&text))
    }

    // -- what a send costs ----------------------------------------------------------

    /// What the sends `request_json` lists cost at LEZ's fees now ([`spending::answer`]).
    pub fn spend_estimate(&self, request_json: String) -> String {
        reply_value(spending::answer(&request_json, || self.lez_for(None, &Progress::none()).fee_state()))
    }

    // -- sending a market's zXMR ------------------------------------------------------

    /// What a send would do ([`sends::plan`]). `env_json` is the context every page's question carries; the
    /// request holds the names a send says.
    pub fn send_plan(&self, request_json: String, _env_json: String) -> String {
        reply(Request::parse(&request_json).and_then(|r| {
            let z = self.reader();
            Ok(sends::plan(&r, &sends::read(&z, &r)?))
        }))
    }

    pub fn send_zxmr(&self, request_json: String) -> String {
        let r = match Request::parse(&request_json) {
            Ok(r) => r,
            Err(e) => return err(e),
        };
        self.job("send_zxmr", &format!("Sending {}", sends::symbol(r.market)), move |s, p| {
            let z = s.zxmr(None, p);
            // Read again: the page's plan is as old as its last answer.
            let plan = sends::plan(&r, &sends::read(&z, &r)?);
            if !plan.reason.is_empty() {
                return Err(format!("Nothing was sent. {}", plan.reason));
            }
            p.sending();
            let id = locked(&s.s.sends).begin(&z.config.program_id, &r, &plan, now_ms());
            let sent = sends::send(&z, r.market, &plan, p);
            locked(&s.s.sends).end(id, &p.txs(), sent.as_ref().err());
            sent.map(|()| json!({ "id": id })).map_err(|stopped| stopped.why)
        })
    }

    /// The sends the depositor's account made from this node, newest first ([`Journal::view`]).
    pub fn sends(&self) -> String {
        let config = self.config();
        ok(locked(&self.s.sends).view(&config.program_id, &config.account_hex(Role::User)))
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

    /// The Use pages' logic for a holder (`exits.rs`): the liquidated vaults it may redeem from, with when
    /// payouts start. `request_json` is `{}`; `env_json` as for `curate_view`.
    pub fn use_view(&self, request_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let request: Value = if request_json.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&request_json).map_err(|e| format!("request: {e}"))?
            };
            if !request.is_object() && !request.is_null() {
                return Err("the request is not a JSON object".into());
            }
            let env = self.env_as(&env_json, Role::User)?;
            let records = self.curate_records()?;
            Ok(json!({
                "liquidations": crate::exits::liquidations(&records, &env),
                "settlements": crate::exits::settlements(&records, &env),
            }))
        };
        reply_value(run())
    }

    /// The whole bridge at a glance (`overview.rs`), over every market, vault and operator. `env_json` as for
    /// `curate_view`; no role's account is read.
    pub fn overview(&self, env_json: String) -> String {
        let run = || -> Result<Value> {
            let env = curate::model::Env::from_json(&env_json)?;
            Ok(crate::overview::view(&*self.curate_records()?, &env))
        };
        reply_value(run())
    }

    // -- the accounts of the roles --------------------------------------------------

    /// What each role acts as: `{ curator, operator, oracle, user }`, each
    /// `{ account (hex, "" for none), source (chosen | none) }`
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
        // With no account yet, nothing can be staked, pushed or disputed as it (the module refuses those reads).
        let has_account = config["account"].as_str().is_some_and(|a| !roles::is_none(a));
        let null = Value::Null;
        let (attestation, relayer, push, disputes) = if configured && has_account {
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
    /// `operator`, `oracle`, `user` or `relayer`; `choice` is what the wallet said of `to`, which the warnings name it by.
    fn change_for(&self, role: &str, to: &str, choice: Option<&roles::Choice>) -> Result<roles::Change> {
        self.change_with(role, to, choice, false)
    }

    /// [`change_for`](Self::change_for), or with `clearing`: what leaving the role with no account would leave
    /// behind (a save of the settings that sets it to none), which is never offered as a choice.
    fn change_with(
        &self,
        role: &str,
        to: &str,
        choice: Option<&roles::Choice>,
        clearing: bool,
    ) -> Result<roles::Change> {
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
            let mut change = roles::check_relayer_change(config["account"].as_str().unwrap_or(""), to, &holds);
            if change.ok && choice.is_some_and(|c| c.private) {
                change.ok = false;
                change.refusal = roles::NO_PRIVATE.to_owned();
            }
            if change.ok {
                self.must_be_the_wallets(&mut change, false);
            }
            return Ok(change);
        }
        let role = Role::parse(role)?;
        let config = self.config();
        // A transaction being sent refuses the change at once, without waiting on LEZ for the records.
        let sending = self.s.jobs.busy();
        let from = config.account_hex(role);
        let records = (|| -> Option<Value> {
            if sending || from.is_empty() {
                return None;
            }
            self.json(&config, &self.reader().records().ok()?).ok()
        })();
        let mut change = if clearing {
            roles::check_clear(&config, role, sending)
        } else {
            roles::check_change(&config, role, to, sending)
        };
        let private = choice.is_some_and(|c| c.private);
        if change.ok && private && !roles::takes_private(role.name()) {
            change.ok = false;
            change.refusal = roles::NO_PRIVATE.to_owned();
        }
        if change.ok && !clearing {
            self.must_be_the_wallets(&mut change, private);
        }
        if change.ok && !from.is_empty() {
            let held = records.as_ref().map(|r| roles::holdings(r, &from));
            let balances = match &records {
                Some(records) if role == Role::User => self.zxmr_held(&config, records, &from),
                _ => roles::Balances::default(),
            };
            let leaving = roles::Named::new(&from, config.choice_of(role.name(), &from));
            let next = (!clearing).then(|| roles::Named::new(&change.to, choice));
            change.warnings = roles::left_behind(role, &leaving, next.as_ref(), held.as_ref(), &balances);
        }
        Ok(change)
    }

    /// Refuse the change unless `lez_core` lists the account as one of the wallet's own (its public
    /// accounts) and it can sign ([`signer::unusable`]): the node would otherwise sign as a name nobody
    /// holds the key of, as someone else's account or as a program, and every send as it would fail.
    /// A `private` one is asked for among its private accounts, and no program's address is ever one.
    fn must_be_the_wallets(&self, change: &mut roles::Change, private: bool) {
        let refuse = |change: &mut roles::Change, why: String| {
            change.ok = false;
            change.refusal = why;
        };
        let lez = self.b.lez();
        match if private { lez.private_accounts() } else { lez.own_accounts() } {
            Ok(list) if private && list.contains(&change.to) => {}
            Ok(list) if list.iter().any(|a| a.eq_ignore_ascii_case(&change.to)) => {
                let bridge = self.config().program_id;
                match crate::hash(&change.to).and_then(|a| signer::unusable(&self.b.lez(), &bridge, &a)) {
                    Ok(None) => {}
                    Ok(Some(why)) => refuse(change, format!("{why} Choose another one.")),
                    Err(e) => refuse(change, format!("It could not be read whether this account can sign: {e}")),
                }
            }
            Ok(list) if list.is_empty() => refuse(
                change,
                "The LEZ wallet lists no accounts: open and unlock it (the LEZ App), then choose one of its accounts."
                    .to_owned(),
            ),
            Ok(_) => refuse(change, "That is not one of the LEZ wallet's accounts: choose one it lists.".to_owned()),
            Err(e) => refuse(
                change,
                format!(
                    "The LEZ wallet's accounts could not be read, so it is not known that this one is its own: {e}"
                ),
            ),
        }
    }

    /// The zXMR `account` holds in each market.
    fn zxmr_held(&self, config: &Config, records: &Value, account: &str) -> roles::Balances {
        let Ok(holder) = crate::hash(account) else { return roles::Balances { unread: true, ..Default::default() } };
        let mut balances = roles::Balances::default();
        for id in records["market"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_u64()) {
            let balance = self
                .reader()
                .token(id, Some(holder))
                .and_then(|t| self.json(config, &t))
                .ok()
                .and_then(|t| t["balance"].as_str().and_then(|b| b.parse::<u128>().ok()));
            match balance {
                Some(0) => {}
                Some(b) => balances.held.push((id, b)),
                None => balances.unread = true,
            }
        }
        balances
    }

    /// `account`: the account as hex or base58, or the wallet's entry of `lez.accounts.select` ([`roles::read_choice`]).
    pub fn account_change(&self, role: String, account: String) -> String {
        reply(
            roles::read_choice(&account)
                .and_then(|(account, choice)| self.change_for(&role, &account, choice.as_ref())),
        )
    }

    /// Which of `accounts_json` (a JSON array of ids, hex) no role can act as: `{ "<id>": why }`, the others not in it.
    /// For a list to choose from; `account_change` refuses them whatever was listed.
    pub fn unusable_accounts(&self, accounts_json: String) -> String {
        let run = || -> Result<Value> {
            let accounts: Vec<String> = serde_json::from_str(&accounts_json).map_err(|e| format!("accounts: {e}"))?;
            let (lez, bridge) = (self.reader().lez, self.config().program_id);
            let mut said = serde_json::Map::new();
            for id in accounts {
                if let Some(why) = signer::unusable(&lez, &bridge, &crate::hash(&id)?)? {
                    said.insert(id, Value::String(why));
                }
            }
            Ok(Value::Object(said))
        };
        reply_value(run())
    }

    /// Act as `account` in `role` from now on, if the change is allowed
    /// (`account_change`): the role's account in this module's config, the
    /// rest kept; for the relayer, `monero_attestation_module`'s own `account`
    /// through its `configure`, the rest of its config kept. A change that leaves
    /// something behind (`warnings`) is made only when `shown` says what the person saw: the same
    /// warnings now (a JSON array of sentences), else it is refused with the new ones. Answers with the change.
    ///
    /// `account` is the account as hex or base58, or the entry the LEZ wallet gave (`{ ref, kind, label }`, the receipt of its
    /// `lez.accounts.select`: a public account with an `lez:<network>` CAIP-10 ref, else refused): the module signs as its id, and keeps
    /// the CAIP-10 ref and the label with the role's choice (`role_accounts` says them while the role acts as that account).
    pub fn choose_account(&self, role: String, account: String, shown: String) -> String {
        let run = || -> Result<Value> {
            let (account, choice) = roles::read_choice(&account)?;
            // What the person was shown: the warnings of the change (`account_change`), as a JSON array of
            // sentences; "" or [] when it had none. Not a flag: what is read again now may be more than what
            // was shown, and that is not agreed to.
            let shown: Vec<String> = if shown.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str(&shown).map_err(|e| format!("the warnings shown, as a list of sentences: {e}"))?
            };
            let change = self.change_for(&role, &account, choice.as_ref())?;
            if !change.ok {
                return Err(change.refusal);
            }
            if !change.warnings.is_empty() && shown.is_empty() {
                return Err(format!(
                    "Not changed: this leaves things behind with the account it acts as now, and needs your confirmation first. {}",
                    change.warnings.join(" ")
                ));
            }
            if !change.warnings.is_empty() && shown != change.warnings {
                return Err(format!(
                    "Not changed: what this leaves behind is not what you were shown, so it needs your confirmation again. {}",
                    change.warnings.join(" ")
                ));
            }
            if role == roles::RELAYER {
                let mut att = self.attestation_read("get_config", json!([]))?;
                att["account"] = Value::String(change.to.clone());
                self.attestation_read("configure", json!([att.to_string()]))?;
                self.keep_choice(roles::RELAYER, &change.to, choice);
            } else {
                let role = Role::parse(&role)?;
                let config = self.update_config(false, |held, busy| {
                    if busy {
                        return Err(
                            "A transaction is being sent as the account now: wait for it to end, then change it."
                                .to_owned(),
                        );
                    }
                    if held.account_hex(role) != change.from {
                        return Err("The account changed while this was being checked: choose again.".to_owned());
                    }
                    if role == Role::Oracle {
                        if let Some(why) = roles::oracle_refusal(held) {
                            return Err(why);
                        }
                    }
                    let mut config = held.clone();
                    config.accounts.set(role, change.to.clone());
                    match &choice {
                        Some(c) => config.account_choices.insert(role.name().to_owned(), c.clone()),
                        None => config.account_choices.remove(role.name()),
                    };
                    Ok(config)
                })?;
                self.ensure_check(&config);
            }
            Ok(json!({ "change": change, "roles": self.config().roles_json() }))
        };
        reply_value(run())
    }

    /// Keep what the wallet said of the relayer's account (or forget the old one), which the attestation module holds the account of.
    /// A note that cannot be stored is not an error: the account is changed.
    fn keep_choice(&self, role: &str, account: &str, choice: Option<roles::Choice>) {
        let kept = self.update_config(false, |held, _| {
            let mut config = held.clone();
            match &choice {
                Some(c) if c.account == account => config.account_choices.insert(role.to_owned(), c.clone()),
                _ => config.account_choices.remove(role),
            };
            Ok(config)
        });
        if let Err(e) = kept {
            eprintln!("zxmr_module: the wallet's name for the {role}'s account was not kept: {e}");
        }
    }

    // -- the oracle ---------------------------------------------------------------

    /// Keep a feed fresh (`keep`) or not, save the config (with the feed
    /// program it used, for the worker), and answer with the oracle's status.
    fn oracle_keep(&self, feed: &str, keep: bool, price: Option<u128>) -> Result<crate::oracle::OracleStatus> {
        let feed = crate::account_id(feed).map_err(|e| format!("feed: {e}"))?;
        let z = self.reader();
        let price = z.oracle_keep_price(&feed, keep, price)?;
        let feed_program = z.config.feed_program.clone();
        // Read, changed and written under the one lock: another change at the same time stays.
        self.update_config(false, |held, _| {
            let mut config = held.clone();
            config.oracle = crate::oracle::keep_in(config.oracle, &hex::encode(feed), price);
            if config.feed_program.is_empty() {
                config.feed_program = feed_program;
            }
            Ok(config)
        })?;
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
            Ok(due) => {
                // A feed whose last posts failed waits its turn (`backoff_ms`), not every look.
                let now = now_ms();
                let due: Vec<_> = {
                    let errors = locked(&self.s.feed_errors);
                    due.into_iter().filter(|(f, _)| errors.get(&hex::encode(f)).is_none_or(|e| e.next <= now)).collect()
                };
                if due.is_empty() {
                    String::new()
                } else {
                    let held = locked(&self.s.config);
                    let svc = self.pinned(&held);
                    self.s.jobs.submit_unique("oracle", "Posting the price feeds", move |p| {
                        p.say("Posting the feeds");
                        let posted = svc.zxmr(None, p).oracle_post(due);
                        svc.record_posts(&posted);
                        svc.forget_records();
                        Ok(Value::Null)
                    });
                    String::new()
                }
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

    /// Keep what each post of the oracle's own came to: one that went through is counted, with its fee; an
    /// error stays (and is said on the feed, in `oracle_status`) until a post of that feed succeeds, and the
    /// feed waits longer each time.
    fn record_posts(&self, posted: &[crate::oracle::Posted]) {
        let now = now_ms();
        let mut errors = locked(&self.s.feed_errors);
        for q in posted {
            let key = hex::encode(q.feed);
            match &q.error {
                None => {
                    eprintln!("zxmr_module: oracle posted {} to {key}", q.price);
                    errors.remove(&key);
                    let mut posts = locked(&self.s.auto_posts);
                    let p = posts.entry(key).or_insert(AutoPosts { count: 0, last: now, cost: Some(Cost::NOTHING) });
                    *p = AutoPosts { count: p.count + 1, last: now, cost: p.cost.zip(q.cost).map(|(a, b)| a.and(b)) };
                }
                Some(e) => {
                    let failures = errors.get(&key).map_or(1, |f| f.failures.saturating_add(1));
                    let next = now.saturating_add(crate::oracle::backoff_ms(failures));
                    eprintln!(
                        "zxmr_module: oracle: {key}: {e} (failure {failures}, next try in {} s)",
                        (next - now) / 1000
                    );
                    errors.insert(key, Failure { message: unsent::plain(e), failures, at: now, next });
                }
            }
        }
    }

    // -- key images --------------------------------------------------------------------

    /// One look of the operator's worker: while the reserve wallet's owner lets this module use it
    /// (`wallet_automation`) and it is open, register the key image of each proven deposit in the
    /// operator's vaults, as a job of the module's own.
    pub fn key_image_tick(&self) {
        let config = self.config();
        let access = match self.b.automation_grants() {
            Ok(status) => wallet::duty_wallet(&status.grants, THIS_MODULE).is_ok(),
            // Not known now: what the last look said stands.
            Err(_) => return,
        };
        if config.program_id.is_empty() || config.account_of(Role::Operator).is_err() || !access {
            locked(&self.s.key_image_errors).clear();
            locked(&self.s.key_image_look).error = None;
            return;
        }
        let Ok(waiting) = self.look_for_key_images(&self.reader()) else { return };
        let now = now_ms();
        let due: Vec<RequestId> = {
            let mut errors = locked(&self.s.key_image_errors);
            errors.retain(|d, _| waiting.contains(d));
            waiting.into_iter().filter(|d| errors.get(d).is_none_or(|e| e.next <= now)).collect()
        };
        if due.is_empty() {
            return;
        }
        let held = locked(&self.s.config);
        let svc = self.pinned(&held);
        self.s.jobs.submit_unique("key_images", "Registering key images", move |p| {
            let z = svc.zxmr(None, p);
            // The person may have registered one since the look.
            let still = svc.look_for_key_images(&z)?;
            for deposit in due.into_iter().filter(|d| still.contains(d)) {
                p.say(&format!("Registering the key image of deposit {deposit}"));
                let sent = z.register_deposit_key_image(deposit).and_then(|ix| z.submit(&ix));
                svc.record_key_image(deposit, sent.err());
            }
            svc.forget_records();
            Ok(Value::Null)
        });
    }

    /// The deposits whose key image is due, as `z` reads them; an error stays until a look succeeds.
    fn look_for_key_images<C: Chain, W: Wallet, L: Lez>(&self, z: &Zxmr<C, W, L>) -> Result<Vec<RequestId>> {
        let program = self.config().program_id;
        let mut closed = {
            let look = locked(&self.s.key_image_look);
            if look.program == program {
                look.closed.clone()
            } else {
                BTreeSet::new()
            }
        };
        let found = z.key_images_due(&mut closed);
        let error = found.as_ref().err().cloned();
        let mut look = locked(&self.s.key_image_look);
        if let Some(e) = error.as_ref().filter(|e| look.error.as_ref() != Some(e)) {
            eprintln!("zxmr_module: key images: {e}");
        }
        *look = KeyImageLook { program, closed, error };
        found
    }

    /// Keep what registering `deposit`'s key image came to: an error stays until it succeeds.
    fn record_key_image(&self, deposit: RequestId, error: Option<String>) {
        let mut errors = locked(&self.s.key_image_errors);
        let Some(message) = error else {
            eprintln!("zxmr_module: registered the key image of deposit {deposit}");
            errors.remove(&deposit);
            return;
        };
        let now = now_ms();
        let failures = errors.get(&deposit).map_or(1, |f| f.failures.saturating_add(1));
        let next = now.saturating_add(crate::oracle::backoff_ms(failures).min(KEY_IMAGE_RETRY_MS));
        eprintln!("zxmr_module: key image of deposit {deposit}: {message} (failure {failures})");
        errors.insert(deposit, Failure { message: unsent::plain(&message), failures, at: now, next });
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
        reply_value(self.deploy_status_json().map(|mut v| {
            crate::address::decorate(&mut v);
            v
        }))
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

    pub fn deploy_plan(&self, path: String) -> String {
        reply_value(deploy::plan(&path))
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
        // Under the config's lock: a change of an account either sees this job (and is refused) or
        // comes first (and this job signs as it). The job keeps the config it was asked under.
        let held = locked(&self.s.config);
        let svc = self.pinned(&held);
        let id = self.s.jobs.submit(kind, label, move |p| {
            p.say("Reading the program's state from LEZ");
            let done = work(&svc, p).map(|mut v| {
                crate::address::decorate(&mut v);
                v
            });
            svc.forget_records();
            done
        });
        drop(held);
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
            p.sending();
            if let Instruction::RegisterVault { market, collateral_index, collateral, .. } = &ix {
                z.check_vault_funds(*market, *collateral_index, *collateral)?;
            }
            to_value(z.submit(&ix))
        })
    }

    pub fn job_status(&self, job: JobId) -> String {
        reply_value(self.s.jobs.status(job))
    }

    pub fn submit(&self, instruction_json: String) -> String {
        // `"as": "user"` names the role the instruction is sent as, for the one that may be sent as
        // more than one (a settlement: `roles::roles_of`); the program never sees it.
        let (instruction_json, role) = match split_role(&instruction_json) {
            Ok(x) => x,
            Err(e) => return err(e),
        };
        let ix = match self.instruction(&instruction_json) {
            Ok(ix) => ix,
            Err(e) => return err(e),
        };
        // Refused before it is queued: a role the instruction is not sent as.
        if let Err(e) = crate::roles::role_for(&ix, role) {
            return err(e);
        }
        let op = serde_json::from_str::<Value>(&instruction_json)
            .ok()
            .and_then(|v| v["op"].as_str().map(|o| o.replace('_', " ")));
        let label = op.map_or_else(|| "Sending an instruction to LEZ".to_owned(), |o| format!("Sending {o} to LEZ"));
        let password = None::<String>;
        self.job("submit", &label, move |s, p| {
            let z = s.zxmr(password, p);
            to_value(z.submit_as(&ix, role))
        })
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
                    Some(h) => crate::account_id(h).map_err(|e| format!("{}: {e}", program.name())),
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
            let feed = crate::account_id(&feed).map_err(|e| format!("feed: {e}"))?;
            let price: u128 = price.trim().parse().map_err(|e| format!("price: {e}"))?;
            Ok((feed, price))
        })();
        match args {
            Err(e) => err(e),
            Ok((feed, price)) => self.job("feed_post", "Posting a price", move |s, p| {
                let config = s.config();
                let posted = s.zxmr(None, p).feed_post(&feed, price)?;
                // A post that went through ends what the oracle's own last one failed with.
                locked(&s.s.feed_errors).remove(&hex::encode(feed));
                s.json(&config, &posted)
            }),
        }
    }

    /// Whether the account's headers may be finalized by hand now: not while the attestation module sends as
    /// the same account.
    fn may_finalize(&self) -> Result<()> {
        let push = self.attestation_read("push_status", json!([]))?;
        if push["autoRelay"]["enabled"].as_bool() == Some(true) {
            return Err("Automatic pushing is on: your node finalizes your headers itself.".into());
        }
        if roles::is_pushing(&push) {
            return Err("Your node is pushing headers: finalize them once it is done.".into());
        }
        Ok(())
    }

    /// What the relayer's account can finalize now ([`crate::finalize::ready`]).
    pub fn finalize_ready(&self) -> String {
        let run = || crate::finalize::ready(&self.lez_for(None, &Progress::none()), &self.b.chain().relay_setup()?);
        reply_value(run())
    }

    pub fn finalize_headers(&self) -> String {
        if self.s.jobs.has("finalize_headers") {
            return err("your headers are being finalized already: wait for it");
        }
        if let Err(e) = self.may_finalize() {
            return err(e);
        }
        self.job("finalize_headers", "Finalizing your headers", move |s, p| {
            let lez = s.lez_for(None, p);
            crate::finalize::run(&lez, &s.b.chain().relay_setup()?, &|| s.may_finalize(), &|step| p.stage(step))
        })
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
        assert_eq!(spending::cost(&ok), None);
        // What LEZ charged is what the job says; without its receipt, the most the reply's own `fee` offered.
        let offered = r#"{"success":true,"tx_hash":"ab12","fee":{"max_fee":"90000000"}}"#;
        let paid = r#"{"block_id":1234,"receipt":{"success":true,"fee_base":"26810256","tip":"0"}}"#;
        let cost = |record: &str| spending::cost(&judge(offered, in_block, |_| Ok(record.to_owned())).unwrap());
        assert_eq!(cost(paid), Some(Cost { fee: 26_810_256, at_most: false }));
        assert_eq!(cost(""), Some(Cost { fee: 90_000_000, at_most: true }));
        // A block id LEZ gives as text is read too.
        let text = |_: &str| Ok(r#"{"block_id":"77","receipt":{"success":true}}"#.to_owned());
        assert_eq!(judge(sent, in_block, text).unwrap()["block_id"], 77);
        // No block id known: still included.
        let none = |_: &str| Ok("{}".to_owned());
        assert!(judge(sent, in_block, none).unwrap().get("block_id").is_none());
        // Refused: nothing was sent.
        let refused = judge(r#"{"success":false,"error":"nonce too low"}"#, in_block, tx).unwrap_err();
        assert_eq!(refused, "Refused by LEZ, nothing was sent: nonce too low");
        // The wallet's network error does not say that nothing was sent.
        let lost = judge(r#"{"success":false,"error":"send: wallet FFI error 8"}"#, in_block, tx).unwrap_err();
        assert!(lost.contains("it may have the transaction") && !lost.starts_with(REFUSED), "{lost}");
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
        // LEZ charges for that one too.
        let costly = |_: &str| Ok(r#"{"block_id":9,"receipt":{"success":false,"fee_base":"80000000"}}"#.to_owned());
        let failed = judge(sent, in_block, costly).unwrap_err();
        assert!(
            failed.starts_with("Failed: included in LEZ block 9, fee 0.08 LGO, but the program refused it there"),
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
        /// The LEZ wallet's own accounts (`lez_core`'s `list_accounts`).
        own: Mutex<Vec<String>>,
        /// Its private accounts.
        private: Mutex<Vec<String>>,
        /// The accounts LEZ holds, by id (hex); nothing for any other.
        on_lez: Mutex<BTreeMap<String, Value>>,
        /// Accounts the LEZ wallet names and holds no key of.
        keyless: Mutex<Vec<String>>,
        /// The accounts that signed what reached `lez_core`'s send.
        signed: Mutex<Vec<String>>,
        /// What the wallet answers to a send.
        refusal: Mutex<String>,
        /// Why a send fails when simulated.
        reverts: Mutex<Option<String>>,
        /// What `phi_monero_wallet_backend`'s `automation_status` says; none: no backend.
        automation: Mutex<Option<wallet::Automation>>,
        /// `lez_core`'s `get_fee_state`, empty when it cannot read them.
        fees: Mutex<String>,
    }

    struct SlowLez(Arc<World>);

    impl Lez for SlowLez {
        fn send(&self, a: Vec<String>, _: u64, signs: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            locked(&self.0.signed).extend(a.into_iter().zip(signs).filter(|(_, s)| *s).map(|(a, _)| a));
            Err(locked(&self.0.refusal).clone())
        }
        fn revert_reason(&self, _: &[String], _: u64, _: &[bool], _: &[u8], _: &[String]) -> Option<String> {
            locked(&self.0.reverts).clone()
        }
        fn account(&self, id: &str) -> Result<Value> {
            self.0.reads.pass();
            Ok(locked(&self.0.on_lez).get(id).cloned().unwrap_or(Value::Null))
        }
        fn holds_key(&self, id: &str) -> Result<bool> {
            Ok(locked(&self.0.own).iter().any(|a| a == id) && !locked(&self.0.keyless).iter().any(|a| a == id))
        }
        fn native_balance(&self, _: &str) -> Result<u128> {
            Ok(1_000_000)
        }
        fn fee_state(&self) -> Result<FeeState> {
            FeeState::parse(&locked(&self.0.fees))
        }
        fn own_accounts(&self) -> Result<Vec<String>> {
            Ok(locked(&self.0.own).clone())
        }
        fn private_accounts(&self) -> Result<Vec<String>> {
            Ok(locked(&self.0.private).clone())
        }
        fn send_private(&self, _: &PrivateSend) -> Result<Value> {
            self.0.upload.pass();
            Ok(json!({ "success": true, "tx_hash": "ab12", "block_id": 7 }))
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
        fn automation_grants(&self) -> Result<wallet::Automation> {
            locked(&self.0.automation).clone().ok_or_else(|| "mock: no backend".to_owned())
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
            own: Mutex::new([A, B, C, 0x11, 0x77].iter().map(|n| hex::encode([*n; 32])).collect()),
            on_lez: Mutex::new(BTreeMap::new()),
            keyless: Mutex::new(Vec::new()),
            private: Mutex::new(Vec::new()),
            signed: Mutex::new(Vec::new()),
            refusal: Mutex::new("mock: nothing is sent".to_owned()),
            reverts: Mutex::new(None),
            automation: Mutex::new(None),
            fees: Mutex::new(String::new()),
        });
        let svc = Service::new(Mock(Arc::clone(&world)));
        let config = json!({
            "network": "regtest",
            "programId": hex::encode([0x11; 32]),
            "account": hex::encode([0x22; 32]),
            // Every role has chosen the same account: none acts as the old `account` any more.
            "accounts": { "curator": who(A), "operator": who(A), "oracle": who(A), "user": who(A) },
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

    /// `choose_account` as the app makes it: the warnings of the change are read, shown and passed back.
    fn choose(svc: &Service<Mock>, role: &str, to: impl AsRef<str>) -> String {
        let shown = parsed(&svc.account_change(role.into(), to.as_ref().into()))["result"]["warnings"].to_string();
        svc.choose_account(role.into(), to.as_ref().into(), shown)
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
    fn a_settlement_names_the_role_it_is_sent_as_and_no_other_instruction_may() {
        let (svc, world) = setup();
        world.reads.open();
        // A role that may not send it, an unknown one and a role that is not a name make no job.
        for (json, why) in [
            (r#"{"op":"settle_exit","vault":1,"as":"oracle"}"#, "this cannot be sent as the oracle role"),
            (r#"{"op":"announce_settlement","vault":1,"as":"user"}"#, "this cannot be sent as the user role"),
            (r#"{"op":"settle_exit","vault":1,"as":"boss"}"#, "unknown role"),
            (r#"{"op":"settle_exit","vault":1,"as":7}"#, "as: a role name"),
        ] {
            let r = parsed(&svc.submit(json.into()));
            assert_eq!(r["ok"], false, "{json}");
            assert!(r["error"].as_str().unwrap().starts_with(why), "{r}");
        }
        // The roles that may are queued, and the key is not part of the instruction.
        for role in ["user", "curator", "operator"] {
            let r = parsed(&svc.submit(format!(r#"{{"op":"settle_exit","vault":1,"as":"{role}"}}"#)));
            assert_eq!(r["ok"], true, "{r}");
            assert_eq!(r["result"]["label"], "Sending settle exit to LEZ");
        }
        let (json, role) = split_role(r#"{"op":"settle_exit","vault":1,"as":"user"}"#).unwrap();
        assert_eq!(role, Some(crate::roles::Role::User));
        assert!(!json.contains("\"as\""), "{json}");
        assert_eq!(split_role(r#"{"op":"settle_exit","vault":1}"#).unwrap().1, None);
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

    #[test]
    fn the_oracle_stands_aside_while_a_person_waits_and_for_a_bounded_time() {
        let (svc, _world) = setup();
        assert!(!svc.stands_aside());
        assert_eq!(parsed(&svc.step_aside(20_000))["result"]["asideMs"], 20_000);
        assert!(svc.stands_aside());
        svc.step_aside(0);
        assert!(!svc.stands_aside());
        // An app that is gone cannot hold it: the time is bounded, and runs out.
        assert_eq!(parsed(&svc.step_aside(u64::MAX))["result"]["asideMs"], 30_000);
        svc.step_aside(20);
        std::thread::sleep(Duration::from_millis(40));
        assert!(!svc.stands_aside());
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
    fn a_config_with_only_account_leaves_every_role_with_none() {
        let (_set_up, world) = setup();
        let svc = Service::new(Mock(Arc::clone(&world)));
        let config = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        let r = roles(&svc);
        for role in ["curator", "operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": "", "source": "none" }), "{role}");
        }
        // The stored config is what it was: the old account, and no accounts of any role.
        let c = parsed(&svc.get_config())["result"].clone();
        assert_eq!(c["account"], who(A));
        assert_eq!(c["accounts"], json!({ "curator": "", "operator": "", "oracle": "", "user": "" }));
    }

    /// The views show LEZ ids as LEZ does: the config, the records and the job results carry the base58 address
    /// of each id beside its hex, and the program ids may be saved as an address too.
    #[test]
    fn every_reply_with_an_account_says_its_address_and_a_program_may_be_saved_as_one() {
        let (svc, _world) = setup();
        let address = crate::address::encode(&[0x11; 32]);
        // Saved as the address, kept as hex, said as both.
        let config = json!({ "network": "regtest", "programId": address, "stateAccount": crate::address::encode(&[0x33; 32]),
                             "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        let c = parsed(&svc.get_config())["result"].clone();
        assert_eq!(c["programId"], who(0x11));
        assert_eq!(c["stateAccount"], who(0x33));
        assert_eq!(c["programIdAddress"]["address"], address);
        assert_eq!(c["programIdAddress"]["short"], crate::address::short(&address));
        assert_eq!(c["programIdAddress"]["name"], crate::address::default_name(&address));
        // The hex still saves.
        let hex_config =
            json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(hex_config.to_string()))["ok"], true);
        assert_eq!(parsed(&svc.get_config())["result"]["programId"], who(0x11));
        // A hash is not an account: no address beside it.
        assert!(c.get("expectedImageIdAddress").is_none());
    }

    #[test]
    fn the_time_zone_is_a_setting_that_is_stored_checked_and_used_at_once() {
        let (svc, _world) = setup();
        let base = json!({ "network": "regtest", "programId": who(0x11), "account": who(A) });
        let with = |zone: &str| {
            let mut c = base.clone();
            c["timeZone"] = json!(zone);
            svc.configure(c.to_string())
        };
        // Local is the default, and the machine's zone is named beside it.
        let c = parsed(&svc.get_config())["result"].clone();
        assert_eq!(c["timeZone"], "");
        assert!(c["localTimeZone"].as_str().is_some_and(|n| !n.is_empty()), "{c}");
        // A name that is none is refused in words, and nothing is stored.
        let bad = parsed(&with("Mars/Olympus"));
        assert_eq!(bad["ok"], false);
        assert!(bad["error"].as_str().unwrap().starts_with("Unknown time zone \"Mars/Olympus\""), "{bad}");
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "");
        // A zone is stored in one spelling, and the next text uses it with no restart.
        assert_eq!(parsed(&with(" Europe/Paris "))["ok"], true);
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "Europe/Paris");
        assert_eq!(crate::timefmt::moment(1_799_762_700), "12 Jan 2027, 15:05 CET");
        assert_eq!(parsed(&with("utc"))["ok"], true);
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "UTC");
        assert_eq!(crate::timefmt::moment(1_799_762_700), "12 Jan 2027, 14:05 UTC");
        // A save that does not mention it leaves it as it is.
        assert_eq!(parsed(&with("Asia/Kolkata"))["ok"], true);
        assert_eq!(parsed(&svc.configure(base.to_string()))["ok"], true);
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "Asia/Kolkata");
        // What the app sends back is the config it read, `localTimeZone` with it: that is not stored.
        let mut read = parsed(&svc.get_config())["result"].clone();
        read["timeZone"] = json!("UTC");
        assert_eq!(parsed(&svc.configure(read.to_string()))["ok"], true);
        assert!(parsed(&svc.get_config())["result"]["localTimeZone"].is_string());
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "UTC");
        // Back to the machine's own.
        assert_eq!(parsed(&with(""))["ok"], true);
        assert_eq!(parsed(&svc.get_config())["result"]["timeZone"], "");
    }

    #[test]
    fn a_role_chooses_its_account_and_the_others_keep_theirs() {
        let (svc, _world) = setup();
        let chosen = parsed(&choose(&svc, "curator", who(B)));
        assert_eq!(chosen["ok"], true, "{chosen}");
        assert_eq!(chosen["result"]["change"]["ok"], true);
        assert_eq!(chosen["result"]["roles"]["curator"], json!({ "account": who(B), "source": "chosen" }));
        let r = roles(&svc);
        assert_eq!(r["curator"], json!({ "account": who(B), "source": "chosen" }));
        for role in ["operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": who(A), "source": "chosen" }), "{role}");
        }
        // The user's own, and the oracle's.
        choose(&svc, "user", who(C));
        choose(&svc, "oracle", who(C));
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
        // One that names a role's account is checked as a choice of it is: this one leaves something behind
        // (here: what the curator holds could not be read), so it is made with choose_account, which asks.
        let named = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "accounts": { "curator": who(C) } });
        let r = parsed(&svc.configure(named.to_string()));
        assert_eq!(r["ok"], false, "{r}");
        assert!(
            r["error"].as_str().unwrap().starts_with("Not saved: it would change the curator role's account"),
            "{r}"
        );
        assert_eq!(roles(&svc)["curator"]["account"], who(B));
    }

    #[test]
    fn a_role_with_no_account_at_all_waits_for_a_choice() {
        // A module never configured: no role has an account.
        let (_set_up, world) = setup();
        let svc = Service::new(Mock(Arc::clone(&world)));
        let config = json!({ "network": "regtest", "programId": who(0x11), "account": "0".repeat(64) });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        let r = roles(&svc);
        for role in ["curator", "operator", "oracle", "user"] {
            assert_eq!(r[role], json!({ "account": "", "source": "none" }), "{role}");
        }
        // The first choice asks nothing; the others stay as they were.
        let c = parsed(&choose(&svc, "oracle", who(B)));
        assert_eq!(c["ok"], true, "{c}");
        assert_eq!(c["result"]["change"]["warnings"], json!([]));
        assert_eq!(roles(&svc)["oracle"]["source"], "chosen");
        assert_eq!(roles(&svc)["curator"]["source"], "none");
        // Not an account, or an unknown role.
        for (role, to) in
            [("curator", ""), ("curator", "zz"), ("curator", "0".repeat(64).as_str()), ("boss", who(B).as_str())]
        {
            assert_eq!(parsed(&choose(&svc, role, to))["ok"], false, "{role} {to}");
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
        assert_eq!(parsed(&choose(&svc, "oracle", who(B)))["ok"], true);
        let keep = json!({
            "network": "regtest", "programId": who(0x11), "account": who(A),
            "oracle": { "auto": true, "prices": { feed.clone(): "5" } },
        });
        assert_eq!(parsed(&svc.configure(keep.to_string()))["ok"], true);
        let c = parsed(&choose(&svc, "oracle", who(C)));
        assert_eq!(c["ok"], false);
        let why = c["error"].as_str().unwrap();
        assert!(
            why.starts_with(&format!("Your node keeps 1 price feed fresh as {}", crate::account_short(&who(B)))),
            "{why}"
        );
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
        assert_eq!(parsed(&choose(&svc, "curator", who(C)))["ok"], true);
        // Once nothing is kept fresh it changes.
        let stop = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "oracle": {} });
        assert_eq!(parsed(&svc.configure(stop.to_string()))["ok"], true);
        assert_eq!(parsed(&choose(&svc, "oracle", who(C)))["ok"], true);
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
        assert_eq!(parsed(&choose(&svc, "user", who(B)))["ok"], false);
        world.reads.open();
        let start = Instant::now();
        while svc.busy() {
            assert!(start.elapsed() < Duration::from_secs(10), "the jobs never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(parsed(&choose(&svc, "user", who(B)))["ok"], true);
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
        assert_eq!(parsed(&choose(&svc, "relayer", who(B)))["ok"], false);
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
        let c = parsed(&choose(&svc, "relayer", who(B)));
        assert_eq!(c["ok"], true, "{c}");
        let sent = locked(&world.configured).clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["account"], who(B));
        assert_eq!(sent[0]["attestation"], who(0x6b));
        assert_eq!(sent[0]["refreshSecs"], 7);
        assert_eq!(sent[0]["network"], "regtest");
        // This module's roles are untouched.
        assert_eq!(roles(&svc)["curator"]["account"], who(A));
        // Chosen by the wallet's entry: the attestation module is given the id, and the ref and label are kept here.
        let c = parsed(&choose(&svc, "relayer", entry("lez:local", C, "public", "Relay")));
        assert_eq!(c["ok"], true, "{c}");
        assert_eq!(locked(&world.configured).last().unwrap()["account"], who(C));
        assert_eq!(
            roles(&svc)["relayer"],
            json!({ "account": who(C), "ref": crate::address::caip10("lez:local", &[C; 32]), "label": "Relay" })
        );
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
    fn a_relayer_with_no_account_yet_gets_its_first_one() {
        let (svc, world) = setup();
        // The module refuses its account's reads while it has none: there is nothing held to keep.
        attestation(&world, "", json!({}), json!({}), json!({}), json!([]));
        for read in ["relayer", "push_status", "disputes"] {
            locked(&world.att).remove(read);
        }
        let c = parsed(&choose(&svc, "relayer", who(B)));
        assert_eq!(c["ok"], true, "{c}");
        assert_eq!(locked(&world.configured).last().unwrap()["account"], who(B));
    }

    #[test]
    fn the_curator_account_is_the_one_a_curate_call_acts_as_whatever_the_client_says() {
        let (svc, _world) = setup();
        choose(&svc, "curator", who(B));
        choose(&svc, "operator", who(C));
        let env = |account: &str| json!({ "now": 1, "account": account, "network": "regtest" }).to_string();
        // The environment's account is the role's, not the client's.
        assert_eq!(svc.env_as(&env(&who(0x99)), Role::Curator).unwrap().account, who(B));
        assert_eq!(svc.env_as(&env(&who(0x99)), Role::Operator).unwrap().account, who(C));
        assert_eq!(svc.env_as(&env(""), Role::User).unwrap().account, who(A));
    }

    // The review's demonstrations, as tests of the fixed behaviour.

    #[test]
    fn an_interrupted_deploy_is_made_again_and_only_a_running_one_is_refused() {
        let (svc, _world) = setup();
        locked(&svc.s.deploys).records.insert(
            "token".into(),
            deploy::Record { header: who(0x31), phase: "uploading".into(), ..Default::default() },
        );
        assert_eq!(locked(&svc.s.deploys).running, None, "no worker runs: the module was restarted");
        // It is tried again: the only thing in the way is what the chain says about the old header (the mock
        // LEZ cannot be read), never "is being deployed".
        let again = parsed(&svc.deploy("token".into(), program_file("interrupted.bin")));
        assert!(!again["error"].as_str().unwrap_or_default().contains("is being deployed"), "{again}");
        assert!(again["error"].as_str().unwrap().contains("LEZ gave no account"), "{again}");
        assert_eq!(locked(&svc.s.deploys).running, None, "the reservation is given back");
    }

    #[test]
    fn configure_cannot_swap_a_roles_account_while_a_transaction_is_sent_and_a_partial_accounts_keeps_the_others() {
        let (svc, world) = setup();
        assert_eq!(parsed(&choose(&svc, "operator", who(B)))["ok"], true);
        world.reads.shut();
        let first = parsed(&svc.submit(r#"{"op":"execute","market":1,"change":1}"#.into()));
        assert_eq!(first["ok"], true);
        world.reads.until_reached(1);
        assert!(svc.busy());
        let swap = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true,
                           "accounts": { "operator": who(C) } });
        let refused = parsed(&svc.configure(swap.to_string()));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused["error"].as_str().unwrap().starts_with("A transaction is being sent"), "{refused}");
        assert_eq!(roles(&svc)["operator"]["account"], who(B));
        world.reads.open();
        let start = Instant::now();
        while svc.busy() {
            assert!(start.elapsed() < Duration::from_secs(10), "the jobs never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        // A document that names one role does not take back the others (the operator keeps B).
        let partial = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true,
                              "accounts": { "user": who(A) } });
        assert_eq!(parsed(&svc.configure(partial.to_string()))["ok"], true);
        assert_eq!(roles(&svc)["operator"], json!({ "account": who(B), "source": "chosen" }));
    }

    #[test]
    fn a_job_signs_as_the_accounts_it_was_asked_under() {
        let (svc, _world) = setup();
        let (hold, release) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel::<()>();
        // One job runs; a second waits behind it, asked while the user's account is A.
        svc.job("hold", "holding", move |_, _| {
            started.send(()).unwrap();
            release.recv().unwrap();
            Ok(Value::Null)
        });
        running.recv_timeout(Duration::from_secs(5)).unwrap();
        let id = parsed(&svc.job("who", "reading", |s, _| Ok(json!(s.config().account_hex(Role::User)))))["result"]
            ["job"]
            .as_u64()
            .unwrap();
        // The account is changed behind its back (what a route without the guard would do).
        svc.update_config(false, |held, _| {
            let mut c = held.clone();
            c.accounts.set(Role::User, who(C));
            Ok(c)
        })
        .unwrap();
        hold.send(()).unwrap();
        let start = Instant::now();
        while svc.busy() {
            assert!(start.elapsed() < Duration::from_secs(5), "the jobs never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(parsed(&svc.job_status(id))["result"]["result"], who(A));
        assert_eq!(roles(&svc)["user"]["account"], who(C));
    }

    #[test]
    fn a_change_that_leaves_something_behind_needs_the_acknowledgement_and_only_the_wallets_accounts_are_accepted() {
        let (svc, world) = setup();
        // Holdings cannot be read in the mock, which is a warning: not changed until the person says so.
        let c = parsed(&svc.account_change("user".into(), who(B)))["result"].clone();
        assert_eq!(c["ok"], true, "{c}");
        assert!(!c["warnings"].as_array().unwrap().is_empty(), "{c}");
        let refused = parsed(&svc.choose_account("user".into(), who(B), String::new()));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused["error"].as_str().unwrap().starts_with("Not changed: this leaves things behind"), "{refused}");
        assert_eq!(roles(&svc)["user"]["source"], "chosen");
        // Warnings that are not the ones shown (new ones at the click, or other text) are not agreed to.
        for shown in [r#"["something else"]"#, r#"[]"#, r#"["a", "b"]"#] {
            let r = parsed(&svc.choose_account("user".into(), who(B), shown.into()));
            assert_eq!(r["ok"], false, "{shown}: {r}");
            assert!(r["error"].as_str().unwrap().starts_with("Not changed:"), "{shown}: {r}");
        }
        let wrong = parsed(&svc.choose_account("user".into(), who(B), r#"["something else"]"#.into()));
        assert!(wrong["error"].as_str().unwrap().contains("not what you were shown"), "{wrong}");
        assert!(parsed(&svc.choose_account("user".into(), who(B), "not json".into()))["error"]
            .as_str()
            .unwrap()
            .starts_with("the warnings shown"));
        assert_eq!(roles(&svc)["user"]["source"], "chosen");
        assert_eq!(parsed(&choose(&svc, "user", who(B)))["ok"], true);
        // Any hex is not an account: only what lez_core lists as the wallet's own.
        let stranger = parsed(&choose(&svc, "curator", who(0x99)));
        assert_eq!(stranger["ok"], false, "{stranger}");
        assert!(
            stranger["error"].as_str().unwrap().starts_with("That is not one of the LEZ wallet's accounts"),
            "{stranger}"
        );
        assert_eq!(roles(&svc)["curator"]["source"], "chosen");
        // Not read, or no wallet open: said, and nothing changes.
        locked(&world.own).clear();
        let none = parsed(&svc.account_change("curator".into(), who(B)))["result"].clone();
        assert!(none["refusal"].as_str().unwrap().starts_with("The LEZ wallet lists no accounts"), "{none}");
        assert_eq!(parsed(&choose(&svc, "curator", who(B)))["ok"], false);
        // The same for a save of the settings.
        let swap = json!({ "network": "regtest", "programId": who(0x11), "account": who(0x99), "allowMutable": true,
                           "accounts": { "curator": who(0x99) } });
        assert_eq!(parsed(&svc.configure(swap.to_string()))["ok"], false);
    }

    /// The entry the LEZ wallet's `lez.accounts.select` receipt names an account by.
    fn entry(chain: &str, n: u8, kind: &str, label: &str) -> String {
        json!({ "ref": crate::address::caip10(chain, &[n; 32]), "kind": kind, "label": label }).to_string()
    }

    #[test]
    fn the_wallets_entry_is_the_choice_and_its_ref_and_label_are_kept_with_it() {
        let (svc, _world) = setup();
        // Before: the account alone says no ref and no label.
        assert_eq!(roles(&svc)["user"], json!({ "account": who(A), "source": "chosen" }));
        let given = entry("lez:local", B, "public", "  Main  ");
        // What the change would do is the same for the entry as for the id.
        let c = parsed(&svc.account_change("curator".into(), given.clone()))["result"].clone();
        assert_eq!(c["to"], who(B), "{c}");
        assert_eq!(c["ok"], true, "{c}");
        assert_eq!(parsed(&choose(&svc, "curator", given))["ok"], true);
        let r = roles(&svc);
        assert_eq!(
            r["curator"],
            json!({ "account": who(B), "source": "chosen", "ref": crate::address::caip10("lez:local", &[B; 32]), "label": "Main" })
        );
        // The other roles are not touched.
        assert_eq!(r["operator"], json!({ "account": who(A), "source": "chosen" }));
        // It survives a save of the settings that knows nothing of it, and is the module's, never a document's.
        let doc = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true,
                          "accountChoices": { "user": { "account": who(A), "ref": "lez:local:x", "label": "forged" } } });
        assert_eq!(parsed(&svc.configure(doc.to_string()))["ok"], true);
        assert_eq!(roles(&svc)["curator"]["label"], "Main");
        assert!(roles(&svc)["user"].get("label").is_none());
        // What a change leaves behind names both accounts by their labels.
        let next = parsed(&svc.account_change("curator".into(), entry("lez:local", C, "public", "Spare")));
        let warning = next["result"]["warnings"][0].as_str().unwrap().to_owned();
        let named = |label: &str, n: u8| format!("{label} ({})", crate::account_short(&who(n)));
        assert!(warning.contains(&named("Main", B)) && warning.contains(&named("Spare", C)), "{warning}");
        // The stored config has it, and reads back.
        let stored: Config = serde_json::from_str(&svc.get_config())
            .map(|v: Value| serde_json::from_value(v["result"].clone()).unwrap())
            .unwrap();
        assert_eq!(stored.account_choices["curator"].account_ref, crate::address::caip10("lez:local", &[B; 32]));
        // Choosing by the bare id forgets it: nothing says what the wallet called another account.
        assert_eq!(parsed(&choose(&svc, "curator", who(C)))["ok"], true);
        assert_eq!(roles(&svc)["curator"], json!({ "account": who(C), "source": "chosen" }));
    }

    /// An account as LEZ answers it, with `data` under the program loader.
    fn loaded(data: &[u8]) -> Value {
        let loader = hex::encode(monero_attestation_types::loader::PROGRAM_LOADER);
        json!({ "nonce": "0", "actor_states": [{ "program": loader, "data": hex::encode(data) }] })
    }

    /// A program's header as the loader keeps it: the variant, the image id, the first segment, immutable.
    fn a_header() -> Vec<u8> {
        let mut h = vec![0u8];
        h.extend([7; 32]);
        h.extend([9; 32]);
        h.push(1);
        h
    }

    #[test]
    fn a_role_cannot_act_as_a_program_or_as_an_account_the_wallet_has_no_key_of() {
        let (svc, world) = setup();
        locked(&world.on_lez).insert(who(B), loaded(&a_header()));
        locked(&world.on_lez).insert(who(C), json!({ "nonce": "3", "actor_states": [] }));
        locked(&world.own).push(who(0x33));
        locked(&world.keyless).push(who(0x33));
        // (0x11 is the bridge program of the config.)
        for (account, why) in [(0x11, "the bridge program's address"), (B, "a program's address"), (0x33, "no key")] {
            for role in ["oracle", "curator", "operator", "user"] {
                let c = parsed(&svc.account_change(role.into(), who(account)))["result"].clone();
                assert_eq!(c["ok"], false, "{role}: {c}");
                assert!(c["refusal"].as_str().unwrap().contains(why), "{role}: {c}");
                let chosen = parsed(&choose(&svc, role, who(account)));
                assert!(chosen["error"].as_str().unwrap().contains(why), "{role}: {chosen}");
                assert_eq!(roles(&svc)[role]["account"], who(A));
            }
        }
        // An account of a person is one to act as, whether LEZ has it yet (C) or not (0x77).
        for account in [C, 0x77] {
            assert_eq!(parsed(&svc.account_change("oracle".into(), who(account)))["result"]["ok"], true);
        }
    }

    #[test]
    fn the_accounts_a_role_cannot_act_as_are_said_with_why() {
        let (svc, world) = setup();
        locked(&world.on_lez).insert(who(B), loaded(&a_header()));
        let asked = json!([who(0x11), who(B), who(C)]).to_string();
        let said = parsed(&svc.unusable_accounts(asked))["result"].clone();
        assert!(said[who(0x11)].as_str().unwrap().contains("the bridge program's address"), "{said}");
        assert!(said[who(B)].as_str().unwrap().contains("a program's address"), "{said}");
        assert!(said.get(who(C)).is_none(), "{said}");
    }

    #[test]
    fn a_send_the_wallet_cannot_sign_is_stopped_before_it_and_says_which_account() {
        let (svc, world) = setup();
        let lez = svc.lez_for(None, &Progress::none());
        let send = |signer: &str| {
            lez.send(vec![who(0x11), signer.to_owned()], 0, vec![false, true], vec![], vec![who(0x11), who(0x11)])
                .unwrap_err()
        };
        // One it can sign reaches the wallet; an account that only takes part (0x11) needs no key.
        locked(&world.keyless).push(who(0x11));
        assert_eq!(send(&who(A)), "mock: nothing is sent");
        assert_eq!(*locked(&world.signed), [who(A)]);
        // A role left on an account the wallet does not hold the key of.
        locked(&world.keyless).push(who(B));
        let said = send(&who(B));
        assert!(said.starts_with("Nothing was sent as ") && said.contains(&crate::account_short(&who(B))), "{said}");
        assert!(said.contains("no key"), "{said}");
        assert!(lez.transfer(&who(B), &who(A), 1).unwrap_err().contains("no key"));
        // Nor one that is a program now, whoever holds its key.
        locked(&world.on_lez).insert(who(C), loaded(&a_header()));
        assert!(send(&who(C)).contains("a program's address"), "{}", send(&who(C)));
        // With no wallet open no account has a key: that is what is said.
        locked(&world.own).clear();
        assert!(send(&who(A)).contains("unlock your LEZ wallet"), "{}", send(&who(A)));
        assert_eq!(*locked(&world.signed), [who(A)], "nothing else reached the wallet");
    }

    #[test]
    fn a_lez_core_that_cannot_sign_is_named_and_the_account_is_not_blamed() {
        let (svc, world) = setup();
        let lez = svc.lez_for(None, &Progress::none());
        let send = || lez.send(vec![who(A)], 0, vec![true], vec![], vec![who(0x11)]).unwrap_err();
        let refused = "Refused by LEZ, nothing was sent: send_generic_public_transaction: wallet FFI error ";
        // The wallet has the key and still finds no signer: #46's `lez_core`.
        *locked(&world.refusal) = format!("{refused}99");
        let said = send();
        // 99 is the wallet's general error: it stays, and the cause is said as likely.
        assert!(said.ends_with(&format!("{refused}99")) && said.contains("likely"), "{said}");
        assert!(said.contains("lez_core") && said.contains("0.8.1"), "{said}");
        assert!(!said.contains("Choose another account"), "{said}");
        // No other refusal names it.
        for other in ["26", "21", "990"] {
            *locked(&world.refusal) = format!("{refused}{other}");
            let said = send();
            assert!(said.ends_with(&format!("{refused}{other}")) && !said.contains("0.8.1"), "{said}");
        }
    }

    #[test]
    fn a_failed_job_says_why_and_whether_lez_may_have_the_transaction() {
        let (svc, world) = setup();
        let run = |refusal: &str, reverts: Option<String>| {
            *locked(&world.refusal) = refusal.to_owned();
            *locked(&world.reverts) = reverts;
            let r = parsed(&svc.job("t", "Sending", |s, p| {
                s.lez_for(None, p).send(vec![who(A)], 0, vec![true], vec![], vec![who(0x11)])
            }));
            let id = r["result"]["job"].as_u64().unwrap();
            loop {
                let job = parsed(&svc.job_status(id))["result"].clone();
                if job["state"] == "failed" {
                    return job;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let code = |n: u32| format!("{REFUSED}send_generic_public_transaction: wallet FFI error {n}");
        // The simulator's reason is asked for, and said in words; its own text is among the technical details.
        let why = format!("sender {} holds less than the transferred amount 9", crate::account_address(&who(A)));
        let job = run(&code(26), Some(why.clone()));
        assert_eq!((job["refusal"]["kind"].as_str(), job["unsure"].as_bool()), (Some("funds"), Some(false)), "{job}");
        let error = job["error"].as_str().unwrap();
        assert!(error.starts_with("Not enough LGO. ") && !error.contains("FFI"), "{error}");
        assert!(job["refusal"]["technical"].as_str().unwrap().contains(&why), "{job}");
        // Included and refused there: sent, and its outcome is known.
        let job = run("Failed: included in LEZ block 4, but the program refused it there (ab): null", None);
        assert_eq!((job["refusal"].clone(), job["unsure"].as_bool()), (Value::Null, Some(false)), "{job}");
        // No answer: LEZ may have it.
        let job = run("lez_core: no answer within 180 s (send)", None);
        assert_eq!((job["refusal"].clone(), job["unsure"].as_bool()), (Value::Null, Some(true)), "{job}");
    }

    #[test]
    fn a_label_of_an_account_the_role_no_longer_acts_as_is_not_said() {
        let (svc, _world) = setup();
        assert_eq!(parsed(&choose(&svc, "user", entry("lez:local", B, "public", "Main")))["ok"], true);
        assert_eq!(roles(&svc)["user"]["label"], "Main");
        // The account is changed behind its back, as a settings file or a route without the guard would.
        svc.update_config(false, |held, _| {
            let mut c = held.clone();
            c.accounts.set(Role::User, who(C));
            Ok(c)
        })
        .unwrap();
        assert_eq!(roles(&svc)["user"], json!({ "account": who(C), "source": "chosen" }));
    }

    #[test]
    fn only_a_depositor_acts_as_a_private_account_and_only_as_the_wallets_own() {
        let (svc, world) = setup();
        let private = entry("lez:local", 0x77, "private", "Hidden");
        let change = |role: &str| parsed(&svc.account_change(role.into(), private.clone()))["result"].clone();
        assert!(change("user")["refusal"].as_str().unwrap().contains("LEZ wallet lists no accounts"));
        locked(&world.private).push(who(0x77));
        for role in ["curator", "operator", "oracle"] {
            assert_eq!(
                (change(role)["ok"].clone(), change(role)["refusal"].as_str()),
                (json!(false), Some(roles::NO_PRIVATE))
            );
        }
        assert_eq!(parsed(&choose(&svc, "user", private.clone()))["ok"], true);
        assert_eq!((roles(&svc)["user"]["private"].clone(), svc.config().is_private(Role::User)), (json!(true), true));
        // The same id named as a public account is not one the wallet signs as.
        let public = parsed(&svc.account_change("user".into(), entry("lez:local", 0x77, "public", "x")));
        assert_eq!(public["result"]["ok"], false);
        // A public account chosen next is public again.
        assert_eq!(parsed(&choose(&svc, "user", entry("lez:local", B, "public", "Main")))["ok"], true);
        assert!(!svc.config().is_private(Role::User));
    }

    /// While the wallet proves, `lez_core` answers nothing: reads say so at once, and work again after.
    #[test]
    fn a_private_send_says_that_the_wallet_is_busy_and_is_refused_for_an_account_it_does_not_hold() {
        let (svc, world) = setup();
        let me = [0x77; 32];
        let tx = move || PrivateSend::new([1; 32], me, &[(me, [1; 32], true)], vec![], |_| Ok(vec![])).unwrap();
        let none = svc.lez_for(None, &Progress::none()).send_private(&tx()).unwrap_err();
        assert!(none.starts_with("Nothing was sent: "), "{none}");
        locked(&world.private).push(hex::encode(me));
        world.upload.shut();
        let started = parsed(&svc.job("t", "Sending", move |s, p| s.lez_for(None, p).send_private(&tx())));
        world.upload.until_reached(1);
        let read = svc.lez_for(None, &Progress::none()).account(&who(A)).unwrap_err();
        assert!(read.starts_with("lez_busy: your LEZ wallet is proving"), "{read}");
        world.upload.open();
        while svc.busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let job = parsed(&svc.job_status(started["result"]["job"].as_u64().unwrap()))["result"].clone();
        assert_eq!(
            (job["state"].as_str(), job["sent"].as_str()),
            (Some("done"), Some("Included in LEZ block 7")),
            "{job}"
        );
        assert!(svc.lez_for(None, &Progress::none()).account(&who(A)).is_ok());
    }

    #[test]
    fn the_wallets_entry_is_refused_when_it_is_not_an_account_of_this_chain() {
        let (svc, _world) = setup();
        let refuses = |given: String, what: &str| {
            for r in [
                parsed(&svc.account_change("curator".into(), given.clone())),
                parsed(&choose(&svc, "curator", given.clone())),
            ] {
                assert_eq!(r["ok"], false, "{given}: {r}");
                assert!(r["error"].as_str().unwrap().contains(what), "{given}: {r}");
            }
            // Nothing changed.
            assert_eq!(roles(&svc)["curator"], json!({ "account": who(A), "source": "chosen" }), "{given}");
        };
        // Another namespace, said.
        refuses(entry("eip155:1", B, "public", "x"), "eip155:1");
        // One that does not say what it is.
        refuses(json!({ "ref": crate::address::caip10("lez:local", &[B; 32]) }).to_string(), "public or private");
        // Malformed refs and entries.
        refuses(json!({ "ref": "lez:local:0OIl", "kind": "public" }).to_string(), "not an account address");
        refuses(json!({ "ref": hex::encode([B; 32]), "kind": "public" }).to_string(), "not a CAIP-10");
        refuses(json!({ "kind": "public" }).to_string(), "not a CAIP-10");
        refuses("{ not json".to_owned(), "the account the wallet gave");
        // A public account of the right chain that the wallet does not hold is refused as any other is.
        let stranger =
            parsed(&svc.account_change("curator".into(), entry("lez:local", 0x99, "public", "x")))["result"].clone();
        assert_eq!(stranger["ok"], false, "{stranger}");
        assert!(
            stranger["refusal"].as_str().unwrap().starts_with("That is not one of the LEZ wallet's accounts"),
            "{stranger}"
        );
    }

    #[test]
    fn any_lez_network_is_kept_as_the_wallet_gave_it_and_another_namespace_is_not_lez() {
        let (svc, _world) = setup();
        for net in ["lez:testnet", "lez:devnet", "lez:custom"] {
            assert_eq!(parsed(&choose(&svc, "oracle", entry(net, B, "public", "x")))["ok"], true, "{net}");
            assert_eq!(roles(&svc)["oracle"]["ref"], crate::address::caip10(net, &[B; 32]));
            assert_eq!(parsed(&choose(&svc, "oracle", who(A)))["ok"], true);
        }
    }

    #[test]
    fn a_config_that_cannot_be_read_is_kept_and_nothing_is_signed_until_it_is_saved_again() {
        let (svc, world) = setup();
        let dir = std::env::temp_dir().join(format!("zxmr-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zxmr.json");
        let garbage = r#"{"network": "regtest", "accounts": {"curator": "#;
        std::fs::write(&path, garbage).unwrap();
        svc.start(dir.clone());
        let problem = svc.config_problem().expect("a problem");
        assert!(problem.starts_with("The saved settings ("), "{problem}");
        assert!(problem.contains("Nothing is signed or sent until you save the settings again"), "{problem}");
        // The status says it, and a send is refused with it.
        let v = parsed(&svc.verification())["result"].clone();
        assert_eq!(v["config"]["ok"], false);
        assert_eq!(v["config"]["problem"], problem.as_str());
        let z = svc.zxmr(None, &Progress::none());
        assert!(z.lez.refuse.as_deref().is_some_and(|r| r.contains("Nothing is signed")), "{:?}", z.lez.refuse);
        assert!(z.lez.send(vec![], 0, vec![], vec![], vec![]).unwrap_err().starts_with("refused: The saved settings"));
        let _ = &world;
        // The file is as it was until the person saves.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), garbage);
        let config = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        assert_eq!(svc.config_problem(), None);
        assert_eq!(
            std::fs::read_to_string(dir.join("zxmr.json.unreadable")).unwrap(),
            garbage,
            "kept beside the new one"
        );
        assert!(serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).is_ok());
        assert!(!dir.join("zxmr.json.tmp").exists(), "written whole and renamed");
        // A missing file is a module never configured, not a problem.
        let fresh = std::env::temp_dir().join(format!("zxmr-config-new-{}", std::process::id()));
        std::fs::create_dir_all(&fresh).unwrap();
        let (svc2, _w2) = setup();
        svc2.start(fresh.clone());
        assert_eq!(svc2.config_problem(), None);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fresh);
    }

    #[test]
    fn each_unreadable_config_is_kept_and_only_a_save_of_the_settings_ends_the_refusal() {
        let (svc, _world) = setup();
        let dir = std::env::temp_dir().join(format!("zxmr-config-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zxmr.json");
        let first = r#"{"network": "regtest", "first": "#;
        std::fs::write(&path, first).unwrap();
        svc.start(dir.clone());
        assert!(svc.config_problem().is_some());
        // A change that is not a save of the settings (an account chosen, a feed kept) is refused and writes
        // nothing: it would put the default over the file.
        let refused = parsed(&choose(&svc, "oracle", who(B)));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused["error"].as_str().unwrap().starts_with("Not changed. The saved settings ("), "{refused}");
        let kept = svc.oracle_keep(&hex::encode([0x77u8; 32]), false, None).unwrap_err();
        assert!(kept.starts_with("Not changed. The saved settings ("), "{kept}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        assert!(svc.config_problem().is_some(), "still refusing to sign");
        // A save of the settings keeps the file, then writes.
        let config = json!({ "network": "regtest", "programId": who(0x11), "account": who(A), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(config.to_string()))["ok"], true);
        assert_eq!(svc.config_problem(), None);
        assert_eq!(std::fs::read_to_string(dir.join("zxmr.json.unreadable")).unwrap(), first);
        // A second corrupt file, after another start, is kept as well: none overwrites a copy.
        let second = r#"{"network": "regtest", "second": "#;
        std::fs::write(&path, second).unwrap();
        let (again, _w) = setup();
        again.start(dir.clone());
        assert!(again.config_problem().is_some());
        assert_eq!(parsed(&again.configure(config.to_string()))["ok"], true);
        assert_eq!(std::fs::read_to_string(dir.join("zxmr.json.unreadable")).unwrap(), first);
        assert_eq!(std::fs::read_to_string(dir.join("zxmr.json.unreadable.1")).unwrap(), second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_of_the_settings_keeps_what_was_kept_fresh_and_a_change_of_one_feed_keeps_the_others() {
        use crate::oracle::keep_in;
        let (svc, _world) = setup();
        // Two feeds kept, one after the other, each on top of the other.
        let one = keep_in(Default::default(), "aa", Some(5));
        let two = keep_in(one, "bb", Some(6));
        assert!(two.auto && two.prices.len() == 2);
        let left = keep_in(two, "aa", None);
        assert!(left.auto && left.prices.keys().collect::<Vec<_>>() == ["bb"]);
        assert!(!keep_in(left, "bb", None).auto);
        // The oracle as it is NOW is what a save that does not mention it keeps.
        svc.update_config(false, |held, _| {
            let mut c = held.clone();
            c.oracle = keep_in(c.oracle, "cc", Some(7));
            Ok(c)
        })
        .unwrap();
        let save = json!({ "network": "regtest", "programId": who(0x11), "account": who(0x22), "allowMutable": true });
        assert_eq!(parsed(&svc.configure(save.to_string()))["ok"], true);
        assert_eq!(svc.config().oracle.prices.get("cc"), Some(&7));
    }

    #[test]
    fn a_save_that_leaves_a_role_with_no_account_asks_as_a_choice_does() {
        // No role has an account, and the old `account` is no one's.
        let (_set_up, world) = setup();
        let svc = Service::new(Mock(Arc::clone(&world)));
        let none = json!({ "network": "regtest", "programId": who(0x11), "account": "0".repeat(64) });
        assert_eq!(parsed(&svc.configure(none.to_string()))["ok"], true);
        assert_eq!(parsed(&choose(&svc, "curator", who(B)))["ok"], true);
        // Clearing it leaves what it holds behind, and what it holds cannot be read here: choose_account asks,
        // a save refuses.
        let clear = json!({ "network": "regtest", "programId": who(0x11), "account": "0".repeat(64), "accounts": { "curator": "" } });
        let r = parsed(&svc.configure(clear.to_string()));
        assert_eq!(r["ok"], false, "{r}");
        assert!(
            r["error"].as_str().unwrap().starts_with("Not saved: it would clear the curator role's account"),
            "{r}"
        );
        assert_eq!(roles(&svc)["curator"]["account"], who(B));
        // A role with nothing to leave behind is cleared by a save.
        let c = svc.change_with("curator", "", None, true).unwrap();
        assert!(c.ok && !c.warnings.is_empty(), "{c:?}");
        assert!(svc.change_with("oracle", "", None, true).unwrap().refusal.starts_with("It has no account now"));
    }

    /// What a page asks before it confirms a send: LEZ's fees are read then, and unreadable ones are an answer.
    #[test]
    fn a_page_is_told_what_a_send_costs_before_it_is_confirmed() {
        let (svc, world) = setup();
        let ask = || {
            let request = json!({ "items": [{ "spend": "stake", "count": 1 }, { "spend": "prove_deposit" }] });
            parsed(&svc.spend_estimate(request.to_string()))
        };
        let unread = ask();
        assert_eq!((unread["ok"].clone(), unread["result"]["fee"].clone()), (json!(true), Value::Null), "{unread}");
        assert_eq!(unread["result"]["text"], "LEZ charges a fee for this. The current price could not be read.");
        *locked(&world.fees) = r#"{"base_fee_exec":"8","base_fee_stor":"8"}"#.to_owned();
        assert_eq!(ask()["result"]["text"], "About 0.027 LGO in LEZ fees at the current price.");
        // A price that was read and then is not: the answer does not keep the old one.
        *locked(&world.fees) = String::new();
        assert_eq!(ask()["result"]["fee"], Value::Null);
        assert_eq!(parsed(&svc.spend_estimate("{}".into()))["ok"], false);
    }

    #[test]
    fn headers_are_not_finalized_by_hand_while_the_attestation_module_sends() {
        let (svc, world) = setup();
        let refusal = |push: Value| {
            locked(&world.att).insert("push_status".into(), push);
            let r = parsed(&svc.finalize_headers());
            assert_eq!(r["ok"], false, "{r}");
            r["error"].as_str().unwrap().to_owned()
        };
        let on = json!({ "running": false, "state": "idle", "autoRelay": { "enabled": true } });
        assert_eq!(refusal(on), "Automatic pushing is on: your node finalizes your headers itself.");
        let pushing = json!({ "running": true, "state": "running", "autoRelay": { "enabled": false } });
        assert_eq!(refusal(pushing), "Your node is pushing headers: finalize them once it is done.");
        // What cannot be read is not taken for neither.
        locked(&world.att).remove("push_status");
        assert_eq!(parsed(&svc.finalize_headers())["ok"], false);
        // Neither: it is a job.
        locked(&world.att).insert(
            "push_status".into(),
            json!({ "running": false, "state": "idle", "autoRelay": { "enabled": false } }),
        );
        assert_eq!(parsed(&svc.finalize_headers())["result"]["kind"], "finalize_headers");
    }

    /// A LEZ whose sends land, charged what the receipt says.
    struct Charging;
    impl Lez for Charging {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            let record = r#"{"block_id":1234,"receipt":{"success":true,"fee_base":"26810256","tip":"0"}}"#;
            judge(r#"{"success":true,"tx_hash":"ab12"}"#, |_| Ok(true), |_| Ok(record.to_owned()))
        }
        fn account(&self, _: &str) -> Result<Value> {
            Ok(Value::Null)
        }
    }

    #[test]
    fn a_finished_send_says_what_it_cost() {
        let (svc, _world) = setup();
        let started = parsed(&svc.job("submit", "Sending", |_, p| {
            let lez = Guarded {
                inner: Charging,
                refuse: None,
                busy: Arc::new(|| None),
                progress: p.clone(),
                proving: Arc::default(),
            };
            lez.send(vec![], 0, vec![], vec![], vec![])
        }));
        let id = started["result"]["job"].as_u64().unwrap();
        let start = Instant::now();
        let over = loop {
            let job = parsed(&svc.job_status(id))["result"].clone();
            if job["state"] == "done" {
                break job;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{job}");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(over["sent"], "Included in LEZ block 1234, fee 0.0268 LGO");
    }

    /// `oracle_status` of one feed the module keeps fresh, as LEZ gives it.
    fn status_of(feed: [u8; 32]) -> crate::oracle::OracleStatus {
        crate::oracle::OracleStatus {
            program: None,
            account: [0; 32],
            now: 0,
            auto: true,
            refresh_secs: 0,
            xmr_asset_id: [0; 32],
            feeds: vec![crate::oracle::Feed {
                account: feed,
                program: [0; 32],
                base: [0; 32],
                base_is_xmr: true,
                quote: [0; 32],
                asset: zxmr_core::CollateralAsset::of(&[0; 32]),
                source: [0; 32],
                mine: true,
                kind: "manual",
                price: None,
                price_q64: 0,
                timestamp: None,
                age_ms: None,
                max_price_age_ms: 0,
                state: crate::oracle::FeedState::NoPrice,
                used_by: vec![],
                configured_price: Some(5),
                keep_fresh: true,
                refresh_after_ms: 0,
                error: None,
                auto_posted: None,
            }],
        }
    }

    #[test]
    fn a_feed_the_oracle_cannot_post_says_so_and_waits_longer_each_time() {
        let (svc, _world) = setup();
        let feed = [0x77u8; 32];
        let failed = |e: &str| vec![crate::oracle::Posted { feed, price: 5, cost: None, error: Some(e.to_owned()) }];
        svc.record_posts(&failed("no gas"));
        svc.record_posts(&failed("no gas again"));
        let held = locked(&svc.s.feed_errors).get(&hex::encode(feed)).cloned().unwrap();
        assert_eq!((held.failures, held.message.as_str()), (2, "no gas again"));
        assert!(held.next >= held.at + 60_000, "the second wait is a minute");
        // Says so on the feed.
        let mut status = status_of(feed);
        svc.annotate_feeds(&mut status);
        let e = status.feeds[0].error.clone().unwrap();
        assert_eq!((e.message.as_str(), e.failures), ("no gas again", 2));
        assert!(e.retry_in_ms > 0 && e.retry_in_ms <= 60_000, "{e:?}");
        assert!(
            e.text.starts_with("The last 2 posts of this feed failed: no gas again Trying again in "),
            "{}",
            e.text
        );
        // The wallet's code stays out of the feed's line.
        svc.record_posts(&failed(&Unsent::unread("wallet FFI error 8").to_string()));
        svc.annotate_feeds(&mut status);
        let e = status.feeds[0].error.clone().unwrap();
        assert!(e.message.starts_with("LEZ did not answer. ") && !e.text.contains("FFI"), "{}", e.text);
        // A post that goes through ends it.
        svc.record_posts(&[crate::oracle::Posted { feed, price: 5, cost: None, error: None }]);
        svc.annotate_feeds(&mut status);
        assert!(status.feeds[0].error.is_none());
    }

    #[test]
    fn the_posts_the_oracle_made_on_its_own_are_counted_with_their_fees() {
        let (svc, _world) = setup();
        let feed = [0x77u8; 32];
        let post = |fee: Option<u128>, error: Option<&str>| {
            let cost = fee.map(|fee| Cost { fee, at_most: false });
            svc.record_posts(&[crate::oracle::Posted { feed, price: 5, cost, error: error.map(str::to_owned) }]);
            let mut status = status_of(feed);
            svc.annotate_feeds(&mut status);
            status.feeds.remove(0).auto_posted
        };
        // A post that failed is none.
        assert_eq!(post(None, Some("no gas")), None);
        let one = post(Some(500_000), None).unwrap();
        assert_eq!(one.text, "Posted once since your node started, 0 s ago. Fees: 0.0005 LGO.");
        let two = post(Some(700_000), None).unwrap();
        assert_eq!(two.count, 2);
        assert_eq!(two.text, "Posted 2 times since your node started, last 0 s ago. Fees: 0.0012 LGO.");
        // LEZ did not say what one cost: the others' sum is not the cost.
        let three = post(None, None).unwrap();
        assert_eq!(three.text, "Posted 3 times since your node started, last 0 s ago.");
        // Another feed has its own count.
        let mut other = status_of([0x78; 32]);
        svc.annotate_feeds(&mut other);
        assert_eq!(other.feeds[0].auto_posted, None);
        // Without LEZ's receipts it is the most they may have cost.
        let cost = Some(Cost { fee: 21_000_000, at_most: true });
        let text = crate::oracle::AutoPosted::new(14, 1_000, cost, 1_000 + 12 * 60_000).text;
        assert_eq!(text, "Posted 14 times since your node started, last 12 min ago. Fees: at most 0.021 LGO.");
    }

    /// A key image the node could not register is said in `wallet_automation`, tried again within a
    /// minute however often it failed, and forgotten once it is registered or the node has no access.
    #[test]
    fn a_key_image_the_node_cannot_register_is_said_and_tried_again_within_a_minute() {
        let (svc, world) = setup();
        *locked(&world.automation) = Some(wallet::Automation {
            grants: vec![wallet::Grant {
                wallet: "reserve".into(),
                module: THIS_MODULE.into(),
                scope: "duties".into(),
                granted_at: 1,
                expires_at: None,
                hot: true,
                open: true,
            }],
            expired: vec![],
        });
        let said = || parsed(&svc.wallet_automation())["result"]["keyImageErrors"].clone();
        assert_eq!(said(), json!([]));
        for _ in 0..8 {
            svc.record_key_image(8, Some("refresh the wallet".into()));
        }
        assert_eq!(said(), json!([{ "deposit": 8, "error": "refresh the wallet", "failures": 8 }]));
        let held = locked(&svc.s.key_image_errors)[&8].clone();
        assert!(held.next > held.at && held.next <= held.at + 60_000, "{held:?}");
        svc.record_key_image(8, None);
        assert_eq!(said(), json!([]));

        // Without the owner's access the node registers nothing, and has nothing to say.
        svc.record_key_image(8, Some("refresh the wallet".into()));
        *locked(&world.automation) = Some(wallet::Automation { grants: vec![], expired: vec![] });
        svc.key_image_tick();
        assert!(!svc.busy());
        assert_eq!(said(), json!([]));
    }

    /// When the look itself fails (LEZ is busy), that is said: nobody waits for a node that cannot see what is due.
    #[test]
    fn a_failed_look_for_key_images_is_said_until_one_succeeds() {
        let (svc, world) = setup();
        let grant = |open| wallet::Grant {
            wallet: "reserve".into(),
            module: THIS_MODULE.into(),
            scope: "duties".into(),
            granted_at: 1,
            expires_at: None,
            hot: true,
            open,
        };
        *locked(&world.automation) = Some(wallet::Automation { grants: vec![grant(true)], expired: vec![] });
        let said = || parsed(&svc.wallet_automation())["result"]["keyImagesError"].clone();
        assert_eq!(said(), Value::Null);
        svc.key_image_tick();
        assert!(said().is_string(), "no program to read: {}", said());
        // The wallet is closed: the node does not look, and the page says what is missing.
        *locked(&world.automation) = Some(wallet::Automation { grants: vec![grant(false)], expired: vec![] });
        svc.key_image_tick();
        assert_eq!(said(), Value::Null);
    }

    /// `wallet_automation` with the clock passed in: each grant with its end in words, the ended grants of this
    /// module only, and the banner's decision. Without a backend it is unavailable, and says nothing to renew.
    #[test]
    fn wallet_automation_says_when_the_access_ends() {
        let (svc, world) = setup();
        // The zone is the setting's: UTC here, whatever the machine's.
        crate::timefmt::apply("UTC");
        let end = 1_799_762_700u64;
        let read = |now: u64| -> Value {
            let r: Value = serde_json::from_str(&svc.wallet_automation_at(now)).unwrap();
            assert_eq!(r["ok"], true, "{r}");
            r["result"].clone()
        };
        let none = read(end);
        assert_eq!(none["available"], false);
        assert_eq!(none["expired"], json!([]));
        assert_eq!(none["expiry"]["state"], "none");

        let grant = |wallet: &str, module: &str, expires_at: Option<u64>| wallet::Grant {
            wallet: wallet.into(),
            module: module.into(),
            scope: "duties".into(),
            granted_at: 1,
            expires_at,
            hot: true,
            open: wallet == "reserve",
        };
        let ended = |wallet: &str, module: &str| wallet::ExpiredGrant {
            wallet: wallet.into(),
            module: module.into(),
            scope: "duties".into(),
            granted_at: 1,
            expires_at: end - 1,
        };
        *locked(&world.automation) = Some(wallet::Automation {
            grants: vec![
                grant("reserve", THIS_MODULE, Some(end)),
                grant("x", "other_module", Some(end)),
                grant("cold", THIS_MODULE, None),
            ],
            expired: vec![ended("old", THIS_MODULE), ended("old", "other_module")],
        });
        let r = read(end - 10 * 86_400);
        assert_eq!(r["available"], true);
        assert_eq!(r["wallet"], "reserve");
        let grants = r["grants"].as_array().unwrap();
        assert_eq!(grants.len(), 2);
        assert_eq!(grants[0]["until"], "until 12 Jan 2027, 14:05 UTC (in 10 days)");
        assert_eq!(grants[0]["expiresAt"], end);
        assert_eq!(grants[1]["until"], "no end date");
        // The ended grants are this module's own, in the backend's words.
        assert_eq!(r["expired"].as_array().unwrap().len(), 1);
        assert_eq!(r["expired"][0]["wallet"], "old");
        assert_eq!(r["expired"][0]["expiresAt"], end - 1);
        // The wallet that matters most is the one that has ended.
        assert_eq!(r["expiry"]["state"], "expired");
        assert_eq!(r["expiry"]["wallet"], "old");
        assert_eq!(r["expiry"]["canRenew"], true);

        // Renewed since: the live grant of the same wallet says it.
        *locked(&world.automation) = Some(wallet::Automation {
            grants: vec![grant("reserve", THIS_MODULE, Some(end))],
            expired: vec![ended("reserve", THIS_MODULE)],
        });
        let r = read(end - 20 * 86_400);
        assert_eq!(r["expiry"]["state"], "ok");
        assert_eq!(r["expiry"]["title"], "Your node's access to reserve ends in 20 days");
        let r = read(end - 14 * 86_400);
        assert_eq!(r["expiry"]["state"], "soon");
        // The call without a clock reads the machine's: an end a hundred days off is ok, a day ago is ended.
        let real = now_ms() / 1000;
        for (end, state) in [(real + 100 * 86_400, "ok"), (real - 86_400, "expired")] {
            *locked(&world.automation) =
                Some(wallet::Automation { grants: vec![grant("reserve", THIS_MODULE, Some(end))], expired: vec![] });
            let r: Value = serde_json::from_str(&svc.wallet_automation()).unwrap();
            assert_eq!(r["result"]["expiry"]["state"], state);
        }

        // An older backend lists no `expired`.
        *locked(&world.automation) =
            Some(wallet::Automation { grants: vec![grant("reserve", THIS_MODULE, Some(end))], expired: vec![] });
        let r = read(end + 1);
        assert_eq!(r["expired"], json!([]));
        assert_eq!(r["expiry"]["state"], "expired");
    }
}
