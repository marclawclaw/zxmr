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
//! transactions' inclusion evidence, from its node), `phi_monero_wallet_core_module`
//! (marclawclaw's fork, which adds the transaction key, received outputs,
//! signed key images and spend-key signatures) and `lez_core`. Checkpoints,
//! relaying and attestation reads are `monero_attestation_module`'s own calls. The wallet's sensitive calls
//! take its password, which a method passes as `wallet_password`. With none
//! given, the wallet calls go to `phi_monero_wallet_backend`'s automation (its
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use zxmr_core::monero::Hash;

use crate::{
    forge::{NodeBlock, RelaySetup},
    headers_store::{self, Source},
    inclusion::{self, wait_until, Wall, Watch, PACE},
    private::{self, PrivateSend},
    service::{err, now_ms, ok, reply_value, Backends, Service},
    spending::FeeState,
    unsent::Unsent,
    wallet::{self, Backend, BackendWallet, BACKEND_MODULE, THIS_MODULE},
    Chain, Evidence, Lez, ReceivedOutput, Result, Wallet,
};

/// The module runs its calls concurrently (`"concurrency": "multi"` in
/// `metadata.json`): every method takes `&self` and the state is behind the
/// service's short locks (`service.rs`). No call blocks another.
pub trait ZxmrModule: Send + Sync + 'static {
    /// Store the module's config: `{ network, programId, stateAccount,
    /// account, expectedImageId, allowMutable, timeZone }` (timeZone: "" for the machine's own, `UTC`, or an
    /// IANA name; refused if it is none; the answer of `get_config` adds `localTimeZone`) (network
    /// `mainnet`|`stagenet`|`testnet`|`regtest`; the rest hex;
    /// `expectedImageId`: the zXMR program's image id for a devnet's own
    /// build, empty for the reviewed build this module ships with;
    /// `allowMutable`: accept a mutable program, for a devnet).
    /// `monero_attestation_module` has its own: its node's network, and the
    /// attestation it relays to. The result is the program check, as
    /// `verification().program` gives it.
    fn configure(&self, config_json: String) -> String;
    /// The stored config.
    fn get_config(&self) -> String;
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
    fn verification(&self) -> String;
    /// Which wallet calls the wallet module offers (all, from marclawclaw's
    /// fork 0.0.1), and whether they can go through `phi_monero_wallet_backend`'s
    /// automation.
    fn wallet_support(&self) -> String;
    /// The reserve wallet's automation in `phi_monero_wallet_backend`
    /// (marclawclaw's fork, branch `automation`; testnet only):
    /// `{ available, module, grants, expired, wallet, error, expiry }`. `available`: the
    /// backend answers `automation_status`; `grants`: this module's, each
    /// `{ wallet, module, scope, grantedAt, expiresAt, hot, open, until }` (`until`: its end in words, in
    /// the time zone of Settings); `expired`: this module's grants that ended, `{ wallet, module, scope, grantedAt, expiresAt }`
    /// (none from a backend that does not list them); `expiry`: what the app's banner says
    /// (`wallet::expiry`: `{ state, wallet, expiresAt, when, title, text, kicker, canRenew, reason }`);
    /// `wallet`: the one its duties use now (the granted wallet that is
    /// open), or null with `error` saying why. Without automation, the
    /// duties need the wallet password. Grants are made and revoked in the
    /// Monero wallet app, never here.
    fn wallet_automation(&self) -> String;

    /// **Jobs.** A call that sends to LEZ or builds a proof takes long: it
    /// waits for the wallet, the Monero node and LEZ's blocks. Those calls
    /// (`submit`, `register_vault`, `prove_deposit`, `register_deposit_key_image`,
    /// `register_handover_key_image`, `justify_spend`, `report_spend`,
    /// `initialize`, `create_token`, `feed_create`, `feed_post`, `forge_header`)
    /// answer at once with the job, `{ job (its number), kind, label, state
    /// (queued|running|done|failed), text (a sentence for the person), step,
    /// ahead (jobs before it), queuedAt, startedAt, finishedAt, elapsedMs,
    /// result, error }`, after checking what can be checked without
    /// asking anyone (arguments that do not parse fail at once, as an
    /// `{ ok: false }` reply). `job_status(job)` reads it: while it runs,
    /// `text` and `step` say what it waits for; once `state` is `done`,
    /// `result` is what the call returned when it was a blocking one;
    /// `failed` has the `error`. Jobs run one after the other, in the order
    /// asked, because they sign as the same account. A job is kept until
    /// 64 later ones have ended; one asked after the module restarted is
    /// unknown. No other call waits for a job.
    fn job_status(&self, job: u64) -> String;

    /// The text a reserve wallet signs (wallet RPC `sign`, spend key) to open
    /// a vault in `market` for the configured account.
    fn reserve_message(&self, market: u64) -> String;
    /// How `OpenMarket` names attestation program `program` (hex), as JSON
    /// for its `attestation` field: the program, the hash of its published
    /// config, `image_id` (hex, as its deployer published it: verify it) and
    /// an optional `exposure_cap` (decimal, or empty for none).
    fn attestation_choice(&self, program: String, image_id: String, exposure_cap: String) -> String;

    /// Open a vault with reserve address `reserve`, one of the wallet
    /// module's addresses: it signs `reserve_message(market)` with that
    /// address's spend key, unlocked with `wallet_password`. `collateral` is
    /// decimal; `terms_json` is `{ bond_bps, operator_fee_bps }`. A job; its
    /// result is what `submit` returns.
    fn register_vault(
        &self,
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
    /// unlocked with `wallet_password`. A job; its result is what `submit`
    /// returns.
    fn prove_deposit(
        &self,
        deposit: u64,
        txid: String,
        reserve: String,
        tx_key: String,
        wallet_password: String,
    ) -> String;
    /// Register the key image of a deposit's output, signed by the reserve
    /// wallet (the wallet module, unlocked with `wallet_password`). A job.
    fn register_deposit_key_image(&self, deposit: u64, wallet_password: String) -> String;
    /// Register the key image of a handover's output, signed by the
    /// acceptor's reserve wallet (the wallet module, unlocked with `wallet_password`).
    /// A job.
    fn register_handover_key_image(&self, handover: u64, wallet_password: String) -> String;
    /// Justify a spend of `vault`'s reserve. `payments_json` lists what it
    /// paid, `[{ "redemption": id } | { "handover": id }]`; every other output
    /// is change, proven with the reserve's view key and registered with its
    /// signed key image. The payments are proven with the transaction key,
    /// `tx_key` or, if empty, the wallet's. The wallet module, the reserve
    /// wallet, is unlocked with `wallet_password`. A job (one transaction
    /// for each step; `stage` says which); its result is the list of what
    /// each returned.
    fn justify_spend(
        &self,
        vault: u64,
        txid: String,
        payments_json: String,
        tx_key: String,
        wallet_password: String,
    ) -> String;
    /// Report a spend of `vault`'s registered outputs. A job.
    fn report_spend(&self, vault: u64, txid: String) -> String;

    /// Submit any instruction, as JSON (`{ "op": "request_deposit", … }`);
    /// the job's result is what the program returns. Bytes may be hex and a
    /// Monero address its string, as records are written. A job.
    fn submit(&self, instruction_json: String) -> String;
    /// An instruction's borsh encoding, as hex.
    fn encode(&self, instruction_json: String) -> String;
    /// The program's root, read from LEZ: the bridge's globals.
    fn state(&self) -> String;
    /// One of the program's records, read from LEZ: `kind` is `market`,
    /// `vault`, `deposit`, `redemption` or `handover`; null if absent. A
    /// market's collateral specs carry `asset`: `{ "kind": "native" }` for
    /// LEZ's native token, `{ "kind": "token", "definition": … }` for a token.
    fn get(&self, kind: String, id: u64) -> String;
    /// Every record of `kind` (as `get` names it), in id order: one LEZ read
    /// per id the bridge gave out.
    fn list(&self, kind: String) -> String;
    /// Every record of every kind: `{ market: […], vault: […], deposit: […],
    /// redemption: […], handover: […] }`, each in id order.
    fn records(&self) -> String;
    /// Market `market`'s zXMR token: `{ market, name, definition (the token
    /// id), tokenProgram, ataProgram, supply, holder, holding, holdingExists,
    /// balance }`, for `holder` (hex) or, if empty, the depositor's account; with none chosen
    /// `holder`, `holding` and `balance` are null.
    fn token(&self, market: u64, holder: String) -> String;
    /// What the LEZ wallet's private accounts hold of each market's zXMR in their own state, as the wallet last saw
    /// it: `[{ market, account, balance }]`, none that is empty.
    fn private_holdings(&self) -> String;
    /// What sending a market's zXMR would do (`sends.rs`). `request_json` is `{ market, from, fromLabel, to, toLabel,
    /// toVia ("wallet" | "typed"), amount }`: `to` an address, `amount` in zXMR as typed, `from` read only by
    /// `send_zxmr`. Answer: `{ reason, from, to, toText, toError, amount, max, review, source, privacy, creates }`:
    /// `reason` why it cannot be sent now ("" when it can), `from` and `to` hex, `amount` in piconero, `max` the whole
    /// balance as typed, and the rest the sentences to show. `env_json` is the context the pages' questions carry and
    /// is not read.
    fn send_plan(&self, request_json: String, env_json: String) -> String;
    /// Send it, as the depositor's account. A job. `request_json` is `send_plan`'s, with the plan's `from`: refused if
    /// the account is another by then. A recipient that never held the token gets its holding account first, in a
    /// transaction of its own.
    fn send_zxmr(&self, request_json: String) -> String;
    /// The sends the depositor's account made from this node, newest first: `[{ id, market, outcome ("sending" | "sent"
    /// | "failed" | "unknown"), title, detail, when }]`. Kept in `sends.json`.
    fn sends(&self) -> String;
    /// Collateral `index` of market `market`: `{ market, index, asset
    /// ({ kind: "native" } or { kind: "token", definition }), holder,
    /// holding (a token's associated holding; null for the native token),
    /// balance, escrow (the market's), escrowBalance }`, for `holder` (hex)
    /// or, if empty, the configured account. The native token's balances
    /// are `lez_core`'s `get_balance`.
    fn collateral(&self, market: u64, index: u64, holder: String) -> String;

    /// The price feeds (`oracle.rs`): every feed of the price-feed program
    /// (`feedProgram`, else the one deployed here): `{ program, account, now,
    /// auto, refreshSecs, xmrAssetId, feeds: [{ account, program, base,
    /// baseIsXmr, quote, asset ({ kind: "native" } or { kind: "token",
    /// definition }), source (its poster), mine (the configured account
    /// posts it), kind ("manual", or "standard" for another program's price
    /// account that a market names), price (the quote's base units per XMR),
    /// priceQ64, timestamp, ageMs, maxPriceAgeMs, state
    /// (fresh|stale|no_price), usedBy: [{ market, collateral, retired }],
    /// configuredPrice, keepFresh, refreshAfterMs }] }`, times in
    /// milliseconds. **The manual feed is testnet only**: its prices are
    /// typed in by its poster, not taken from a market.
    fn oracle_status(&self) -> String;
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
    /// `headers_times(now, items)`: `[{ at, tense: past | future | moment }]` as
    /// texts, a time that has happened never "in". `headers_push_text(env)`:
    /// what the push button and the lines under it say.
    fn headers_view(&self, env_json: String) -> String;
    fn headers_times(&self, now: u64, items_json: String) -> String;
    fn headers_push_text(&self, env_json: String) -> String;
    /// Answering disputes (`answers.rs`), pure like the rest of
    /// `headers_*`: `headers_answers(env)` is what Relay says about who
    /// answers the disputes of the account's headers and challenges
    /// (`monero_attestation_module`'s `autoDefend`, `awaiting`): the Respond
    /// buttons' words, the line that tells the person an answer is due, the
    /// toggle's confirmation and every sentence that depends on it.
    fn headers_answers(&self, env_json: String) -> String;
    /// Relay · Headers' "Push a false header" (`forge.rs`), for playing with
    /// the fraud-proof protocol on a devnet or testnet. `forge_status()`: a
    /// read, `{ hidden (mainnet: the page shows nothing), available, code,
    /// reason, action, height, tip, funder, balance, stake, fees, cost,
    /// challengeWindowMs, responseWindowMs, challengerBond, confirm: { title,
    /// lines, button } }`. `forge_header()`: pushes the false header from a
    /// new throwaway relayer account that the configured account funds (never
    /// the person's own relayer account), refused on mainnet and on an
    /// attestation that is not `FraudProof`; returns `{ forger, height,
    /// claim, windowEndsAt, funded, text, … }`. A job (it takes about a
    /// minute); its result is that.
    fn forge_status(&self) -> String;
    fn forge_header(&self) -> String;
    /// **Testnet only.** Create the configured account's feed of XMR in
    /// `quote` (`native` for LEZ's native token, else a token definition,
    /// hex) on the price-feed program, with no price yet. A job; its result is
    /// the feed, as `oracle_status` lists it.
    fn feed_create(&self, quote: String) -> String;
    /// **Testnet only.** Post `price` (a decimal string: base units of the
    /// feed's quote token per XMR) to the feed `feed` (hex), whose poster
    /// must be the configured account. A job; its result is `{ feed, price }`.
    fn feed_post(&self, feed: String, price: String) -> String;
    /// **Testnet only.** Keep the feed `feed` fresh: the module posts `price`
    /// (a decimal string; empty for the one configured, else the one on LEZ)
    /// again before it goes stale, and saves it in the config's `oracle`.
    /// Turns `oracle.auto` on. Returns `oracle_status()`. The module signs by
    /// itself while it is on, as a hot account does.
    fn oracle_keep_fresh(&self, feed: String, price: String) -> String;
    /// **Testnet only.** Stop keeping the feed `feed` fresh: forget its price
    /// in the config's `oracle`; the last one turns `oracle.auto` off.
    /// Returns `oracle_status()`.
    fn oracle_stop_keeping(&self, feed: String) -> String;
    /// A person is waiting for LEZ's wallet (choosing an account, say): the
    /// module posts no price on its own for `ms` milliseconds, at most 30,000,
    /// so that `lez_core` is free for them; 0 ends it now. Call it again while the person waits. `{ asideMs }`.
    fn step_aside(&self, ms: u64) -> String;
    /// What the token `token` is (`native`, or a token definition, hex):
    /// `{ id, asset, exists, name, decimals (9 for the native token; null
    /// for a token, whose definition has none), totalSupply, authority, error
    /// }`. `exists` is false, with `error` saying why, when the account holds
    /// no token definition. Names are display only: tokens are told apart by
    /// id.
    fn token_info(&self, token: String) -> String;
    /// Whether the feed `feed` can price the collateral `token` (`native`
    /// or a definition, hex) in a market: `{ ok, code (ok | no_feed_program
    /// | not_found | not_a_price_account | not_xmr | wrong_quote), reason,
    /// feed }`, compared by asset id. `feed` is the account (hex) of the
    /// price-feed program, or `<account>:<program>` (hex) for a price account
    /// of any program in LEZ's standard shape, a `twap_oracle`'s for one. A
    /// missing or stale price is shown in `feed`, not refused.
    fn feed_check(&self, feed: String, token: String) -> String;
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
    fn deploy_status(&self) -> String;
    /// Deploy `program` (`zxmr`, `attestation`, `token`, `ata` or `feed`) from the
    /// RISC Zero program binary at `path` (a file on this machine), immutable,
    /// paid by the configured account: the module makes the program's accounts
    /// with `lez_core` and uploads in the background, one transaction a
    /// 96 KiB segment and one for the header; `deploy_status` shows it
    /// `deploying`, then `deployed` with the program's id. Refused while
    /// another upload runs and for a program that is deployed. A deploy that
    /// stopped (`failed`, `interrupted`) is made again with new accounts.
    /// Returns `{ program, header, segments }`: the accounts are made before it
    /// answers (local to the wallet), the upload is the background's.
    fn deploy(&self, program: String, path: String) -> String;
    /// What `deploy` of the binary at `path` sends, to say before it is confirmed: `{ segments, transactions,
    /// text }`. Sends nothing; for the app only, as it reads the file it is given.
    fn deploy_plan(&self, path: String) -> String;
    /// Start the configured bridge, once: the configured account becomes its
    /// admin. `token` and `ata` (hex) name the token programs it calls; empty
    /// takes the ones this module deployed. Refused until the program passes
    /// its check, as every send is. A job; its result is null.
    fn initialize(&self, token: String, ata: String) -> String;
    /// Create market `market`'s zXMR token, before the market is opened. A
    /// job; its result is `{ market, definition, holding, tokenProgram }`.
    fn create_token(&self, market: u64) -> String;

    /// The curator's logic (`curate/`), which the view only shows: the labels,
    /// help and kinds of a market's parameters (`params`: `[{ group, items:
    /// [{ key, label, kind, unit?, suffix, help, default, doc }] }]`), the
    /// wizard's constants (`wizardSteps`, `wizardStepDefs`, `networks`,
    /// `wizardRatios`, `wizardParams`) and `maxCollaterals`, for the network the
    /// module is set to (the form starts from that network's values, a time
    /// typed in the unit of its value: minutes under an hour).
    fn curate_meta(&self) -> String;
    /// One market's derived state for the curator's pages, from the records
    /// last read (`records`): parameter texts, pending changes in words,
    /// health, operators, applicants, each active vault's next duty and which
    /// duties are open, activity, fees earned. `env_json` is `{ now, names,
    /// meta, oracle }` (the program's clock in ms, account names, tokens'
    /// symbols and decimals by id, `oracle_status`'s answer). Shapes:
    /// `curate/view.rs`.
    fn curate_view(&self, market: u64, env_json: String) -> String;
    /// A curator's instruction built from `args_json`, or why not:
    /// `{ instruction (exactly what `submit` takes), pretty, mode (now |
    /// timelock), title, summary, effect, caveats, createToken? }` or `{
    /// error, field? }`. `action`: `param` `{key,text}`, `approve`
    /// `{operator}`, `remove` `{operator}`,
    /// `add_stake` `{amount}`, `unstake` `{amount}`, `retire` `{index}`,
    /// `list` `{token,feed,secure,liquidation}`, `feed` `{index,feed}`,
    /// `cancel` `{id}`, `execute` `{id}`, `flag` `{vault}`, `liquidate`
    /// `{vault}`, `liquidate_exited` `{vault}`. Amounts are text as typed. Built
    /// from the records last read; nothing is sent.
    fn curate_plan(&self, action: String, market: u64, args_json: String, env_json: String) -> String;
    /// The Open a market wizard's rules on a draft: each step's problems, what
    /// the draft comes to in words and, when asked and the draft is complete,
    /// the OpenMarket plan. Request and answer: `curate/wizard.rs`.
    fn curate_wizard(&self, request_json: String, env_json: String) -> String;

    /// The operator's logic (`operate.rs`), which the Operate pages only show,
    /// from the records last read: for each market what it asks (the least
    /// collateral a vault registers with, for each token) and where the
    /// account stands, for each of its vaults whether it waits for the
    /// curator's approval, has it proposed or is approved, and whether it may
    /// close at once, and whether the amount typed may be registered. `env_json`
    /// as for `curate_view`. Request and answer: `operate.rs`.
    fn operate_view(&self, request_json: String, env_json: String) -> String;
    /// The Use pages' logic for a holder of a market's zXMR (`exits.rs`), from the records last read:
    /// `{ liquidations: { "<vault>": { vault, market, issued, line, payouts, redeem: { text, reason, open } } } }`,
    /// the liquidated vaults with zXMR left to redeem from, each with when payouts start (`payouts.text`) and, when
    /// redeeming is not open yet, why (`redeem.reason`). `request_json` is `{}`; `env_json` as for `curate_view`.
    fn use_view(&self, request_json: String, env_json: String) -> String;
    /// The whole bridge at a glance (`overview.rs`), from the records last read, over every market, vault and
    /// operator: zXMR minted, burned and in circulation with its history in the order of the requests, the
    /// collateral in XMR against what the vaults owe, the operators that came and went, how deposits and
    /// redemptions ended, and a row a market. Every sentence is the page's. `env_json` as for `curate_view`; no
    /// account is read. Answer: `overview.rs`.
    fn overview(&self, env_json: String) -> String;
    /// The id a text names (`address.rs`): LEZ's base58 text of an account or program id, or 64 hexadecimal digits
    /// (an older config): `{ text, ok, hex, address, short, error }`. A pure function: nothing is read. `env_json`
    /// is the context the pages' questions carry and is not read.
    fn address_of(&self, text: String, env_json: String) -> String;
    /// What sends cost at LEZ's fees now (`spending.rs`), before they are confirmed: `request_json` is
    /// `{ items: [{ spend, count }] }`, `spend` a name of `spending::Spend` ("claim_header", or a bridge
    /// instruction's `op`). Answer: `{ fee, amount, text }`: `fee` in base units of LGO, `amount` the same for
    /// reading, `text` the sentence to show; `fee` and `amount` null when LEZ's fees could not be read.
    fn spend_estimate(&self, request_json: String) -> String;
    /// Finalize the relayer account's own headers whose challenge window has run, oldest first and up to 60 at
    /// once (`finalize.rs`): for a relayer who pushes by hand, as automatic pushing does it itself. A job; its
    /// result: `{ headers, text }`. Refused while automatic pushing is on or a push runs.
    fn finalize_headers(&self) -> String;
    /// What `finalize_headers` would do now: `{ pending, ready, transactions, spend, button, reason, nextAt }`:
    /// `pending` the account's claims not final yet, `ready` the headers it would finalize, `spend` the items for
    /// `spend_estimate`, `button` its label, `reason` why there is nothing to finalize yet and `nextAt` when there
    /// will be (wall clock, milliseconds), or null.
    fn finalize_ready(&self) -> String;

    /// **The account of each role.** `role_accounts()`: what each of `curator`,
    /// `operator`, `oracle` and `user` acts as, `{ "<role>": { account (hex,
    /// "" for none), source ("chosen" | "none") } }`. `none`: the role never
    /// chose one and its actions wait for a choice, whatever the config's old
    /// single `account` holds (it is no role's account). The relayer's account is
    /// `monero_attestation_module`'s own. `account_change(role, account)`
    /// says what choosing `account` for `role` (or `relayer`) would do, before
    /// it happens: `{ role, from, to, ok, refusal, warnings }`; `refusal` says
    /// why not (an oracle account whose feeds the node keeps fresh, a relayer
    /// with a stake, pending headers, a running push or an automation, a
    /// transaction being sent, an account that cannot sign: a program's, or one
    /// the LEZ wallet has no key for), `warnings` what stays behind with the old
    /// account. `choose_account(role, account, shown)` makes the change when it is
    /// allowed (and, when it has `warnings`, only when `shown`, the warnings the person saw as a JSON array of sentences, is the same as now: else it is refused with the new ones) and answers `{ change, roles }`, else with `refusal` as its
    /// error; for `relayer` it sets `monero_attestation_module`'s `account`
    /// through its `configure`, the rest of its config kept.
    /// `unusable_accounts(accounts_json)` says which of a JSON array of ids (hex)
    /// cannot sign as any role, `{ "<id>": why }`, for a list to choose from.
    fn role_accounts(&self) -> String;
    fn unusable_accounts(&self, accounts_json: String) -> String;
    fn account_change(&self, role: String, account: String) -> String;
    fn choose_account(&self, role: String, account: String, shown: String) -> String;

    fn on_context_ready(&self, _ctx: &RustModuleContext) {}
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
            account: config["account"].as_str().unwrap_or("").to_owned(),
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

/// How long `phi_monero_wallet_backend` may take for a duty call (one engine
/// call), and to say whether it has automation at all: a core without the
/// backend should not hold a proof up for long.
const BACKEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const BACKEND_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// `phi_monero_wallet_backend`, called by name. This module does not list it as a
/// dependency (module/README.md, "Automation": the backend's fork is in no
/// catalogue yet), so a core without it loads this module as before, and the
/// wallet calls go to `phi_monero_wallet_core_module` with the password.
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

/// `phi_monero_wallet_backend.automation_status()`, if it has automation.
fn automation_status() -> Result<wallet::Automation> {
    let r = BackendClient { timeout: BACKEND_PROBE_TIMEOUT }.call("automation_status", &[])?;
    wallet::parse_automation(&wallet::backend_reply("automation_status", r)?)
}

/// Where the wallet calls go, chosen at the first one.
enum Chosen {
    /// `phi_monero_wallet_core_module`, with the password if one was given.
    Core,
    /// `phi_monero_wallet_backend`'s automation, on the wallet granted to this
    /// module that is open.
    Backend(BackendWallet<BackendClient>),
}

/// The wallet: `phi_monero_wallet_core_module` (marclawclaw's fork) when the
/// caller gave the password; otherwise `phi_monero_wallet_backend`'s automation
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
                wallet: wallet::duty_wallet(&grants.grants, THIS_MODULE)?,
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
    unwrap_ok(&r.map_err(|e| format!("phi_monero_wallet_core_module: {e}"))?.to_string())
        .map_err(|e| format!("phi_monero_wallet_core_module: {e}"))
}

