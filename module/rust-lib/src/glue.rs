//! Logos module glue for `zxmr_module` (Rust-first authoring).
//!
//! The builder derives the `.lidl` contract from the [`ZxmrModule`] trait.
//! Every method returns a JSON string, `{ "ok": true, "result": … }` or
//! `{ "ok": false, "error": … }`. Records and roots are written with
//! [`crate::view`]: `u128` amounts as decimal strings, hashes and accounts as
//! hex, Monero addresses as their strings on the configured network.
//! Instructions are read back the same way ([`crate::instruction_from_json`]).
//!
//! The adapters below implement [`Node`], [`Wallet`] and [`Lez`] with the
//! generated clients of `monero_node_module`, `monero_wallet_core_module` (marclawclaw's
//! fork, which adds the transaction key, received outputs, signed key images
//! and spend-key signatures) and `lez_core`. The wallet's sensitive calls
//! take its password, which a method passes as `wallet_password`. The payment
//! builders also take a transaction key as an argument (`tx_key`, for a
//! payment from another wallet): an empty string means "ask the wallet".

use std::path::PathBuf;

use serde_json::{json, Value};
use zxmr_core::{monero::Hash, DepositTerms, Instruction};

use crate::{view, wallet, Config, Kind, Lez, Node, Payment, ReceivedOutput, Result, Wallet, Zxmr};

pub trait ZxmrModule: Send + 'static {
    /// Store the module's config: `{ network, programId, stateAccount,
    /// account, attestation }` (network `mainnet`|`stagenet`|`testnet`|
    /// `regtest`; the rest hex; `attestation` is the attestation program
    /// `relay` feeds, and may be empty).
    fn configure(&mut self, config_json: String) -> String;
    /// The stored config.
    fn get_config(&mut self) -> String;
    /// Which wallet calls the wallet module offers (all, from marclawclaw's
    /// fork 0.0.1).
    fn wallet_support(&mut self) -> String;

    /// The text a reserve wallet signs (wallet RPC `sign`, spend key) to open
    /// a vault in `market` for the configured account.
    fn reserve_message(&mut self, market: u64) -> String;
    /// A confirmed transaction with its inclusion proof.
    fn evidence(&mut self, txid: String) -> String;
    /// A light-client checkpoint ending at height `top`, to start an
    /// attestation program, refusing forks deeper than `max_fork_depth`
    /// blocks: its tip, and its borsh (hex), as the attestation program's
    /// `Initialize` carries it.
    fn checkpoint(&mut self, top: u64, max_fork_depth: u64) -> String;
    /// Submit up to `max_blocks` block headers the configured attestation
    /// program has not seen: `{ from, to }`, the heights sent.
    fn relay(&mut self, max_blocks: u64) -> String;
    /// The configured attestation program's root: its tip, its published
    /// config and its stall history.
    fn attestation(&mut self) -> String;
    /// How `OpenMarket` names attestation program `program` (hex), as JSON
    /// for its `attestation` field: the program, the hash of its published
    /// config, `image_id` (hex, as its deployer published it: verify it) and
    /// an optional `exposure_cap` (decimal, or empty for none).
    fn attestation_choice(&mut self, program: String, image_id: String, exposure_cap: String) -> String;

    /// Open a vault with reserve address `reserve`, one of the wallet
    /// module's addresses: it signs `reserve_message(market)` with that
    /// address's spend key, unlocked with `wallet_password`. `collateral` is
    /// decimal; `terms_json` is `{ bond_bps, operator_fee_bps }`.
    fn register_vault(
        &mut self,
        market: u64,
        collateral_index: u64,
        reserve: String,
        collateral: String,
        terms_json: String,
        wallet_password: String,
    ) -> String;
    /// Prove the payment of deposit `deposit` into `reserve`, with the paying
    /// wallet's transaction key: `tx_key` (hex, as `get_tx_key` prints it) for
    /// a payment from another wallet, or empty to ask the wallet module,
    /// unlocked with `wallet_password`.
    fn prove_deposit(
        &mut self,
        deposit: u64,
        txid: String,
        reserve: String,
        tx_key: String,
        wallet_password: String,
    ) -> String;
    /// Register the key image of a deposit's output, signed by the reserve
    /// wallet (the wallet module, unlocked with `wallet_password`).
    fn register_deposit_key_image(&mut self, deposit: u64, wallet_password: String) -> String;
    /// Register the key image of a handover's output, signed by the
    /// acceptor's reserve wallet (the wallet module, unlocked with `wallet_password`).
    fn register_handover_key_image(&mut self, handover: u64, wallet_password: String) -> String;
    /// Justify a spend of `vault`'s reserve. `payments_json` lists what it
    /// paid, `[{ "redemption": id } | { "handover": id }]`; every other output
    /// is change, proven with the reserve's view key and registered with its
    /// signed key image. The payments are proven with the transaction key,
    /// `tx_key` or, if empty, the wallet's. The wallet module, the reserve
    /// wallet, is unlocked with `wallet_password`.
    fn justify_spend(
        &mut self,
        vault: u64,
        txid: String,
        payments_json: String,
        tx_key: String,
        wallet_password: String,
    ) -> String;
    /// Report a spend of `vault`'s registered outputs.
    fn report_spend(&mut self, vault: u64, txid: String) -> String;

    /// Submit any instruction, as JSON (`{ "op": "request_deposit", … }`);
    /// returns what the program returns. Bytes may be hex and a Monero
    /// address its string, as records are written.
    fn submit(&mut self, instruction_json: String) -> String;
    /// An instruction's borsh encoding, as hex.
    fn encode(&mut self, instruction_json: String) -> String;
    /// The program's root, read from LEZ: the bridge's globals.
    fn state(&mut self) -> String;
    /// One of the program's records, read from LEZ: `kind` is `market`,
    /// `vault`, `deposit`, `redemption` or `handover`; null if absent.
    fn get(&mut self, kind: String, id: u64) -> String;
    /// Every record of `kind` (as `get` names it), in id order: one LEZ read
    /// per id the bridge gave out.
    fn list(&mut self, kind: String) -> String;
    /// Every record of every kind: `{ market: […], vault: […], deposit: […],
    /// redemption: […], handover: […] }`, each in id order.
    fn records(&mut self) -> String;
    /// Market `market`'s zXMR token: `{ market, name, definition (the token
    /// id), tokenProgram, ataProgram, supply, holder, holding, holdingExists,
    /// balance }`, for `holder` (hex) or, if empty, the configured account.
    fn token(&mut self, market: u64, holder: String) -> String;

    fn on_context_ready(&mut self, _ctx: &RustModuleContext) {}
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

