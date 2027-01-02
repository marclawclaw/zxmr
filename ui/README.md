# zxmr_ui

zXMR in Logos Basecamp: a `ui_qml` module, a QML view over
[`zxmr_module`](../module/README.md), with a backend module (`src/`) that
relays its calls to the core modules and asks the Monero wallet app to pay and
to share a key or an address, and, for
Monero's chain,
`monero_attestation_module`
([logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation)),
styled with the
[Logos design system](https://github.com/logos-co/logos-design-system)
(`Logos.Theme`, `Logos.Controls`, `Logos.Layouts`).

One app, a role for each kind of user, chosen in a sidebar:

| Role | Pages | For | Shows | Signs |
|---|---|---|---|---|
| **Use** | Markets, Mint, zXMR Balances, Burn & Redeem (the order of the flow; each page's title is its tab's name) | anyone holding or minting zXMR | **Markets**: each market by its zXMR's name, with a Choose operator button (greyed, with why, where no operator is open). A market's operators and the mint form. **Mint**: a Mint zXMR button, then each deposit as five steps. **zXMR Balances**: balances and each token's details (ids under Technical details, the JSON copy under More). **Burn & Redeem**: the operator chosen for you (it can pay, shortest queue, best backed; others one click away), Burn after a confirmation | deposit requests, payment proofs, redemptions, default claims |
| **Operate** | Dashboard, Activities, Parameters, Balances | an operator | **Dashboard**: each vault with its state (active, flagged, exiting, liquidated, closed), where the curator's approval of it stands, ratio, issued against its cap, collateral, fees earned and reserve; Withdraw and close for a vault still waiting for approval; Open a vault; whether the reserve wallet is automated. **Activities**: what is due (key images, redemptions, spends to justify) with its deadline, then what happened; a redemption is paid from the reserve wallet and proven on LEZ here. **Parameters**: deposit terms, taking deposits, what is fixed, the curator's changes on the timelock, leaving and closing. **Balances**: collateral to add or withdraw (limited by the secure ratio), fees, the reserve's XMR as the program and the wallet report it | deposit terms, accepting deposits, add and withdraw collateral, leave, close, a vault's opening (the reserve wallet signing in the wallet app), a deposit's key image, the proof of a redemption's payment (the payment itself is sent in the Monero wallet app) |
| **Curate** | Dashboard, Operators, Parameters, Balances (a picker for each market, the account's own first) | a curator | **Dashboard**: supply, backing, the stake, the fees earned, the market's activity newest first, health, what is fixed for its life, and Open a market. **Operators**: one list of the operators by status (waiting for approval, approval proposed, ready to execute, approved, ended), each row with its actions, one that cannot be done yet greyed out with why. **Parameters**: the rules (the cap per operator also has "Lower it now", at once), the collateral, changes on the timelock. **Balances**: the stake, fees earned | every curator instruction (`open_market`, `propose`, `cancel_change`, `execute`, `raise_min_stake`, `lower_max_per_operator`, `add_stake`, `retire_collateral`, `remove_operator`, the vault duties `flag_undercollateralized`, `liquidate_undercollateralized`, `liquidate_exited`): each an action button, a small form, a confirmation of what will be sent, then `submit`. For an account that is not the market's curator each is greyed out, with why |
| **Relay** | Stakes, Headers, Disputes, Oracle | a relayer, or anyone watching | **Stakes** (a `FraudProof` attestation's; Relay opens on it until the account is staked): what the account can do (push headers, challenge) or what is missing, the relayer stake (held, free to withdraw, the unstaking wait; Stake, Unstake, Withdraw), a challenger's bond per challenge against the account's balance and what open disputes hold; **Headers**: Monero's chain tip beside the attested one, the challenge window, pushing headers (by hand up to a height, then finalizing them by hand, or both automatically; greyed out, with one reason above the button, until the account is staked or while level with Monero), the heights side by side in a list that scrolls and follows Monero or LEZ (cards on a phone), the attestation's program check with its details folded; **Disputes** (a `FraudProof` attestation's): the headers the module finds forged, ongoing disputes (whose move, by when), past outcomes in words; **Oracle** (testnet only): every price feed (pair, price per XMR, age and state, who posts it, which markets use it), a form to create one, and Post price / Keep fresh for the feeds this account posts. On a test attestation Stakes and Disputes are greyed out in the menu, with the reason written under it | a stake (`stake`), leaving (`unstake`) and `withdraw`; headers pushed (`push_headers`) and finalized (`finalize_headers`); a challenge (`challenge`), after a warning; a feed made (`feed_create`) or a price posted (`feed_post`); each after a confirmation that says its fee. After one confirmation, by the modules on their own: headers (`autoRelay`), disputes answered (`autoDefend`), a price kept fresh (`oracle_keep_fresh`) |

**Overview**, above the roles, is for everyone and signs nothing (LEZ is read through its wallet, so that has to be unlocked, but no account is needed): zXMR minted, burned and in circulation, the
collateral against what is owed, the operators in and out, deposits and redemptions, and each market.

Operators, curators and relayers run nodes on their own servers that do their
duties; the UI shows status and, later, only what the owner's key signs. Remote
control of a server's Logos core is planned by Logos and not built here.
**Settings** holds `zxmr_module`'s config (network, bridge program; the LEZ
account of each role is not here: each role selects its own, at the top of its
pages) and the attestation program `monero_attestation_module` relays to and
reads (its config, shared with other apps that read Monero through it; its
relaying account is kept, or none), the Monero node of
the chosen network (`monero_node_module`'s, shared too) and where the LEZ
wallet that signs is opened (the LEZ App). Under Advanced are the bridge's state account, a
price-feed program deployed already (test networks; empty uses the one the Deploy page deployed) and
the build ids; with no `zxmr_module`
config stored the app opens there.

## The account of each role

Each role acts as a LEZ account of its own, chosen on its pages, not one for the whole app:
the curator (Curate, and the program's deploy and start), the operator (Operate: its LEZ
signing account, apart from its Monero reserve), the oracle (Relay · Oracle: the feeds it
posts and keeps fresh), the depositor (Use) and the relayer (Relay · Stakes, Headers,
Disputes: `monero_attestation_module`'s own `account`, which zxmr_module sets through that
module's `configure`, keeping the rest of its config). `zxmr_module` keeps the first four in
its config (`accounts: { curator, operator, oracle, user }`, hex, "" for none), and every
action signs as the account of the role it belongs to (`module/rust-lib/src/roles.rs`): the
account a page shows is the account its action signs.

* **No fallback, nothing preselected.** A config stored before roles had accounts holds only
  `account`; it is no role's account (zxmr_module keeps it as stored and nothing that signs
  reads it). `role_accounts()` says for each role `{ account, source }`, source `chosen` (the
  person's own) or `none`, whatever `account` holds (the all-zero account is none too). A role
  with none has its actions greyed, each with "Select the curator's account first: at the top
  of this page." The relayer's account is `monero_attestation_module`'s own; one set there is
  shown, since zXMR cannot tell who set it. The page never says "no account" for one it did
  not read: until the role's account is read it says it is reading, and when the read failed,
  that it cannot tell (`ZxmrClient.rolesRead`, `rolesError`, `attestationConfigRead`,
  `attestationConfigError`). The module's configs are read before anything that waits on LEZ, so
  a locked wallet never leaves a remembered account unread.
* **How an account is shown.** As the LEZ App shows it: the name the person gave it there (lez_core's
  labels, `get_all_labels_for_account`, read for the accounts the roles use and for the picker), else the
  LEZ App's own default, "Account 7VDm" (the first four characters of its address), and the address
  as base58 shortened to its first 6 and last 4 characters ("7VDm7Y…oain"): `Zxmr.js` `accountName`
  and `nameOf` put the name and the address together; the address itself is zxmr_module's, never made
  or cut in QML (see "Addresses" below); the picker's short addresses are `src/select_logic.*`'s. Hex is the
  modules' internal form and is never shown (a block hash, a transaction id and an image id are hashes, not
  accounts: they stay hex). A name that was read is kept while the wallet is locked; a wallet
  that was never open in this session lists the default name.
* **Addresses.** A LEZ account or program id is shown as LEZ shows it: the base58 (Bitcoin alphabet) of its
  32 bytes, the all-zero id `11111111111111111111111111111111`. zxmr_module's replies keep the hex a call takes
  and put `<field>Address` beside every id a person may read (`curator` and `curatorAddress`, `feed_program` and
  `feedProgramAddress`; `address::decorate`): `{ address, short, name }`, the whole address (what a copy button
  copies), its first 6 and last 4 characters, and the LEZ App's default name ("Account 7VDm"). An id the client holds
  alone (a role's account, the relayer's, the attestation program: another module's data) is asked of the module
  (`address_of`, `ZxmrClient.addressBook`, `resolveAddresses`). A field that takes an id (Settings' bridge program,
  a token's definition) takes the address or, as before, 64 hexadecimal digits: `AddressOf.qml` asks the module what
  was typed and the id (hex) is what the rest of the app reads.
* **Selecting** (`qml/AccountSelect.qml`, one component for every role). The wallet app's
  `lez.choose_deposit_account` (the LEZ wallet UI's, pinned at rev 1e5362ec) does not fit: it
  ignores what it is asked but the requester's name, offers a deposit address ("Receive a
  deposit", words about receiving from the Logos Blockchain), and refuses with `unavailable`
  on a network with no deposit channel, which a local devnet has none of. So the backend
  (`src/select_logic.*`) asks for the account in the shape of the draft LIP's
  `lez.accounts.select`, `{ schema: "lez.accounts.v1", chain: "lez:<network>", kinds:
  ["public"], count: "one" }`, and answers it from `lez_core`'s accounts (reads only), as
  `{ accounts: [{ ref (CAIP-10: lez:<network>:<base58 id>), kind, label }] }`, which the view
  lists. An account that cannot sign (a program's, such as the bridge's own, or one the wallet has no
  key for) is listed last, greyed out with why (`zxmr_module`'s `unusable_accounts`). When a wallet answers that intent, the request goes to it as it is. The intent is not
  declared in `metadata.json` because nothing asks it yet.
* **Changing an account** is checked by the module before it happens (`account_change`), and
  a refusal is said, with why: a relayer account that has a stake, headers in their challenge
  window, a push running, disputes open or either automation on; an oracle account whose
  prices the node keeps fresh; any role's account while a transaction is being sent. A change
  that leaves something behind (markets, vaults, deposits or redemptions still held by the
  account being left, and the zXMR the user's account holds) is allowed and says what stays, for example "You curate zXMR-1 as Curator (Db1gh9…13Wm). If you switch to Operator (BrGB6S…ahhk), you can't manage zXMR-1 from here until you switch back. Nothing moves: the market stays with Curator.", and waits for **Change anyway**; the app then sends `choose_account` with the warnings that were shown (a JSON array), and the module refuses a change whose warnings are not those. A
  stake is never lost track of: it belongs to the account that made it.
* **The sidebar and the switcher** choose no account. They show the Monero network and say
  that each role selects its own. There is one choice per role, and none that competes.

## Layout

As the design canvas has it (the zXMR app design, one board per screen):
a sidebar (`qml/Sidebar.qml`), in a `LogosSidebarLayout`, with

1. the app's name and ⟳ (refresh);
2. **Overview**: the whole bridge in numbers and charts, no role's page; the LEZ wallet has to be unlocked, no account is needed. While it is open no role or page stays lit;
3. the four roles as a 2×2 grid: Use, Operate, Curate, Relay;
4. the role's pages, as above;
5. the Monero network (the one place the app shows the network; no account is chosen here: each role selects its own at the top of its pages, see "The account of each role"), and **Settings**. Settings is the current place while it (or Deploy, under its Advanced) is open: no role or page stays lit.

Where the content would get narrower than the layout's minimum (560) beside
it, that is under 792 wide (a phone, a tablet, a narrow pane), the same
choices are a switcher over the content (`qml/Switcher.qml`): name, network,
⟳, Overview and Settings; the roles in a row; the role's pages in a row when it has more
than one (short labels where a name is long: Balances, Redeem). There is no ☰ drawer: the design
system keeps navigation out of drawers on a phone (its `mobile-ready-ui`
skill also asks hosted apps not to draw a sidebar; the design chose one, so
it is the layout component's, and goes at narrow widths). Each page's own
header puts what it holds beside the title (the chain's status, a vault's
state) under it below desktop width.

Until `zxmr_module` has a config, Overview, the roles and pages are disabled, with a
line under them, "Set up the bridge first", and Settings is the page: a click
on a role then changes nothing, visibly. Colours are the design system's
(`Theme.palette`), not the canvas's.

## How it calls zxmr_module

Through its backend module. The app has one (`"backend": "module"`), so
Basecamp sandboxes the view: its `logos` bridge reaches `zxmr_ui`'s backend
and nothing else (no `LogosAPI`, so `logos.callModuleAsync` answers
`LogosAPI not available`), and the backend is restricted to its view. Every
call therefore goes to one slot, `callModule(callId, module, method,
argsJson, timeoutMs)` (`src/zxmr_ui.rep`), and its answer comes back as the
signal `answered(callId, payload)`.

The backend sends only the pairs of an allow-list (`src/relay_logic.cpp`),
each with its arguments' types, to the module's typed client (the SDK has no
generic call):

| Module | Methods |
|---|---|
| `zxmr_module` | `get_config`, `state`, `records`, `token`, `collateral`, `wallet_automation`, `verification`, `configure`, `submit`, `prove_deposit` (its wallet password empty), `create_token` (a market's token, before its OpenMarket: Curate), `register_deposit_key_image`, `justify_spend` (its transaction key and wallet password empty: the reserve wallet's grant gives them), `job_status(job)` (how far a background job is; see below) |
| `zxmr_module` and `monero_attestation_module`, the Deploy page's group (`deployCalls`) | `zxmr_module`: `deploy_status`, `deploy(program, path)`, `initialize(token, ata)`; `monero_attestation_module`: `initialize(checkpoint, pow)` |
| `zxmr_module`, the price feeds' group (`oracleCalls`) | `oracle_status()`; `token_info(token)` (a token is `native` or its definition account, 64 hexadecimal digits); `feed_check(feed, token)` (a feed is 64 hexadecimal digits); `feed_create(quote)`; `feed_post(feed, price)` and `oracle_keep_fresh(feed, price)` (a price is digits, more than zero; empty only for `oracle_keep_fresh`, which then keeps the price it has); `oracle_stop_keeping(feed)`. `oracle_post` and `set_price` are gone: a feed is an account of its own, created before any market. |
| `monero_attestation_module` (v0.3.17) | `get_config`, `attestation`, `suspicious_headers`, `disputes`, `configure`, `challenge`, `evidence(program, txid)` (how deep it has a payment); answering disputes: `awaiting` (the disputes that await the account's move), `respond(program, claim, challenger)` (one move, one transaction: a person's call, after a confirmation), `set_auto_defend(enabled)` (the person's choice to let the node answer on its own; `configure` keeps it too); `step_aside(ms)` (hold back header pushes while an account is being selected; `zxmr_module` has one too, for price posts); Headers: `headers` (each height's final block and pending claims), `place` (where it places a block's miner transaction: from a module without `headers`), `push_headers` (a job: it answers at once, and the view reads `push_status` every 2 s and can `push_cancel` it; while the module waits to try again after a call that got no answer (`retry`) the card says why and for how long, a push whose tries are spent is shown as failed in plain words, and when `push_status` itself is not answered three reads in a row the card says "The attestation module isn't answering" instead of "Pushing N headers…", and keeps asking, every 4 s); Stakes: `relayer` (the configured account's stake), `stake`, `unstake`, `withdraw` |
| `zxmr_module`, Relay · Headers' Try the protocol (`forgeCalls`, forge.rs) | `forge_status()` (a read: whether a false header may be pushed now, its reason if not, what it costs and the words of the confirmation; `hidden` on mainnet) and `forge_header()` (a person's click, after the confirmation: a new throwaway relayer account is funded from your account, staked and claims a false sibling of Monero's next block; about a minute, so no timeout). Neither takes an argument: the module reads everything it needs. A fixture's answers are the module's own (`tests/fixtures/forge_calls.json`, written by forge.rs's test, `UPDATE_FORGE_FIXTURE=1`) |
| `zxmr_module`, what a send costs and finalizing by hand (`spendCalls`, spending.rs, finalize.rs) | `spend_estimate(request)` (`{ items: [{ spend, count }] }`: the LEZ fees of what a confirmation is about to send, at the current price, as a sentence; see "Nothing is spent unasked"); `deploy_plan(path)` (how many transactions deploying a file sends); `finalize_ready()` (your headers whose challenge windows have passed, the button's words, its reason while none has) and `finalize_headers()` (a job: it finalizes them) |
| `monero_node_module` | `get_node_config`, `set_node_config`, `get_info` (Settings, the Monero node; Headers); `raw_json_rpc` for `get_block_headers_range` only, `{ start_height, end_height }`, at most 20 headers (Headers: a page at a time, older ones as the list is scrolled) |
| `zxmr_module`, Relay · Headers' logic (`headersCalls`, headers.rs; pure) | `headers_view(env)` (the list for the window, anchored at Monero's tip or LEZ's newest header, from what zxmr_module holds: it reads Monero's node and the attestation itself, in the background from the client's start, newest first then older, and keeps what it read for both sides, so Follow: Monero | LEZ re-draws from that and reads only what is missing or new; a row for each height: the state, its words, who relayed it and every time in them; headers_store.rs, headers.rs), `headers_times(now, items)` (a time in words; what has happened is never "in"), `headers_push_text(env)` (what Push says while it runs and when it is done), `headers_answers(env)` (who answers disputes: the Respond buttons' words and confirmations, the attention line, the switch's confirmation and every sentence that depends on it; see Disputes). The view makes no reads for the list and draws the answers; a fixture's answers are the module's own (`tests/fixtures/headers_calls.json`, written by `module/rust-lib/tests/headers_fixture.rs`) |

Anything else, wrong arguments or a wallet password are refused with
`{ ok: false, error }` and nothing goes out. The modules speak JSON
(`{ ok, result | error }`), which comes back as it is; a call that fails is
`{ ok: false, error }` too. `timeoutMs` 0 (a submission, a proof, a
challenge) waits up to 10 minutes; otherwise the backend's deadline is the
view's, and the view answers itself 5 s after it if the backend cannot.

Paying a redemption twice pays twice, so the backend writes down that it is
about to ask the wallet, in `payouts.json` in the app's own folder, before it
asks. The record then becomes "paid" with the transaction id, or goes when the
wallet says nothing was sent. While there is a record the redemption is not
offered for payment, also after a restart; when the wallet never said how a
payment ended, the person settles it (the transaction id from the wallet's
activity, or "It was not sent"). A record that cannot be read or written stops
the payment. The records are this computer's: a payment made from another one is
entered with "I already paid it".

In QML every call goes through `ZxmrClient.callModule` (`qml/ZxmrClient.qml`;
`call` is zxmr_module's), which unwraps the reply (`Zxmr.unwrap`). Calls made
while the backend starts wait for it; a backend that stops fails the calls it
held. With a fixture (tests, screenshots) the fixture answers and nothing is
relayed.

### Calls that send are background jobs

`zxmr_module` runs every call that sends to LEZ or builds a proof as a background job, one
after the other, so a long one holds nothing else back: `submit`, `register_vault`,
`prove_deposit`, `register_deposit_key_image`, `register_handover_key_image`, `justify_spend`,
`report_spend`, `initialize`, `create_token`, `feed_create`, `feed_post`, `forge_header` and
`finalize_headers`. Each
answers at once `{ ok: true, result: job }` with `job = { job (a number), kind, label, state
("queued" | "running" | "done" | "failed"), text (a sentence for the person), step, ahead,
queuedAt, startedAt, finishedAt, elapsedMs, result, error }`; arguments that do not parse still
fail at once as `{ ok: false, error }`. `job_status(job)` answers the same shape: `result` is what
the call used to return once the state is `done`, `error` why once it is `failed`; an unknown job
is `{ ok: false, error: "no job N: …" }`. A done job also has `sent` ("Included in LEZ block 1234, fee
0.0268 LGO", "" until it is in a block; the fee is what the receipts of all its transactions say, or
"fee at most …", the most offered, where LEZ gives the wallet no receipt): the pages say a send as that, then what it did ("Included in LEZ block
1234, fee 0.0268 LGO: market 1 is open."; `Z.sentNote`), and the backend's flows put it in their `note` once `ok`. `deploy`, `configure`, the oracle's keep-fresh calls and
every read are unchanged.

- **QML**: `ZxmrClient.callJob(method, args, done, progress)` makes the call (30 s deadline), asks
  `job_status` every `jobPollMs` (1 s, 20 s deadline each), says the job's `text` to `progress`
  and to `client.jobText` (the newest live job's; `JobLine.qml` shows it once, in `Main.qml`), and
  ends with `done(error, result)` as the blocking call did. A poll that gets no answer is asked
  again, up to 5 in a row; the sixth ends the job in words that say it may have gone through and
  to check before trying again. Nothing is called back once the view closed. Every job call the
  QML makes (`submitJson`, `createNextToken`, `feedCreate`, `feedPost`, `pushFalseHeader`, `finalizeHeaders`,
  Activities' key image, Deploy's `initialize` of zxmr) goes through it.
- **Backend**: `prove_deposit` and `register_vault`, which the backend makes itself, follow the
  job the same way (`ZxmrUiBackend::followJob`; the decisions are `src/job_logic.*`, tested in
  `tests/backend/job_logic_test.cpp`). While the job runs its sentence is the `note` of `proofsJson`
  and `vaultJson`, which Deposit and Open a vault show as one line; when it ends the flow gets the
  `{ ok, result | error }` the blocking call gave.
- **Fixtures**: a call that `fixture.calls.jobs` does not list answers as before (the fixture's
  reply is the final one, no polling). `calls.jobs[method]` is a list of the `job_status` replies
  in turn (each poll takes the next, the last repeats): `{ state: "running", text }`, `{ state:
  "done", result }`, `{ state: "failed", error }`, or `{ error }` alone for a poll that fails; the
  call itself answers `{ job, state: "queued", text }`.

## The Monero wallet app: intents, through the backend module

Paying a deposit, sharing its transaction key and choosing a payout address
are the person's decisions, made in the Monero wallet app
([marclawclaw/logos-monero-wallet-ui](https://github.com/marclawclaw/logos-monero-wallet-ui/tree/zxmr-intents),
branch `zxmr-intents`, whose README documents each intent). zXMR asks for
them with intents, and **never takes the Monero wallet password**: the
wallet app asks for it, in its own sheets.

Only a module asks: the wallet app answers through `intents_module` from its
backend, and a QML view's `logos.request` reaches only QML providers. A core
module has no screen, so Basecamp would hold what it asks unseen; an app's
backend asking right after a click in the app's screen is opened at once. And
`review_send` hands over a send only to the module that prepared it. So the
app has a backend module, `zxmr_ui_backend` (`"backend": "module"`,
`src/zxmr_ui.rep`, `src/zxmr_ui_backend.*`, its decisions in
`src/pay_logic.*`), that

* asks `intents_module` (`request`, then `result` once `settled`) for the
  six intents in `metadata.json`'s `uses` (five of the Monero wallet's, and the shell's own, below);
* calls `phi_monero_wallet_backend` itself: `wallet_status`, `list_wallets`,
  `prepare_send`, `send_status`, `cancel_send`;
* hands the transaction key `monero.wallet.tx_key` shares straight to
  `zxmr_module.prove_deposit`: the key is never a PROP, so the view never
  sees it.

The view reads the backend's state as JSON PROPs (`payJson`, `proofsJson`, `addressJson`,
`manageJson`) through `ZxmrClient` (`pay`, `depositProofs`, `chosenAddress`, `walletApp`).

The sixth intent in `uses` is not the wallet's: `basecamp.apps.launch`, which the shell itself
provides (no chooser, no consent: it is navigation), brings an app forward by its name. zXMR raises
it for the LEZ App (`phi_lez_wallet_ui`), where the person unlocks the
LEZ wallet: see the setup block below. It exists in Basecamp since its `basecamp://` links
(2fabc3c, September 2026); the Basecamp `nix run` builds (a1a7fca, December 2026) has it.

**Saying what is read.** While `ZxmrClient.loading` (and any read of the LEZ, attestation or Monero
node modules), the backend sees every call the view relays, and `readingJson` says what is going
(`src/read_logic.*`; `ZxmrClient.reading`, `readingText`): "Reading the bridge program on LEZ…",
"Reading markets (3 of 7)…" (reads of one kind are counted together), "Waiting for the attestation
module to answer (12 s)" once a read takes 8 s, "LEZ wallet syncing: block X of Y" while `lez_core`'s
`get_last_synced_block` is behind its `get_current_block_height` (asked at most every 3 s while a
read has taken 2 s), and after a failure what was not read and why ("Could not read
the attestation's settings: the attestation module did not answer in 14 s (it may be waiting on LEZ).
Trying again.", "Could not read your account: …"; a state to set up is not a failure). A read that
got no answer, or whose module got none from another, is asked again without a click: the backend says
when (`readAgain`, after 5 s, 10 s and so on up to every minute) and the view reads again what is not
read. Its sentence stands until it is answered.

| Intent | Raised from | Params | Its answer, used for |
|---|---|---|---|
| `monero.wallet.unlock` | Pay from my Monero wallet, with no wallet open and one on the bridge's network to open | `{ wallet }` | paying on |
| `monero.accounts.manage` | the same, with none or several to choose from; Operate's Revoke and Manage access, and Grant when the wallet app has no `monero.wallet.automate` | `{}` (a hand-off) | the person opens a wallet, or grants or revokes automation, there |
| `monero.wallet.automate` | Open a vault's **Grant your node signing access**, and the Dashboard's **Let your node use the reserve wallet** | `{ wallet, module: "zxmr_module", scope: "duties", purpose }` (all four, filled in by the backend: `src/grant_logic.*`) | `{ wallet, module, scope, network }`; `cancelled` (declined), `bad_request`, `failed`. Whatever it answers, `phi_monero_wallet_backend.automation_status()` is read after it, and only what that shows is called granted |
| `monero.wallet.review_send` | right after `prepare_send({ address: reserve, amount })` | `{ requestId, exactAmount }` (the deposit's amount: one transaction, the fee on top) | `{ requestId, txids }`: the payment's txid |
| `monero.wallet.tx_key` | once sent, or Ask my Monero wallet for its key (a txid alone) | `{ txid, wallet? }` | `{ txKey }`, to `prove_deposit(deposit, txid, reserve, txKey, "")` |
| `monero.wallet.receive_address` | Redeem's Choose in my Monero wallet | `{ label: "zXMR redemption", fresh: true }` | `{ address, network, … }`: filled in if `network` is the bridge's |
| `monero.wallet.receive_address` | Open a vault's Select reserve account in Monero wallet | `{ label: "zXMR reserve", primary: true }` | `{ address, wallet, network, addressIndex: 0, … }`: the reserve is that wallet's main address, `wallet` the one to grant (`primary` is the wallet app's, on marclawclaw/logos-monero-wallet-ui `zxmr-intents-primary`, and `monero.wallet.automate` is `zxmr-intents-automate` at 5e98b67, which the flake pins; an older app ignores it, and a subaddress, another network or no index is refused here: `reservePick`, `src/vault_logic.*`) |

**Pay and prove a deposit** (Mint, a deposit awaiting payment) shows a
row per step (unlock, prepare, review, key, prove), each done, now, yours
(waiting on you in the wallet app), next or stopped, then what stopped it
and what to do:

* refused before or at the review (cancelled, a split or another amount
  under `exactAmount`, the preview expired, Tor not ready): **nothing was
  sent**, Pay again. On any refusal the backend reads `send_status` first
  (the wallet README's rule: `failed` is no proof nothing was sent), and
  `cancel_send`s a send still preparing or previewed;
* `send_status` committing, unknown, or forgotten: **the payment may have
  gone out**. The page says to check the wallet's activity first and offers
  Check the payment again (`send_status` again), never Pay again;
* sent, but the key not shared: Ask my wallet for the key again (the txid
  is all it needs);
* the proof refused (not deep enough yet, headers not relayed): Prove again,
  with the key the backend holds.

Paid from another wallet stays: the transaction id and its key, proven with
`prove_deposit(…, txKey, "")`. The password field is gone.

**Open a vault** (Operate · Dashboard) takes a market, its collateral (a token, or
LEZ's native token) and amount, the fee and bond of new deposits, the cap the
curator is asked for, and the Monero Reserve Account ("where Monero deposits are
paid by users, to mint zXMR tokens"); then Review and Open the vault. The market
list marks each row's state apart: selected (a border, a tint and a filled mark),
hovered, and not approved (a word, in warning colour; still selectable, and the
line under it says what selecting does: ask its curator, on the card below).
The operator registers first and the curator approves after: `register_vault`
needs no approval, but at least the market's minimum collateral for the token,
which the curator sets for each listed token. The page shows each market's
minimums (zxmr_module's `operate_view`) and greys the button, with the reason,
while the amount typed is below it. The Dashboard says, for each vault, where the
approval stands: *Waiting for the curator's approval*, *Approval proposed, takes
effect at …*, *Approved, taking deposits*, and gives *Withdraw and close* while it
waits (all the collateral back at once, no exit delay). Each of the other reasons
the form cannot send yet (a vault there already, an amount over your balance,
terms the program refuses, the wallet closed or not granted, the market
unverified) is the text under the button.
The reserve account is picked in the Monero wallet app, never preselected: nothing is
shown (no wallet, no address) and nothing is chosen, whatever wallets the backend
lists, until the person raises `monero.wallet.receive_address { primary: true }` with
**Select reserve account in Monero wallet** (`chooseReserve`, answered into
`reservePickJson`). One next action shows at a time, the others greyed with a
reason: select, then **Grant your node signing access** (what the node signs: the
reserve-ownership message, key images and spends of that wallet; it sends no XMR,
you pay redemptions yourself), then the Review. **Grant** raises `monero.wallet.automate`
with the wallet picked, `zxmr_module`, the scope and a one-line purpose, and the wallet app
opens the account itself if it is closed, so nothing says "open it first". **The scope is
`duties`**: zxmr_module's duties on a reserve wallet are its view key, a transaction's key,
the received outputs, the signed key images and a signature with the spend key
(`module/rust-lib/src/wallet.rs`'s `Wallet`); it never builds or sends a payout, so
`duties+payouts` (which would let it send Monero with nobody confirming) is not asked for, and
the page says so before the click. The answer in words (`automateJson`, `src/grant_logic.*`):
allowed (called granted only when `automation_status` shows the grant, with the scope it shows),
declined (what that leaves), refused (`bad_request`: nothing granted), failed (the status is
read first: a grant that went through is shown as granted, one that did not as "nothing was
granted, ask again", and when the status cannot be read, asking again waits for **Check access
again**), and a wallet app without the intent (the manual **Grant in the Monero wallet app**). The hot-wallet warning shows once
access is asked for or in force. The wallet list is read again when the app
comes back to the front, so there is no button for it. `monero.wallet.unlock` opens the wallet
if it is not (its password is asked there), and
`openVault` (`src/vault_logic.*`) checks that the
reserve is its primary address and that `zxmr_module` has an open grant on it
(`automation_status`), then calls `zxmr_module.register_vault` with the
password empty. **No intent of the wallet app signs a message**, so the reserve
message (`reserve_message(market)`, shown on the page) is signed by
`zxmr_module` through the wallet's automation grant (`sign_message` on a wallet
granted to it, which makes the wallet hot: testnet only). Without a grant
nothing is signed or sent, and the page says to grant it in the wallet app. What
would let a person sign without a grant: an intent such as `monero.wallet.sign {
message, address, wallet? }` answering `{ signature }` after the password on
the wallet's own sheet, and `register_vault` taking that signature (or `submit`
with the `RegisterVault` instruction's `ownership`). `register_vault` is not
in the relay's allow-list: only the backend's `openVault` makes it.

**When the node's access ends** (`qml/ExpiryBanner.qml`, one component, a step of the setup block at the top of Operate, Relay
and Curate, on every page of each; no page of one role depends on another's). The access a person gives the
node on the reserve wallet lasts 90 days unless they chose "no end date" in the Monero wallet app, and when it
ends the node stops doing the operator's duties, so a missed deadline costs collateral. The module decides and
words it (`wallet_automation().expiry`, `module/rust-lib/src/wallet.rs`: `{ state, wallet, expiresAt, when,
title, text, kicker, canRenew, reason }`, with the clock passed in); the banner is layout only:

| state | when | tone | shown |
|---|---|---|---|
| `ok` | more than 14 days before the end | quiet | yes |
| `soon` | 14 days or less | warning | yes |
| `urgent` | 3 days or less | red | yes |
| `expired` | from the end on | red | yes |
| `no_end`, `none` | no end date, or no access | none | no (the Dashboard card says "no end date") |

"Your node's access to <wallet> ends in 60 days", then "It ends on <date> UTC."; from 14 days, also "After that your node stops
signing for the reserve, so you would have to do the duties yourself, before their deadlines: a missed one costs
collateral."; expired: "… has ended", "It ended on <date> UTC. Your node no longer signs for the reserve, so you
have to do the duties yourself, … Renew it to let your node do them again." Relay and Curate add the line "The
operator's reserve wallet" (only the operator's duties use this wallet; a relayer and a curator sign with a LEZ
account). Of several wallets the module says the one in the worst state, then names the others that ended or end within 14 days. **Renew** raises
`monero.wallet.automate` for that wallet again (the same request as Grant: the wallet app shows its review, with
the end date to choose), and then reads `automation_status`: only what that shows is called granted, with
"It lasts until <date> UTC" or "It has no end date". It is greyed, with the reason written, while the wallet
app cannot be reached, while it is being waited on, or until a request that failed is checked
(**Check access again**); a wallet app without the request gets "Renew in the Monero wallet app". The outcome
shows in the banner, which stays until the role is left even when a renewal with no end date takes its reason
away. Nothing moves when the data is read again: `ZxmrClient.expiry` is the last answer, replaced only when it
differs, kept when a read is under way or fails (Relay and Curate show nothing new then, no error), and Relay
and Curate read it after their own load, not before it. It is read again every 5 minutes, so "in 3 days" does
not go stale. Open a vault says "Access: until …" for the picked wallet once it is granted, and Operate ·
Activities says that the access has ended where it says whether the node may sign. This adds no call to the
relay's allow-list: `wallet_automation` carries it.

**Operate's reserve wallet** shows `zxmr_module.wallet_automation()` in words,
with no badge: "Your node registers key images with <wallet>, without your
password", then that the operator account pays the LEZ fee and redemptions stay with the person, then a two-sentence hot-wallet note (it can sign with the wallet's
keys, so its funds are at risk: keep only what the reserve needs), with the
grant's scope and whether the wallet is open (it acts only then); or "Not
automated: duties need you", with what that means for the key image and
redemption deadlines. When the access has an end, or has ended, the card also says so in the module's
words (`wallet_automation().expiry`, below), in the tone of its state, with **Renew** beside Revoke; the Grant
line reads `grants[].until` ("until 12 Jan 2027, 15:05 CET (in 60 days)" or "no end date"), in the time zone of Settings (the machine's own
by default; UTC or an IANA name by choice: `timeZone` in zxmr_module's config, which timefmt.rs and src/time_logic.* both
word times in; relative times ("in 7 min") do not depend on it). Revoke (and Manage access) raises `monero.accounts.manage`; Grant
asks `monero.wallet.automate` for the wallet that holds a vault's reserve (the backend finds it
by its address, else says so and offers the manual way): zXMR never grants automation itself,
the wallet app does after the person's click on its own review. Open a vault is one column in the order it is
done (market, collateral and terms, reserve wallet, confirm); a market that has
not approved the account is greyed (select it to ask its curator), and the
text the reserve wallet signs is folded away
under a `Details` line.

Until the backend module is ready, the buttons that need it are disabled and
the deposit says to pay from any wallet.

Reads go to the modules on start and on ⟳: `get_config`, `state`, then
`monero_attestation_module`'s `get_config` and, with an attestation
configured there, `attestation("")` (its root, `program` and `configHash`),
then `records` (every market, vault, deposit, redemption and handover, in one
call), then `token(market, "")` for each market, then `collateral(market,
index, "")` for each listed collateral (your balance of it and the market's
escrow; LEZ's native token's balances are LEZ's own). Records
come with accounts and hashes in hex, Monero addresses as strings and u128
amounts as decimal strings; a redemption's address goes back as the string
typed (checked here first). Writes wait for their block, then the view reads
again.

## Words

What the screens call things, so every role says the same. Module names,
program ids' formats, code names and file paths stay out of what a person
reads (they go under *Technical details*, below, or into the README).

| Say | Not | Meaning |
|---|---|---|
| **your node** | `zxmr_module`, `monero_attestation_module`, "the backend" | the Logos node on this device that does the app's work |
| **the Monero node** | `monero_node_module`, `monerod` | the node that reads Monero (Settings → Monero) |
| **the bridge** | "the zXMR program", `zxmr` | zXMR's programs on LEZ: markets, vaults, deposits |
| **the attestation** | "light client", `monero_attestation_module` | LEZ's record of Monero's chain, which every market names as its source |
| **your account** | "LEZ account", "root account", PDA | the account a role acts as, selected at the top of its pages |
| **header pushed** (a relayer *pushes* headers) | "claim" for a header | a relayer's statement that a Monero header is right, put on LEZ |
| **false header** (one pushed that is wrong: forged, or not on Monero's chain) | "forged" as a status | what a challenge disputes; the row says "False header: challenge it" |
| **forged** (a header that is wrong) | "false claim", "suspicious" | what a **challenge** disputes; the **dispute** is what follows |
| **take the collateral** | "claim default", "claim" | when an operator does not pay in time, the holder takes collateral instead |
| **start** | initialize, "initialized", STARTED | what a deployed program needs before use; one word everywhere (Deploy page, setup card) |
| **collateral**, **stake**, **bond** | | an operator's vault holds collateral; a curator and a relayer lock a stake; a challenge posts a bond |
| **build id** | image id | which compiled program (Settings → Advanced) |
| **amounts with their symbol** | "units", "base units", raw integers | `Z.amount`: "5,000 USDL", "20 LGO", "1.25 XMR" |
| **Monero** + the network | repeated per page | the network is shown once, in the sidebar; only a market on another network says so |

A fraud-proof attestation is optimistic by design: a header stands unless a
person challenges it in the window, and nobody should be told it is a limit
("not verified"): say how it is checked ("Checked by fraud proofs"). A person
starts each challenge; the app only detects.

## Shared patterns

Use these; do not make another.

**Greyed, with the reason, never hidden.** An action that cannot be done now
is listed, greyed out, and its reason is written under it. `ActionButton`
(`text`, `reason`, `primary`, `linkText`, `linked()`) does it: `reason: ""`
is an ordinary button; `reason: "Stake first."` greys it and writes the
sentence under it (`showReason: false` only where the reason is written
beside already, as EditRow's is). `linkText` adds the link that fixes it
("Go to Stakes ›", signal `linked`). The reason itself is `Reason` (a
sentence and an optional link), usable on its own.

*The one exception, the person's own:* Relay · Headers' **Try the protocol**
card (a button that pushes a false header on purpose, to play with the
fraud-proof protocol) is **not shown at all on Monero's mainnet**: there is
nothing to play with there, and a greyed button would only invite it. The
module says so (`forge_status().hidden`) and the view agrees by the configured
network (`headersNetwork`), in which case it does not even ask. On every other
network the rule holds: the card is listed and greyed, with the reason written
under the button, when a false header cannot be pushed now. Hide nothing else.

**One reason for a group.** When several buttons wait for the same thing,
say it once, above them: `ActionRow { reason: ...; linkText: ...; onLinked: ... }`
greys out every `ActionButton` and `ConfirmButton` in it
(`sharedReason`) and writes the sentence once, with its link; a button's own
`reason` still shows under it. Pass `reason: ""` and it is an ordinary row.

**One button pattern.** A card's buttons are compact, left-aligned, side by
side and wrapping: an `ActionRow` holding them, **one** `primary` (the
card's main action, first) and the rest secondary. No full-width bars, no
two primaries, no primary per table row (the one exception: Respond, on a
Headers row that awaits your answer: the answer owed is the page's main
action). `ConfirmButton` (an action with a
second click) follows it: compact Ask, then Confirm (primary) and Cancel.

**What stops a role is said once, for every button.** `ZxmrClient.roleReason(role, spends)` is why a role can
send nothing now: the settings are unreadable, the LEZ wallet is locked, no account is selected, the program failed
its check, the wallet cannot sign as the account, or the account holds too little for the fee. The last two come from
`zxmr_module`'s `able_roles` (`able.rs`), read with the balances. A `ConfirmButton` with `role` set says it
before its own `reason`; a button that opens a form asks `roleReason` itself. A page adds only its own checks.

**Nothing is spent unasked.** Every click that sends a LEZ transaction asks
first, in a `ConfirmButton` or a `LogosWarningDialog`: what is sent, from which
account, and the fee. Cancel sends nothing. Name what is sent
(`spend: [{ spend: "feed_post", count: 1 }]` with `client`) and `SpendLine`
writes the fee: zxmr_module's `spend_estimate`, at the current price, read when
the question opens ("About 0.027 LGO in LEZ fees at the current price."). It
never holds the button back: while the price cannot be read the line says so. A
new kind of transaction needs its gas in `module/rust-lib/src/spending.rs`.
A switch that lets a module send on its own asks with `TurnOnDialog`: how often
it sends, the fee of one and of a day, the account, that it is a hot wallet and
that it goes on after a restart. The switch moves once the change went through;
switching off does not ask. Opening a page sends nothing and writes no setting.

**Ids go under *Technical details*.** `Details { Field { … } }` is a closed
line "Technical details ⌄" that opens to its content (`title` can say
something else, `expanded` opens it). Hashes, account and program ids, image
ids, raw JSON: inside one of these, short in the text (`Z.short`), full in
the Field's copy button.

**Steps in order.** `StepRow { stepState: "done" | "now" | "todo" | "wait" | "failed"; text }`:
a tick for done, bold for now, muted for todo, and words only where the
person must act ("Your turn") or it stopped ("Stopped").

**No badges.** A word is coloured only where it needs a look (overdue,
forged, no price, failed): `Tone` is that word, not a pill. Never for a
normal state ("Ready", "Active", "Paid") the text beside already says. A hot
wallet is a plain sentence ("This is a hot wallet: …"), not a tag. No "Not
available yet" boxes: say nothing, or one plain line.

**Numbers and ids** (`Zxmr.js`). `Z.amount(raw, meta)` an amount of a token
with its symbol (`client.tokenOf(token)` / `Z.tokenMeta(token, metas)` give
`meta`; LGO is native); `Z.xmrAmount(piconero)` "1.25 XMR"; `Z.count(n)` a
plain whole number with groups of three (heights, counts); `Z.short(id, n)`
the one id shortener (`abcd…wxyz`).

**Times of what happened.** An event in the past reads "just now" or "4 min ago", never "in 4 min": a Monero block's time may be ahead of the clock (regtest allows it) and LEZ's clock need not equal the device's. Relay · Headers gets them from zxmr_module (`headers_times`, `headers_view`; headers.rs `ago`, `ago_short`); `Z.relative` is for what is still to come (a deadline, a window's end) and for the other roles' times, which are LEZ's own clock. Inputs that show a number group it too,
and read it back without the commas.

## The curator's logic is in the module

What the Curate pages decide is `zxmr_module`'s (`module/rust-lib/src/curate/`),
not QML's: the curator's instructions (which of `Instruction` to build, with
exact integers: a cap or a fee above 2^53 is not rounded), each parameter's
text, input and validation, the timelock text, what is pending, health, the
operators and duties, the activity and fees, and the wizard's rules and
conversions. QML draws what comes back and keeps one-line handlers. Four calls
(`curate_meta`, `curate_view`, `curate_plan`, `curate_wizard`, in the backend's
allow-list like every call; each answers `{ ok, result | error }`):

| Call | Arguments | Answer |
|---|---|---|
| `curate_meta()` | none | the constants: `params` (the parameter groups: key, label, help, kind, suffix), `maxCollaterals`, and the wizard's `wizardSteps` (names), `wizardStepDefs` (each step: `name`, `intro`, `kind` collaterals, ratios or params, `extra` stake or none, `id`, `items`: its parameters), `networks`, `wizardRatios`, `wizardParams` (default texts), for the network `zxmr_module` is set to: the form starts from that network's values, each time typed in the unit of its value (minutes under an hour, hours, days where the field is in days; each item has `unit`, and `doc`, the link to its page by its key). The Parameters page reads each market's own `params.<key>.suffix`: a market opened with 3 days reads `3 days` on any network. Read once (`client.readCurateMeta()`, again when the network changes), kept in `client.curateMeta` |
| `use_view(request, env)` | `{ mint?: { vault, amount, held?, fee? }, burn?: { vault, amount, address?, held? } }`: what is being typed (`amount` in piconero, `held` the account's balance of the vault's collateral or of the market's zXMR, `fee` `spend_estimate`'s of `request_deposit`, for LGO collateral), `{}` for none | `liquidations`: each liquidated vault with zXMR left, when payouts start (`payouts.text`) and `redeem` (`open`, `reason`); `settlements`; `claims` (`deposits` and `redemptions` of the account that wait for the operator, each with why its collateral cannot be taken yet); `mint` and `burn` (`reason`: why LEZ would refuse it). Shapes: `holder.rs` |
| `overview(env)` | none | Overview's numbers, over every market, vault and operator: `tiles`, `supply` (its history as points on an axis from 0 to 1, in the order of the requests), `collateral`, `vaults` (each one's collateral and what it owes, on one axis), `operators` (`states`, `came`, `went`), `deposits` and `redemptions` by outcome, `markets`; `empty` says why there is nothing. Shapes: the doc comment of `overview.rs` |
| `operate_view(request, env)` | `{ account?, market?, collateral?, amount?, held?, fee? }` (`held` and `fee`, for LGO collateral: the account's balance and `spend_estimate`'s fee of `register_vault`, which come out of the same LGO; without a market, the fee of `add_collateral`) | `markets` (each market's minimum collateral for every token, in words, and where the account stands), `vaults` (the account's active vaults: the approval's words, `stage`, whether it closes at once, with why not, and how much collateral may be added and withdrawn, with why no more), `reserves` (each address that an unfinished vault has for its reserve, with why no other vault may), `register` (the minimum for the collateral picked, and why what is typed may not be registered). Shapes: `operate.rs` |
| `curate_view(market, env)` | a market id | `operatorList` (the operators by status: groups, rows with their words, times, facts and actions, each with its `reason` while it cannot be done), `proposeReason` (why no change may be proposed: the timelock holds 16) and `feedReason` (by collateral: no other feed prices its token), `minimum` and `collateralPending` (the least collateral of each token), `params` (text, input, pending line, by key), `pending` (every change, with its line, timing and why it cannot be executed), `health`, `activity`, `fees`, with every sentence the pages show. Shapes: the doc comment of `view::build` |
| `curate_plan(action, market, args, env)` | `action` `param` `{key,text}`, `approve` `{operator}`, `remove`, `add_stake` `{amount,held?}` (`held`: what the account holds of the stake's token, in base units; more than that is refused), `unstake` `{amount}`, `retire`, `list` `{token,feed,secure,liquidation,minimum}`, `minimum` `{index,amount}`, `feed`, `cancel`/`execute` `{id}`, `flag`/`liquidate`/`liquidate_exited` `{vault}`; amounts are the text as typed | a plan `{ instruction (what `submit` takes), pretty, mode (now or timelock), title, summary, effect, caveats, sections, outcome, outcomeWithId?, createToken? }`, or `{ error, field? }`. `sections` is the review's body, each `{ title, lead?, items, numbered }`: What happens (numbered), What is fixed for good, What comes next, Good to know, Who signs. `outcome` ("the market is open") is what the send did, for the result line: "Included in LEZ block 1234: market 1 is open." |
| `curate_wizard(request, env)` | the draft's texts, the stake token's balance (a stake above it does not go on), the attestation (`att`: a known one picked, or one pasted), the attestation this node relays for (`relayed`), the attestation's choice, `plan: true` at Review | each step's problems and reason, `attestations` (the attestations that exist, found on chain: each named by a market, plus the one this node relays for, deduplicated, each by its LEZ address in base58 with its image id, build and who names or relays it; `mode` says whether to list them (`one` is the choice, with nothing picked unless exactly one is known, or `pick`) or to paste, and `effective` the one chosen), token states, feed lines and options, the stake and cap in each other's units, the rules summary, and (at Review) the plan |
| `address_of(text, env)` | an address as typed: LEZ's base58 text of an account or program id (the Bitcoin alphabet, as the LEZ App shows it), or 64 hexadecimal digits | `{ text, ok, hex, address, short, name, error }`: the id as the module's calls take it (hex) and as it is shown (base58, `short` is the first 6 and the last 4 characters, `name` the LEZ App's default name). Settings' program fields, the token field and the client's `addressBook` ask it |

`env` is `{ now, names, meta, oracle, account, network, attestation }`, what the client knows and the module
does not (the clock, local names, token metadata, the feeds, how far the attestation has come): `client.now` and
`client.curateEnv`. A request for a stake in LGO adds `fee` (`client.feeOf`), which comes out of the same balance.
The clock moves every 15 s. `CurateQuery` and `OperateQuery` with `followsClock` ask again as it
does, quietly (nothing greys, a failed answer keeps the last one), for the views whose words or
actions depend on the time.
The module answers from the records it last read (the cache is dropped by
`submit`), so no number goes through JavaScript: a refusal names its `field`.

Calls are asynchronous, so the pages ask through `CurateQuery` (`request`:
`{ method, args, env? }`; `result`, `pending`, `error`). It keeps the last
`result` while a new answer is pending, so nothing flickers, and it asks again
when the records or `env` change. The dialog and the wizard grey Review and
Send while `pending` and never act on a stale answer. A page shows nothing of
another market's `view`.

Tests: the logic is Rust unit tests (`cargo test` in `module/rust-lib`: the
parameters, plans, changes, duties, health, view, wizard, and the big
numbers); the QML tests only check what is on screen. The fixture (tests,
screenshots) answers the `curate_*` calls from `tests/fixtures/curate_calls.json`,
made by the real Rust from `demo.json` (`overview`'s vaults, deposits and redemptions are
`overview_records.json`'s: a bridge whose supply adds up, which the demo's, made for its screens, does not):
`tests/fixtures/curate_requests.json`
lists what the screens ask, and
`UPDATE_CURATE_FIXTURE=1 cargo test --no-default-features --test curate_fixture`
(in `module/rust-lib`) rewrites the answers. Without the variable that test
fails when the file is stale. A question the file lacks prints
`curate fixture miss: <call> <key>`: add the key to `curate_requests.json`.

What is still JavaScript, and why: `Zxmr.js`'s formatters and `Z.tokenState`,
which every role and `TokenField` share (the module has its own copies for the
curator, `curate/fmt.rs`); `Z.canonicalJson` (the fixture's keys); and the
values a page derives on its own from client state (an account's balance of a
token, a vault's name).

## Each role's files

The LEZ account is each role's own choice, not a shared setting: `AccountSelect`
is one shared component, mounted at the top of each role's view, so each future
role app mounts its own. See "The account of each role" below. Until an account
is chosen the settings save with the all-zero account, which the app reads as none.

Use, Operate, Curate and Relay are meant to become four apps, so each role's
code stays its own: a role's views import no other role's. Curate's are
`CurateView`, `CuratePage` (what the four pages share), `CurateDashboardPage`,
`CurateOperatorsPage`, `OperatorsList`, `CurateParametersPage`, `CurateBalancesPage`,
`CurateDialog`, `MarketWizard` (Open a market), `PlanSummary` (what a plan will do, shared by the dialog and the wizard), `CuratePendingCard`, `CurateMarketPicker` and `CurateQuery` (asks the module's
`curate_*` calls, below); a test checks they name no other role's view.
What several roles use is shared: `Card`, `Field`, `Page`, `Tone`, `EditRow`,
the button and reason components, `Details`, `StepRow`, `ErrorFrame` (the red
outline of a value that cannot be used), `TokenField` (below), `WizField`,
`ZxmrClient` and `Zxmr.js`. The next two sections say how to use them.

`OverviewPage` is no role's either: it names none of their views, asks one read-only call (`overview`) and
draws the answer. Its charts are plain QML: `StepChart` (running totals, with the values of a point on hover,
press or the arrow keys), `SegmentBar` (how a whole splits), `ShortList` (a list's first rows, then all), and
`Chart.js`, the one place that holds the charts' colours.

`DeployPage` is a page of its own, under Settings → Advanced ("Deploy programs…" opens it):
outside the four roles, it names none of their views and calls only
`zxmr_module` and `monero_attestation_module` through the client. Deploying
needs a LEZ account with funds and the program binaries in one folder
(`zxmr.bin`, `attestation.bin`, `token.bin`, `ata.bin`, `feed.bin`); a program that is not
the reviewed build is accepted under its own image id, which Settings then
holds, and the page says so.

Opening a market sends the market's token first: `zxmr_module.create_token`
for the id the bridge gives out next (read again just before), then the
`OpenMarket`. A token that exists already is the one the market takes; if
another market took the id in between, the confirmation says which token
belongs to which.

A curator's change is a small form, a confirmation that says what the program
will do and when (at once, or proposed on the timelock with when it becomes
executable; it does not expire) and shows the exact JSON given to
`zxmr_module.submit`, then Send.
`crates/zxmr-core/tests/curator_json.rs` checks that JSON reads back as the
instruction it names.

## Screens, and what feeds them

| Role · page | Screen | zxmr_module calls | From the fixture only (Gaps) |
|---|---|---|---|
| Overview | zXMR minted, burned and in circulation, now and step by step; the collateral against what each vault owes; the operators in and out; deposits and redemptions by outcome; a row a market | `overview` | — |
| Use · Markets | every market | `state`, `records` (markets, vaults); `monero_attestation_module.attestation("")` for the header status | relaying column |
| Use · Markets | a market: whether it reads the verified attestation, choose an operator, mint | `records`, `verification` (its market check, under the title); `collateral` (your balance of the vault's collateral, beside the bond); `use_view` (`mint`: why it can't be reserved now); `submit` `request_deposit` (vault's terms, market's curator fee, the amount to the piconero) | names, token symbols |
| Use · zXMR Balances | balances, each token's details | `records` (markets), `token` (token id, token program, supply, your holding and balance), `get_config` (bridge program); Copy all as JSON | token symbols |
| Use · Mint | the list, and a deposit's tracker: Pay from my Monero wallet (its confirmation covers the proof that follows, and says its fee) and its steps, or a payment from another wallet; proving the payment, again or by hand, and taking the late operator's collateral ask first | `records` (deposits, vaults, markets); `use_view` (`claims`: why the operator's collateral can't be taken yet); the backend's pay flow (`monero.wallet.unlock`, `prepare_send`, `monero.wallet.review_send`, `monero.wallet.tx_key`), then its proof, one a deposit in `proofsJson`: `evidence` every 10 s until LEZ has the market's confirmations, then `prove_deposit` with the key; another wallet's payment (txid, tx key) takes the same path through `proveWithKey`. The keys are held in memory only: after a restart, the transaction id and "Ask my Monero wallet for its key" start the proof again; `submit` `claim_deposit_default` once the operator is late | — |
| Use · Redeem | burn for XMR, redeem from a liquidated vault, settle a vault whose operator announced its settlement, take a late operator's collateral; each asks first, with its fee | `records`, `use_view` (`liquidations`, `settlements`, `claims`, `burn`), `token` (your balance); `monero.wallet.receive_address` (Choose in my Monero wallet, its network checked); `submit` `request_redemption` (the address as typed or chosen, checked here); `submit` `claim_redemption_default` | — |
| Operate · Dashboard | your vaults and where each one's approval stands (Withdraw and close while it waits), Open a vault (the markets' minimums, form, reserve wallet, confirmation, steps), and whether its reserve wallet is automated | `records` (vaults, markets: approvals and pending changes), `operate_view` (the approval's words, the minimums, what may be registered), `collateral` (your balance of each collateral), `wallet_automation`, `reserve_message`; the backend: `listReserveWallets`, `unlockReserve`, `openVault` (`monero.wallet.unlock`, `register_vault`); `monero.accounts.manage` (Grant / Revoke) |
| Operate · Activities | what is due and its deadline; what happened | `records` (deposits, redemptions, handovers); a deposit's key image, which the node registers by itself under an open grant on this vault's reserve wallet (the row says so; its button, `register_deposit_key_image(deposit, "")`, comes back with the reason when `wallet_automation()` has the deposit in `keyImageErrors` or a `keyImagesError`, and is greyed out without that grant); a redemption: the backend's payout flow (`monero.wallet.unlock`, `prepare_send`, `monero.wallet.review_send`), then `evidence` until the payment is deep enough and `justify_spend` (below); justifying a reported spend needs the operator node | the node's log |
| Operate · Parameters | the vault's settings and exits: Leave, **Announce settlement** (for good; says it cannot be taken back), **Settle the vault** (greyed until a price observed 30 blocks' time after the announcement can exist), what happens next and when, and for a liquidated vault when payouts start, "do not move or spend the reserve until reports end" and Finish the vault | `records`, `operate_view` (`vaults[id].exit`, `liquidated[id]`); `submit` `set_deposit_terms`, `set_accepting_deposits`, `leave`, `announce_settlement`, `settle_exit`, `sweep_liquidated`, `close_vault` | requested cap (the program keeps none) |
| Operate · Balances | collateral, fees, the reserve | `records`, `collateral`, `operate_view` (`vaults[id].add`, `.withdraw`); `submit` `add_collateral`, `withdraw_collateral`; the backend's `readReserveBalance` (`balances(0)` of the open wallet) | fees withdrawable (none: the program pays them at the mint), node log, gas, duty key |
| Curate · Dashboard | the market at a glance (health in plain rows, only a row that needs a look is coloured; how Monero's blocks are checked in words, the ids under Technical details); **Open another market**, a wizard (below). An account that curates nothing sees "You don't curate a market yet" on every page, with **Open a market** as the main action and a link to look at another's market | `records` (markets, vaults, deposits, redemptions, pending changes), `verification`; `attestation_choice(program, image_id, exposure_cap)` (the config hash for the OpenMarket); `submit` `open_market` | node status, relaying |
| Curate · Operators | ONE list of the market's operators, grouped by where each stands: **Waiting for your approval** (a vault registered, collateral locked, nothing approves its operator), **Approval proposed** (on the timelock: when it can be executed; it does not expire), **Ready to execute**, **Approved** (the limit as text: what its collateral covers), and a short last group (leaving, removed, liquidated, closed). A row says the name (else "Account 3eHk"), the short base58 address, the vault, its collateral and where it stands with its times; a click opens its panel (facts, and its actions: **Approve** (one button, no input), **Execute** (the primary action of a ready row), **Cancel**, **Remove**, **Flag** / **Liquidate** / **Liquidate at exit** / **Settle** while the vault owes something). One that cannot be done yet is greyed out with why, and when. Nothing executes an approval by itself: the curator presses Execute from when it is due, however long after. Quiet link under the list: **Approve an account that has no vault yet…** (its base58 address). The module (`curate/operators.rs`) decides every group, sentence and action; `OperatorsList.qml` draws them | `records` (vaults, redemptions); `submit` of each curator instruction and vault duty | node status |
| Curate · Parameters | what waits on the timelock first (only when something does), the rules folded by group (each group's values in a line, periods in days where they read better), collateral | `records`; `submit` `propose` (`SetParams`, `ListCollateral` and `SetFeed`, each naming `feed` and `feed_program`), `cancel_change`, `execute`, `raise_min_stake`, `retire_collateral`; "List a token" picks its token with a TokenField and a feed of that token | — |
| Curate · Balances | withdrawals waiting first, the first-loss stake, the fees earned (one sentence: they are paid at each mint, so there is nothing to withdraw) | `records`; `collateral`; `submit` `add_stake`, `propose` (`Unstake`) | — |
| Relay · Headers | Monero's tip ("mined X ago") and the attested tip ("moved X ago": the attestation's clock, `stalls.advanced_at`, when the tip last moved on LEZ; a time already past never reads "in": one ahead of the clock, as a regtest block's may be, is "just now"), how far behind; the challenge window, said once (or, on a test attestation that doesn't check proof of work, a line saying so); Pushing headers: the signing account in a plain "hot wallet" sentence, its stake (FraudProof), how far behind Monero the attested tip is, what one stake covers (`StakeExplainer`, also on Stakes), Push missing headers up to a height (Monero's tip until edited; it asks first: how many transactions and headers, the account, the height, the fee, and under fraud proofs that they are finalized here later for another; while it runs the button says "Pushing 12 headers…" and a line how many header transactions are sent ("312 of 1,836 header transactions sent, about 25 min left": the attestation module's time left at its pace of the last minute, given once it has three transactions and 10 s to go by, rounded (10 s under a minute, the minute under an hour) and renewed at most every 10 s, half way towards the new figure, so that it does not jump; zxmr_module's `headers_push_text` does it, the view passes its last answer's `memo` back), with, apart, that each header is final once its challenge window has passed, the list switches to Follow: LEZ and scrolls to the newest header, then "Pushed 12 headers, heights 1,901–1,912; final in about 1 min." (while the module says it is not finalizing, no time is promised: "Included in LEZ: 12 headers, heights 1,901–1,912. Not final yet: finalizing is failing."; the line is asked again when that changes); greyed out with the one reason and a Go to Stakes link above it until the account is staked, and while level with Monero), **Finalize N headers** (fraud proofs, with automatic pushing off and headers of yours pending: greyed until the first window has passed, with when; it asks first, sends at most 60 headers a click and says what is left; `finalize_ready`, `finalize_headers`), Automatically push headers (`autoRelay`; turning it on asks first: two transactions a header, about 720 blocks a day, the fee of a day and of the headers missing now, the hot wallet; by hand only while it is off; the switch is free while a push runs, with the line "Takes over when this push is done: your node then pushes each new header itself." under it, or "Switch it on and your node takes over when this push is done." when it is off: the push is the one sender while it runs; under the line that says what it is doing, one line in the warning colour when the module says the claims whose windows ran are not being finalized (`push_status().autoRelay.finalize`, attestation module v0.3.14, null while it works, or nothing is ready, or automatic pushing is off; `autoRelay.state` stays "level" or "relaying" regardless): "Headers are not being finalized (the LEZ wallet refused it: the transaction would fail). Retrying.", the reason cut at 90 characters, with **Details** beside it, folded: the module's own error, the passes failed in a row, when the first failed, how many headers wait and how many the next try sends. The line has a slot of one line's height, kept while automatic pushing is on, so the table below never moves as it comes and goes; `wallet FFI error 26` is said in words wherever a push's or finalizing's error is, zxmr_module's `headers_push_text`), **Answer disputes automatically** (`autoDefend`, off by default; one switch with Stakes and Disputes) and, while it is off, a primary **Respond** and its deadline on the row of a header of yours under challenge, an attention line above the page saying so; the heights as a table that scrolls in its own area, a page of twenty at first and twenty more, older, each time it is scrolled to its end (Monero block height, Monero block hash, Mined (short: "24 h ago"), Block hash on LEZ: the one the attestation program holds for that height on LEZ, which is what was pushed; Relayer: "you" or the other relayer's short address, copyable, "—" where it is not known; Status, with under it, in words, why a row could not be read, the raw error on hover) or, on a phone, a card each; Follow: Monero | LEZ anchors the list at Monero's newest block or at the newest header the attestation has, one still in its challenge window included. Status, by the module: **Not on LEZ** (grey), **Pushed, final in 42 s** (amber), **Window over, finalizing** (amber: its window has ended and the attestation does not yet hold the block as final; never "final" until it does, so a refused finalizing is not hidden), **Final** (green), **Different block on LEZ** (red; both hashes shown), **False header: challenge it** (red; why in words, a link to Disputes), **Checking…** (grey, this row's LEZ read is in flight) and **Couldn't read LEZ** (a Try again link; a module's "busy:" answer, or a timeout while your push is sending, is asked again by itself, with a growing wait, and never shown as a failure: the page says LEZ is busy with your push). A row shows with whichever side is known at once, the LEZ side "Checking…" only where the background read has not reached it; **Try the protocol** (under the push card; not shown on mainnet at all, the one exception to "greyed, never hidden"): one line saying that a header false on purpose is pushed from a new throwaway relayer account, so you can watch your node flag it and challenge it in Disputes; **Push a false header** (greyed with the reason when your LEZ wallet is locked, there is no attestation, it is not checked by fraud proofs, the Monero node has no block above the attestation's tip yet ("mine a block first" on regtest) or your account cannot pay it). Its confirmation says what is sent (a copy of Monero's next block with another nonce, claimed with a hash of zero), that it is not your relayer account's stake that is at risk, which account pays what (the throwaway account's stake and 2 LGO for fees, not paid back: the challenger who wins takes its share, the rest is burnt) and how long the claim stays open; then the height and the throwaway account, and **Open Disputes ›**, where the claim is listed once your node has checked it; a line with **Start checking** while the node does not check new headers (`autoWatch` off; not for a test attestation); **The attestation**: the program check (a tick or the reason it fails) and three folded Technical details (program account and build id, limits and settings, relay gaps when any); with none configured, an empty state and Open Settings | `zxmr_module`: `headers_view`, `headers_times`, `headers_push_text`, `headers_answers`, `forge_status`, `forge_header`, `finalize_ready`, `finalize_headers`; `monero_attestation_module`: `get_config`, `attestation("")` (the tip, `programCheck`), `awaiting()`, `respond("", claim, challenger)`, `set_auto_defend(enabled)`, `suspicious_headers("")`, `relayer("", "")`, `stake()`, `push_headers(height)`, `configure` | who pushed a final block (its record goes when it is finalized) |
| Relay · Disputes | A line saying the node checks every pending header (the module's `autoWatch`, which saving an attestation in Settings or on Deploy switches on with it: checking costs nothing, only a challenge posts a bond, and a person starts each one), or, where it is off, a line saying so with **Start checking**: opening the page does not switch it on; the headers the module finds forged, each with who pushed it, its window, hashes under Technical details, and Challenge (greyed out with why and a Go to Stakes link when the account's balance is short of the bond and its fee); ongoing disputes (Your move / Their move with a deadline, a captioned bar, rounds and the last move under Technical details); past outcomes in words; Answer disputes automatically (mirrored from Stakes), and on a dispute that awaits your move, with the switch off, the deadline, what the move does and a primary **Respond** (confirmation, then one transaction); "Nothing to dispute" on a test attestation | `suspicious_headers("")`, `disputes()`, `awaiting()`, `respond("", claim, challenger)`, `set_auto_defend(enabled)`, `challenge("", claim)` (v0.3.0), `configure` (Start checking); `zxmr_module`: `headers_answers` | relayers |
| Relay · Stakes | What this account can do ("Ready to push headers" / "Ready to challenge", or what is missing: "Stake 3.2 LGO to push headers"), its account under Technical details; the relayer stake: held (staked, leaving, lost), free to withdraw, headers pushed, the wait before withdrawing, **Answer disputes automatically** (the switch's home: off by default, turning it on asks first), Stake, Unstake, Withdraw (each asks first, with its fee; greyed out, each with its reason, or one reason above them when all three wait for the same); an attention line on top while a dispute awaits your move and the switch is off; challenging: the bond per challenge (posted with each challenge from the balance, never deposited beforehand), the balance, what it covers, what open disputes hold; an empty state on a test attestation | `relayer("", "")`, `stake()`, `unstake()`, `withdraw()`, `disputes()`, `awaiting()`, `set_auto_defend(enabled)`; `lez_core.get_balance`; `zxmr_module`: `headers_answers` | |
| Relay · Oracle (**testnet only**) | a plain "Testnet only" banner (a typed-in price is not a market price; a market that holds value needs a real oracle); **every feed** of the price-feed program: pair (XMR / quote token, compared by the token's account, never its symbol; the poster's short id told apart where two feeds look alike), price per XMR, age, status (stale or no price in colour; fresh in words), the markets that use it (cards on a phone); **Create a feed** (the quote chosen with a TokenField; it asks first); an editable price with **Post price** behind a confirmation and a **Keep fresh automatically** switch (turning it on asks first: the price, how often it is posted, the fee of a post and of a day), for each feed this account posts (another's has none), and what the node posted by itself since it started, with its fees (`autoPosted`); with no feed program deployed, a card that says so and opens Settings · Deploy | `zxmr_module`: `oracle_status()`, `token_info(token)`, `feed_create(quote)`, `feed_post(feed, price)`, `oracle_keep_fresh(feed, price)`, `oracle_stop_keeping(feed)` (its own group on the allow-list, and `OraclePage.qml`, so it can become an app of its own) | any price that is not typed in |
| The setup block (every role, `qml/AccountSelect.qml`) | ONE block at the top of the page for what to do before its actions work, in the order it has to be done: unlock the LEZ wallet, select the role's account, keep the node's access to the reserve in force (Operate, Relay and Curate). It shows the first step not done (headline, one line, one primary button, a secondary) and, under it or alone once nothing is left, the quiet line "Relayer account: Relayer · 7VDm7Y…oain · used as a hot wallet · LEZ wallet locked" with **Select account** / **Change** (it raises LIP 601's `lez.accounts.select` through intents_module: a wallet app that provides it asks the person and its receipt's one public account is the choice; chain `lez:<LEZ network>` from lez_core's `get_sequencer_addr` as the LEZ App names it: testnet, devnet, local, custom; while none does (`unavailable`), or it answers `failed`, zXMR lists lez_core's public accounts in the same shape and the person picks, with a quiet note when the wallet was asked; the person's `cancelled` is final, `src/select_logic.*`; a failure carries its `kind` and `title` (the LEZ wallet not answering is titled so, "No account to choose from" is only for a wallet with none) and, when it was a read of lez_core's accounts, `retry`: **Check again** then reads only that again, in place, `retryAccountSelect`). While the selection needs the wallet, header pushes and price posts wait (see "An account selection comes first"). The decision (which step, hot wallet or not, which buttons can be pressed and why not) is the backend's (`src/setup_logic.*`, answered per role in `setupJson` to the facts the page read); see "The top of a role's page" | backend `describeSetup`, `selectAccount`, `pickAccount`, `retryAccountSelect`, `cancelAccountSelect`, `openLezWallet`; `zxmr_module`: `role_accounts`, `account_change`, `choose_account`, `wallet_automation` | — |
| Settings | what every role shares, in titled groups: **Monero** (the network as a list of choices, the Monero node), **Bridge** (its program, the attestation program), **Advanced** (folded: the bridge's state account, a devnet's own build ids, Deploy). Save is greyed out, with "Nothing has changed.", until something changes (first run: a short numbered path and "Save and continue"). Not the account | `get_config`, `configure`; `monero_attestation_module`'s `get_config`, `configure` | — |
| Settings · Deploy | the five programs (zxmr, attestation, token, ata, feed) on the LEZ network the wallet is connected to: state in words (a coloured word only when it failed), the id under Technical details, whether it is the reviewed build, Deploy (it asks first: how many transactions, from which account, the fee; Confirm is greyed while the file cannot be read or the account does not cover all its parts), Use in Settings, Start (the bridge, as the curator; the attestation, as the relayer, from a checkpoint with a proof-of-work mode; `initialize` in the module; it asks first, with its fee); one primary per row (the next step), each button greyed out with its reason | `deploy_status` (read every 2.5 s while an upload runs), `deploy_plan(folder/<program>.bin)`, `deploy(program, folder/<program>.bin)`, `initialize("", "")`, `configure` (the ids of what was deployed, and a devnet's own image id); `monero_attestation_module.initialize(checkpoint, pow)` | per-segment progress (`lez_core` uploads in one call: the segments and the elapsed time are shown) |

**An account selection comes first.** A batch of 8 headers holds `lez_core`, which serves one call at a time,
for some 22 s on a 4-core machine, and a catch-up sends one after the other: a selection's own reads of the
wallet timed out. So from Select account until the account is set, the backend asks both modules to
`step_aside` (20 s, renewed every 10 s, at most 5 min a selection); the last one runs out by itself, so the
page reads what the account holds first. The transaction in flight ends first, which the dialog says: "Your
node is sending headers (312 of 1,836 sent), which keeps your LEZ wallet busy. It finishes the transaction it
is on, then waits while you choose.", with **Turn off automatic pushing** when it is automatic. After 20 s
with no answer the dialog says so and offers **Ask again**. Neither a bigger batch nor a fixed pause after
each would do: 16 headers keep `lez_core` for 42 to 46 s, past the 30 s a read waits, for no more headers a
minute, and reads time out during a batch, not between two.

**The top of a role's page** (`qml/AccountSelect.qml`, `src/setup_logic.*`; replaces the LEZ-wallet card and
the account bar that used to stack, and the reserve access banner under them). The LEZ wallet, the role's
account and what the node may do on its own are one domain, read in one order, so there is one block with the
next step and one quiet line:

| State (wallet · account · access) | Headline and line | Primary | Secondary |
|---|---|---|---|
| first read not done · any | "Reading which account the relayer uses…" ("Relayer account: none selected" once that is read and none is) | Select greyed: Reading… | |
| any · read failed | "Can't tell which account the relayer uses" | Check again | |
| locked · none | "Unlock your LEZ wallet": open the LEZ App and unlock it, then select the account | Open LEZ App | Check again (Select greyed: Unlock your LEZ wallet first) |
| locked · remembered | same; the account stays on the line, "kept, used once it is unlocked" (a hot wallet: your node cannot sign with it until then) | Open LEZ App | Check again |
| unlocked · none | "Select the relayer's account": nothing is chosen for you | Select account | |
| unlocked · remembered, not in the open wallet | "This account is not in your open LEZ wallet" | Select another | Open LEZ App |
| unlocked · remembered · reserve access soon / urgent / expired (Operate, Relay, Curate) | the module's words (`wallet_automation().expiry`) | Renew | Check access again |
| unlocked · remembered · everything in force | the quiet line only | Change | |

The order is the dependency: a locked wallet lists and signs nothing, so it comes before the account
(Select is greyed with that reason, not hidden); the reserve access is Monero-side but follows the
account, so a person is not shown two things to do at once, and an access that needs them is still on the
line while an earlier step is pending. In force (ok, no end date) it is one more phrase on Operate's line
("reserve access until 12 Jan") and nothing on Relay or Curate. **Hot wallet** is said only where the
node signs with the account without asking: the relayer while it pushes headers or answers disputes
on its own (`autoRelay`, `autoDefend`), the oracle while it keeps prices fresh (`oracle.auto`), the operator
while the node's access to the reserve is in force. The curator and the depositor sign on a click and are not
called hot. A program that is not there yet is a state to set up, not an error, and a different card:
when `state` answers `not_deployed: …` or `not_initialized: …`
(`attestation_not_deployed` and `attestation_not_initialized` for the attestation; the codes are
zxmr_module's, `absent_code`), the app shows a neutral card (`SetupCard.qml`) in place of the red
banner: the program Settings names (short), *Open Deploy* (primary) and *Open Settings*.
**zXMR never opens the LEZ wallet and never asks for its password**: no code path of the app reaches
`lez_core`'s `open` or `create_new` (not on `callModule`'s allow-list, and the backend makes no such
call), so there is no password field. *Open LEZ App* asks Basecamp to bring the app forward with the
shell's `basecamp.apps.launch` intent (`{ "app": "phi_lez_wallet_ui" }`; declared in `metadata.json`'s
`uses`, raised by the backend like the Monero wallet's intents: `openLezWallet`, `src/open_logic.*`,
answer in `openLezJson`). Basecamp answers `ok` whether or not the app exists (by design, so an app
cannot probe what is installed), so a refusal (`not_deployed`, `unavailable`, `timeout`) is the only
failure the block can say: "…Open LEZ App in the sidebar." While the unlock step (or a locked Overview) shows, the backend reads
`lez_core.list_accounts` every 3 s (`watchLezWallet`, `lezWalletOpen`: an empty list is a locked wallet),
and the client reads LEZ again by itself once the wallet is unlocked; *Check again* is the fallback. The
bridge's card is above every page, which show their empty states; the attestation's is on Relay · Headers
and Disputes. Any other error is still the red banner.

Deadlines and ages compare the program's clock (milliseconds) with this
device's.

### The Open a market wizard, and TokenField

Curate · Dashboard opens `MarketWizard.qml`: eight small steps and a review, in a
full-page dialog. The steps are the module's (`wizardStepDefs`); the page renders
what it is given, so a step can move or split without a change here. **1 Collaterals**: at least one row, each a token (a
`TokenField`) and the price feed that prices XMR in it (the picker lists only
feeds of base XMR whose quote token has that token's account: two tokens with
one symbol are two tokens; `feed_check(feed, token)` confirms the pick), "+"
adds a row, a row can be removed (not the last), one row holds the first-loss
stake, and the attestation defaults to Settings' (or another, its program,
image id and network typed). **2 Rates and fees**: the curator fee.
**3 Collateral ratios**: each collateral's secure and liquidation ratio and least
collateral of a vault. **4 Bonds and stake**: the highest bond, the handover bond,
the stake minimum, and the first-loss stake (in the stake token), shown converted at
the stake token's feed price (the price is quote base units per XMR; LGO has 9
decimals, a token's definition carries none: base units). **5 Penalties**.
**6 Amounts (XMR)**: the smallest amount and the highest Monero fee of a spend.
**7 Time periods**: every period, the redemptions per period and the market timelock;
a time under an hour is typed in minutes. **8 Monero confirmations**. Each parameter
has a "How this works" link to its page (`docs/market-parameters.md#<key>`) and, beside it, "Copy link" (the address on the clipboard, "Copied" for two seconds; for where the browser cannot be opened). Then
the review (every collateral and every group of parameters as set; what
`create_token` and `open_market` will send, with `feed` and `feed_program` per
collateral) and Send. There is no exposure cap in the wizard: a market opens with
none (it is a property of the attestation's security, which other markets relying
on it could use up; it will be designed at the attestation's level).

What is typed is kept in the client's `marketDraft` through Back/Next and
closing and opening the wizard, until the market is opened or **Discard draft**.
Each step has **Reset to defaults** for its own fields only. A greyed Next or
Review says why beside the button ("Needed before going on: price feed for
collateral 2; timelock"); a field that cannot be used gets a red outline and a
short message once it is left or the person pressed the greyed button. Every
action elsewhere (ActionButton, EditRow, ConfirmButton, the curator's dialog)
is the same: listed, greyed out, with its reason.

`TokenField.qml` chooses a token from a list: "LGO (native)", then every token a
market lists or the view has a symbol for, by symbol (two tokens with one symbol
carry their short id), and last **Another token (paste its account)**, which asks
for the definition account. A known token's details are loaded as it is chosen; a
pasted account's are loaded by **Load details** (automatic once the address is 64
digits): `token_info` shows the name, the decimals (or "None in the definition:
amounts are in base units"), the total supply and the authority; an account that
holds no token definition says so. The wizard, Curate's "List a token" and
Oracle's "Create a feed" use it.

When no feed prices a collateral's token, the wizard says so and links to
Relay → Oracle (`oracleRequested`; the draft is kept, and the Dashboard offers to
continue it). Step 2 is a summary of the ratios and parameters, with **Change**;
step 3 shows what the account holds of the stake token (LGO from the wallet, a
listed token from the collateral read) and, with a cap and a price, a suggested
stake. **More** holds *Reset this step to defaults* and *Discard the draft*;
the last step's primary button is **Open a market**.

## Gaps

What a screen needs that `zxmr_module` (or the chain) does not give yet. A
screen does not announce them (no "not available yet" boxes): it leaves the
column or the line out, or says one plain line; the fixture
(`tests/fixtures/demo.json`, `extras`) fills them in for screenshots only.

1. **Symbols and decimals.** `CollateralSpec` names a collateral token by id
   only, so a token's amounts show as raw units. LEZ keeps no symbol for any
   token: it names a market's zXMR `zXMR market N`, and the view calls it
   `zXMR-N`. LEZ's native token (`asset: { kind: "native" }`, id all zeros)
   is the exception: the view shows it as `LGO (native)`, 9 decimals, as
   LEZ's wallet shows it.
2. **Names.** No registry names curators or operators: accounts show as hex.
3. **Price feed.** No oracle: a market's price is whatever its feed account
   last set (`SetPrice`). The view shows its age and says when it is too old
   for deposits.
4. **Relaying.** Who relays for a market, header shares and relayers'
   stakes are not shown yet. Disputes are (logos-monero-attestation
   v0.3.0), on a `FraudProof` attestation; a devnet's `Unchecked` test
   attestation shows Devnet mode instead.
5. **Nodes.** No operator, curator or relayer node exists to report its
   duties, gas or health, and Basecamp cannot reach a server's Logos core yet.
6. **History.** Fees earned over time and past duties need events or an
   indexer.
7. **The wallet's side, packaged.** The backend module depends on
   `phi_monero_wallet_backend` and the intents need the φ Monero Wallet app,
   both [our forks](../README.md#why-we-use-forks). Logos's catalogue has
   neither: they come from the [nightly's catalogue](#install-the-nightly-without-building),
   and `nix run ./ui` opens the wallet app beside this one. Without the wallet
   app, pay from any wallet and prove it with the txid and its key.
8. **Adding the token to a LEZ wallet.** No intent for it: Copy all as JSON
   instead.
9. **Operator actions** (deposit terms, collateral, closing, leaving) exist
   as `submit` instructions but are listed, not offered, in this version. The
   curator's are offered (Curate).
10. **Free capacity** counts an operator's cap and collateral; the market's
    stake and exposure cap, which the program also checks, are not counted.

## Automatic pushing says what it is doing

`monero_attestation_module` v0.3.11's `push_status` carries `autoRelay` (`{ enabled, state, why, reason, error,
behind, failures, nextInMs, held, at }`) and `auto` (the push that runs is autoRelay's own catch-up). The Headers
card shows it under the switch, in zxmr_module's words (`headers_push_text`, stage `auto`: `headers.rs`),
and never says the node pushes when it does not:

| state / why | the card says | the way out |
|---|---|---|
| `starting` | Starting: your node is looking at where the attestation stands | none |
| `level` | Level with Monero: it pushes each new header as it is mined | none |
| `relaying` | a batch at a time, N still to go (and that a cancelled catch-up goes a batch every ~20 s until the switch is cycled) | none |
| `catching_up` | Catching up on its own, with the push's progress and time left below | Cancel |
| `waiting` · `not_staked` / `stake_not_active` | Waiting for your stake / your stake is not active | Go to Stakes |
| `waiting` · `wallet_closed` | your LEZ wallet is closed, so the node cannot sign | Open the LEZ App |
| `waiting` · `node_unreachable` / `no_attestation` / `program_refused` | the Monero node cannot be reached / no attestation / the program failed its check | Open Settings |
| `waiting` · `no_account` | no account to push as | the account bar at the top of the page |
| `waiting` · `attestation_unreadable` / `manual_push` | the attestation cannot be read now / a push you started runs | none: it goes on by itself |
| `retrying` | the last try failed (why), trying again in N s, K failures in a row | none |

A catch-up of autoRelay's own is a push: the button reads "Catching up…", the line counts its header
transactions and the time left as for a push by hand, and **Cancel** works; under it the card says what Cancel does
here (it stops the catch-up after the transaction in flight, and automatic pushing then claims one batch about
every 20 s until it is switched off and on). `push_headers` answering "autoRelay is catching up on its own" is not
an error: the view follows that catch-up and says no second push was started. While the switch is on and
nothing runs the card reads `push_status` every 5 s, so a catch-up that starts by itself is shown.

## Disputes: a person challenges, and answers or lets the node answer

On a `FraudProof` attestation, Relay's **Disputes** page lists what
`monero_attestation_module` finds wrong among the pending headers
(`suspicious_headers("")`): a forged proof of work or RandomX cache, with
**Challenge · bond N**; a header that relies on a forged cache (the button
challenges the cache claim); and a header with a real proof of work that is
not the node's block at its height, which no fraud proof can show, so it has
no button (the attestation's heaviest-chain rule and fork limit handle it).

To play with it: Relay · Headers' **Try the protocol** pushes a false header on
purpose (from a new throwaway relayer account, funded from yours: see the Headers
row of "Screens"), not on mainnet. Your node's watcher lists it here within a
few seconds of its being claimed, as a forged proof of work; challenge it within
its window, and the throwaway relayer, which never answers, loses its stake.

The module detects on its own; **it never challenges on its own**. The
button opens a warning: the bond is posted from the module's LEZ account,
and what follows depends on **Answer disputes automatically** (below): the
node plays every round itself, or you respond to each. If a round's deadline
(the attestation's response window) passes unanswered, or the header turns
out to be true, the bond is lost. Only **Post the bond and challenge** calls
`challenge`. **Your disputes** (`disputes()`) shows each dispute the account
is party to, as challenger or as the relayer challenged: whose move, by when,
rounds played and left, the outcome.

**No LEZ transaction for a dispute is sent without the person's consent**
(`monero_attestation_module` v0.3.7). Its duties answer disputes on their own
(`autoDefend`) only when **Answer disputes automatically** is on, which it
is not until the person turns it on, after a confirmation that says the
account then signs each move without asking while the wallet is unlocked (a
hot wallet) and that a deadline missed loses the stake or the bond. The
switch lives on Stakes, by the relayer stake, and is mirrored on Headers
(under Automatically push headers) and Disputes (Ongoing disputes). While it
is off the node still reads every dispute (`awaiting()`), and:

* a header of yours under challenge, on Headers, and a dispute that awaits
  your move, on Disputes, get a primary **Respond** button with the deadline
  ("Respond before 14:32: it costs a LEZ transaction", the time of day on
  this device, from the module's time left). It opens a confirmation of the
  move sent (said as what it does, not as a code) and from which account;
  only **Send this move** calls `respond(program, claim, challenger)`: one
  transaction. A button is greyed out, with why, while the wallet is closed,
  no account is set, the attestation program failed its check or a
  transaction is on its way. This is the one primary in a table row: the
  answer owed is the page's main action.
* an attention line (a coloured `Tone`, in a card at the top of Stakes,
  Headers and Disputes) says how many disputes await, the first deadline and
  what a missed one loses, while the switch is off.

All of it is zxmr_module's (`headers_answers`, `answers.rs`; Headers' rows
carry `answerKey`, `answerLine`, `answerTone`, `answerButton`): the sentences
that depend on who answers (the hot wallet line, the Automatically push
headers text, the Unstake dialog, the challenge dialog, Stakes' bond note,
the Ongoing and None texts) change with the switch there, and QML only lays
them out. A module before v0.3.7 has no switch: it always answers on its own,
and the app says so and greys the switch out.

The section reads on refresh; the module's `fraud_detected` and
`dispute_changed` events are not subscribed to yet.

## Install the nightly, without building

Every night `.github/workflows/nightly.yml` builds zXMR's default branch for
Linux (x86_64 and aarch64) and publishes a catalogue a released Basecamp
installs from. In Basecamp's Settings, Package Repositories, add

```
https://github.com/marclawclaw/zxmr/releases/download/nightly/logos-repo.json
```

then install **φ zXMR**, **φ Monero Wallet** and **φ LEZ App**. Keep Logos's
own repository on: `lez_core`, `monero_node_module` and `tor_module` come from
it. Its `lez_core` 0.8.1 cannot sign zXMR's program calls
([why](../README.md#lez-core-lez_core-our-own-build-not-a-fork)).
The packages are unsigned, so Basecamp asks before it installs them. A new
nightly shows as an update; the last seven versions of zXMR stay installable.

The version is `<next patch>-nightly.<date>.<run>`. Our forks and
`monero_attestation_module` keep their own version, so a fork that changed
without a new version is offered as a reinstall, not as an update.

`gh workflow run nightly.yml` publishes one at once.

## Build, test, screenshots

```sh
nix build ./ui                  # the module (lib/qml, the backend plugin, metadata)
nix build ./ui#lgx              # the package Basecamp installs (with icons/zxmr.png)
nix run ./ui                    # Basecamp with zxmr_module and this view
nix build ./ui#screenshots      # the backend's logic test, the QML tests, then a PNG of every screen
nix flake check ./ui            # the same, as a check
```

`nix run ./ui` (Basecamp's `dev` build, with the QML inspector on port
3768) loads the view and `zxmr_module` from this tree, with every module it
needs: `monero_attestation_module` (logos-monero-attestation v0.3.7, a
`module/flake.nix` input) and `tor_module` included (the flakes name it for
`monero_node_module`, whose flake does not publish its dependencies). It also
opens two wallet apps beside it:

- the **φ LEZ App** (logos-execution-zone-wallet-ui 1.5.0, built on
  `zxmr_module`'s `lez_core`): `zxmr_module` signs through `lez_core`, which
  signs with the wallet that app opens;
- the **φ Monero Wallet** app (marclawclaw/logos-monero-wallet-ui), which
  answers the backend's intents (pay a deposit, Choose in my Monero wallet, a
  transaction key). It is built here from its source on this app's
  `phi_monero_wallet_backend`, so the run has one backend and one wallet core.

φ in front of a name marks our apps. A fork also has its own package ID
(`phi_…`): published Basecamp builds refuse a package that takes the name of
one in the Logos catalogue unless Logos signed it, and with its own ID the fork
sits beside the original. [Why we use forks](../README.md#why-we-use-forks) says
what each one adds and when we can drop it.

A local nix build needs a working host store.

### Against a local devnet

With a LEZ sequencer, the bridge deployed and a regtest monerod (as
`tools/demo-up.sh` runs them; its `run/demo.json` has every value below), in
`nix run ./ui`:

1. **LEZ App** tab: *Set up your wallet*, *I already have a wallet*, then
   the devnet wallet's storage file (`run/lez-wallet/storage.json`) and
   config file (`run/lez-wallet/wallet_config.json`, which names the
   sequencer), password empty; *Open Wallet*. Use a copy: the app saves to
   it. One wallet per `lez_core`: to switch, restart Basecamp. After a
   restart the app remembers the files and asks only *Unlock*; until then
   zXMR shows "Unlock your LEZ wallet" at the top of each role's pages (*Check again* reads once more).
2. **zXMR** tab, **Settings**: network `regtest`, the bridge program id
   (`programs.zxmr`), the attestation program (`programs.attestation`) and each program's image id
   (`zxmrModuleConfig.expectedImageId`,
   `attestationModuleConfig.expectedImageId`); *Save*. Then, at the top of each
   role's pages (Use, Operate, Curate, Relay, and Relay · Oracle), *Select account*: the account, read from the LEZ wallet's public ones, that role acts as (they may be the same account or four).
3. Same page, **Monero node**: the devnet's monerod (`monerod`, e.g.
   `http://127.0.0.1:28081`), *Use this node*; it says *Reached: height N*.
   In a fresh data dir `monero_node_module` has no regtest node at all
   ("network not configured: regtest") until this is set.
4. ⟳ (or any page): Markets lists the bridge's markets.
5. **Monero Wallet** tab: the devnet's wallets (`depositor`, which pays
   deposits, and `reserve`, the operator's) are files to copy, with their
   `.keys`, into
   `<data dir>/module_data/phi_monero_wallet_core_module/<id>/wallets/` (`<id>`
   is the one directory there, made when Basecamp first starts; restart
   Basecamp or reopen the app after copying). In the app, pick **regtest**
   in the network chip while no wallet is open, then *Open* on `depositor`,
   password `pw` (demo-up's). The app reaches the node set in step 3: its
   node settings and zXMR's *Monero node* are the same `monero_node_module`
   entry for the network, so one setting serves both. The chip says
   *REGTEST · SYNCED* and Balance shows the wallet's XMR.
6. Paying a deposit (Mint, *Pay from my Monero wallet*) and Redeem's
   *Choose in my Monero wallet* now open Basecamp's *Use this app?* chooser,
   then the Monero Wallet's sheet: review and send for a deposit, *Share an
   address* for a redemption (the address lands in zXMR's field).

A second Basecamp beside one on the display: offscreen, with its own data
dir, inspector port and config dir (the LEZ App keeps its last wallet
in QSettings, `~/.config/Logos/ExecutionZoneWalletUI.conf`, shared by every
instance otherwise):

```sh
env -u WAYLAND_DISPLAY QT_QPA_PLATFORM=offscreen QML_INSPECTOR_PORT=3779 \
  XDG_CONFIG_HOME=$PWD/bc2/config nix run ./ui -- --user-dir $PWD/bc2/user
```

Standalone Basecamp never takes the single-instance lock, and its module
sockets (`local:logos_<module>_<id>`) are named from its data dir, so the
two share nothing else.

With no config stored, the view opens on Settings, filled from the real
module's `get_config`; the other screens need a LEZ sequencer with the bridge
deployed.

`screenshots` runs the backend's pay-flow decisions and its relay's
allow-list (`tests/backend`, Qt Core alone: which wallet to unlock, what a
`review_send` answer means given `send_status`, the amounts; how a background job is followed; which calls go
out and with what arguments), then `tests/tst_zxmr.qml` (qmltestrunner: the
relay against a fake backend replica, the encodings and
arithmetic, the client against the fixture, the mint submitting the right
instruction, the sidebar and the switcher opening what they name, navigation
disabled before setup, Relay's empty state, fields taking focus and keys,
every screen loading without a QML warning at 1280, 700 and 390 wide; and,
at 1280 and 390, each state of paying from the Monero wallet app, a payment
from another wallet sent with no password, each answer to Choose in my
Monero wallet and each automation state on Operate, against a fake backend
that records the calls) and
`tests/Shots.qml`, which renders each screen offscreen twice:
`<screen>.png` with the fixture's extras, `gaps/<screen>.png` without them,
as the real build shows it today. Every screen has a phone render
(`<screen>-phone.png`, 390 wide, the switcher over the content) besides the
desktop one (1280, with the sidebar); `use-markets-tablet.png` and
`operate-tablet.png` are 700 wide. `setup.png` is the app with no config
stored, `overview.png` the whole Overview page on one tall render, `relay-unset.png` Relay with no attestation configured,
`relay.png` Headers on the fixture's `Unchecked` attestation,
`relay-headers-fraud.png` (and `-phone`) Headers on a `FraudProof` one with
its forged headers flagged, `relay-disputes.png` (and `-phone`) Disputes on it:
two forged headers, one already challenged, a header off the node's chain
that cannot be challenged, and two disputes; `relay-disputes-devnet.png`
Disputes on a test attestation, `relay-oracle.png` (and `-phone`) Oracle: the feeds, one posted by this account, `relay-oracle-none.png` with no feed program deployed.
`use-deposit-review`, `-uncertain`, `-key` and `-prove` are deposit 17 while
it is paid from the Monero wallet app (waiting on the review; may have gone
out; paid, key declined; paid, proof refused), the first three also as
phones; `operate-manual` is Operate with the reserve wallet not automated. The harness
sets `Theme.viewWidth` to each render's width, as Basecamp does, so type and
touch sizes follow the width class. Without nix, with Qt 6 and the design
system checked out:

```sh
cmake -S ui/tests/backend -B build && cmake --build build && build/pay_logic_test && build/relay_logic_test && build/vault_logic_test && build/read_logic_test && build/open_logic_test && build/job_logic_test && build/dispatch_test
export QT_QPA_PLATFORM=offscreen QML_XHR_ALLOW_FILE_READ=1
export QV4_GC_TIMELIMIT=0   # Qt 6.9.2's incremental GC crashes this suite (flake.nix)
qmltestrunner -import $DESIGN_SYSTEM/src/qml -input ui/tests/tst_zxmr.qml
qml -I $DESIGN_SYSTEM/src/qml ui/tests/Shots.qml -- $PWD/ui/tests/fixtures/demo.json shots/ [pattern]
```

(`pattern`, a regular expression, renders only the screens it matches, e.g.
`phone`.)

Offscreen renders use Qt's software renderer, which has no `MultiEffect`: the
design system's icons (copy, refresh, the notices' glyphs) are blank in the
PNGs, Basecamp's own offscreen included, and drawn on a real display.

The fixture is a module's worth of replies in their real shapes (`calls`,
generated from `zxmr_core`'s types; `modules.monero_attestation_module`, that
module's `get_config` and `attestation("")`, whose `configHash` the markets'
`source.config` names), the accounts the Operate and Curate
shots act as (`personas`), `extras` for the gaps, and `walletApp`, the
backend's state (`pay`, `address`) that a test or a shot sets. It is loaded only by
the tests and the harness, which set `Main.fixture`; it is not in the
package (`lib/qml` holds only `qml/`).

## Driving it with the QML inspector

`nix run ./ui` starts Basecamp with the QML inspector (logos-qt-mcp) on port
3768. Find items by `objectName`: `sideRole0`–`sideRole3` and `sidePage0`… in
the sidebar, `topRole…`, `topPage…`, `topOverview` and `topSettings` in the switcher,
`sideOverview`, `sideSettings`, `refreshButton`, `screens` (the page shown: 0–3 the roles, 4
Settings, 5 Deploy, 6 Overview), `relayState`, `programIdField`, `nodeUrlField`, `saveNodeButton`,
`nodeStatus`. Another Basecamp beside it takes `--user-dir <dir>` and
`QML_INSPECTOR_PORT=<port>`.

`qml_send_keys` types into the application's focus widget
(`QApplication::focusWidget()`), falling back to the main window when there
is none, which is the case while Basecamp's window is not the active one (a
headless compositor, a VNC session with focus elsewhere): the keys then miss
the field even after a click on it. The view's fields do take focus on a
click and take keys after it (`test_fields_take_focus_and_keys`), so this is
the inspector's limit, not the app's. Set the field's `text` with
`qml_set_property` instead, or activate the window first.

**Redeeming from a liquidated vault** (Use · Burn & Redeem, "Redeem from a liquidated vault"): `use_view` lists
the market's liquidated vaults that still hold zXMR, each with when payouts start, in the module's words; the
button is greyed with that time while reports are open, and sends `redeem_liquidated` after a second click.
Nothing here is sent without a click. **Saved settings that could not be read** are said in a line at the top of
every page (`verification().config.problem`); a feed the node cannot post says why under the feed on the Oracle
page. A settlement is announced by the operator's account from Parameters. Anyone may settle it once a price posted
after the announcement plus the delay exists, so the operator cannot wait for a price it likes: Parameters
(the operator, `"as": "operator"`), Use · Redeem (a holder: "Settle a vault that is winding down", what it does,
the price now, when it is possible, the LEZ fee and that waiting lets the operator pick; greyed with why until
then, `"as": "user"`) and the Curate duties (**Settle**, `"as": "curator"`) offer it, each signed by the account of
the role it is sent as (`submit` takes the role from `as`; see module/README.md).
