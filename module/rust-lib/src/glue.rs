//! Logos module glue for `zxmr_module` (Rust-first authoring).
//!
//! The builder derives the `.lidl` contract from the [`ZxmrModule`] trait.
//! Every method returns a JSON string, `{ "ok": true, "result": … }` or
//! `{ "ok": false, "error": … }`. Records and roots are written with
//! [`crate::view`]: `u128` amounts as decimal strings, hashes and accounts as
//! hex, Monero addresses as their strings on the configured network.
//! Instructions are read back the same way ([`crate::instruction_from_json`]).
//!
//! The adapters below implement [`Chain`], [`Wallet`] and [`Lez`] with the
//! generated clients of `monero_attestation_module` (logos-monero-attestation's:
//! transactions' inclusion evidence, from its node), `monero_wallet_core_module`
//! (marclawclaw's fork, which adds the transaction key, received outputs,
//! signed key images and spend-key signatures) and `lez_core`. Checkpoints,
//! relaying and attestation reads are `monero_attestation_module`'s own calls. The wallet's sensitive calls
//! take its password, which a method passes as `wallet_password`. With none
//! given, the wallet calls go to `monero_wallet_backend`'s automation (its
//! owner's grant to this module on the reserve wallet, made in the Monero
//! wallet app) when that backend offers `automation_status`. The payment
//! builders also take a transaction key as an argument (`tx_key`, for a
//! payment from another wallet): an empty string means "ask the wallet".
//!
//! The zXMR program is checked once it is known (startup, `configure`):
//! its header in LEZ's program loader must carry the reviewed build's image
//! id and be immutable ([`crate::verify`]). Until it passes, every send is
//! refused with the reason. Each market is checked against the attestation
//! `monero_attestation_module` verified, and flagged if it differs
//! (`verification`).

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use zxmr_core::{monero::Hash, DepositTerms, Instruction};
use zxmr_program_types::tokens::TokenPrograms;

use crate::{
    curate,
    deploy::{self, Program},
    forge::{NodeBlock, RelaySetup},
    headers_store::{self, Source},
    verify::{self, MarketCheck, ProgramCheck},
    view,
    wallet::{self, Backend, BackendWallet, BACKEND_MODULE, THIS_MODULE},
    Chain, Config, Evidence, Kind, Lez, Payment, ReceivedOutput, Result, Wallet, Zxmr,
};