/// `monero_node_module`, for the configured network.
struct NodeClient {
    network: String,
}

impl Node for NodeClient {
    fn json_rpc(&self, method: &str, params: Value) -> Result<Value> {
        let r = modules()
            .monero_node_module
            .raw_json_rpc(&self.network, method, &params.to_string())
            .map_err(|e| format!("monero_node_module: {e}"))?;
        unwrap_ok(&r)
    }

    fn endpoint(&self, path: &str, body: Value) -> Result<Value> {
        let r = modules()
            .monero_node_module
            .raw_endpoint(&self.network, path.trim_start_matches('/'), &body.to_string())
            .map_err(|e| format!("monero_node_module: {e}"))?;
        unwrap_ok(&r)
    }
}

/// `monero_wallet_core_module` (marclawclaw's fork). The calls that reveal
/// secrets or sign take the password.
struct WalletClient {
    password: Option<String>,
}

impl WalletClient {
    fn password(&self, what: &str) -> Result<&str> {
        self.password.as_deref().ok_or_else(|| format!("the wallet password is needed for {what}"))
    }
}

/// A wallet module reply: its result, or its error.
fn wallet_reply(r: std::result::Result<Value, impl std::fmt::Display>) -> Result<Value> {
    unwrap_ok(&r.map_err(|e| format!("monero_wallet_core_module: {e}"))?.to_string())
        .map_err(|e| format!("monero_wallet_core_module: {e}"))
}

