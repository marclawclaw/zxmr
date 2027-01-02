# zxmr_module

The zXMR bridge client as a Logos core module, written in Rust. It turns what
a Monero wallet and Monero's chain say into the evidence the zXMR program
checks, and submits instructions to the program on LEZ. Monero's chain comes
through `monero_attestation_module`
([logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation) v0.3.6), which reads monerod through
`monero_node_module`, relays headers to attestation programs and reads them.

| Depends on | For |
|---|---|
| `monero_attestation_module` (logos-monero-attestation v0.3.17) | a transaction's inclusion evidence (`evidence(txid)`: the pruned transaction, its Merkle path and header, its height, block hash and confirmations, as borsh); for `forge_header`, its `get_config`, `program_check`, `height` and `block(height)`; for `finalize_headers`, its `get_config`, `program_check` and `push_status`; it brings `monero_node_module` and `tor_module` |
| `phi_monero_wallet_core_module` ([marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-core-module)) | transaction keys (`revealTxKey`), received outputs (`receivedOutputs`), signed key images (`exportSignedKeyImages`), the reserve's signature (`signMessage`) and its view key (`revealViewKey`), to prove change |
| `lez_core` | `send_generic_public_transaction` to the program, `get_account_public` for its root and records; `transfer_public` to pay `forge_header`'s throwaway account; `get_fee_state` for `spend_estimate` and `get_transaction` for what a send cost |
| `phi_monero_wallet_backend` ([marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-backend/tree/automation), optional, called by name: not listed) | the same wallet calls without the password, on the reserve wallet its owner granted `zxmr_module` automation on (see Automation) |

## Contract

Every method returns `{ "ok": true, "result": … }` or `{ "ok": false, "error": … }`.
Records, roots and evidence are serde's JSON of the Rust types written for
any client, JavaScript included (`rust-lib/src/view.rs`): `u128` amounts
(collateral, stake, supply, prices, difficulty) are decimal strings, bytes
(accounts, hashes, keys, blobs) hex, map keys included, and Monero addresses
their strings on the configured network. `u64`s stay numbers.

* Config: `configure({ network, programId, stateAccount, account, accounts,
  feedProgram })` (ids in hex; `stateAccount` and `feedProgram` may be
  empty), `get_config`, `wallet_support`,
  `wallet_automation` (the reserve wallet's automation grant, below). The
  attestation headers are relayed to is `monero_attestation_module`'s config,
  not this module's.
* **An account for each role** (`rust-lib/src/roles.rs`). `accounts: { curator, operator,
  oracle, user }` (hex, "" for none; every key optional) is the LEZ account each role signs,
  pays and is the caller as: **curator** (every curator instruction, the opening of a market
  and its token, `deploy`, `initialize`), **operator** (a vault's instructions and duties, the
  reserve's ownership message), **oracle** (`feed_create`, `feed_post`, the node keeping a
  price fresh), **user** (the depositor's: deposits, payment proofs, redemptions, defaults,
  the default holder of `token` and of `collateral`). `role_of(instruction)` is one table with
  no wildcard, so a new instruction cannot be sent before it has a role. **One instruction has more
  than one**: anyone may `SettleExit` an announced vault (that the operator cannot wait for a price it
  likes), so `roles_of` lists operator, user and curator for it and the caller names one with `"as":
  "user"` in the JSON `submit` takes (a name not in the list, an unknown one or no string is refused
  before a job is queued; without `as` it is the first, the operator). It signs as that role's account.
  Every other instruction keeps its one role and refuses any other name. The relayer's
  account is not here: it is `monero_attestation_module`'s `account`. **No fallback**: a
  config stored before roles holds only `account` (kept as it was, and read by nothing that
  signs). It is no role's account: a role with none in `accounts` has none, whatever `account`
  holds (zXMR never chooses an account for the person), and its calls fail with
  `no_account: choose the account the curator acts as (Curate: Select account)`. `configure` without `accounts` leaves them as they are; a value that is not
  64 hexadecimal digits is refused. `role_accounts()` answers `{ "<role>": { account,
  source } }` (`source`: `chosen` or `none`). `account_change(role, account)`
  says what choosing `account` for `role` (one of the four, or `relayer`) would do before it
  happens: `{ role, from, to, ok, refusal, warnings }`. A change is refused while a
  transaction is being sent as the account; for the oracle while the node keeps a price
  fresh (`oracle.auto` or `oracle.prices`; `configure` refuses it too); for the relayer
  while its account has a stake, headers in their challenge window, a push running, an open
  dispute or `autoRelay` / `autoDefend` on, or when any of that cannot be read. A change
  that leaves markets, vaults, open deposits or redemptions, or zXMR, with the account being left is
  allowed with a warning: what the person has there (markets and vaults by name, zXMR by amount),
  what they can't do until they switch back, that nothing moves, and which deadlines keep running. It names both accounts by
  the wallet's label and short address, so pass the wallet's entry for `account` where there is one. It also says when the
  holdings could not be read. An account is accepted only if `lez_core` lists it among the
  wallet's own public accounts (no wallet open: refused, say so) and it can sign (`signer.rs`): a program's
  address, above all the bridge's own, and an account the wallet has no key for are refused with why.
  `unusable_accounts(accounts_json)` says the same of a list, for the app to grey them out. The signers of
  every send are checked too, so a role left on such an account gets a sentence, not the wallet's
  `wallet FFI error 99`. When the wallet has the keys and still answers 99, the error (`unsent.rs`) names `lez_core` as the likely cause:
  Logos's 0.8.1 marks no account as signing (#46), and its version number does not tell it from the build that does. `account` is a hex id or base58
  address, or the entry the LEZ wallet gave through LIP 601's `lez.accounts.select` (`{ ref, kind, label }`, `ref`
  the CAIP-10 account `lez:<LEZ network>:<base58 id>`, the network (testnet, devnet, local, custom) as the app matched it with the wallet's sequencer: another namespace's, or a malformed one is refused; a `private` one only for the user role, whose `role_accounts` entry then says `private: true`, see [private accounts](../docs/private-accounts.md)); the module
  signs as the id and keeps the ref and label with the role's choice (`account_choices` in the config, said by `role_accounts` as
  `ref` and `label` while the role acts as that account; only `choose_account` writes it). `choose_account(role,
  account, shown)` makes it when `account_change` allows it (`{ change, roles }`, else
  the refusal as the error); with warnings it refuses unless `shown` is those same warnings, a JSON
  array of sentences (the app sends what the person was shown and confirmed; warnings that are new
  at the click are refused with the new ones, "not what you were shown"); `configure` takes no part in
  moving or clearing an account that leaves something behind (it names the role and points to
  `choose_account`), merges `accounts` role by role (a role not named keeps its account), and
  checks the busy rules and writes under one lock. Jobs sign as the accounts they were asked
  under (the config is pinned when a job is submitted). for
  `relayer` it calls `monero_attestation_module`'s `configure` with its own config and only
  `account` changed. `curate_view`, `curate_plan`, `curate_wizard` and `operate_view` take
  the account of the role whatever `env.account` says, so a page shows what its action signs.