impl Wallet for WalletClient {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.tx_key(txid);
        }
        let password = self.password("the transaction key")?;
        wallet::parse_tx_key(&wallet_reply(modules().phi_monero_wallet_core_module.reveal_tx_key(password, txid))?)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.received_outputs();
        }
        wallet::parse_received_outputs(&wallet_reply(modules().phi_monero_wallet_core_module.received_outputs())?)
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.signed_key_images();
        }
        let password = self.password("the signed key images")?;
        let r = modules().phi_monero_wallet_core_module.export_signed_key_images(password, true);
        wallet::parse_signed_key_images(&wallet_reply(r)?)
    }

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.sign_with_spend_key(address, message);
        }
        let password = self.password("a spend-key signature")?;
        let r = modules().phi_monero_wallet_core_module.sign_message(password, message, address);
        wallet::parse_signature(&wallet_reply(r)?)
    }

    fn view_secret(&self) -> Result<Hash> {
        if let Chosen::Backend(b) = self.chosen()? {
            return b.view_secret();
        }
        let password = self.password("the view key")?;
        let r = wallet_reply(modules().phi_monero_wallet_core_module.reveal_view_key(password))?;
        crate::hash(r["viewKey"].as_str().ok_or("no viewKey")?)
    }
}

/// How long `lez_core` may take to simulate and send a transaction, or to
/// see it in a block.
const LEZ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// How long `lez_core` may take to answer a read (an account, a balance, a
/// transaction), and to make an account or save its wallet. Every call to
/// `lez_core` here asks for its own limit: the protocol's default (20 s) is
/// not relied on, and a call that gets no answer is an error, never a wait.
const LEZ_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);
const LEZ_WALLET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// How long `lez_core` may take to upload a whole program: its segments one
/// by one, each waited for.
const UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3600);