impl Wallet for WalletClient {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        let password = self.password("the transaction key")?;
        wallet::parse_tx_key(&wallet_reply(modules().monero_wallet_core_module.reveal_tx_key(password, txid))?)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        wallet::parse_received_outputs(&wallet_reply(modules().monero_wallet_core_module.received_outputs())?)
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        let password = self.password("the signed key images")?;
        let r = modules().monero_wallet_core_module.export_signed_key_images(password, true);
        wallet::parse_signed_key_images(&wallet_reply(r)?)
    }

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        let password = self.password("a spend-key signature")?;
        let r = modules().monero_wallet_core_module.sign_message(password, message, address);
        wallet::parse_signature(&wallet_reply(r)?)
    }

    fn view_secret(&self) -> Result<Hash> {
        let password = self.password("the view key")?;
        let r = wallet_reply(modules().monero_wallet_core_module.reveal_view_key(password))?;
        crate::hash(r["viewKey"].as_str().ok_or("no viewKey")?)
    }
}

/// How long `lez_core` may take to simulate and send a transaction, or to
/// see it in a block.
const LEZ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// `lez_core`.
struct LezClient;

impl Lez for LezClient {
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value> {
        // The first funded signer pays, with the wallet's default fees. The
        // wallet simulates the transaction first and refuses one that would
        // revert; it answers `{ success, tx_hash, error, … }` once the
        // sequencer took it.
        let modules = modules();
        let lez = &modules.lez_core;
        let r = lez
            .send_generic_public_transaction_with_timeout(
                &accounts,
                root,
                &signers,
                &message,
                "",
                &actor_programs,
                "",
                false,
                LEZ_TIMEOUT,
            )
            .map_err(|e| format!("lez_core: {e}"))?;
        let sent: Value = serde_json::from_str(&r).map_err(|e| format!("lez_core: bad reply {r:?}: {e}"))?;
        let hash = match (sent["success"].as_bool(), sent["tx_hash"].as_str()) {
            (Some(true), Some(hash)) if !hash.is_empty() => hash.to_owned(),
            _ => return Err(format!("lez_core: not sent: {}", sent["error"].as_str().unwrap_or(&r))),
        };
        // Wait for its block: the next message's dry run must see what this
        // one wrote, and its nonce.
        if !lez.poll_transaction_status_with_timeout(&hash, LEZ_TIMEOUT).map_err(|e| format!("lez_core: {e}"))? {
            return Err(format!("lez_core: transaction {hash} not included"));
        }
        let tx = lez.get_transaction(&hash).map_err(|e| format!("lez_core: {e}"))?;
        let tx: Value = serde_json::from_str(&tx).unwrap_or(Value::Null);
        if tx["receipt"]["success"].as_bool() == Some(false) {
            return Err(format!("lez_core: transaction {hash} reverted: {}", tx["receipt"]));
        }
        Ok(sent)
    }

    fn account(&self, id: &str) -> Result<Value> {
        let r = modules().lez_core.get_account_public(id).map_err(|e| format!("lez_core: {e}"))?;
        if r.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&r).map_err(|e| e.to_string())
    }
}

/// A module's answer: `{ ok, result }` or `{ ok: false, error }` (the Rust
/// modules' JSON strings), `{ success, value, error }` (a C++ module's
/// `LogosResult`, as the SDK hands it over), or anything else as it is.
fn unwrap_ok(s: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(s).map_err(|e| format!("bad reply: {e}"))?;
    let error = |v: &Value| v["error"].as_str().map(str::to_owned).unwrap_or_else(|| v["error"].to_string());
    match (v["ok"].as_bool(), v["success"].as_bool()) {
        (Some(true), _) => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        (None, Some(true)) => Ok(v.get("value").cloned().unwrap_or(Value::Null)),
        (Some(false), _) | (None, Some(false)) => Err(error(&v)),
        (None, None) => Ok(v),
    }
}

fn ok(result: Value) -> String {
    json!({ "ok": true, "result": result }).to_string()
}

fn err(msg: impl std::fmt::Display) -> String {
    json!({ "ok": false, "error": msg.to_string() }).to_string()
}