* **Who may call.** `gate.rs` holds one table over every method of the contract
  (no wildcard; a method not in it is refused, and a test checks the table against the contract
  and that every method of the glue asks it first). Reads are open. What signs, spends, posts,
  deploys, configures or starts or stops an automation (`configure`, `submit`, `register_vault`,
  `prove_deposit`, the key-image and spend calls, the feeds' writes, `forge_header`,
  `finalize_headers`, `deploy`, `initialize`, `create_token`, `choose_account`), and `deploy_plan`, which
  reads the file it is given, is for the zXMR app's backend module
  (`zxmr_ui_backend`, exactly), through `logos_rust_sdk::current_caller()`. **The host is
  refused by default**: `logoscore` and `logosctl` present as the host's anchor, and so can any
  other app's view on a Basecamp that loads plugins with the host's identity (Basecamp's current
  `PluginLoader` gives each plugin an identity of its own, and the pinned protocol seeds it
  with nothing, but the host that loads a plugin decides, and Logos cannot tell the two apart
  from here). A server operator who drives the node from a shell allows the host explicitly,
  when starting the node: `ZXMR_MODULE_ALLOW_HOST=1 logoscore …` / `ZXMR_MODULE_ALLOW_HOST=1
  logosctl daemon start`. The module processes inherit the daemon's environment. Never set it in
  an app's own run. The wallet engine does the same with `MONERO_WALLET_CORE_ALLOW_HOST=1`. Any other
  module, a derived caller or one that cannot be told is refused with a sentence naming it.
  **Can another module use `zxmr_ui_backend` to pass this gate?** Not in Basecamp (read at logos-basecamp
  `ab3e98b`, logos-capability-module `0edae0e`, and this checkout's own Basecamp log): before it lets the core
  start an app's backend, `PluginLoader::restrictBackendToView` registers with `capability_module` that
  `zxmr_ui_backend` may be called by `zxmr_ui` (its view) and `core` only, and the app does not open if that
  fails. `capability_module.requestModule`, the one way a module gets a token to call another, then refuses
  every other module (`access policy denies`), and the view reaches the backend's `callModule` over a private
  socket whose one-time secret `view_endpoint` hands out, behind the same rule. The caveats are Logos's: a
  module with no rule registered is open to every caller (there is none under `logoscore`/`logosctl`, where
  the backend is not loaded), and `core` is the host's own name. `monero_attestation_module`
  (v0.3.17) has its own table of the same kind: reads are open, `configure` (the relayer's account,
  which this module sets) and the Relay and Deploy pages' sends are for `zxmr_module` and
  `zxmr_ui_backend` by name, and the host needs `MONERO_ATTESTATION_ALLOW_HOST=1` on a server
  relayer driven from a shell (the e2e's and the demo's test daemons set it, with the two above).
* **Saved settings.** The config is written to a temporary file and renamed. A file that
  cannot be read or parsed is kept as it is (copied to `zxmr.json.unreadable` before the
  first save over it), `verification().config` says `{ ok: false, problem }` in plain words, and
  nothing is signed or sent until the settings are saved again.
* **Oracle posts.** The last error of each feed's post is kept: `oracle_status` feeds carry
  `error: { message, failures, at, retryInMs, text }` until a post goes through, and the node's
  retries of a failing feed back off (30 s, doubling, at most 15 min).
* **After a liquidation, leaving and settling** (`rust-lib/src/exits.rs`; the program: `AnnounceSettlement`,
  `SettleExit`, the reports window after a liquidation). `operate_view`'s `vaults[id].exit` (a vault
  that winds down) says what comes next and when, and gives `announce` and `settle` with `detail` and
  the `reason` each cannot be used now; `liquidated[id]` (a liquidated vault not finished) says when
  payouts start (`liquidation.at + max_chain_lag + payment_grace`, later if the attestation was behind,
  at most `removal_notice` more), the warning not to move the reserve until then, and `sweep`. `use_view`
  answers a holder `liquidations[vault]` with `payouts.text` and `redeem.reason` (greyed until payouts
  start), and `settlements[vault]` for a vault whose operator announced a settlement that nobody settled: `line`,
  `price` (the price now), and `settle` (`detail`: what it does, the LEZ fee and that waiting lets the operator
  pick; `reason` until a price posted after the announcement plus the delay exists and is fresh). Curate's
  `curate_view` offers it in `vaults[id].actions.settleExit` and `curate_plan("settle_exit")` plans it as the
  curator's. Program refusals are sentences (`refusal.rs`, no wildcard), e.g. `DeadlineNotPassed` while
  reports are open, `TooManyChanges`, `WouldUnderback`, a payment proof that is the receiver's.
* **The whole bridge at a glance** (`rust-lib/src/overview.rs`). `overview(env)` answers, over every market,
  vault and operator: zXMR minted, burned (by redemptions, and by holders of liquidated vaults) and in
  circulation, with the history step by step; the collateral valued in XMR at each market's feed against what
  is owed; the operators by where they stand, and who came and went; how deposits and redemptions ended; a
  row a market. It reads the records this module last read, needs no account and sends nothing. LEZ keeps no
  date for a mint, a burn, or a vault's opening or closing, so the history is in the order of the requests'
  ids and only a liquidation or a leaving has a time. A redemption against a liquidated vault leaves no record
  of its own: what the records do not explain is the history's last step. Shape: the file's doc comment.
* **Sending zXMR** (`rust-lib/src/sends.rs`). `send_plan(request, env)` answers what the Send page shows:
  `{ reason ("" when it can be sent), from, to, toText, toError, amount, max, review, source, privacy, creates,
  warning }`
  for a request `{ market, from, fromLabel, to, toLabel, toVia (wallet|typed), amount (in zXMR, as typed) }`.
  `send_zxmr(request)` is a job: it plans the request again, refuses it with the plan's `reason`, or if the
  depositor's account is no longer `from`, creates the recipient's holding when it has none (a transaction of
  its own, paid by the sender) and transfers. `sends()` lists what this node sent from the depositor's account,
  newest first, from `sends.json`; a send cut short by a crash is listed as one whose outcome isn't known.
  Public accounts only.