pub trait ZxmrModule: Send + 'static {
    /// Store the module's config: `{ network, programId, stateAccount,
    /// account, expectedImageId, allowMutable }` (network
    /// `mainnet`|`stagenet`|`testnet`|`regtest`; the rest hex;
    /// `expectedImageId`: the zXMR program's image id for a devnet's own
    /// build, empty for the reviewed build this module ships with;
    /// `allowMutable`: accept a mutable program, for a devnet).
    /// `monero_attestation_module` has its own: its node's network, and the
    /// attestation it relays to. The result is the program check, as
    /// `verification().program` gives it.
    fn configure(&mut self, config_json: String) -> String;
    /// The stored config.
    fn get_config(&mut self) -> String;
    /// What is verified: `{ program, attestation, markets }`. `program`: the
    /// zXMR program's check (`{ program, ok, code (ok|not_a_program|
    /// wrong_image_id|mutable|unreadable), reason, imageId, expected,
    /// expectedFrom (shipped|override), immutable, allowMutable }`, null if
    /// none is configured); until it is `ok` the module sends nothing.
    /// `attestation`: `monero_attestation_module`'s `program_check()`, or
    /// null with `attestationError`. `markets`: each market's `{ market, ok,
    /// code (ok|attestation_unverified|other_attestation|wrong_image_id),
    /// reason, attestation, imageId }`: verified when it names the
    /// attestation that module verified, with its image id; flagged
    /// otherwise.
    fn verification(&mut self) -> String;
    /// Which wallet calls the wallet module offers (all, from marclawclaw's
    /// fork 0.0.1), and whether they can go through `monero_wallet_backend`'s
    /// automation.
    fn wallet_support(&mut self) -> String;
    /// The reserve wallet's automation in `monero_wallet_backend`
    /// (marclawclaw's fork, branch `automation`; testnet only):
    /// `{ available, module, grants, wallet, error }`. `available`: the
    /// backend answers `automation_status`; `grants`: this module's, each
    /// `{ wallet, module, scope, grantedAt, expiresAt, hot, open }`;
    /// `wallet`: the one its duties use now (the granted wallet that is
    /// open), or null with `error` saying why. Without automation, the
    /// duties need the wallet password. Grants are made and revoked in the
    /// Monero wallet app, never here.
    fn wallet_automation(&mut self) -> String;

    /// The text a reserve wallet signs (wallet RPC `sign`, spend key) to open
    /// a vault in `market` for the configured account.
    fn reserve_message(&mut self, market: u64) -> String;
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
    /// `vault`, `deposit`, `redemption` or `handover`; null if absent. A
    /// market's collateral specs carry `asset`: `{ "kind": "native" }` for
    /// LEZ's native token, `{ "kind": "token", "definition": … }` for a token.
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
    /// Collateral `index` of market `market`: `{ market, index, asset
    /// ({ kind: "native" } or { kind: "token", definition }), holder,
    /// holding (a token's associated holding; null for the native token),
    /// balance, escrow (the market's), escrowBalance }`, for `holder` (hex)
    /// or, if empty, the configured account. The native token's balances
    /// are `lez_core`'s `get_balance`.
    fn collateral(&mut self, market: u64, index: u64, holder: String) -> String;

    /// The price feeds (`oracle.rs`): every feed of the price-feed program
    /// (`feedProgram`, else the one deployed here): `{ program, account, now,
    /// auto, refreshSecs, xmrAssetId, feeds: [{ account, program, base,
    /// baseIsXmr, quote, asset ({ kind: "native" } or { kind: "token",
    /// definition }), source (its poster), mine (the configured account
    /// posts it), kind ("manual"), price (the quote's base units per XMR),
    /// priceQ64, timestamp, ageMs, maxPriceAgeMs, state
    /// (fresh|stale|no_price), usedBy: [{ market, collateral, retired }],
    /// configuredPrice, keepFresh, refreshAfterMs }] }`, times in
    /// milliseconds. **The manual feed is testnet only**: its prices are
    /// typed in by its poster, not taken from a market.
    fn oracle_status(&mut self) -> String;
    /// Relay · Headers (`headers_store.rs`, `headers.rs`). `headers_view(env)` asks for
    /// the list of heights and answers with the rows to draw: Monero's blocks beside what
    /// the attestation holds, every word of each row's state, from what this module has read
    /// and keeps (`monero_node_module`, `monero_attestation_module`). The first call starts
    /// a worker that reads in the background, from Monero's newest block down and LEZ's
    /// newest header down, whether the page shows or not; a height read stays, so another
    /// view of the same heights (following Monero or LEZ) reads nothing. `env`: `{ follow:
    /// "monero" | "lez", shown, visible, retry, pushing, now, tip, advancedAt, suspicious,
    /// fraud, answers }`; answer `{ rows, window, top, lezTop, more, nodeHeight, moneroTop,
    /// reading, error, lez, lezError, busy, reads }`.
    /// `headers_times(now, items)`: `[{ at, tense: past | future }]` as
    /// texts, a time that has happened never "in". `headers_push_text(env)`:
    /// what the push button and the lines under it say.
    fn headers_view(&mut self, env_json: String) -> String;
    fn headers_times(&mut self, now: u64, items_json: String) -> String;
    fn headers_push_text(&mut self, env_json: String) -> String;
    /// Answering disputes (`answers.rs`), pure like the rest of
    /// `headers_*`: `headers_answers(env)` is what Relay says about who
    /// answers the disputes of the account's headers and challenges
    /// (`monero_attestation_module`'s `autoDefend`, `awaiting`): the Respond
    /// buttons' words, the line that tells the person an answer is due, the
    /// toggle's confirmation and every sentence that depends on it.
    fn headers_answers(&mut self, env_json: String) -> String;
    /// Relay · Headers' "Push a false header" (`forge.rs`), for playing with
    /// the fraud-proof protocol on a devnet or testnet. `forge_status()`: a
    /// read, `{ hidden (mainnet: the page shows nothing), available, code,
    /// reason, action, height, tip, funder, balance, stake, fees, cost,
    /// challengeWindowMs, responseWindowMs, challengerBond, confirm: { title,
    /// lines, button } }`. `forge_header()`: pushes the false header from a
    /// new throwaway relayer account that the configured account funds (never
    /// the person's own relayer account), refused on mainnet and on an
    /// attestation that is not `FraudProof`; returns `{ forger, height,
    /// claim, windowEndsAt, funded, text, … }`. Takes about a minute.
    fn forge_status(&mut self) -> String;
    fn forge_header(&mut self) -> String;
    /// **Testnet only.** Create the configured account's feed of XMR in
    /// `quote` (`native` for LEZ's native token, else a token definition,
    /// hex) on the price-feed program, with no price yet. Returns the feed,
    /// as `oracle_status` lists it.
    fn feed_create(&mut self, quote: String) -> String;
    /// **Testnet only.** Post `price` (a decimal string: base units of the
    /// feed's quote token per XMR) to the feed `feed` (hex), whose poster
    /// must be the configured account. Returns `{ feed, price }`.
    fn feed_post(&mut self, feed: String, price: String) -> String;
    /// **Testnet only.** Keep the feed `feed` fresh: the module posts `price`
    /// (a decimal string; empty for the one configured, else the one on LEZ)
    /// again before it goes stale, and saves it in the config's `oracle`.
    /// Turns `oracle.auto` on. Returns `oracle_status()`. The module signs by
    /// itself while it is on, as a hot account does.
    fn oracle_keep_fresh(&mut self, feed: String, price: String) -> String;
    /// **Testnet only.** Stop keeping the feed `feed` fresh: forget its price
    /// in the config's `oracle`; the last one turns `oracle.auto` off.
    /// Returns `oracle_status()`.
    fn oracle_stop_keeping(&mut self, feed: String) -> String;
    /// What the token `token` is (`native`, or a token definition, hex):
    /// `{ id, asset, exists, name, decimals (9 for the native token; null
    /// for a token, whose definition has none), totalSupply, authority, error
    /// }`. `exists` is false, with `error` saying why, when the account holds
    /// no token definition. Names are display only: tokens are told apart by
    /// id.
    fn token_info(&mut self, token: String) -> String;
    /// Whether the feed `feed` (hex) can price the collateral `token`
    /// (`native` or a definition, hex) in a market: `{ ok, code (ok |
    /// no_feed_program | not_found | not_a_price_account | not_xmr |
    /// wrong_quote), reason, feed }`, compared by asset id. A missing or
    /// stale price is shown in `feed`, not refused.
    fn feed_check(&mut self, feed: String, token: String) -> String;
    /// Which programs are deployed, and what starts them: `{ ready: { ok,
    /// reason }, account, programs: [{ name (zxmr | attestation | token |
    /// ata | feed), label, state (not_deployed | deploying | interrupted | failed |
    /// deployed), program (the header account, hex, once there is one),
    /// segments, path, elapsedMs (while deploying), error, check: { ok
    /// (null when no image id is expected), code (ok | unchecked |
    /// wrong_image_id | mutable), imageId, immutable, expected, expectedFrom
    /// }, initialized (zxmr and attestation) }] }`. The chain says what is
    /// deployed (a header on the program's account) and whether it is the
    /// image id this module expects; deploys are this module's own record
    /// (`deploy.json`).
    fn deploy_status(&mut self) -> String;
    /// Deploy `program` (`zxmr`, `attestation`, `token`, `ata` or `feed`) from the
    /// RISC Zero program binary at `path` (a file on this machine), immutable,
    /// paid by the configured account: the module makes the program's accounts
    /// with `lez_core` and uploads in the background, one transaction a
    /// 96 KiB segment and one for the header; `deploy_status` shows it
    /// `deploying`, then `deployed` with the program's id. Refused while
    /// another upload runs and for a program that is deployed. A deploy that
    /// stopped (`failed`, `interrupted`) is made again with new accounts.
    /// Returns `{ program, header, segments }`.
    fn deploy(&mut self, program: String, path: String) -> String;
    /// Start the configured bridge, once: the configured account becomes its
    /// admin. `token` and `ata` (hex) name the token programs it calls; empty
    /// takes the ones this module deployed. Refused until the program passes
    /// its check, as every send is.
    fn initialize(&mut self, token: String, ata: String) -> String;
    /// Create market `market`'s zXMR token, before the market is opened.
    /// Returns `{ market, definition, holding, tokenProgram }`.
    fn create_token(&mut self, market: u64) -> String;

    /// The curator's logic (`curate/`), which the view only shows: the labels,
    /// help and kinds of a market's parameters (`params`: `[{ group, items:
    /// [{ key, label, kind, unit?, suffix, help, default }] }]`), the
    /// wizard's constants (`wizardSteps`, `networks`, `wizardRatios`) and
    /// `maxCollaterals`. The same for every call.
    fn curate_meta(&mut self) -> String;
    /// One market's derived state for the curator's pages, from the records
    /// last read (`records`): parameter texts, pending changes in words,
    /// health, operators, applicants, each active vault's next duty and which
    /// duties are open, activity, fees earned. `env_json` is `{ now, names,
    /// meta, oracle }` (the program's clock in ms, account names, tokens'
    /// symbols and decimals by id, `oracle_status`'s answer). Shapes:
    /// `curate/view.rs`.
    fn curate_view(&mut self, market: u64, env_json: String) -> String;
    /// A curator's instruction built from `args_json`, or why not:
    /// `{ instruction (exactly what `submit` takes), pretty, mode (now |
    /// timelock), title, summary, effect, caveats, createToken? }` or `{
    /// error, field? }`. `action`: `param` `{key,text}`, `approve`
    /// `{operator,cap}`, `cap` `{operator,cap}`, `remove` `{operator}`,
    /// `add_stake` `{amount}`, `unstake` `{amount}`, `retire` `{index}`,
    /// `list` `{token,feed,secure,liquidation}`, `feed` `{index,feed}`,
    /// `cancel` `{id}`, `execute` `{id}`, `flag` `{vault}`, `liquidate`
    /// `{vault}`, `liquidate_exited` `{vault}`. Amounts are text as typed. Built
    /// from the records last read; nothing is sent.
    fn curate_plan(&mut self, action: String, market: u64, args_json: String, env_json: String) -> String;
    /// The Open a market wizard's rules on a draft: each step's problems, what
    /// the draft comes to in words and, when asked and the draft is complete,
    /// the OpenMarket plan. Request and answer: `curate/wizard.rs`.
    fn curate_wizard(&mut self, request_json: String, env_json: String) -> String;

    fn on_context_ready(&mut self, _ctx: &RustModuleContext) {}
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