fn reply<T: serde::Serialize>(r: Result<T>) -> String {
    match r.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

fn reply_value(r: Result<Value>) -> String {
    match r {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

fn opt(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

#[derive(Default)]
struct ZxmrModuleImpl {
    config: Config,
    path: Option<PathBuf>,
}

impl ZxmrModuleImpl {
    fn zxmr(&self, password: Option<String>) -> Zxmr<NodeClient, WalletClient, LezClient> {
        Zxmr {
            node: NodeClient { network: self.config.network.clone() },
            wallet: WalletClient { password },
            lez: LezClient,
            config: self.config.clone(),
        }
    }

    /// Build an instruction and submit it.
    fn send(&self, build: impl FnOnce(&Zxmr<NodeClient, WalletClient, LezClient>) -> Result<Instruction>) -> String {
        self.send_with("", build)
    }

    /// [`Self::send`], with the wallet unlocked by `wallet_password` (if not empty).
    fn send_with(
        &self,
        wallet_password: &str,
        build: impl FnOnce(&Zxmr<NodeClient, WalletClient, LezClient>) -> Result<Instruction>,
    ) -> String {
        let z = self.zxmr(opt(wallet_password).map(str::to_owned));
        reply(build(&z).and_then(|ix| z.submit(&ix)))
    }

    /// `value` as the module writes records ([`view`]).
    fn json<T: serde::Serialize + ?Sized>(&self, value: &T) -> Result<Value> {
        view::to_json(value, self.config.address_network().ok())
    }

    fn view_reply<T: serde::Serialize>(&self, r: Result<T>) -> String {
        reply_value(r.and_then(|v| self.json(&v)))
    }

    fn get_record(&self, kind: &str, id: u64) -> Result<Value> {
        let z = self.zxmr(None);
        let records = match Kind::parse(kind)? {
            Kind::Market => self.json(&z.list(&[id], |p, id| p.bridge.market(id).cloned())?)?,
            Kind::Vault => self.json(&z.list(&[id], |p, id| p.bridge.vault(id).cloned())?)?,
            Kind::Deposit => self.json(&z.list(&[id], |p, id| p.bridge.deposit(id).cloned())?)?,
            Kind::Redemption => self.json(&z.list(&[id], |p, id| p.bridge.redemption(id).cloned())?)?,
            Kind::Handover => self.json(&z.list(&[id], |p, id| p.bridge.handover(id).cloned())?)?,
        };
        Ok(records.get(0).cloned().unwrap_or(Value::Null))
    }

    fn instruction(&self, json: &str) -> Result<Instruction> {
        crate::instruction_from_json(json, self.config.address_network()?)
    }
}

impl ZxmrModule for ZxmrModuleImpl {
    fn on_context_ready(&mut self, ctx: &RustModuleContext) {
        let path = PathBuf::from(&ctx.instance_persistence_path).join("zxmr.json");
        if let Some(c) = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()) {
            self.config = c;
        }
        self.path = Some(path);
    }

    fn configure(&mut self, config_json: String) -> String {
        let config: Config = match serde_json::from_str(&config_json) {
            Ok(c) => c,
            Err(e) => return err(format!("bad config: {e}")),
        };
        if let Err(e) = config.address_network().and(config.account_id()) {
            return err(e);
        }
        if let Some(path) = &self.path {
            if let Err(e) = std::fs::write(path, serde_json::to_string_pretty(&config).expect("serializable")) {
                return err(format!("cannot save the config: {e}"));
            }
        }
        self.config = config;
        ok(Value::Null)
    }

    fn get_config(&mut self) -> String {
        reply(Ok(&self.config))
    }

    fn wallet_support(&mut self) -> String {
        ok(json!({
            "viewKey": true,
            "txKey": true,
            "receivedOutputs": true,
            "signedKeyImages": true,
            "signWithSpendKey": true,
        }))
    }

    fn reserve_message(&mut self, market: u64) -> String {
        reply(self.zxmr(None).reserve_text(market))
    }

    fn evidence(&mut self, txid: String) -> String {
        self.view_reply(self.zxmr(None).evidence(&txid))
    }

    fn checkpoint(&mut self, top: u64, max_fork_depth: u64) -> String {
        let run = || -> Result<Value> {
            let cp = self.zxmr(None).checkpoint(top, max_fork_depth)?;
            let tip = cp.entries.last().ok_or("an empty checkpoint")?;
            Ok(json!({
                "height": tip.height,
                "hash": hex::encode(tip.hash),
                "network": format!("{:?}", cp.network),
                "maxForkDepth": cp.max_fork_depth,
                "borsh": hex::encode(borsh::to_vec(&cp).map_err(|e| e.to_string())?),
            }))
        };
        reply(run())
    }

    fn relay(&mut self, max_blocks: u64) -> String {
        reply(self.zxmr(None).relay(max_blocks).map(|(from, to)| json!({ "from": from, "to": to })))
    }

    fn attestation(&mut self) -> String {
        let z = self.zxmr(None);
        self.view_reply(self.config.attestation().and_then(|a| z.attestation_head(&a)))
    }

    fn attestation_choice(&mut self, program: String, image_id: String, exposure_cap: String) -> String {
        let run = || {
            let program = crate::hash(&program).map_err(|e| format!("program: {e}"))?;
            let image_id = crate::hash(&image_id).map_err(|e| format!("image id: {e}"))?;
            let cap = match opt(&exposure_cap) {
                Some(c) => Some(c.parse::<u128>().map_err(|e| format!("exposure cap: {e}"))?),
                None => None,
            };
            self.zxmr(None).attestation_choice(&program, image_id, cap)
        };
        reply(run())
    }

    fn register_vault(
        &mut self,
        market: u64,
        collateral_index: u64,
        reserve: String,
        collateral: String,
        terms_json: String,
        wallet_password: String,
    ) -> String {
        self.send_with(&wallet_password, |z| {
            let index = u16::try_from(collateral_index).map_err(|_| "collateral index out of range")?;
            let collateral: u128 = collateral.parse().map_err(|e| format!("collateral: {e}"))?;
            let terms: DepositTerms = serde_json::from_str(&terms_json).map_err(|e| format!("terms: {e}"))?;
            z.register_vault(market, index, &reserve, collateral, terms)
        })
    }

    fn prove_deposit(
        &mut self,
        deposit: u64,
        txid: String,
        reserve: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        self.send_with(&wallet_password, |z| z.prove_deposit(deposit, &txid, &reserve, opt(&tx_key)))
    }

    fn register_deposit_key_image(&mut self, deposit: u64, wallet_password: String) -> String {
        self.send_with(&wallet_password, |z| z.register_deposit_key_image(deposit))
    }

    fn register_handover_key_image(&mut self, handover: u64, wallet_password: String) -> String {
        self.send_with(&wallet_password, |z| z.register_handover_key_image(handover))
    }

    fn justify_spend(
        &mut self,
        vault: u64,
        txid: String,
        payments_json: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        let z = self.zxmr(opt(&wallet_password).map(str::to_owned));
        let run = || {
            let payments: Vec<Payment> = serde_json::from_str(&payments_json).map_err(|e| format!("payments: {e}"))?;
            z.submit_all(&z.justify_spend(vault, &txid, &payments, opt(&tx_key))?)
        };
        reply(run())
    }

    fn report_spend(&mut self, vault: u64, txid: String) -> String {
        self.send(|z| z.report_spend(vault, &txid))
    }

    fn submit(&mut self, instruction_json: String) -> String {
        let ix = self.instruction(&instruction_json);
        self.send(|_| ix)
    }

    fn encode(&mut self, instruction_json: String) -> String {
        let ix = self.instruction(&instruction_json);
        reply(ix.and_then(|ix| borsh::to_vec(&ix).map(hex::encode).map_err(|e| e.to_string())))
    }

    fn state(&mut self) -> String {
        self.view_reply(self.zxmr(None).root().map(|r| r.head))
    }

    fn get(&mut self, kind: String, id: u64) -> String {
        reply_value(self.get_record(&kind, id))
    }

    fn list(&mut self, kind: String) -> String {
        let run = || {
            let kind = Kind::parse(&kind)?;
            let all = self.json(&self.zxmr(None).list_kind(kind)?)?;
            Ok(all[kind.name()].clone())
        };
        reply_value(run())
    }

    fn records(&mut self) -> String {
        self.view_reply(self.zxmr(None).records())
    }

    fn token(&mut self, market: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::hash(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            self.zxmr(None).token(market, holder)
        };
        self.view_reply(run())
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<ZxmrModuleImpl>();
}