* Price feeds (`rust-lib/src/oracle.rs`; [docs/oracle-feeds.md](../docs/oracle-feeds.md)):
  a market's collateral names a price feed, an account of a feed program in
  LEZ's oracle standard (an `OracleState::Price` account, answered to `ReadPrice`; XMR's
  price in the collateral, by asset id; any program's, `twap_oracle`'s too). This module reads and writes the repository's **manual feed**
  (**testnet only**: its prices are typed in by its poster, not taken from
  a market; a market of value needs a real oracle), the program `feedProgram`
  in the config names, else the one deployed from here. `oracle_status()`
  lists every feed of that program: `{ program, account, now, auto,
  refreshSecs, xmrAssetId, feeds: [{ account, program, base, baseIsXmr,
  quote, asset, source (its poster), mine, kind ("manual", or "standard" for
  another program's feed a market names), price (decimal
  string, base units of the quote per XMR), priceQ64, timestamp, ageMs,
  maxPriceAgeMs (the smallest `max_price_age` of the markets naming it, else
  an hour), state (fresh|stale|no_price), usedBy: [{ market, collateral,
  retired }], configuredPrice, keepFresh, refreshAfterMs, error, autoPosted }] }`.
  `autoPosted` is what the node posted of the feed on its own since it started: `{ count,
  lastAt, text }` ("Posted 14 times since your node started, last 12 min ago. Fees: at most
  0.021 LGO."), null when it posted nothing.
  `feed_create(quote)` (`native` or a token definition, hex) creates the
  account's feed of XMR in that token, with no price yet; `feed_post(feed,
  price)` posts a price (a decimal string) to one of its feeds.
  `oracle_keep_fresh(feed, price)` and `oracle_stop_keeping(feed)` set or
  clear the price the module posts again by itself, saved in the config's
  `oracle`: `{ auto, prices: { "<feed account hex>": "<price>" }, refreshSecs
  }` (settable with `configure` too; a config without `oracle` leaves it as
  it is). With `auto` on, a worker looks every 15 s and posts a feed's
  configured price once the one on LEZ is half of its `maxPriceAgeMs` old
  (`refreshSecs`, if set, can only make that sooner), so deposits are not
  refused. `auto` is off by default, and while it is on the module signs by
  itself, as a hot account does. For the market wizard: `token_info(token)`
  (`{ id, asset, exists, name, decimals, totalSupply, authority, error }`:
  whether an account is a token definition, and what it says) and
  `feed_check(feed, token)` (`{ ok, code (ok|no_feed_program|not_found|
  not_a_price_account|not_xmr|wrong_quote), reason, feed }`: whether a feed
  prices that collateral, compared by asset id, never by name).
* Verification: `configure` also takes `expectedImageId` (hex, a devnet's
  own build of the zXMR program; empty for the reviewed build the module
  ships, `ZXMR_IMAGE_ID`) and `allowMutable` (a devnet), and returns the
  program check. `verification()`: `{ program, attestation, markets }`:
  the zXMR program's check (`{ program, ok, code (ok|not_a_program|
  wrong_image_id|mutable|unreadable), reason, imageId, expected,
  expectedFrom (shipped|override), immutable, allowMutable }`; until it is
  `ok` every transaction is refused with `reason`; `unreadable`, which is
  also what an empty answer from lez_core gives, as it answers while no LEZ
  wallet is open, is checked again on each call, so a check made before the
  wallet is unlocked passes once it is),
  `monero_attestation_module`'s `program_check()` (or `attestationError`),
  and each market's `{ market, ok, code (ok|attestation_unverified|
  other_attestation|wrong_image_id), reason, attestation, imageId }`: a
  market is verified when its `ChainSource` names the attestation that
  module verified, with its image id.
* A program with no state on LEZ answers with an error that starts with a
  code, `<code>: <text>`, which the app tells from a failure: `not_deployed`
  (no program at the configured id), `not_initialized` (deployed, no root),
  `wallet_closed` (LEZ answers nothing for the program and the configured
  account alike: no LEZ wallet open), and for the attestation program
  `attestation_not_deployed` and `attestation_not_initialized`
  (`absent_code`). The header on LEZ, as `deploy_status` reads it, says
  deployed or not.
* `reserve_message(market)`: the text the reserve wallet signs, which names
  the market's bridge, network, attestation and market.
* `attestation_choice(program, image_id, exposure_cap)`: the `attestation`
  field of an `OpenMarket`: the program, the hash of the config it publishes,
  and the image id as its deployer published it, which no program can check.
* Deploying and starting the programs (the app's Deploy page):
  `deploy_status()` (which of `zxmr`, `attestation`, `token`, `ata` and
  `feed` (the manual price feed, `feed.bin`, checked against
  `FEED_IMAGE_ID` or the config's `expectedFeedImageId`) are on LEZ, from the chain: a loader header on the program's account, its image
  id against the one expected, immutable or not, whether the two with state
  hold it; the module's own record `deploy.json` only adds what is being
  uploaded, from which file, and why one stopped), `deploy(program, path)`
  (the RISC Zero binary at `path` on this machine, immutable; a background
  thread makes the accounts with `lez_core`, uploads in 96 KiB segments and
  writes the header last; `deploy_status` shows it `deploying` with the
  elapsed time, `lez_core` taking the upload as one call that serves nothing
  else, which `deploy_status` answers from its last read meanwhile; a deploy
  that stopped is made again, with new accounts, because a segment is
  written once), `initialize(token, ata)` (starts the bridge: the configured
  account becomes its admin; empty token programs are the ones this module
  deployed) and `create_token(market)` (a market's zXMR token, made before
  `OpenMarket` for the id the market will take, with a fresh account of the
  wallet as its first holding). Each `send` is refused until the program's
  check passes, as every send is; `deploy` is not.
* Monero's chain is `monero_attestation_module`'s: `evidence(txid)`,
  `checkpoint(top, max_fork_depth)`, `attestation(program)` (an
  attestation's tip, config, stall history and config hash), `place(program,
  txid)`, `relay(max_blocks)` and `submit_header(height)` are its calls. This
  module's own `evidence`, `checkpoint`, `relay` and `attestation` went with
  the move; it calls the other module's `evidence` for every proof it builds.
* What a send costs (`rust-lib/src/spending.rs`). `spend_estimate({ items: [{ spend, count }] })`
  says it before it is confirmed: `{ fee, amount, text }`, "About 0.027 LGO in LEZ fees at the
  current price." `spend` is a name of the table there (`prove_deposit`, `claim_header`, …), each with
  the cycles and bytes measured in [docs/gas.md](../docs/gas.md) and `program/README.md`, priced at the
  fees `lez_core` gives now; `fee` is null, and the text says so, when they cannot be read. What a send
  did cost is in the job's `sent` and `txs`: LEZ's receipt's base fee and tip, or, as `lez_core` has
  receipts only of a sequencer it runs itself, "at most" the fee the transaction offered. For a deploy,
  `deploy_plan(path)` says how many segments and transactions the file is.
* Calls that send are **jobs** (below): `register_vault`, `prove_deposit`,
  `register_deposit_key_image`, `register_handover_key_image`, `justify_spend`
  (finds which output pays each listed redemption or handover; the rest must be
  change, proven with the reserve's view key; sent as `OpenJustification`, one
  `ClaimSpendOutput` per output, one `RegisterChangeKeyImage` per change
  output and `SettleJustification`, each under LEZ's cycle cap), `report_spend`.
  They answer at once with the job; `job_status(job)` has what they return.
* The curator's logic (`src/curate/`), which the Curate pages only show: `curate_meta()`
  (the parameters' labels, help and kinds and the wizard's constants, for the
  network the module is set to: the form's starting values are the network's
  (`FORM_START` in `curate/params.rs`: docs/timing.md's three columns, mainnet's are the program's
  own, stagenet, testnet and regtest are shorter, see the README's table), each time typed
  in the unit of its value, minutes under an hour; only the form's start,
  `MarketParams::with_defaults` is the program's and unchanged; a change that is
  due stays until it is executed or cancelled (it does not expire), which the wizard says; the wizard's
  steps and which parameters each asks are the module's too, `wizardStepDefs`,
  with a link to each parameter's page, `docs/market-parameters.md#<key>`),
  `curate_view(market, env)` (a market's parameters, pending changes, health,
  operators, duties, activity and fees, with their sentences),
  `curate_plan(action, market, args, env)` (a curator's instruction from the
  text typed, with its title, summary, effect and caveats, or why not and which
  field) and `curate_wizard(request, env)` (the Open a market wizard's checks,
  conversions and plan, with the attestations that exist: those the markets name and the one this
  node relays for, each by its base58 LEZ address, `curate/attestations.rs`; `address_of(text, env)`
  is `address.rs`'s base58 or hex). Every reply that holds a LEZ account or program id (records, tokens, feeds,
  the config, deploy and verification status, a job's result) also has its base58 address beside it
  (`<field>Address`: `{ address, short, name }`, `address::decorate`); the hex stays, as the calls take it, and a call
  that takes an account takes the base58 as well (`account_id`). They read the records the module last read (kept until a
  `submit`), compute with exact integers (`u64`/`u128`, the program's own
  collateral rule) and send nothing; `env` is what only the client knows
  (`now`, names, token metadata, the feeds). `ui/README.md` has the shapes;
  `tests/curate_fixture.rs` writes the UI fixture's answers
  (`ui/tests/fixtures/curate_calls.json`) from the demo records
  (`UPDATE_CURATE_FIXTURE=1`).
* The operator's logic (`src/operate.rs`), which the Operate pages only show:
  `operate_view(request, env)` says, for each market, the least collateral a
  vault registers with (set by its curator for each token), and, for each vault
  of the account, whether it waits for the curator's approval ("Waiting for the
  curator's approval", "Approval proposed, takes effect at …", "Approved, taking
  deposits"), and whether it may be closed at once (a vault that waits has issued
  nothing: all its collateral comes back in one transaction). It also says
  whether the amount typed may be registered. Operators register first and the
  curator approves after: the curator's `curate_view` lists the operators by status
  (`operatorList`, `src/curate/operators.rs`: waiting, approval proposed, ready
  to execute, approved, ended), each with only the actions possible now. Nothing
  executes an approval by itself: the curator presses Execute.