/// How long `lez_core` may take to prove a transaction and send it: as long as the bridge accepts what is proven
/// (`MAX_PROVING_SKEW`, an hour from the time the message names).
const PROVING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3600);

/// How long `lez_core` may take to read the blocks since it last did, for what private accounts hold.
const SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Have the wallet read LEZ up to its last block: what it knows of its private accounts is only what it read.
fn sync_wallet() -> Result<()> {
    let lez = &modules().lez_core;
    let failed = |e| format!("lez_core: {e}");
    let last = lez.get_current_block_height_with_timeout(LEZ_READ_TIMEOUT).map_err(failed)?;
    if last <= 0 {
        return Err("LEZ gave no last block: is the LEZ wallet unlocked and its network reachable?".into());
    }
    match lez.sync_to_block_with_timeout(last, SYNC_TIMEOUT).map_err(failed)? {
        0 => Ok(()),
        code => Err(format!("the LEZ wallet could not read LEZ up to block {last} (error {code})")),
    }
}

/// `lez_core`. Whether a send is allowed and whether LEZ may be read are the
/// service's (`service::Guarded`).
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
        // The signers' nonces before the send: a higher one says the
        // transaction is in a block (`inclusion`).
        let watch = Watch::before(signing(&accounts, &signers), |id| self.account(id))
            .map_err(|e| Unsent::unread(&e).to_string())?;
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
        landed(&r, &watch, |id| self.account(id))
    }

    fn send_private(&self, tx: &PrivateSend) -> Result<Value> {
        // A state the wallet has not seen change would be spent twice, and LEZ refuse the proof after minutes.
        sync_wallet()?;
        let others = &tx.dependencies;
        let r = modules()
            .lez_core
            .send_generic_private_transaction_with_accounts_with_timeout(
                &tx.accounts(),
                tx.root,
                &tx.message,
                &tx.program.binary,
                &private::disclosed(&tx.program.program),
                &others.iter().map(|g| g.binary.clone()).collect::<Vec<_>>(),
                &others.iter().map(|g| private::disclosed(&g.program)).collect::<Vec<_>>(),
                &tx.programs(),
                "",
                false,
                PROVING_TIMEOUT,
            )
            .map_err(|e| format!("lez_core: {e}"))?;
        // No public account signs it, so no nonce says that it landed: `lez_core` waits for the block itself.
        let none = Watch::before(std::iter::empty::<&str>(), |id| self.account(id))?;
        let sent = landed(&r, &none, |id| self.account(id))?;
        // What the account holds now. The transaction is in a block whether or not this works, and the next send
        // reads it again.
        if let Err(e) = sync_wallet().and_then(|()| self.persist()) {
            eprintln!("zxmr_module: after a private transaction: {e}");
        }
        Ok(sent)
    }

    fn private_accounts(&self) -> Result<Vec<String>> {
        let rows =
            modules().lez_core.list_accounts_with_timeout(LEZ_WALLET_TIMEOUT).map_err(|e| format!("lez_core: {e}"))?;
        Ok(private::listed(&rows))
    }

    fn private_account(&self, id: &str) -> Result<Value> {
        let r = modules()
            .lez_core
            .get_account_private_with_timeout(id, LEZ_READ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        if r.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&r).map_err(|e| e.to_string())
    }

    fn private_balance(&self, id: &str) -> Result<u128> {
        let r = modules()
            .lez_core
            .get_balance_with_timeout(id, false, LEZ_READ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        r.trim().parse().map_err(|_| "the LEZ wallet gave no balance for its private account".to_owned())
    }

    fn revert_reason(
        &self,
        accounts: &[String],
        root: u64,
        signers: &[bool],
        message: &[u8],
        actor_programs: &[String],
    ) -> Option<String> {
        // `dry_run`: simulated, not sent, and the report carries the reason that a refused send only logs.
        let r = modules()
            .lez_core
            .send_generic_public_transaction_with_timeout(
                accounts,
                root,
                signers,
                message,
                "",
                actor_programs,
                "",
                true,
                LEZ_READ_TIMEOUT,
            )
            .ok()?;
        let report: Value = serde_json::from_str(&r).ok()?;
        report["dry_run"]["revert_reason"].as_str().map(str::to_owned)
    }

    fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
        // The wallet's own native transfer: it knows `to` may be a new
        // account of its own and attaches what admits it. `from` signs.
        let watch = Watch::before([from], |id| self.account(id)).map_err(|e| Unsent::unread(&e).to_string())?;
        let r = modules()
            .lez_core
            .transfer_public_with_timeout(from, to, &hex::encode(amount.to_le_bytes()), "", false, LEZ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        landed(&r, &watch, |id| self.account(id))?;
        Ok(())
    }

    fn own_accounts(&self) -> Result<Vec<String>> {
        // The public accounts the wallet holds a key of; empty while no wallet is open.
        let rows =
            modules().lez_core.list_accounts_with_timeout(LEZ_WALLET_TIMEOUT).map_err(|e| format!("lez_core: {e}"))?;
        Ok(rows
            .iter()
            .filter(|r| r["is_public"].as_bool().unwrap_or(false))
            .filter_map(|r| r["account_id"].as_str())
            .map(str::to_ascii_lowercase)
            .collect())
    }

    fn holds_key(&self, id: &str) -> Result<bool> {
        // The public half of the key; empty when the wallet has none for `id`, and while no wallet is open.
        modules()
            .lez_core
            .get_public_account_initial_key_with_timeout(id, LEZ_READ_TIMEOUT)
            .map(|key| !key.is_empty())
            .map_err(|e| format!("lez_core: {e}"))
    }

    fn new_account(&self) -> Result<String> {
        let id = modules()
            .lez_core
            .create_account_public_with_timeout(LEZ_WALLET_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        // Empty when the wallet could not make one: none is open.
        if id.is_empty() {
            return Err("lez_core made no account: is the LEZ wallet unlocked?".into());
        }
        Ok(id)
    }

    fn persist(&self) -> Result<()> {
        match modules().lez_core.save_with_timeout(LEZ_WALLET_TIMEOUT).map_err(|e| format!("lez_core: {e}"))? {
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
                // The wallet waits for each segment and the header inside the
                // upload; this is a read of the header on LEZ, every `PACE`
                // from this thread, not a wait that holds `lez_core`.
                let header_on_lez =
                    wait_until(&Wall::start(), PACE, LEZ_TIMEOUT, || Ok(!self.account(header)?.is_null()))?;
                if header_on_lez {
                    Ok(())
                } else {
                    Err(format!("Sent, but the header's transaction {hash} was not included in a LEZ block in time"))
                }
            }
            _ => Err(format!("Refused by LEZ, nothing was deployed: {}", sent["error"].as_str().unwrap_or(&r))),
        }
    }

    fn account(&self, id: &str) -> Result<Value> {
        let r = modules()
            .lez_core
            .get_account_public_with_timeout(id, LEZ_READ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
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
        let r = modules()
            .lez_core
            .get_balance_with_timeout(id, true, LEZ_READ_TIMEOUT)
            .map_err(|e| format!("lez_core: {e}"))?;
        match r.trim() {
            "" => crate::native_balance_of(&self.account(id)?),
            b => b.parse().map_err(|e| format!("lez_core: balance {b:?}: {e}")),
        }
    }

    fn fee_state(&self) -> Result<FeeState> {
        let r =
            modules().lez_core.get_fee_state_with_timeout(LEZ_READ_TIMEOUT).map_err(|e| format!("lez_core: {e}"))?;
        FeeState::parse(&r)
    }
}

/// The accounts of a send that sign it.
fn signing<'a>(accounts: &'a [String], signers: &'a [bool]) -> impl Iterator<Item = &'a str> {
    accounts.iter().zip(signers).filter(|(_, signs)| **signs).map(|(a, _)| a.as_str())
}

/// What `lez_core` answers to a send (`{ success, tx_hash, error, … }`),
/// once the transaction is in a block and did not fail there, with the
/// block's id as `block_id` (the states: `jobs::included_text`). `watch`: the
/// signers' nonces before the send; `read` reads an account.
///
/// The block is waited for from here, with short reads every
/// [`inclusion::PACE`]: `lez_core`'s `poll_transaction_status` holds it, and
/// everything that asks it something, for the whole wait.
fn landed(r: &str, watch: &Watch, read: impl FnMut(&str) -> Result<Value>) -> Result<Value> {
    let lez = &modules().lez_core;
    crate::service::judge(
        r,
        |hash| {
            inclusion::included(
                watch,
                hash,
                read,
                |hash| {
                    lez.poll_transaction_status_with_timeout(hash, LEZ_TIMEOUT).map_err(|e| format!("lez_core: {e}"))
                },
                &Wall::start(),
                LEZ_TIMEOUT,
            )
        },
        |hash| lez.get_transaction_with_timeout(hash, LEZ_READ_TIMEOUT).map_err(|e| format!("lez_core: {e}")),
    )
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

/// How long `monero_attestation_module` may take to answer a read of what it
/// is set to and what it checked: a status asked for often must not wait for
/// a module that is busy (the headers it relays, a push).
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// `monero_attestation_module`'s `method`, called by name (a module built
/// before it has the call answers with an error).
fn attestation_call(method: &str) -> Result<Value> {
    let v = logos_rust_sdk::LogosModuleSDK::new()
        .plugin("monero_attestation_module")
        .call_json_with_timeout(method, &Value::Array(Vec::new()), PROBE_TIMEOUT)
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
fn spawn_headers(store: Arc<std::sync::Mutex<headers_store::Store>>) {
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

/// The calls' outside world, as the Logos modules.
struct Real;

impl Backends for Real {
    type C = ChainClient;
    type W = WalletClient;
    type L = LezClient;

    fn chain(&self) -> ChainClient {
        ChainClient
    }

    fn wallet(&self, password: Option<String>) -> WalletClient {
        WalletClient::new(password)
    }

    fn lez(&self) -> LezClient {
        LezClient
    }

    fn attestation_call(&self, method: &str) -> Result<Value> {
        attestation_call(method)
    }

    fn attestation_request(&self, method: &str, args: Value) -> Result<Value> {
        named_call("monero_attestation_module", method, args, HEADERS_TIMEOUT)
    }

    fn automation_grants(&self) -> Result<wallet::Automation> {
        automation_status()
    }
}

fn parse_json(s: &str) -> Result<Value> {
    serde_json::from_str(s).map_err(|e| format!("not JSON: {e}"))
}

/// Who is calling this dispatch. Read at the top of each method, on the dispatching thread (the SDK
/// answers `Unknown` anywhere else).
fn caller() -> crate::gate::Caller {
    use crate::gate::Caller;
    match logos_rust_sdk::current_caller() {
        logos_rust_sdk::LogosCaller::Unknown => Caller::Unknown,
        logos_rust_sdk::LogosCaller::HostAnchor => Caller::Host,
        logos_rust_sdk::LogosCaller::Module { name, .. } => Caller::Module(name),
        logos_rust_sdk::LogosCaller::Derived { parent, leaf } => Caller::Derived { parent, leaf },
        logos_rust_sdk::LogosCaller::Operator { name } => Caller::Operator(name),
    }
}

/// The first line of every method: it asks `gate::METHODS` whether its caller may call it, and
/// answers the refusal (and says it in the log) when not.
macro_rules! gate {
    ($method:literal) => {
        if let Err(refused) = crate::gate::admit($method, &caller(), crate::gate::host_allowed()) {
            eprintln!("zxmr_module: {refused}");
            return err(refused);
        }
    };
}

/// The module: the service, and the contract mapped onto it.
struct ZxmrModuleImpl {
    svc: Service<Real>,
    /// What Relay · Headers has read, and whether its worker runs.
    headers: Arc<std::sync::Mutex<headers_store::Store>>,
    headers_worker: AtomicBool,
}

impl Default for ZxmrModuleImpl {
    fn default() -> Self {
        ZxmrModuleImpl { svc: Service::new(Real), headers: Arc::default(), headers_worker: AtomicBool::new(false) }
    }
}

impl ZxmrModule for ZxmrModuleImpl {
    fn on_context_ready(&self, ctx: &RustModuleContext) {
        self.svc.start(PathBuf::from(&ctx.instance_persistence_path));
    }

    fn configure(&self, config_json: String) -> String {
        gate!("configure");
        self.svc.configure(config_json)
    }

    fn get_config(&self) -> String {
        gate!("get_config");
        self.svc.get_config()
    }

    fn verification(&self) -> String {
        gate!("verification");
        self.svc.verification()
    }

    fn wallet_support(&self) -> String {
        gate!("wallet_support");
        self.svc.wallet_support()
    }

    fn wallet_automation(&self) -> String {
        gate!("wallet_automation");
        self.svc.wallet_automation()
    }

    fn job_status(&self, job: u64) -> String {
        gate!("job_status");
        self.svc.job_status(job)
    }

    fn reserve_message(&self, market: u64) -> String {
        gate!("reserve_message");
        self.svc.reserve_message(market)
    }

    fn attestation_choice(&self, program: String, image_id: String, exposure_cap: String) -> String {
        gate!("attestation_choice");
        self.svc.attestation_choice(program, image_id, exposure_cap)
    }

    fn register_vault(
        &self,
        market: u64,
        collateral_index: u64,
        reserve: String,
        collateral: String,
        terms_json: String,
        wallet_password: String,
    ) -> String {
        gate!("register_vault");
        self.svc.register_vault(market, collateral_index, reserve, collateral, terms_json, wallet_password)
    }

    fn prove_deposit(
        &self,
        deposit: u64,
        txid: String,
        reserve: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        gate!("prove_deposit");
        self.svc.prove_deposit(deposit, txid, reserve, tx_key, wallet_password)
    }

    fn register_deposit_key_image(&self, deposit: u64, wallet_password: String) -> String {
        gate!("register_deposit_key_image");
        self.svc.register_deposit_key_image(deposit, wallet_password)
    }

    fn register_handover_key_image(&self, handover: u64, wallet_password: String) -> String {
        gate!("register_handover_key_image");
        self.svc.register_handover_key_image(handover, wallet_password)
    }

    fn justify_spend(
        &self,
        vault: u64,
        txid: String,
        payments_json: String,
        tx_key: String,
        wallet_password: String,
    ) -> String {
        gate!("justify_spend");
        self.svc.justify_spend(vault, txid, payments_json, tx_key, wallet_password)
    }

    fn report_spend(&self, vault: u64, txid: String) -> String {
        gate!("report_spend");
        self.svc.report_spend(vault, txid)
    }

    fn submit(&self, instruction_json: String) -> String {
        gate!("submit");
        self.svc.submit(instruction_json)
    }

    fn encode(&self, instruction_json: String) -> String {
        gate!("encode");
        self.svc.encode(instruction_json)
    }

    fn state(&self) -> String {
        gate!("state");
        self.svc.state()
    }

    fn get(&self, kind: String, id: u64) -> String {
        gate!("get");
        self.svc.get(kind, id)
    }

    fn list(&self, kind: String) -> String {
        gate!("list");
        self.svc.list(kind)
    }

    fn records(&self) -> String {
        gate!("records");
        self.svc.records()
    }

    fn token(&self, market: u64, holder: String) -> String {
        gate!("token");
        self.svc.token(market, holder)
    }

    fn send_plan(&self, request_json: String, env_json: String) -> String {
        gate!("send_plan");
        self.svc.send_plan(request_json, env_json)
    }

    fn send_zxmr(&self, request_json: String) -> String {
        gate!("send_zxmr");
        self.svc.send_zxmr(request_json)
    }

    fn sends(&self) -> String {
        gate!("sends");
        self.svc.sends()
    }

    fn deploy_status(&self) -> String {
        gate!("deploy_status");
        self.svc.deploy_status()
    }

    fn deploy(&self, program: String, path: String) -> String {
        gate!("deploy");
        self.svc.deploy(program, path)
    }

    fn deploy_plan(&self, path: String) -> String {
        gate!("deploy_plan");
        self.svc.deploy_plan(path)
    }

    fn initialize(&self, token: String, ata: String) -> String {
        gate!("initialize");
        self.svc.initialize(token, ata)
    }

    fn create_token(&self, market: u64) -> String {
        gate!("create_token");
        self.svc.create_token(market)
    }

    fn private_holdings(&self) -> String {
        gate!("private_holdings");
        self.svc.private_holdings()
    }

    fn collateral(&self, market: u64, index: u64, holder: String) -> String {
        gate!("collateral");
        self.svc.collateral(market, index, holder)
    }

    fn oracle_status(&self) -> String {
        gate!("oracle_status");
        self.svc.oracle_status()
    }

    fn headers_view(&self, env_json: String) -> String {
        gate!("headers_view");
        let run = || -> Result<Value> {
            let env = parse_json(&env_json)?;
            if !self.headers_worker.swap(true, Ordering::SeqCst) {
                spawn_headers(Arc::clone(&self.headers));
            }
            // The store is locked to read what it holds, never while the worker reads.
            self.headers.lock().map_err(|e| e.to_string())?.view(&env, now_ms())
        };
        reply_value(run())
    }

    fn headers_times(&self, now: u64, items_json: String) -> String {
        gate!("headers_times");
        reply_value(parse_json(&items_json).and_then(|i| crate::headers::times(now, &i)))
    }

    fn headers_push_text(&self, env_json: String) -> String {
        gate!("headers_push_text");
        reply_value(parse_json(&env_json).and_then(|e| crate::headers::push_text(&e)))
    }

    fn headers_answers(&self, env_json: String) -> String {
        gate!("headers_answers");
        reply_value(parse_json(&env_json).and_then(|e| crate::answers::view(&e)))
    }

    fn forge_status(&self) -> String {
        gate!("forge_status");
        self.svc.forge_status()
    }

    fn forge_header(&self) -> String {
        gate!("forge_header");
        self.svc.forge_header()
    }

    fn feed_create(&self, quote: String) -> String {
        gate!("feed_create");
        self.svc.feed_create(quote)
    }

    fn feed_post(&self, feed: String, price: String) -> String {
        gate!("feed_post");
        self.svc.feed_post(feed, price)
    }

    fn oracle_keep_fresh(&self, feed: String, price: String) -> String {
        gate!("oracle_keep_fresh");
        self.svc.oracle_keep_fresh(feed, price)
    }

    fn oracle_stop_keeping(&self, feed: String) -> String {
        gate!("oracle_stop_keeping");
        self.svc.oracle_stop_keeping(feed)
    }

    fn step_aside(&self, ms: u64) -> String {
        gate!("step_aside");
        self.svc.step_aside(ms)
    }

    fn token_info(&self, token: String) -> String {
        gate!("token_info");
        self.svc.token_info(token)
    }

    fn feed_check(&self, feed: String, token: String) -> String {
        gate!("feed_check");
        self.svc.feed_check(feed, token)
    }

    fn curate_meta(&self) -> String {
        gate!("curate_meta");
        self.svc.curate_meta()
    }

    fn curate_view(&self, market: u64, env_json: String) -> String {
        gate!("curate_view");
        self.svc.curate_view(market, env_json)
    }

    fn curate_plan(&self, action: String, market: u64, args_json: String, env_json: String) -> String {
        gate!("curate_plan");
        self.svc.curate_plan(action, market, args_json, env_json)
    }

    fn curate_wizard(&self, request_json: String, env_json: String) -> String {
        gate!("curate_wizard");
        self.svc.curate_wizard(request_json, env_json)
    }

    fn role_accounts(&self) -> String {
        gate!("role_accounts");
        self.svc.role_accounts()
    }

    fn unusable_accounts(&self, accounts_json: String) -> String {
        gate!("unusable_accounts");
        self.svc.unusable_accounts(accounts_json)
    }

    fn account_change(&self, role: String, account: String) -> String {
        gate!("account_change");
        self.svc.account_change(role, account)
    }

    fn choose_account(&self, role: String, account: String, shown: String) -> String {
        gate!("choose_account");
        self.svc.choose_account(role, account, shown)
    }

    fn operate_view(&self, request_json: String, env_json: String) -> String {
        gate!("operate_view");
        self.svc.operate_view(request_json, env_json)
    }

    fn use_view(&self, request_json: String, env_json: String) -> String {
        gate!("use_view");
        self.svc.use_view(request_json, env_json)
    }

    fn overview(&self, env_json: String) -> String {
        gate!("overview");
        self.svc.overview(env_json)
    }

    fn address_of(&self, text: String, env_json: String) -> String {
        gate!("address_of");
        self.svc.address_of(text, env_json)
    }

    fn spend_estimate(&self, request_json: String) -> String {
        gate!("spend_estimate");
        self.svc.spend_estimate(request_json)
    }

    fn finalize_headers(&self) -> String {
        gate!("finalize_headers");
        self.svc.finalize_headers()
    }

    fn finalize_ready(&self) -> String {
        gate!("finalize_ready");
        self.svc.finalize_ready()
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<ZxmrModuleImpl>();
}