/// How long `monero_attestation_module` may take to build a transaction's
/// evidence: three node calls.
const CHAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// `monero_attestation_module`, on its own config's node.
struct ChainClient;

impl Chain for ChainClient {
    fn evidence(&self, txid: &str) -> Result<Evidence> {
        let r = modules()
            .monero_attestation_module
            .evidence_with_timeout(txid, CHAIN_TIMEOUT)
            .map_err(|e| format!("monero_attestation_module: {e}"))?;
        let reply = unwrap_ok(&r).map_err(|e| format!("monero_attestation_module: {e}"))?;
        Evidence::from_reply(&reply, txid)
    }

    fn relay_setup(&self) -> Result<RelaySetup> {
        let r = modules()
            .monero_attestation_module
            .get_config_with_timeout(CHAIN_TIMEOUT)
            .map_err(|e| format!("monero_attestation_module: {e}"))?;
        let config = unwrap_ok(&r).map_err(|e| format!("monero_attestation_module: {e}"))?;
        // Whether it will send to the attestation: its own program check. A
        // module without the call, or none configured, says nothing against.
        let check_failed = match attestation_check() {
            Ok(c) if c["ok"].as_bool() == Some(false) => {
                Some(c["reason"].as_str().unwrap_or("its program check failed").to_owned())
            }
            _ => None,
        };
        Ok(RelaySetup {
            network: config["network"].as_str().unwrap_or("").to_owned(),
            attestation: config["attestation"].as_str().unwrap_or("").to_owned(),
            check_failed,
        })
    }

    fn node_height(&self) -> Result<u64> {
        let r = modules()
            .monero_attestation_module
            .height_with_timeout(CHAIN_TIMEOUT)
            .map_err(|e| format!("monero_attestation_module: {e}"))?;
        let height = unwrap_ok(&r).map_err(|e| format!("monero_attestation_module: {e}"))?;
        height.as_u64().ok_or_else(|| format!("monero_attestation_module: height {height}"))
    }

    fn node_block(&self, height: u64) -> Result<NodeBlock> {
        let r = modules()
            .monero_attestation_module
            .block_with_timeout(height, CHAIN_TIMEOUT)
            .map_err(|e| format!("monero_attestation_module: {e}"))?;
        let b = unwrap_ok(&r).map_err(|e| format!("monero_attestation_module: {e}"))?;
        let text = |key: &str| b[key].as_str().ok_or_else(|| format!("monero_attestation_module: block without {key}"));
        Ok(NodeBlock {
            height,
            hash: crate::hash(text("hash")?)?,
            header: hex::decode(text("header")?).map_err(|e| format!("block header: {e}"))?,
            tx_root: crate::hash(text("txRoot")?)?,
            tx_count: b["txHashes"].as_array().map_or(0, |t| t.len() as u64),
        })
    }
}

/// How long `monero_wallet_backend` may take for a duty call (one engine
/// call), and to say whether it has automation at all: a core without the
/// backend should not hold a proof up for long.
const BACKEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const BACKEND_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// `monero_wallet_backend`, called by name. This module does not list it as a
/// dependency (module/README.md, "Automation": the backend's fork is in no
/// catalogue yet), so a core without it loads this module as before, and the
/// wallet calls go to `monero_wallet_core_module` with the password.
struct BackendClient {
    timeout: std::time::Duration,
}

impl Backend for BackendClient {
    fn call(&self, method: &str, args: &[&str]) -> Result<Value> {
        let args = Value::Array(args.iter().map(|a| Value::String((*a).to_owned())).collect());
        let v = logos_rust_sdk::LogosModuleSDK::new()
            .plugin(BACKEND_MODULE)
            .call_json_with_timeout(method, &args, self.timeout)
            .map_err(|e| format!("{BACKEND_MODULE}: {e}"))?;
        // A Rust module's reply is its JSON string.
        match v {
            Value::String(s) => {
                serde_json::from_str(&s).map_err(|e| format!("{BACKEND_MODULE}.{method}: bad reply {s:?}: {e}"))
            }
            v => Ok(v),
        }
    }
}

/// `monero_wallet_backend.automation_status()`'s grants, if it has automation.
fn automation_status() -> Result<Vec<wallet::Grant>> {
    let r = BackendClient { timeout: BACKEND_PROBE_TIMEOUT }.call("automation_status", &[])?;
    wallet::parse_automation_status(&wallet::backend_reply("automation_status", r)?)
}

/// Where the wallet calls go, chosen at the first one.
enum Chosen {
    /// `monero_wallet_core_module`, with the password if one was given.
    Core,
    /// `monero_wallet_backend`'s automation, on the wallet granted to this
    /// module that is open.
    Backend(BackendWallet<BackendClient>),
}