* Finalizing by hand (`src/finalize.rs`; Relay · Headers). Automatic pushing finalizes the relayer's
  headers once their challenge window has run; a relayer who pushes by hand calls `finalize_headers()`,
  as a stake is not withdrawn while a claim of its is pending. A job: it sends `FinalizeAll` for the
  relayer account's own ready claims, oldest first, 6 a transaction and at most 60 headers, half as many
  a transaction when LEZ's wallet refuses for want of cycles. Refused while automatic pushing is on or a
  push runs. `finalize_ready()` is a read for its button: `{ pending, ready, transactions, spend, button,
  reason, nextAt }`. It looks above the attestation's tip and up to 120 heights below it, where another
  relayer's claims of the same blocks were made final first.
* Trying the fraud-proof protocol on a devnet or testnet (`src/forge.rs`;
  Relay · Headers' "Try the protocol"): `forge_status()` and `forge_header()`
  take no arguments; the funder is the relayer's account (`monero_attestation_module`'s `account`).
  `forge_status()` is a read, `{ hidden, available, code, reason, action,
  network, height, tip, funder, balance, stake, fees, cost,
  challengeWindowMs, responseWindowMs, challengerBond, confirm: { title,
  lines, button } }` (amounts decimal strings of the native token's base
  units): whether a false header can be pushed now and, if not, `reason` in
  words (`code`: `mainnet`, `no_attestation`, `no_account`,
  `wallet_closed`, `attestation_not_deployed`, `attestation_not_initialized`,
  `not_fraud_proof`, `attestation_unverified`, `no_block` (the node has no
  block above the attestation's tip: "mine a block first" on regtest),
  `too_poor`, …); `hidden` on mainnet, where the app shows nothing at all.
  `forge_header()` does what `zxmr_smoke forge` (`tools/demo-forge.sh`) does,
  through this module's own access: a **new account** of the LEZ wallet (the
  forger, never the person's own relayer account: their stake is never at
  risk), paid just its stake and fees (`FEES`, 2 LGO) by the relayer's
  account with `lez_core`'s `transfer_public`, staked as a relayer on the
  attestation `monero_attestation_module` is configured with, claiming a
  true cache of the block's RandomX seed and then a **sibling of the node's
  block at the attestation's tip plus one**: that block with its nonce
  changed and a RandomX hash of zero, which meets the difficulty and is not
  the block's hash. A watcher (`autoWatch`) lists it as `invalid_pow`, the
  person challenges it from Disputes, and the forger never answers: the
  challenger wins by timeout. It is a job. It is **refused on mainnet** (this module's
  network or the attestation module's) and on an attestation that is not
  `FraudProof`, with the reason; it takes about a minute (a RandomX cache,
  the transfer and three transactions, each waited for), and a second call
  while one is queued or runs is refused. It reads `monero_attestation_module`'s
  `get_config`, `program_check`, `height` and `block(height)`. Returns `{
  forger, height, claim, cacheClaim, blockHash, realBlockHash, claimedAt,
  windowEndsAt (the attestation's clock: open to challenges until then),
  challengeWindowMs, responseWindowMs, funder, funded, stake, fees, text }`.
  The funding and fees are the person's to lose: the app confirms them first.
  If a step after the funding fails, the error names the throwaway account,
  which keeps what it was paid. `tests/` of `forge.rs` run the whole flow
  against an in-memory attestation program with real RandomX, and write
  `ui/tests/fixtures/forge_calls.json` (`UPDATE_FORGE_FIXTURE=1`).
* Anything else: `submit(instruction)` with a `zxmr_core::Instruction` as JSON
  (`{ "op": "request_redemption", "vault": 1, … }`), and `encode` for its bytes.
  The job's result is what the program returned (`{ "id": 3 }`, say). Instructions
  take what records give: bytes as hex or as arrays of numbers, an address as
  its string, any whole number as a decimal string (amounts above 2^53 should
  be).
* `state()`: the program's root (the bridge's globals); `get(kind, id)` for a `market`, `vault`, `deposit`, `redemption`
  or `handover`, read from its record's account (null if absent).