/// The wallet: `monero_wallet_core_module` (marclawclaw's fork) when the
/// caller gave the password; otherwise `monero_wallet_backend`'s automation
/// when the backend offers `automation_status`, and the core without a
/// password (which refuses the secrets) when it does not. Chosen at the first
/// wallet call, so reads and submissions that need no wallet never ask the
/// backend.
struct WalletClient {
    password: Option<String>,
    chosen: std::cell::OnceCell<Result<Chosen>>,
}

impl WalletClient {
    fn new(password: Option<String>) -> Self {
        WalletClient { password, chosen: std::cell::OnceCell::new() }
    }

    fn chosen(&self) -> Result<&Chosen> {
        self.chosen.get_or_init(|| self.choose()).as_ref().map_err(Clone::clone)
    }

    fn choose(&self) -> Result<Chosen> {
        if self.password.is_some() {
            return Ok(Chosen::Core);
        }
        match automation_status() {
            Ok(grants) => Ok(Chosen::Backend(BackendWallet {
                backend: BackendClient { timeout: BACKEND_TIMEOUT },
                wallet: wallet::duty_wallet(&grants, THIS_MODULE)?,
            })),
            // No backend loaded, or one without automation.
            Err(_) => Ok(Chosen::Core),
        }
    }

    fn password(&self, what: &str) -> Result<&str> {
        self.password.as_deref().ok_or_else(|| {
            format!(
                "the wallet password is needed for {what} (or {THIS_MODULE}'s automation on the reserve wallet, \
                 granted in the Monero wallet app)"
            )
        })
    }
}

/// A wallet module reply: its result, or its error.
fn wallet_reply(r: std::result::Result<Value, impl std::fmt::Display>) -> Result<Value> {
    unwrap_ok(&r.map_err(|e| format!("monero_wallet_core_module: {e}"))?.to_string())
        .map_err(|e| format!("monero_wallet_core_module: {e}"))
}

impl Wallet for WalletClient {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.tx_key(txid);
        }
        let password = self.password("the transaction key")?;
        wallet::parse_tx_key(&wallet_reply(modules().monero_wallet_core_module.reveal_tx_key(password, txid))?)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.received_outputs();
        }
        wallet::parse_received_outputs(&wallet_reply(modules().monero_wallet_core_module.received_outputs())?)
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.signed_key_images();
        }
        let password = self.password("the signed key images")?;
        let r = modules().monero_wallet_core_module.export_signed_key_images(password, true);
        wallet::parse_signed_key_images(&wallet_reply(r)?)
    }

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.sign_with_spend_key(address, message);
        }
        let password = self.password("a spend-key signature")?;
        let r = modules().monero_wallet_core_module.sign_message(password, message, address);
        wallet::parse_signature(&wallet_reply(r)?)
    }

    fn view_secret(&self) -> Result<Hash> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.view_secret();
        }
        let password = self.password("the view key")?;
        let r = wallet_reply(modules().monero_wallet_core_module.reveal_view_key(password))?;
        crate::hash(r["viewKey"].as_str().ok_or("no viewKey")?)
    }
}

/// How long `lez_core` may take to simulate and send a transaction, or to
/// see it in a block.
const LEZ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// How long `lez_core` may take to upload a whole program: its segments one
/// by one, each waited for.
const UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3600);

/// `lez_core`. `refuse`: why nothing may be sent (the zXMR program failed
/// its check), if so.
struct LezClient {
    refuse: Option<String>,
}

impl Lez for LezClient {
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value> {
        if let Some(why) = &self.refuse {
            return Err(format!("refused: {why}"));
        }
        // The first funded signer pays, with the wallet's default fees. The
        // wallet simulates the transaction first and refuses one that would
        // revert; it answers `{ success, tx_hash, error, … }` once the
        // sequencer took it.
        let r = modules()
            .lez_core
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
        landed(&r)
    }

    fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
        if let Some(why) = &self.refuse {
            return Err(format!("refused: {why}"));
        }
        // The wallet's own native transfer: it knows `to` may be a new
        // account of its own and attaches what admits it.
        let r = modules()
            .lez_core
            .transfer_public_with_timeout(from, to, &hex::encode(amount.to_le_bytes()), "", false, LEZ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        landed(&r)?;
        Ok(())
    }

    fn new_account(&self) -> Result<String> {
        let id = modules().lez_core.create_account_public().map_err(|e| format!("lez_core: {e}"))?;
        // Empty when the wallet could not make one: none is open.
        if id.is_empty() {
            return Err("lez_core made no account: is the LEZ wallet unlocked?".into());
        }
        Ok(id)
    }

    fn persist(&self) -> Result<()> {
        match modules().lez_core.save().map_err(|e| format!("lez_core: {e}"))? {
            0 => Ok(()),
            code => Err(format!("lez_core could not save the wallet (error {code})")),
        }
    }

    fn upload(&self, header: &str, segments: &[String], binary: &[u8], payer: &str) -> Result<()> {
        let lez = &modules().lez_core;
        let r = lez
            .send_program_deployment_transaction_with_timeout(
                header,
                segments,
                binary,
                true,
                payer,
                "",
                false,
                UPLOAD_TIMEOUT,
            )
            .map_err(|e| format!("lez_core: {e}"))?;
        let sent: Value = serde_json::from_str(&r).map_err(|e| format!("lez_core: bad reply {r:?}: {e}"))?;
        match (sent["success"].as_bool(), sent["tx_hash"].as_str()) {
            (Some(true), Some(hash)) if !hash.is_empty() => {
                if lez.poll_transaction_status_with_timeout(hash, LEZ_TIMEOUT).map_err(|e| format!("lez_core: {e}"))? {
                    Ok(())
                } else {
                    Err(format!("lez_core: the header's transaction {hash} was not included"))
                }
            }
            _ => Err(format!("lez_core: not deployed: {}", sent["error"].as_str().unwrap_or(&r))),
        }
    }

    fn account(&self, id: &str) -> Result<Value> {
        let r = modules().lez_core.get_account_public(id).map_err(|e| format!("lez_core: {e}"))?;
        // Empty for a missing account and for any wallet error alike (FFI
        // error 1 while no wallet is open, 10 for an account the sequencer
        // does not have): `Lez::account`'s Null.
        if r.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&r).map_err(|e| e.to_string())
    }

    fn native_balance(&self, id: &str) -> Result<u128> {
        // A decimal string; empty when the wallet could not read it, for
        // instance an account the sequencer does not hold yet: then the
        // account's state says.
        let r = modules().lez_core.get_balance(id, true).map_err(|e| format!("lez_core: {e}"))?;
        match r.trim() {
            "" => crate::native_balance_of(&self.account(id)?),
            b => b.parse().map_err(|e| format!("lez_core: balance {b:?}: {e}")),
        }
    }
}

/// What `lez_core` answers to a send (`{ success, tx_hash, error, … }`),
/// once the transaction is in a block and did not revert.
fn landed(r: &str) -> Result<Value> {
    let lez = &modules().lez_core;
    let sent: Value = serde_json::from_str(r).map_err(|e| format!("lez_core: bad reply {r:?}: {e}"))?;
    let hash = match (sent["success"].as_bool(), sent["tx_hash"].as_str()) {
        (Some(true), Some(hash)) if !hash.is_empty() => hash.to_owned(),
        _ => return Err(format!("lez_core: not sent: {}", sent["error"].as_str().unwrap_or(r))),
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

fn parse_json(s: &str) -> Result<Value> {
    serde_json::from_str(s).map_err(|e| format!("not JSON: {e}"))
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

/// The deploys: each program's accounts (`deploy.json`) and the upload that
/// is running, if any.
#[derive(Default)]
struct DeployState {
    records: deploy::Records,
    running: Option<deploy::Program>,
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

#[derive(Default)]
struct ZxmrModuleImpl {
    config: Config,
    path: Option<PathBuf>,
    /// The zXMR program's check, for the config it was made under.
    check: std::sync::Arc<std::sync::Mutex<Option<ProgramCheck>>>,
    /// The config as the oracle's worker reads it.
    shared: std::sync::Arc<std::sync::Mutex<Config>>,
    /// The oracle's worker runs.
    worker: bool,
    deploys: Arc<Mutex<DeployState>>,
    /// What Relay · Headers has read, and its worker runs.
    headers: Arc<Mutex<headers_store::Store>>,
    headers_worker: bool,
    /// The records `records` read last, as [`curate`] reads them: the
    /// curator's calls work on what the view shows. Dropped when something is
    /// sent; read again when a call finds none.
    curate_records: Arc<Mutex<Option<Arc<curate::model::Records>>>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// `monero_attestation_module`'s `method`, called by name (a module built
/// before it has the call answers with an error).
fn attestation_call(method: &str) -> Result<Value> {
    let v = logos_rust_sdk::LogosModuleSDK::new()
        .plugin("monero_attestation_module")
        .call_json_with_timeout(method, &Value::Array(Vec::new()), CHAIN_TIMEOUT)
        .map_err(|e| format!("monero_attestation_module: {e}"))?;
    match v {
        Value::String(s) => unwrap_ok(&s).map_err(|e| format!("monero_attestation_module: {e}")),
        v => Ok(v),
    }
}

/// A call to `module` by name, as the answer's JSON: `{ ok, result | error }` or a plain value.
fn named_call(module: &str, method: &str, args: Value, timeout: std::time::Duration) -> Result<Value> {
    let v = logos_rust_sdk::LogosModuleSDK::new()
        .plugin(module)
        .call_json_with_timeout(method, &args, timeout)
        .map_err(|e| format!("{module}.{method} did not answer ({e})"))?;
    let v = match v {
        Value::String(s) => unwrap_ok(&s).map_err(|e| format!("{module}.{method}: {e}"))?,
        v => v,
    };
    // A module that fails says so as `{ error }` only.
    match v.as_object() {
        Some(o) if o.len() == 1 && o.contains_key("error") => {
            Err(format!("{module}.{method}: {}", o["error"].as_str().unwrap_or("failed")))
        }
        _ => Ok(v),
    }
}

/// What Relay · Headers' worker reads: Monero's blocks from `monero_node_module` and the
/// attestation's from `monero_attestation_module`, as the view did with their calls.
#[derive(Default)]
struct HeadersSource {
    network: std::sync::Mutex<String>,
}

impl HeadersSource {
    fn network(&self) -> String {
        self.network.lock().map(|n| n.clone()).unwrap_or_default()
    }
}

const NODE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const HEADERS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

impl Source for HeadersSource {
    fn scope(&self) -> Result<String> {
        let c = attestation_call("get_config")?;
        let network = c["network"].as_str().unwrap_or("").to_owned();
        if let Ok(mut n) = self.network.lock() {
            n.clone_from(&network);
        }
        Ok(format!("{network}|{}", c["attestation"].as_str().unwrap_or("")))
    }

    fn node_height(&self) -> Result<u64> {
        let info = named_call("monero_node_module", "get_info", json!([self.network()]), NODE_TIMEOUT)?;
        info["height"].as_u64().ok_or_else(|| "the node gave no height".to_owned())
    }

    fn tip(&self) -> Result<u64> {
        let a = named_call("monero_attestation_module", "attestation", json!([""]), HEADERS_TIMEOUT)?;
        a["chain"]["tip"]["height"].as_u64().ok_or_else(|| "the attestation has no tip".to_owned())
    }

    fn monero(&self, from: u64, to: u64) -> Result<Vec<Value>> {
        let range = json!({ "start_height": from, "end_height": to }).to_string();
        let r = named_call(
            "monero_node_module",
            "raw_json_rpc",
            json!([self.network(), "get_block_headers_range", range]),
            NODE_TIMEOUT,
        )?;
        Ok(r["headers"].as_array().cloned().unwrap_or_default())
    }

    fn lez(&self, from: u64, to: u64) -> Result<Vec<Value>> {
        let r = named_call("monero_attestation_module", "headers", json!(["", from, to]), HEADERS_TIMEOUT)?;
        r.as_array().cloned().ok_or_else(|| "the attestation gave no list of heights".to_owned())
    }
}

/// How long the worker waits after a read, and when it has nothing to read.
const HEADERS_PACE: std::time::Duration = std::time::Duration::from_millis(100);
const HEADERS_IDLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Relay · Headers' worker: reads what the store lacks, one read at a time, as long as the module
/// runs (headers_store.rs says what and how often).
fn spawn_headers(store: Arc<Mutex<headers_store::Store>>) {
    std::thread::spawn(move || {
        let source = HeadersSource::default();
        loop {
            let read = headers_store::Store::step(&store, &source, now_ms());
            std::thread::sleep(if read { HEADERS_PACE } else { HEADERS_IDLE });
        }
    });
}

/// `monero_attestation_module.program_check()`.
fn attestation_check() -> Result<Value> {
    attestation_call("program_check")
}

/// The zXMR program's check: the kept one in `slot` if it is for `config` and
/// settled, else a new one. None without a program configured.
fn ensure_check(config: &Config, slot: &std::sync::Mutex<Option<ProgramCheck>>) -> Option<ProgramCheck> {
    if config.program_id.is_empty() {
        return None;
    }
    let mut slot = slot.lock().ok()?;
    let program = crate::hash(&config.program_id).ok()?;
    let c = match verify::kept_or_new(slot.as_ref(), &LezClient { refuse: None }, &program, config) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("zxmr_module: program check: {e}");
            return None;
        }
    };
    if slot.as_ref() != Some(&c) {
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
    *slot = Some(c.clone());
    Some(c)
}

/// The module's logic for `config`, which refuses every send until the zXMR
/// program has passed its check (`check`).
fn zxmr_for(
    config: &Config,
    check: &std::sync::Mutex<Option<ProgramCheck>>,
    password: Option<String>,
) -> Zxmr<ChainClient, WalletClient, LezClient> {
    let refuse = match (config.program_id.is_empty(), ensure_check(config, check)) {
        (true, _) => None,
        (false, Some(c)) if c.ok => None,
        (false, Some(c)) => Some(c.reason),
        (false, None) => Some("the zXMR program is not checked yet".into()),
    };
    Zxmr { chain: ChainClient, wallet: WalletClient::new(password), lez: LezClient { refuse }, config: config.clone() }
}

/// How often the oracle's worker looks at the feeds it keeps fresh. Prices
/// are re-posted at half of `max_price_age` (an hour by default), so this is
/// fine-grained enough.
const ORACLE_TICK: std::time::Duration = std::time::Duration::from_secs(15);

/// The testnet oracle's worker: while `oracle.auto` is on, post the feeds
/// that are due. It reads the config each tick, so a change in the app
/// takes effect at once. It does nothing while the zXMR program is unchecked.
fn spawn_oracle(
    shared: std::sync::Arc<std::sync::Mutex<Config>>,
    check: std::sync::Arc<std::sync::Mutex<Option<ProgramCheck>>>,
) {
    std::thread::spawn(move || {
        // What the last tick said, so that a standing problem is said once.
        let mut said = String::new();
        loop {
            std::thread::sleep(ORACLE_TICK);
            let config = match shared.lock() {
                Ok(c) => c.clone(),
                Err(_) => return,
            };
            if !config.oracle.auto {
                said.clear();
                continue;
            }
            let line = match zxmr_for(&config, &check, None).oracle_refresh() {
                Ok(posted) => {
                    for p in &posted {
                        match &p.error {
                            None => eprintln!("zxmr_module: oracle posted {} to {}", p.price, hex::encode(p.feed)),
                            Some(e) => eprintln!("zxmr_module: oracle: {}: {e}", hex::encode(p.feed)),
                        }
                    }
                    posted.iter().filter_map(|p| p.error.clone()).collect::<Vec<_>>().join("; ")
                }
                Err(e) => {
                    let line = format!("oracle: {e}");
                    if line != said {
                        eprintln!("zxmr_module: {line}");
                    }
                    line
                }
            };
            said = line;
        }
    });
}

impl ZxmrModuleImpl {
    /// The zXMR program's check for the current config ([`ensure_check`]).
    fn ensure_check(&self) -> Option<ProgramCheck> {
        ensure_check(&self.config, &self.check)
    }

    /// The module's logic, on the config with the price-feed program filled
    /// in from this module's deploy when the config names none.
    fn zxmr(&self, password: Option<String>) -> Zxmr<ChainClient, WalletClient, LezClient> {
        let mut z = zxmr_for(&self.config, &self.check, password);
        if z.config.feed_program.is_empty() {
            if let Some(a) = self.deploys.lock().ok().and_then(|d| deploy::account_of(&d.records, Program::Feed)) {
                z.config.feed_program = hex::encode(a);
            }
        }
        z
    }

    /// Keep a feed fresh (`keep`) or not, save the config (with the feed
    /// program it used, for the worker), and answer with the oracle's status.
    fn oracle_keep(&mut self, feed: &str, keep: bool, price: Option<u128>) -> Result<crate::oracle::OracleStatus> {
        let feed = crate::hash(feed).map_err(|e| format!("feed: {e}"))?;
        let z = self.zxmr(None);
        let oracle = z.oracle_keep_fresh(&feed, keep, price)?;
        self.keep_config(Config { oracle, feed_program: z.config.feed_program.clone(), ..self.config.clone() })?;
        self.zxmr(None).oracle_status()
    }

    /// Keep the config: on disk, and for the oracle's worker.
    fn keep_config(&mut self, config: Config) -> Result<()> {
        if let Some(path) = &self.path {
            std::fs::write(path, serde_json::to_string_pretty(&config).expect("serializable"))
                .map_err(|e| format!("cannot save the config: {e}"))?;
        }
        if let Ok(mut shared) = self.shared.lock() {
            *shared = config.clone();
        }
        self.config = config;
        Ok(())
    }

    /// Each market against the attestation module's verified attestation.
    fn market_checks(&self, verified: &Value) -> Result<Vec<MarketCheck>> {
        let markets = self.zxmr(None).list_kind(Kind::Market)?.market;
        Ok(markets
            .iter()
            .map(|m| verify::check_market(m.id, &m.source.program, &m.source.image_id, verified))
            .collect())
    }

    /// Build an instruction and submit it.
    fn send(&self, build: impl FnOnce(&Zxmr<ChainClient, WalletClient, LezClient>) -> Result<Instruction>) -> String {
        self.send_with("", build)
    }

    /// [`Self::send`], with the wallet unlocked by `wallet_password` (if not empty).
    fn send_with(
        &self,
        wallet_password: &str,
        build: impl FnOnce(&Zxmr<ChainClient, WalletClient, LezClient>) -> Result<Instruction>,
    ) -> String {
        let z = self.zxmr(opt(wallet_password).map(str::to_owned));
        let sent = reply(build(&z).and_then(|ix| z.submit(&ix)));
        self.forget_records();
        sent
    }

    /// `value` as the module writes records ([`view`]).
    fn json<T: serde::Serialize + ?Sized>(&self, value: &T) -> Result<Value> {
        view::to_json(value, self.config.address_network().ok())
    }

    /// The records the curator's calls work on: those `records` last read, or
    /// read now.
    fn curate_records(&self) -> Result<Arc<curate::model::Records>> {
        let mut slot = self.curate_records.lock().map_err(|_| "records: busy".to_owned())?;
        if let Some(r) = slot.as_ref() {
            return Ok(Arc::clone(r));
        }
        let read = curate::model::Records::from_json(&self.json(&self.zxmr(None).records()?)?)?;
        let read = Arc::new(read);
        *slot = Some(Arc::clone(&read));
        Ok(read)
    }

    /// What was sent changes the records: the next curator's call reads them.
    fn forget_records(&self) {
        if let Ok(mut slot) = self.curate_records.lock() {
            *slot = None;
        }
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

    /// The program the config names for `program`, and which image id it must
    /// have.
    fn known(
        &self,
        program: Program,
        records: &deploy::Records,
    ) -> Result<(Option<String>, Option<(String, &'static str)>)> {
        Ok(match program {
            Program::Zxmr => {
                let (want, from) = verify::expected(&self.config)?;
                (Some(self.config.program_id.clone()).filter(|p| !p.is_empty()), Some((hex::encode(want), from)))
            }
            Program::Attestation => {
                let configured = attestation_call("get_config")
                    .ok()
                    .and_then(|c| c["attestation"].as_str().map(str::to_owned))
                    .filter(|a| !a.is_empty());
                // The module's check says which image id it expects, for the
                // attestation it is pointed at.
                let expected = attestation_check().ok().and_then(|c| {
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
                let (want, from) = verify::feed_expected(&self.config)?;
                let configured = Some(self.config.feed_program.clone())
                    .filter(|p| !p.is_empty())
                    .or_else(|| records.get("feed").map(|r| r.header.clone()));
                (configured, Some((hex::encode(want), from)))
            }
            Program::Token | Program::Ata => {
                // The bridge names its token programs once it is initialized.
                let named = self
                    .zxmr(None)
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
                let lez = LezClient { refuse: None };
                let a = lez.account(&hex::encode(zxmr_program_types::state_account(&id))).ok()?;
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
            let d = self.deploys.lock().map_err(|e| e.to_string())?;
            if let Some(busy) = d.running {
                return Ok(deploy::while_uploading(d.last.as_ref(), busy, &d.records, now_ms()));
            }
        }
        let status = self.read_deploy_status()?;
        self.deploys.lock().map_err(|e| e.to_string())?.last = Some(status.clone());
        Ok(status)
    }

    fn read_deploy_status(&self) -> Result<Value> {
        let lez = LezClient { refuse: None };
        let ready = deploy::readiness(&self.config, &lez);
        let (records, running) = {
            let d = self.deploys.lock().map_err(|e| e.to_string())?;
            (d.records.clone(), d.running)
        };
        let now = now_ms();
        let mut programs = Vec::new();
        for program in Program::ALL {
            let (configured, expected) = self.known(program, &records)?;
            let record = records.get(program.name());
            let known = deploy::Known {
                program,
                initialized: None,
                configured,
                expected,
                allow_mutable: self.config.allow_mutable && program == Program::Zxmr,
                running: running == Some(program),
                record,
            };
            let mut s = deploy::status(&lez, &known, now);
            let initialized = self.is_initialized(program, s["program"].as_str());
            s["initialized"] = initialized.map_or(Value::Null, Value::Bool);
            programs.push(s);
        }
        Ok(json!({ "ready": ready, "account": self.config.account, "programs": programs }))
    }

    /// Make a program's accounts and upload it in the background.
    fn start_deploy(&self, program: &str, path: &str) -> Result<Value> {
        let program = Program::parse(program)?;
        let ready = deploy::readiness(&self.config, &LezClient { refuse: None });
        if !ready.ok {
            return Err(ready.reason);
        }
        let payer = self.config.account.clone();
        let (record, binary) = {
            let mut d = self.deploys.lock().map_err(|e| e.to_string())?;
            if let Some(busy) = d.running {
                return Err(format!("{} is being deployed: one at a time", busy.name()));
            }
            let (record, binary) = deploy::prepare(&LezClient { refuse: None }, program, path, &d.records, now_ms())?;
            d.records.insert(program.name().to_owned(), record.clone());
            d.running = Some(program);
            d.save();
            (record, binary)
        };
        let summary = json!({ "program": program.name(), "header": record.header, "segments": record.segments.len() });
        let deploys = Arc::clone(&self.deploys);
        std::thread::spawn(move || {
            eprintln!(
                "zxmr_module: deploying {} at {} in {} segments",
                program.name(),
                record.header,
                record.segments.len()
            );
            let outcome = LezClient { refuse: None }.upload(&record.header, &record.segments, &binary, &payer);
            match &outcome {
                Ok(()) => eprintln!("zxmr_module: deployed {} at {}", program.name(), record.header),
                Err(e) => eprintln!("zxmr_module: deploying {} failed: {e}", program.name()),
            }
            let finished = deploy::finished(record, outcome, now_ms());
            if let Ok(mut d) = deploys.lock() {
                d.records.insert(program.name().to_owned(), finished);
                d.running = None;
                d.save();
            }
        });
        Ok(summary)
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
        if let Ok(mut shared) = self.shared.lock() {
            *shared = self.config.clone();
        }
        let deploys = PathBuf::from(&ctx.instance_persistence_path).join("deploy.json");
        if let Ok(mut d) = self.deploys.lock() {
            if let Some(r) = std::fs::read_to_string(&deploys).ok().and_then(|s| serde_json::from_str(&s).ok()) {
                d.records = r;
            }
            d.path = Some(deploys);
        }
        // The program's check, once LEZ answers (again on each call until
        // it does).
        self.ensure_check();
        // Testnet only: the oracle posts prices by itself while `oracle.auto` is on.
        if self.config.oracle.auto {
            eprintln!(
                "zxmr_module: account {} posts prices by itself (oracle.auto): a hot account, for a testnet only",
                self.config.account
            );
        }
        if !self.worker {
            self.worker = true;
            spawn_oracle(std::sync::Arc::clone(&self.shared), std::sync::Arc::clone(&self.check));
        }
    }

    fn configure(&mut self, config_json: String) -> String {
        let mut config: Config = match serde_json::from_str(&config_json) {
            Ok(c) => c,
            Err(e) => return err(format!("bad config: {e}")),
        };
        if let Err(e) = config.address_network().and(config.account_id()).and(config.oracle.check()) {
            return err(e);
        }
        // A config that does not mention the oracle leaves it as it is.
        let names_oracle = serde_json::from_str::<Value>(&config_json).is_ok_and(|v| v.get("oracle").is_some());
        if !names_oracle {
            config.oracle = self.config.oracle.clone();
        }
        if let Err(e) = self.keep_config(config) {
            return err(e);
        }
        reply(Ok(self.ensure_check()))
    }

    fn get_config(&mut self) -> String {
        reply(Ok(&self.config))
    }

    fn verification(&mut self) -> String {
        let run = || -> Result<Value> {
            let program = self.ensure_check();
            let (attestation, error) = match attestation_check() {
                Ok(v) => (v, None),
                Err(e) => (Value::Null, Some(e)),
            };
            let markets =
                if self.config.program_id.is_empty() { Vec::new() } else { self.market_checks(&attestation)? };
            let mut v = json!({ "program": program, "attestation": attestation, "markets": markets });
            if let Some(e) = error {
                v["attestationError"] = Value::String(e);
            }
            Ok(v)
        };
        reply_value(run())
    }

    fn wallet_support(&mut self) -> String {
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

    fn wallet_automation(&mut self) -> String {
        let status = match automation_status() {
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

    fn reserve_message(&mut self, market: u64) -> String {
        reply(self.zxmr(None).reserve_text(market))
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
        let run = || -> Result<Value> {
            let json = self.json(&self.zxmr(None).records()?)?;
            // What the view shows is what the curator's calls work on.
            if let (Ok(records), Ok(mut slot)) = (curate::model::Records::from_json(&json), self.curate_records.lock())
            {
                *slot = Some(Arc::new(records));
            }
            Ok(json)
        };
        reply_value(run())
    }

    fn token(&mut self, market: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::hash(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            self.zxmr(None).token(market, holder)
        };
        self.view_reply(run())
    }

    fn deploy_status(&mut self) -> String {
        reply_value(self.deploy_status_json())
    }

    fn deploy(&mut self, program: String, path: String) -> String {
        reply_value(self.start_deploy(&program, &path))
    }

    fn initialize(&mut self, token: String, ata: String) -> String {
        let run = || {
            let from = |given: &str, program: Program| -> Result<[u8; 32]> {
                match opt(given) {
                    Some(h) => crate::hash(h).map_err(|e| format!("{}: {e}", program.name())),
                    None => self
                        .deploys
                        .lock()
                        .map_err(|e| e.to_string())
                        .map(|d| deploy::account_of(&d.records, program))?
                        .ok_or_else(|| format!("no {} program is deployed here: give its id", program.name())),
                }
            };
            let tokens = TokenPrograms { token: from(&token, Program::Token)?, ata: from(&ata, Program::Ata)? };
            self.zxmr(None).initialize(tokens)
        };
        reply(run())
    }

    fn create_token(&mut self, market: u64) -> String {
        reply_value(self.zxmr(None).create_token(market))
    }

    fn collateral(&mut self, market: u64, index: u64, holder: String) -> String {
        let run = || {
            let holder = opt(&holder).map(|h| crate::hash(h).map_err(|e| format!("holder: {e}"))).transpose()?;
            let index = u16::try_from(index).map_err(|_| format!("no collateral {index}"))?;
            self.zxmr(None).collateral(market, index, holder)
        };
        self.view_reply(run())
    }

    fn oracle_status(&mut self) -> String {
        self.view_reply(self.zxmr(None).oracle_status())
    }

    fn headers_view(&mut self, env_json: String) -> String {
        let mut run = || -> Result<Value> {
            let env = parse_json(&env_json)?;
            if !self.headers_worker {
                self.headers_worker = true;
                spawn_headers(Arc::clone(&self.headers));
            }
            self.headers.lock().map_err(|e| e.to_string())?.view(&env, now_ms())
        };
        reply_value(run())
    }

    fn headers_times(&mut self, now: u64, items_json: String) -> String {
        reply_value(parse_json(&items_json).and_then(|i| crate::headers::times(now, &i)))
    }

    fn headers_push_text(&mut self, env_json: String) -> String {
        reply_value(parse_json(&env_json).and_then(|e| crate::headers::push_text(&e)))
    }

    fn headers_answers(&mut self, env_json: String) -> String {
        reply_value(parse_json(&env_json).and_then(|e| crate::answers::view(&e)))
    }

    fn forge_status(&mut self) -> String {
        ok(crate::forge::status(&ChainClient, &LezClient { refuse: None }, &self.config))
    }

    fn forge_header(&mut self) -> String {
        reply_value(crate::forge::forge(&ChainClient, &LezClient { refuse: None }, &self.config))
    }

    fn feed_create(&mut self, quote: String) -> String {
        let run = || self.zxmr(None).feed_create(crate::oracle::parse_asset(&quote)?);
        self.view_reply(run())
    }

    fn feed_post(&mut self, feed: String, price: String) -> String {
        let run = || {
            let feed = crate::hash(&feed).map_err(|e| format!("feed: {e}"))?;
            let price: u128 = price.trim().parse().map_err(|e| format!("price: {e}"))?;
            self.zxmr(None).feed_post(&feed, price)
        };
        self.view_reply(run())
    }

    fn oracle_keep_fresh(&mut self, feed: String, price: String) -> String {
        let price = opt(price.trim()).map(|p| p.parse::<u128>().map_err(|e| format!("price: {e}"))).transpose();
        let r = price.and_then(|price| self.oracle_keep(&feed, true, price));
        self.view_reply(r)
    }

    fn oracle_stop_keeping(&mut self, feed: String) -> String {
        let r = self.oracle_keep(&feed, false, None);
        self.view_reply(r)
    }

    fn token_info(&mut self, token: String) -> String {
        let run = || self.zxmr(None).token_info(crate::oracle::parse_asset(&token)?);
        self.view_reply(run())
    }

    fn feed_check(&mut self, feed: String, token: String) -> String {
        let run = || {
            let feed = crate::hash(&feed).map_err(|e| format!("feed: {e}"))?;
            self.zxmr(None).feed_check(&feed, &crate::oracle::parse_asset(&token)?)
        };
        self.view_reply(run())
    }

    fn curate_meta(&mut self) -> String {
        ok(curate::meta())
    }

    fn curate_view(&mut self, market: u64, env_json: String) -> String {
        let run = || -> Result<Value> {
            let env = curate::model::Env::from_json(&env_json)?;
            let records = self.curate_records()?;
            curate::view(&records, market, &env)
        };
        reply_value(run())
    }

    fn curate_plan(&mut self, action: String, market: u64, args_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let args: Value = if args_json.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&args_json).map_err(|e| format!("args: {e}"))?
            };
            let env = curate::model::Env::from_json(&env_json)?;
            let records = self.curate_records()?;
            Ok(curate::plan(&records, &action, market, &args, &env))
        };
        reply_value(run())
    }

    fn curate_wizard(&mut self, request_json: String, env_json: String) -> String {
        let run = || -> Result<Value> {
            let request: Value = serde_json::from_str(&request_json).map_err(|e| format!("request: {e}"))?;
            curate::wizard(&request, &curate::model::Env::from_json(&env_json)?)
        };
        reply_value(run())
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<ZxmrModuleImpl>();
}