* Lists: `list(kind)`, every record of a kind in id order (one LEZ read per
  id the bridge gave out); `records()`, every record of every kind,
  `{ market: […], vault: […], deposit: […], redemption: […], handover: […] }`.
  Ids are shared by every kind and by markets' changes, so `records` reads
  each id as a market, the ids left as a vault, and so on: at most five reads
  per id. The bridge keeps no index to list from.
* `private_holdings()`: what the LEZ wallet's private accounts hold of each
  market's zXMR in their own hidden state, as the wallet last read it:
  `[{ market, account, balance }]`, none that is empty. Only the wallet can
  read these.
* `token(market, holder)`: a market's zXMR token, `{ market, name,
  definition (the token id), tokenProgram, ataProgram, supply, holder,
  holding, holdingExists, balance }`, for `holder` (hex) or, if empty, the
  depositor's account; with none chosen, `holder`, `holding` and `balance` are `null`. The holding is the ATA program's for (token program,
  holder, definition); the supply and balance are read from the token
  program's accounts (`token_core::TokenState`, mirrored as `TokenState`),
  `null` and `"0"` while they do not exist.
* Collateral: a market's collateral specs (in `get`, `list`, `records`)
  carry `asset`, what the collateral is: `{ "kind": "native" }` for LEZ's
  native token, `{ "kind": "token", "definition": … }` for a token of the
  token program. The native token's id is all zeros (`NATIVE_TOKEN`, the
  native token program's id); an instruction may name it as `"native"` in a
  `token` field, e.g. `ListCollateral`'s.
  `collateral(market, index, holder)`: `{ market, index, asset, holder,
  holding, balance, escrow, escrowBalance }` for `holder` (hex) or, if
  empty, the configured account. For a token, `holding` is the holder's
  associated holding and the balances are the token program's; for the
  native token, `holding` is `null` and both balances are native balances,
  read with `lez_core`'s `get_balance` (an account it cannot read falls back
  to its native token program state through `get_account_public`). The
  escrow is the market's (`program/README.md`, Tokens).

## Calls never block each other

**The rule: no call blocks another. What takes long runs as a job.** A caller
that asks for a read gets its answer while a proof is being built, a
transaction waits for its block, the oracle posts, a program uploads or
another module is slow to answer.

How the module keeps it (`rust-lib/src/service.rs`, `jobs.rs`; `glue.rs` only
maps the contract onto them):

* **Calls run concurrently.** `metadata.json` has `"concurrency": "multi"`
  (and `max_workers`, 16): the host runs each call on a worker thread of a
  pool instead of one after the other on the module's single event-loop
  thread, which is how a module runs without it (every call waits for the one
  before it, and `glue.rs`'s `&mut self` methods ran under one lock). Methods
  take `&self` and the module is `Send + Sync`.
* **Jobs.** A call that sends to LEZ, or builds a proof (the wallet, the
  node, then the transaction and its block: seconds to minutes) is queued:
  `submit`, `register_vault`, `prove_deposit`, `register_deposit_key_image`,
  `register_handover_key_image`, `justify_spend`, `report_spend`, `initialize`,
  `create_token`, `feed_create`, `feed_post`, `forge_header`, `finalize_headers` and `send_zxmr`. A call that
  does not parse fails at once as before; otherwise it answers
  `{ ok: true, result: <job> }` in milliseconds, and `job_status(job)` reads the job:
  `{ job, kind, label, state (queued|running|done|failed), text, step, ahead,
  queuedAt, startedAt, finishedAt, elapsedMs, result, error, refusal, sending, unsure, sent, txs }`.
  `refusal` is null, or `{ kind, cause, text, technical }` when the job failed on a transaction that was not
  sent (`unsent.rs`): `cause` and `text` say why and what to do, `technical` is the wallet's code with the
  simulator's own message, and `kind` is "funds" when the account holds too little. `error` is then the cause
  and the text. `sending` says the job got as far as its LEZ transaction, and `unsure` that LEZ may have taken
  one although the send failed. `sent` is
  the state of the job's LEZ transactions in one phrase once they are in a block
  and what they cost ("Included in LEZ block 1234, fee 0.0268 LGO", "Included in LEZ blocks 7 and 9,
  fees 0.0536 LGO"; without LEZ's receipts "fee at most 0.0268 LGO", the most offered; "" until then)
  and `txs` the hashes, blocks and fees. Every send is worded by the states of a LEZ
  transaction: *sending* (before it is accepted), *refused* ("Not enough LGO. …
  This transaction was not sent and cost nothing."), *sent* (accepted, not yet in a block), *not included*
  ("Sent, but not included in a LEZ block in time: it may still be included"),
  *included* ("Included in LEZ block N") and *failed* ("Failed: included in LEZ
  block N, but the program refused it there"). `text` is the
  sentence for the person ("Opening a vault: Asking the Monero wallet to
  sign (4 s)", "Pushing a false header: Claiming the false header: Sending
  the transaction to LEZ and waiting for its block (31 s)"); `result` is what
  the call returned when it blocked; `error` is its error. One thread runs the
  jobs in the order asked, the oracle's posts among them: they sign as one
  LEZ account, whose nonce two concurrent sends would race. The last 64
  finished jobs are kept; a job of before a restart is unknown, which
  `job_status` says as an error. The wallet password a job was asked
  with is held in memory until it ends, never in `job_status`.
* **Locks guard state, never work.** `config`, the program's `check`, the
  deploys' record and the curator's records are each locked to copy or store a
  value, and released before LEZ, a module or the wallet is asked for
  anything: the program's check reads its header with no lock held, a deploy
  makes its accounts before it takes the lock to record them (it reserves the
  upload first, so a second is refused meanwhile), a curator's read that began
  before a send is not kept. No lock is held across a call to another module.
* **The deploy upload** is a thread of its own (it can take minutes, and
  `lez_core` serves nothing else while it runs). `deploy_status` answers from
  the module's record meanwhile, and a read of LEZ fails at once with
  `lez_busy: LEZ Core is uploading the <program> program ...` instead of
  waiting for the end of the upload.
* **Reads of other modules have a short patience** (15 s for what
  `monero_attestation_module` is set to and checked: `verification`,
  `deploy_status`, `forge_status`), so a busy attestation module (a long
  `push_headers`) makes those reads fail, saying so, and never holds up the
  module's other calls. The timeouts of the calls that build a proof are
  longer: they are jobs.

Where the rule stops, and why it is not worked around: `lez_core` is itself a
`single` module (one call at a time). A send holds it for the time the wallet
needs to simulate and send the transaction, a few seconds, and this module does
not hold it longer: it does not call `poll_transaction_status`, which holds
`lez_core`'s wallet for the whole wait for the block (15 s to 5 min), but reads
the signers' nonces, a short call every 2 s from its own thread, and a nonce
above what it was before the send says the transaction is in a block
(`rust-lib/src/inclusion.rs`). During a program upload `lez_core` serves nothing
else for the whole upload, which is why a read fails at once with `lez_busy`
then (the upload is one call of `lez_core`'s). The wallet modules likewise serve one call at a time. A
read that needs them waits on its own thread; what does not (`get_config`,
`job_status`, the `curate_*` and `headers_*` calls on what the module already
holds, `wallet_support`, `encode`) answers at once. `rust-lib/src/service.rs`'s
tests run the calls against a mock LEZ that stops answering, and fail if any call
waits for another or for a lock.

`step_aside(ms)` holds back the node's automatic price posts for `ms`, at most 30 s, so that a
person gets their turn on `lez_core`; `0` ends it and it answers `{ asideMs }`. The app's backend
calls it, and `monero_attestation_module`'s for the header pushes, while an account is being
selected. Registering key images is not held back: a deposit's registration has a deadline.

## The wallet module's calls

Upstream `monero_wallet_core_module` (0.2.1) keeps the keys but does not
export the transaction key (`get_tx_key`), received outputs with key images
(`incoming_transfers`) or signed key images (`export_key_images`), requested in
[logos-co/logos-monero-wallet-core-module#25](https://github.com/logos-co/logos-monero-wallet-core-module/issues/25),
nor sign with the spend key (`sign`). The module depends on
[marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-core-module)
(module version 0.0.1, its own numbering: logos-co's is 0.2.x), which adds them
and lets a regtest wallet sync:

| call | wallet RPC | the module uses |
|---|---|---|
| `revealTxKey(password, txid)` | `get_tx_key` | `txKey`, the main key then any additional keys, for payment proofs |
| `receivedOutputs()` | `incoming_transfers` | each output's `pubKey` (one-time key), `keyImage`, `amount`, `spent` |
| `exportSignedKeyImages(password, all)` | `export_key_images` | each `keyImage` and its 64-byte `signature` (`c‖r`), for key image proofs |
| `signMessage(password, message, address)` | `sign` (spend key) | `signature`, the reserve's `SigV2` ownership signature of `reserve_message` |

Their formats are `monero-wallet-rpc`'s: the fork's `tools/wallet-proofs`
checks on regtest that tx keys, outputs and key images are byte for byte the
same, and that its signatures (randomised, so never equal) pass wallet2's own
checks. The module's tests check that its key image signatures verify as key
image proofs and its message signatures as reserve ownership proofs
(`rust-lib/tests/data/wallet_module_export.json`). Signed key images need
wallet2's own `export_key_images`, which `monero_c` exports only encrypted, so
the fork also takes `monero_c` from
[marclawclaw/logos-monero-nix](https://github.com/marclawclaw/logos-monero-nix),
which adds `LOGOS_Wallet_exportSignedKeyImages` to it.

The transaction key, the signed key images and signatures are what only the
wallet's owner should give out, so the wallet module asks for its password
(or, for an operator's node, its owner grants automation: below):
the methods that use them (`register_vault`, `prove_deposit`,
`register_deposit_key_image`, `register_handover_key_image`, `justify_spend`)
take `wallet_password`. `register_vault`'s reserve must be one of the wallet
module's addresses: it signs for it. `prove_deposit` and `justify_spend` still
take `tx_key` too, for a payment made from another wallet (a depositor's own
`monero-wallet-cli`, say); empty means "ask the wallet module".

## Automation: the duties without the password (testnet)

The wallet password is a person's: an operator's node should not hold it.
[marclawclaw's fork of `phi_monero_wallet_backend`](https://github.com/marclawclaw/logos-monero-wallet-backend/tree/automation)
(branch `automation`, `docs/automation.md`) lets the wallet's owner grant a
named module **automation** on one wallet, in the Monero wallet app
([marclawclaw/logos-monero-wallet-ui](https://github.com/marclawclaw/logos-monero-wallet-ui/tree/zxmr-intents),
branch `zxmr-intents`). While that wallet is open, the granted module makes
the duty calls without a password; the person revokes the grant there. A grant
made through the wallet app lasts 90 days by default, with "no end date" as the person's choice there; a grant
with an `expiresAt` admits nothing after it, and the backend lists it in `automation_status`'s `expired` once it
has ended (an older backend lists none). The wallet is **hot** meanwhile: testnet only.

| `Wallet` (the seam, `rust-lib/src/wallet.rs`) | `phi_monero_wallet_backend` duty call | its reply |
|---|---|---|
| `tx_key(txid)` | `tx_key(wallet, txid)` | `{ ok, txid, txKey }` |
| `received_outputs()` | `received_outputs(wallet)` | `{ ok, outputs: [...] }` |
| `signed_key_images()` | `signed_key_images(wallet)` | `{ ok, offset, signedKeyImages }` |
| `sign_with_spend_key(address, message)` | `sign_message(wallet, address, message)` | `{ ok, address, signature }` |
| `view_secret()` | `view_secret(wallet)` | `{ ok, viewKey, address }` |

`BackendWallet` implements `Wallet` with them, over a `Backend` (one call:
method and string arguments in, the backend's flat `{ ok, … }` out), so the
tests drive it against a fake backend that keeps grants per (wallet, module),
one open wallet and the gate's `not authorized`. In the module, the wallet a
method uses is chosen at its first wallet call:

1. a `wallet_password` given: `phi_monero_wallet_core_module` with it, as before;
2. none, and `phi_monero_wallet_backend` answers `automation_status()`: its duty
   calls, on the wallet granted to `zxmr_module` that is open (the engine
   holds one open wallet at a time). Granted but closed, or not granted, is
   an error that says so;
3. none, and no backend with automation: `phi_monero_wallet_core_module`, which
   refuses the secrets without the password.

**Key images are registered without a click.** While the module is configured with an operator's
account and its reserve wallet is granted and open, the worker that keeps feeds fresh also looks,
every 15 s, for deposits awaiting their key image in that account's active vaults, and registers
each one as `register_deposit_key_image` does: signed by the operator account, which pays the LEZ
fee. One that fails is tried again a minute later, and until it lands
`wallet_automation().keyImageErrors` lists `{ deposit, error, failures }`; when the look itself fails
(LEZ did not answer), `keyImagesError` says why. A look reads only the ids that may still wait for one. Key images a handover
asks for are registered by hand (`register_handover_key_image`).

`wallet_automation()` reports it for the app: `{ available, module,
grants, expired, wallet, error, expiry, keyImageErrors, keyImagesError }`, `grants` being `zxmr_module`'s, each `{ wallet,
module, scope, grantedAt, expiresAt, hot, open, until }` (`until`: its end in words and in the time zone of Settings, "until 12 Jan 2027,
15:05 CET (in 60 days)", "no end date" or "ended …"), `expired` its grants that ended (`{ wallet, module, scope,
grantedAt, expiresAt }`, as the backend lists them; none from an older one), and `expiry` the decision for the
app's banner (`wallet::expiry`, with the clock passed in, `wallet_automation_at(now)` in tests):
`{ state, wallet, expiresAt, when, title, text, kicker, canRenew, reason }`. `state` is `none` (no access),
`no_end`, `ok`, `soon` (14 days or less before the end), `urgent` (3 days or less) or `expired` (from the end
on; the end itself is expired, and so is a grant the backend still lists live after its end by this clock).
`title` and `text` say, in plain words, which wallet, when, "in N days" and, from 14 days before, what it costs to let it lapse
(the node stops signing for the reserve, so the operator must do the duties before their deadlines, and a missed
deadline costs collateral). A wallet with a live grant is never expired, so a renewed one is not
reported ended; of several wallets, the one in the worst state is said (then the open one, which the duties run
on, then the earlier end), and the others that ended or end within 14 days are named after it. It is one call: no method was added (the gate table and the app's
allow-list are as they were). This module never grants
or revokes: only the wallet app (the backend's custodian) can, and the zXMR
app asks it with `monero.wallet.automate { wallet, module: "zxmr_module", scope: "duties", purpose }`
(one review, one click; `monero.accounts.manage` for revoking). The scope is `duties`: nothing in
this module builds or sends a payout, so it never needs `duties+payouts`. Payouts
(`prepare_payout`, then `confirm_send` with `duties+payouts`) are not used:
this module sends no XMR.

**What is not packaged yet.** The module calls the backend by name
(`LogosModuleSDK::plugin("phi_monero_wallet_backend")`), not through a typed
client: `metadata.json` does not list it, because a dependency must be
installable where the module is, and

* the backend (`phi_monero_wallet_backend`) and the core this module needs
  (`phi_monero_wallet_core_module` 0.3.0, which only that backend may ask to
  build, commit or dispose a transaction, or to delete a wallet) are not in
  the marclawclaw-modules catalogue under these names until it releases them.

With both published, the backend becomes a dependency and the by-name
calls a typed client. Until then a core without the backend runs this
module as before. Whether a core lets a module call one it does not list
has not been tried in Basecamp: the unit tests cover the client, not the
host.

## The program it talks to

Two programs on LEZ v0.4.1 (SPEL v0.8.1): the zXMR bridge (`../program`) and
the state attestation programs (logos-monero-attestation's), Monero light
clients that each market names as its source of chain state. Each keeps its root on its PDA with seed
`"state"` (`state_account`) and each record (a market, vault, request; a
header, a height…) on its own PDA (`record_account`). The bridge's root
(`zxmr_program_types::Root`) holds its globals and token programs; an
attestation's (`AttestationHead`) its tip, its published config and its
stall history.

To send an instruction, the module first asks which attestation it may read
(`Program::attestation_for`: that of the market it concerns), fetches that
attestation's root, then runs the instruction on records fetched from LEZ as
the bridge will (`zxmr_program_types::dry_run`). That gives the bridge
records it uses, which the `Execute` message carries as claims, the
attestation records it reads, which it carries as attestation claims (the
bridge checks them with an `Expect` to the program the market names), and its
token effects. The transaction then declares:

* the bridge's root (the message goes to it);
* the caller, signing, under the bridge;
* each claimed bridge record, under the bridge;
* if the run read the attestation: its root and each record read, under the
  attestation program;
* every token and ATA actor the effects reach
  (`TokenPrograms::effects(..).actors()`), with the caller's `(caller, ATA)`
  actor signing when it locks token collateral or burns zXMR, and its
  `(caller, native token program)` actor when it locks native collateral.

The module reads the market's attestation itself, through `lez_core`, for
these dry runs: its root and records are claims of the bridge's
transaction. Headers go to attestation programs from
`monero_attestation_module`, the same way: a dry run of
`Attestation::submit_header` gives the claims of a `Submit`.

No account needs admission evidence: the programs grant the seeds of the
records and token accounts they create. The first funded signer pays the
wallet's default fees. A message carries the time, and the transaction is
valid only in blocks stamped within two minutes after it, so the module
dates it five seconds back. A record changed between the dry run and the
block makes the program refuse the stale claim: send it again.

Reads work the same way: `read(f)` runs `f` on the root, fetching each record
it touches, so the module never downloads the whole state.

Messages the module does not send: each program's `Initialize` creates its
root PDA, the root of its own transaction, which only admission evidence can
admit and `lez_core`'s public send cannot attach; and `CreateToken` needs a
fresh, empty account to sign as the token's first holding. Start the
programs and each market's token with the programs' own client
(`program/README.md`; `monero_attestation_module`'s `checkpoint` gives what
the attestation's `Initialize` carries), then point the modules at them.

The module builds `zxmr_program_types` with its `devnet` feature: the only
attestation deployed so far is a devnet one (`PowMode::Unchecked`, until the
fraud-proof watcher lands), and markets can name it only in a devnet build of
the bridge.

Versions: LEZ v0.4.1, SPEL v0.8.1 and `lez_core` 0.8.1 (`5abb440`): 0.8.0
and the 0.8.1 in Logos's catalogue send no account as authorizing, so no
program call of the module's has a signer or a fee payer
([why we build our own](../README.md#lez-core-lez_core-our-own-build-not-a-fork)).
The LEZ 0.2 `lez_core` cannot be built by the current module builder.

## In a Logos core

`e2e/logosctl.sh` loads the module in a `logosctl` daemon (logoscore 0.4.0)
with `monero_attestation_module`, `monero_node_module`, the wallet module and
`lez_core`, and drives it with `logosctl call` only: regtest monerod through
the node module; a reserve and a depositor wallet in the wallet module (view
key, spend-key signature, a payment, its transaction key, received outputs,
signed key images); `monero_attestation_module`'s checkpoint and the
payment's evidence. With `ZXMR_E2E_LEZ=1`, on a local LEZ v0.4.1 sequencer:
`zxmr_smoke setup` deploys and initializes the programs (the attestation is
logos-monero-attestation's guest) from that checkpoint (what the modules
cannot send), then this module opens market 1, registers a vault (the reserve
wallet signs; it waits for approval, and a second vault is closed at once and
registered again), approves an operator, sets a price and requests a deposit;
`monero_attestation_module` relays the headers and places the payment; this
module proves the payment and registers its key image: zXMR is minted;
`records`, `list` and `token` then show the vault and the depositor's
balance.

```sh
nix build .#e2e        # this module and its dependencies' portable installs, as one modules tree
MODULES=result e2e/logosctl.sh          # monerod on PATH; logosctl 0.4.0 is fetched
ZXMR_E2E_LEZ=1 SEQUENCER=... LEZ_WALLET=... LEZ_SRC=... SMOKE=... \
  ZXMR_BIN=... ATTESTATION_BIN=... TOKEN_BIN=... ATA_BIN=... MODULES=result e2e/logosctl.sh
```

Or, as CI's `logosctl` job does, with only this module and
`monero_attestation_module` built: the script installs `monero_node_module`
and `tor_module` from the official catalogue, the wallet fork (0.3.0) and
`lez_core` 0.8.1 from
[marclawclaw's catalogue](https://github.com/marclawclaw/logos-modules)
(downloaded with `logosctl package download --catalog marclawclaw-modules`,
since the official catalogue does not have the fork), then those two (no catalogue has
`monero_attestation_module` yet):

```sh
nix build .#lgx-portable -o zxmr-lgx
nix build 'github:marclawclaw/logos-monero-attestation/368653aebc73e23b4b68ce8186d1064e132ebe98?dir=module#lgx-portable' -o att-lgx
CATALOGS=https://raw.githubusercontent.com/marclawclaw/logos-modules/main/logos-repo.json \
CATALOG_DOWNLOADS="marclawclaw-modules:phi_monero_wallet_core_module:0.3.0 marclawclaw-modules:lez_core:0.8.1" \
PACKAGES= ATTESTATION_LGX=$(echo att-lgx/*.lgx) ZXMR_LGX=$(echo zxmr-lgx/*.lgx) e2e/logosctl.sh
```

`PACKAGES` takes local `.lgx` files too (a wallet fork or `lez_core` built
with `nix build github:...#lgx-portable`).

CI runs the Monero part in `ci.yml`'s `logosctl` job, and the whole run,
LEZ part included, in `lez-e2e.yml`: a standalone LEZ v0.4.1 sequencer, the
four guests and `zxmr_smoke` built by `../tools/lez-build.sh` and cached
(see the script's header for the inputs of the LEZ part). The same run, left
running, is the local demo: `../tools/demo-up.sh` ([../docs/demo.md](../docs/demo.md)).

`flake.nix` takes `monero_attestation_module` from
`github:marclawclaw/logos-monero-attestation/368653aebc73e23b4b68ce8186d1064e132ebe98?dir=module`, its
builder, `monero_node_module` and `lez_core` following this flake's. It adds
`tor_module` to the module's dependencies for bundling (`configFor`;
`tor_module` follows `monero_node_module`'s): the node module needs it but its
flake publishes no config, so a bundle of this module (the app's
`nix run ./ui`, say) would leave Tor out. `metadata.json` lists only what the
module calls: `monero_node_module` is no longer one, but it stays an input,
for the attestation module and the e2e trees.

## Not done

* Basecamp loads it with the zXMR app (`nix run ../ui`), but the app has
  not run against a deployed bridge in Basecamp: `../tools/demo-up.sh` now
  runs one locally ([../docs/demo.md](../docs/demo.md)).
* `report_spend` calls `monero_attestation_module.evidence` only in the
  regtest test's stand-in for that module (the same calls on monerod, the
  evidence passed as its borsh); `prove_deposit` and `justify_spend` call the
  real one in `lez-e2e`, whose run goes on to a redemption paid from the
  reserve wallet and justified by `../tools/demo-operator.sh`, the operator's
  duties as a node would do them.
* Relayer links (which relayers serve a curator's or an operator's markets),
  a watcher and fraud-proof reads come in logos-monero-attestation, not
  here.
* The programs are a prototype, on a devnet attestation until the fraud-proof
  watcher lands: see
  `program/README.md` and [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation).

## Build and test

```sh
# The pure core, without the Logos SDK:
nix build github:logos-co/logos-module-builder#rust-sdk-src -o logos-rust-sdk-src
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features
# End to end against regtest monerod and monero-wallet-rpc (on PATH), with
# monerod standing in for monero_attestation_module and the programs' roots
# and records held in memory in place of LEZ:
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features --test regtest -- --ignored
# The module (needs a working host store for a local nix build):
nix build
```

The crate depends on `zxmr-core` and `zxmr_program_types` by git revision,
and on logos-monero-attestation's `monero-lightclient` by its `v0.3.1` tag, as
`zxmr-core` does (one source, so the types agree): the builder compiles only
`rust-lib/`, so a path dependency on `../../crates` would not resolve. Bump
the `rev` in `rust-lib/Cargo.toml` after changing the library. The generated
client of `monero_attestation_module` comes from its flake input's contract.
