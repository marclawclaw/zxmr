# LEZ signing grants: a module signs with the person's LEZ wallet only under a visible, expiring grant

> **Parked (2026-12-22).** Grants and authorisation are left to Logos R&D: Logos Core's
> Capability Authority module (LOGOS-MODULE-CAPABILITY-AUTHORITY, raw, in logos-lips'
> `docs/logos-core/raw/spec-module-capability-authority.md`: grants, revocation, authenticated
> caller context) is the place for them, and the LEZ wallet's side is in LIP 601's
> LEZ-WALLET-INTENTS. This note stays as zXMR's requirements: what it automates, the gap in
> lez_core v0.8.1, and what a grant would have to cover.

Status: design, phase 1 (no code). Branch `wip/lez-grant`.

The rule this serves: **any action that spends LEZ gas needs to be explicit from the user.** The
Monero side already has this (an intent, a review sheet in the wallet app, a hot label, per-caller
per-method grants, 90 days by default, expiry banners). The LEZ side has nothing.

Sources read, with the revisions zXMR pins: `lez_core` v0.8.1 = `5abb440`
(logos-blockchain/logos-execution-zone-module; line numbers below are that source, which is not in
the local clone under `~/src/logos-blockchain/`: the clone is at v0.5.1 and read-only here, so the
pinned source was read from the Nix store), LEZ App v1.5.0 = `1ec8b74`
(logos-execution-zone-wallet-ui), and the Monero precedent (below).

## 1. Today's signing paths, and the gap

### 1.1 lez_core has no notion of a caller and no lock

* `src/lez_core_module.cpp` never reads `logos::currentCaller()` (grep: no use of `logos_caller.h`).
  Every method answers whoever asks.
* There is no lock. `open` (L1403) fills `walletHandle` and nothing closes it (the LEZ App says so:
  `LEZWalletBackend.cpp:53`, "it can't close one"). "Unlocked" means "the handle is non-null". A call
  with no wallet open fails with an FFI error, not with a refusal.
* So once the person types the password in the LEZ App, **every module can sign as every account of
  the wallet, until Basecamp stops lez_core.** No grant, no expiry, nothing shown.

### 1.2 Every path that signs or spends gas (all in `lez_core_module.cpp`)

| method | line | picks the account from |
|---|---|---|
| `transfer_public` | 604 | `from_hex`; fee payer from `fee_params_json.payer` |
| `transfer_shielded` / `transfer_deshielded` | 639 / 686 | `from_hex` |
| `transfer_private` / `transfer_private_owned` | 723 / 808 | `from_hex` |
| `transfer_shielded_owned` | 767 | `from_hex` |
| `bridge_withdraw` | 847 | `from_hex` (L2 to L1: moves value out) |
| `send_generic_public_transaction` | 886 | `account_ids[]` + `signing_requirements[]`; `root_mention` = the called actor; `actor_state_program_account_ids_hex[]` = its program; `payer_account_id_hex`; opaque Borsh `message` |
| `send_generic_private_transaction` / `_with_accounts` | 985 / 1019 | private-owned or described accounts |
| `send_program_deployment_transaction` | 1058 | header + segment accounts, `payer_account_id_hex` |

Every send also takes `fee_params_json` (`gas_limit`, `max_fee`, `tip`, `payer`, `refund_to`,
`allow_revert`, L185-246 `SendOptions`) and `dry_run`. **The fee payer co-signs from any account of the
wallet, named or not among the signers**, so a gate that only reads the signers misses it.

Other methods that change the wallet or what it can sign, without gas:

| method | line | effect |
|---|---|---|
| `create_account_public` / `_private` | 424 / 434 | a new key in the wallet |
| `save` | 1434 | writes the wallet |
| `add_label` | 1467 | appends a label (no rename, no remove) |
| `restore_storage` | 1331 | `wallet_ffi_restore_data` on the open wallet |
| `reset_storage` | 1341 | with `clean_wallet_data`, **deletes the wallet's `storage.json`** |
| `create_new` / `open` | 1295 / 1403 | refused while a wallet is open |

Reads (balance, accounts, `list_accounts`, `get_private_account_keys` which returns public keys only,
`get_account_private`, the sequencer queries) are open to everyone. `get_account_private` and
`get_balance(..., false)` read the state of a person's private accounts: a privacy leak, not a spend.
Gating private reads is a possible later tier, outside this design.

### 1.3 What zXMR's modules do through it

zxmr_module (`module/rust-lib/src/glue.rs`, `impl Lez for LezClient`):
`send_generic_public_transaction` (L630), `transfer_public` (L650), `create_account_public` (L671),
`save` (L682), `send_program_deployment_transaction` (L689). Reads: `list_accounts` (L660),
`get_account_public` (L717), `get_balance` (L734).

monero_attestation_module v0.3.12 (`module/rust-lib/src/glue.rs:418`): `send_generic_public_transaction`
with the configured relayer account as signer and payer. It signs on its own from its duties loop
(`glue.rs:910` thread `duties`: relay, finalize, answer disputes) and by hand (`push_headers`,
`stake`, `challenge`, `respond`, ...).

The zXMR app's view reads lez_core directly (QML `callModule("lez_core", ...)` in
`ui/qml/ZxmrClient.qml:958, 1623, 1772`); reads only.

### 1.4 What zXMR already enforces on its own side

`module/rust-lib/src/gate.rs:84-130` (zxmr_module) and `module/rust-lib/src/gate.rs:99-132` of
logos-monero-attestation: a method that signs answers only `zxmr_ui_backend` (the person's clicks), and
the host only when the node was started with `ZXMR_MODULE_ALLOW_HOST=1`. That keeps *other modules*
from using zXMR as a signing proxy. It does nothing about a module that calls lez_core directly.

### 1.5 Is one gate point enough?

For the wallet's keys, **yes, lez_core is the only choke point**: the keys live in its process memory
(the storage file is encrypted with the password), and every signature goes through the ten send
methods above. It is one *function* with eleven call sites and about six wallet-write sites, not one
line. To keep it that way a later method cannot be forgotten: a test reads the method list from
`lez_core_module.h` and fails for a method without a line in the gate table (this is what zXMR's
`gate.rs` tests already do).

Two places outside lez_core need checking, because the gate treats the LEZ App as "the person":

* **The LEZ App's own backend** (`lez_wallet_ui_backend`) exposes `transferPublic`, `bridgeWithdraw`
  and so on as QtRemoteObjects slots (`LEZWalletBackend.rep`). If another module can invoke a slot of
  that backend, it signs as the person and the gate is bypassed. **To verify in phase 2 before
  trusting the design**; if it can, the send slots get the same caller check (the view's identity
  only).
* **The identity is a name the host reports** (`logos::LogosCaller`: `Module{name}`, `Host`,
  `Derived`, `Operator`, `Unknown`), not an authenticated instance. A module installed under
  another's name is that module. This is the same testnet trust model as the Monero grant
  (`logos-monero-wallet-backend/docs/automation.md`, "The testnet trust model, plainly"), and the same
  mainnet path (section 5.3).

## 2. The Monero precedent, and what carries over

| piece | Monero (read) | LEZ equivalent |
|---|---|---|
| identity of the caller | engine fork `logos-monero-wallet-core-module` f40ff07, `src/caller_gate.h`: `admits(logos::currentCaller(), hostAllowed)`, a pure function; `monero_wallet_core_impl.cpp:28-41` | `signing_gate.h` in lez_core, same shape, tested without a wallet. The SDK that zXMR builds with (`logos-cpp-sdk` 3bf5365, in both lez_core's and zXMR's lock) already has `logos_caller.h` (dbe1d63) |
| the grant | backend `rust-lib/src/gate.rs:191-256`: `{ wallet, module, scope, grantedAt, expiresAt? }`, `AUTOMATION_METHODS`, one per (wallet, module), saved in `automation.json`, expired ones kept (20) | grant per (module, account), scoped to methods, programs, instruction tags, fee budget; `grants.json` beside the wallet |
| enforcement | `glue.rs:334-344` `may_automate`, drops mismatched grants, reactor drops expired | one `admit()` at the top of each send |
| intent | ADR-0016 `monero.wallet.automate { wallet, module, scope, purpose? }`; requester attested by `intents_module`, module a claimed param, shown both | `lez.signing.grant` (name provisional) |
| review sheet | `monero_wallet_ui_backend.cpp:1417-1631` (`takeAutomate`), `MoneroWalletView.qml:117-158`: prefilled, one choice (how long), risk text above two buttons, click is consent | `lez_wallet_ui` dialog, built on the deposit-request pattern (`ExecutionZoneWalletView.qml:451-540`, `ReceiveDepositDialog.qml`, `lez_intents.cpp`) |
| hot label | "Hot, automated by M" on Wallets card, title line, Settings row; ended grants kept with Renew/Dismiss | chip on `AccountRow.qml` and the account page; Settings list |
| expiry | 90 days default, "No end date" by name, from 14 days a warning, from 3 days a strong one (`access_end.*`); zXMR `ExpiryBanner.qml` | the same, words decided in C++/Rust |
| what zXMR does | `wallet_automation` (module), `grant_logic.h` (ui), `ExpiryBanner.qml` (Operate, Relay, Curate) | `lez_automation`, `lez_grant_logic`, the same banner component |

Not copied: the Monero grant names a whole wallet (all accounts share keys). LEZ accounts are
separate keys, so a LEZ grant names **accounts**, which is stronger and needs no wallet-address
binding (an account id the open wallet holds no key for is inert).

LIP 601: the PR's text is not in the local `logos-lips` clone (master `3b3298f5` has no intents
text), so it is not re-read here. What we know of it is in our drafts under
`.logos-basecamp-dev/lip601-*.md`: standing approvals are out of its scope and belong to
logos-basecamp #598/#667, to which we already took the prompt contents for Monero. The LEZ profile
already has `lez.messages.sign` and `lez.accounts.select`; `lez.signing.grant` would sit beside them
as an "intent outside the envelope", like `monero.wallet.automate`.

## 3. Proposed design

### 3.1 What a grant is

```
Grant {
  id, module,                    // the caller it admits: "zxmr_module", "monero_attestation_module"
  kind: "session" | "standing",  // 3.6
  accounts: [hex],               // public accounts that may sign or pay; nothing else of the wallet
  ops: [ "generic_public", "transfer_public", "deploy", "create_account" ],
  programs: [ { id: hex,         // the called program (actor_programs[root])
                tags: [ { index, name } ] ?? } ],   // allowed Borsh variant indexes of `message`
  fee: { max_fee_per_tx?, budget_total?, spent },   // declared fees, decimal strings
  transfer_cap?: { per_tx?, total? },               // transfer_public amounts only
  purpose, requester,            // the requester's words; attested requester from intents_module
  grantedAt, expiresAt?          // Unix seconds; none = no end date
}
```

Why these fields, from what lez_core can see at a send:

* **Accounts**: signers, the `payer_account_id_hex`, and `fee_params.payer`/`refund_to` must all be in
  `accounts`. This closes the co-signing hole of 1.2.
* **Programs and tags**: lez_core sees the called actor and its program, and the first byte of the
  Borsh `message` (a Borsh enum starts with a `u8` variant index). It cannot read the rest, and does
  not need to. The tag list is what keeps a relayer's key from doing the wrong thing: for the
  attestation program (`AttestationMessage`, `monero-attestation-types/src/lib.rs:168`) a relayer's
  grant lists `ClaimCache`, `ClaimHeader`, `Finalize`, `Bisect`, `Choose`, `OneStep`, `Timeout`,
  `CloseDispute` (the final set is read off what `duties.rs` sends, when the table is written) and
  **not** `Stake`, `Unstake`, `Withdraw`, `Challenge`, which move the account's funds or start a
  dispute (a challenge is a person's act). The names are the requester's words
  (shown, not checked); the indexes are what is enforced, and they are tied to the program id, so a
  new program build is a new grant.
* **Gas**: the declared fee of each send is known before it is sent (`fee_params_json`, else the
  wallet's defaults from `get_fee_state`) and after it (the result's `fee`). A per-send cap
  (`max_fee_per_tx`) and a running total (`budget_total`, `spent` kept in the grant) are feasible. They
  bound gas, an upper bound since the charge is at most the declared fee.
* **Value**: inside a generic message the amount is opaque, so value is bounded by the program/tag
  list and by what the person put in the account, **not by a number**. A `transfer_public`'s amount is
  visible and gets a cap. The sheet says this plainly, with the account's balance beside it.
* Not grantable in phase 1 (person only): all private and shielded sends, `bridge_withdraw`,
  `restore_storage`, `reset_storage`, label and reads of private accounts. zXMR uses none of them.

### 3.2 Where it is stored

lez_core, in `<instancePersistencePath>/wallet/grants.json` next to `storage.json` (a lez_core
instance has one wallet). Standing grants and ended ones (the last 20, as in Monero) are saved;
session grants are memory only and vanish when lez_core stops. A write that fails is reported in
`list_grants` as `unsaved`, as in the Monero backend, and a revoke takes effect in memory first.

Honest limit: it is a plain file, so anything that can write the instance directory can grant
(Monero's `automation.json` says the same). The mainnet answer is 5.3, not a MAC: the grants hold no
secret and the key that would protect them is the same user's.

### 3.3 How it is enforced

`signing_gate.h`, pure, over `(caller, mode, method, request, grants, now)`:

```
caller  = logos::currentCaller(), copied at the top of the handler (valid on that thread only)
person  = Module "lez_wallet_ui_backend"   // the LEZ App acting for the person; Host only with LEZ_CORE_ALLOW_HOST=1
admit   = person, or a live grant of caller.name that covers the whole request (3.1), else refuse
Unknown, Derived, Operator, an unlisted method: refuse
```

* **Every send method** calls `admit()` first and returns the existing error shape
  (`transferResultToJson(nullptr, ...)`) with `error: "not authorized: <module> holds no signing grant
  for account <x> ..."` and `code: "no_grant"` or `"grant_expired"`, so zXMR can offer "ask the LEZ App".
* **`dry_run: true`** is open to every caller (it signs and sends nothing): needed for estimates.
* **Wallet writes** (`create_account_public`, `save`, `add_label`): any caller with a live grant with
  `ops` containing `create_account`; the person path always. `create_account_private`, `restore_storage`,
  `reset_storage`: the person path only. (zXMR's deploy and `create_token` make an account and then
  save; they hold the `create_account` op.)
* **Revoke and expiry are checked at each call**, with no grace, not by a timer alone: a grant past
  `expiresAt` admits nothing even before it is moved to `expired`. A send already past its check
  completes; a revoke does not undo what was sent (the sheet says so, as for Monero's view key).
* **`mode`** (`module_signing`: `"grants"` or `"open"`, saved with the grants, changed by the person
  path only). `open` is today's behaviour. See 4 and 5 on the default.
* New methods: `issue_grant(json)`, `revoke_grant(id | module)`, `dismiss_ended(id)` (person path
  only), `list_grants()` (open: `{ grants, expired, unsaved, mode }`, each with `hot: true`, `open`),
  `signing_mode()` / `set_signing_mode()`. An event `grants_changed` carries the same body.
* The test that lists every method of `lez_core_module.h` against the gate table, and one per refusal
  (no grant, other account, payer outside, wrong program, tag not listed, fee over cap, expired, host,
  unknown caller).

### 3.4 The intent

zXMR (a backend, `zxmr_ui_backend`) sends `lez.signing.grant` through `intents_module`
(`ui/metadata.json:41-47` gets `{ "intent": "lez.signing.grant" }` in `uses`):

```
{ module: "zxmr_module",
  kind: "standing",
  accounts: ["<hex relayer account>"],
  programs: [ { id: "<attestation program>", tags: [ {index:..., name:"ClaimHeader"}, ... ] } ],
  ops: ["generic_public"],
  fee: { max_fee_per_tx: "...", budget_total: "..." },
  purpose: "Push Monero headers, finalize, and answer disputes as Relayer account 7Kf...q2 (labelled 'relayer')" }
```

Answer: `{ id, module, accounts, expiresAt | null, network }`, after the person decides, and `zxmr` then
**reads `list_grants` and counts only what it shows** (the zXMR rule already used for Monero:
`grant_logic.h`, "nothing here claims access the backend's own status does not show").

Rules copied from ADR-0016: *strict params* (module `^[a-z][a-z0-9_]{0,63}$`, hex lengths, purpose one
line at most 256 characters without control or invisible characters), *attested versus claimed* (Asked by
= the requester `intents_module` attests; the module is a param, both shown, a mismatch called out),
*only what was shown is granted* (the view sends back what it showed, incl. the end date; lez_core
grants only if it still matches), *one at a time* (a second is `busy`), *already held* is a renewal that
always shows the sheet and grants afresh from now.

The one thing an attestation program adds: an intent that names programs and tags must give the sheet
words it can show. The sheet shows the names as "the requester says these are:", and a short fixed line,
"Allowed by number: 4, 5, 6, 9 (not checked against the names)".

### 3.5 The LEZ App screen and the hot label

* **Review dialog** (new `GrantSigningDialog.qml`, from the `depositPrompt` pattern: the backend holds
  one request, `presentRequest` / `answerRequest` / `declineRequest`, a newer replaces the older one,
  a request that arrives before the wallet is open waits for it, and the answer goes through
  `LezIntents`). Prefilled. Text, top to bottom:
  Asked by *zxmr_ui_backend*; to let *zxmr_module* ... sign as **account (label, short id, balance)**;
  for these programs and steps; with at most *X* in fees (total *Y*); **how long: 90 days (ends 20 Mar
  2027) / No end date** (the one choice; a session grant has no choice: "until you close Basecamp or 8 h");
  the risk line right above the buttons: "While this lasts, zXMR can spend up to the balance of this
  account, and the fees, without asking you again. Nothing else in your wallet." Buttons *Decline* and
  *Allow, and mark the account hot*. No checkbox.
* **Hot label**: `LEZAccountModel` gets a role `hotBy` (from `list_grants`); `AccountRow.qml` (the name
  line, L90-115) shows "Hot · zxmr_module · ends 20 Mar" next to the name. It cannot be a lez_core
  label: labels are append-only (`AccountRow.qml:102`: "the core ... can't rename or remove one").
  The account page (`AccountPage.qml`) shows the grant with **Renew** and **Revoke**, and what revoking
  cannot undo.
* **Settings** (`SettingsView.qml`): a "Module access" block listing every grant, ended ones with
  Renew and Dismiss, and the signing mode (3.3) with its plain words.
* **Banner**: from 14 days before an end a notice on the Accounts tab; ended: "zxmr_module can no
  longer sign as ...". Wording decided in C++ like `access_end.*`.

### 3.6 Interactive versus automatic: what lez_core can and cannot tell

lez_core **cannot tell a click from a timer**. Both arrive as `zxmr_module` (or the attestation module)
calling a send. zXMR does not try to fake it. The rule is: *no grant, no signing*, and the **kind** of
grant says what the person agreed to:

| kind | what it is for | length | persisted | hot label |
|---|---|---|---|---|
| `session` | the person's own clicks in zXMR (register, stake, push by hand, deploy, curate) | until lez_core stops, at most 8 hours | no | "Open to zxmr_module until 18:40" |
| `standing` | the node acting alone (oracle keep-fresh, auto relay, auto defend) | 90 days by default, or no end date | yes | "Hot · automated by zxmr_module" |

* On the first click that signs and finds no live grant, zXMR's backend gets `no_grant` from the
  module, and the page shows one button, "Allow in the LEZ App", which sends the `session` request. One
  prompt per account per session, not one per transaction: a header push or a deploy is hundreds of
  transactions. (A per-transaction mode is the same request with `max_sends: 1`, if wanted later.)
* **The automatic loops require `standing`.** The module reads `list_grants` before each pass; with only
  a `session` grant, or none, the loop does nothing and says "automatic pushing needs the LEZ App's
  permission, which has ended" (the pause and the sentence the headers page already has for failures).
  This is the grantee's own discipline, because lez_core cannot see it. What lez_core enforces is the
  scope and the end of every grant, so a session grant's exposure is hours, a standing grant's is its
  scope and 90 days.
* zXMR's own gate (`gate.rs`: only `zxmr_ui_backend` may start what signs) is unchanged: it decides *who
  may ask zxmr_module*; the grant decides *whether zxmr_module may use the account*.

### 3.7 Revoke, expiry, and zXMR's side

* **Revoke** only in the LEZ App (the person path), as in Monero; zXMR cannot revoke or widen its own
  grant. A grantee may surrender its own (`release_grant`, harmless), used when the person switches an
  automatic job off in zXMR and has nothing else running.
* **Expiry in zXMR**: a new `lez_automation` method in zxmr_module (like `wallet_automation`, words in
  Rust: which account, which role, "ends in N days", what lapsing costs: "your relayer stops claiming
  headers, and a challenged claim of yours goes unanswered, which loses its stake") and a second source for
  `ExpiryBanner.qml`. It shows on **Relay** and **Oracle** (the two roles with a standing grant), on
  Curate and Operate only if a standing grant exists for their account (none planned, section 4).
  Renew raises the same request prefilled, as Monero's does. An ended grant keeps the banner until the
  person renews or dismisses it.
* **Hot on the zXMR side**: account pickers (`AccountSelect.qml`) show the chip, and the Dashboard card
  says "keep only what the role needs on this account".

## 4. Which zXMR roles need which grant

| role | what signs on LEZ | automatic? | grant |
|---|---|---|---|
| **Relayer** (attestation module) | `ClaimHeader`, `ClaimCache`, `Finalize` (relay, finalize); `Bisect`, `Choose`, `OneStep`, `Timeout`, `CloseDispute` (dispute answers) | yes: `autoRelay`, `autoDefend` (the duties loop, `glue.rs:910`); by hand otherwise | **standing** for the automatic ones, tags as in 3.1 (no Stake/Unstake/Withdraw/Challenge); `session` for clicks, which may add `Stake`, `Unstake`, `Withdraw`, `Challenge` (person acts), shown on the sheet with the amount of stake. Grantee: `monero_attestation_module` (it signs), and `zxmr_module` for the same account only when it signs itself |
| **Oracle** | `feed_post` to the manual feed program | yes: `oracle.auto`, worker `service.rs:477-483`, `oracle_tick` L1333, job "Posting the price feeds" | **standing**, one program (the feed program), one tag (post), one account, fee budget; hot by nature |
| **Curator** | `Propose*`, `Cancel`, `Execute` (the market's changes) | **no.** `Execute` is built by `curate/plans.rs:592` and sent only when the person presses it. The Parameters page says "Your node executes each when it is due" (`CurateParametersPage.qml:94`): not true, a change that nobody executes expires a timelock later | `session` only. Fix the text now (open question 4) |
| **Operator** | `register_vault`, `prove_deposit`, `register_*_key_image`, `justify_spend`, `report_spend`; on Monero, the reserve (already granted) | **no** on LEZ: all are `Person` in `gate.rs` | `session` only. The *Monero* reserve grant is unchanged |
| **Deploy** (setup) | `send_program_deployment_transaction`, `create_account_public`, `save` | no | `session` with `ops: deploy, create_account`, and the payer account |

The number of grants is small: the relayer account, the oracle account, and a session per account
that a person clicks with.

## 5. Work plan

Forks live under `marclawclaw` (as `logos-monero-wallet-core-module` and `logos-monero-wallet-ui` do);
each is a branch from the pinned revision so that the diff to upstream stays one feature.

### 5.1 Per repo

| repo (branch from) | change | size |
|---|---|---|
| **`marclawclaw/logos-execution-zone-module`** (`5abb440`, v0.8.1) | `signing_gate.h` (pure: caller, grants, request, now); `grants.json` store and expiry; `admit()` in 11 send methods and ~6 wallet writes; `issue_grant`, `revoke_grant`, `dismiss_ended`, `list_grants`, `release_grant`, mode; `grants_changed` event; unit tests with the existing mock FFI (`tests/test_lez_core.cpp`, `mocks/mock_core_ffi.cpp`), a table-completeness test, and a doctest (`doctests/`) | ~900 LOC code, ~700 LOC tests; 4-5 days |
| **`marclawclaw/logos-execution-zone-wallet-ui`** (`1ec8b74`, v1.5.0) | `provides` the intent; `LezIntents` takes it (like `deliver` for deposits); backend slots (`presentSigningRequest`, `answerSigningRequest`, `declineSigningRequest`, `revokeGrant`, `dismissEnded`, `setSigningMode`) and a `grants` PROP; `GrantSigningDialog.qml`; hot role on `LEZAccountModel`, chip in `AccountRow.qml`, grant block in `AccountPage.qml` and `SettingsView.qml`; banner; `access_end` words in C++ with tests; `tests/backend` against the fake SDK; its caller check on the send slots if 1.5 shows they are reachable | ~1100 LOC, ~600 LOC tests; 4-5 days |
| **zxmr** (`module/`, `ui/`, this repo) | module: `lez_grants` (parse `list_grants`, the coverage check, `expiry` words), `lez_automation` method + gate line, `no_grant` mapped to a state, the oracle worker and the auto toggles require `standing`; ui: `lez_grant_logic` (build the request, outcome, counted only from `list_grants`), `ExpiryBanner` second source, buttons "Allow in the LEZ App", chip in `AccountSelect`; fix the Curate text; e2e on the devnet with the two pinned forks | ~800 LOC, ~500 LOC tests; 4 days |
| **marclawclaw/logos-monero-attestation** (v0.3.12) | before a duty pass and before a push: read `list_grants`, stop with a sentence if the standing grant is gone; map `no_grant`; `lez.signing.grant` request fields for the relayer (the tag list lives next to `AttestationMessage`, one table + a test that its indexes match the enum) | ~300 LOC; 1.5 days |
| **liblogos / basecamp / engine** | none, assuming the SDK in the lock (`3bf5365`) already provides `logos_caller.h`; check that lez_core, built by zXMR's builder, gets a caller for calls from modules (the Monero engine does) | 0; 0.5 day to confirm |

**Total**: about 15 working days for one person, 3-4k LOC with as much again in tests. The risky part
is not the code but the checks in 1.5 and the e2e on a real wallet.

### 5.2 How zXMR pins them

`module/flake.nix:17-20` changes `lez_core` to `github:marclawclaw/logos-execution-zone-module/<rev>`;
the attestation module and the ui `follows` it (`ui/flake.nix:31, 37`), so one line moves all.
`ui/flake.nix:35-38` changes `lez_wallet_ui` to `github:marclawclaw/logos-execution-zone-wallet-ui/<rev>`
(still `lez_core.follows`). Lock files regenerate; the reproducible image id of the programs is
unaffected (no program changes).

### 5.3 Upstream compatibility, and a mainnet path

* **The break**: `grants` mode refuses any module that signs through lez_core without a grant:
  lez-programs' amm, token, stablecoin, oracle, nft modules and their apps, the multisig, anything
  third-party. For zXMR's bundle that is intended; for upstream it is a behaviour change.
  Mitigation: the mode flag, default `open` in the upstream proposal (today's behaviour, plus
  `list_grants`), default `grants` in our fork's pin. A module that wants to work in both asks for its
  grant and falls back on `no_grant` only when the mode is `grants`.
* **Wire compatibility** stays: no signature changes. A new refusal code in an existing JSON error.
* **The pinned SDK** has caller identity; an older host gives `Unknown`, which is refused in `grants`
  mode (fails closed) and ignored in `open`.
* **The intent's name and shape** are ours until LIP 601 / #598 settle the common form for standing
  approvals; keep the prompt contents in that thread.
* **Mainnet**: not before the grants move to Logos core's capability authority
  (`logos-lips` `spec-module-capability-authority.md`, as the Monero doc plans): `issue_grant` with a
  `provider_access_scope` on a lez_core interface contract of its signing methods (section 3.1 of that
  spec: a separately visible subset is its own contract), the Runtime-authenticated consumer instead of a
  name, `expires_at`, `revoke_grant`, `grant_changed_event`. Account, program and tag stay lez_core's
  check, as "this wallet only" stays the Monero backend's.
* **Upstream path**: (1) an issue on logos-blockchain/logos-execution-zone-module: "Any module can sign
  with an unlocked wallet", the table of 1.2 and this design's mode flag, offering the PR once the fork
  has run on the devnet; (2) a comment on the standing-approval thread (#598/#667) with the LEZ prompt
  contents; (3) the intent into LIP 601's LEZ profile next to `lez.messages.sign`.

## 6. Open questions

1. **Interactive actions: a session grant, or leave clicks ungated?** Gating only automation would
   leave every module able to sign "interactively" under zXMR's name, since lez_core cannot see a click.
   *Recommended*: session grants, one LEZ App prompt per account per session (3.6). Per-transaction
   approval is unusable for a header push.
2. **Default mode for other modules.** *Recommended*: `grants` in our fork's pin (the whole zXMR bundle
   is ours), `open` as upstream's default until the ecosystem's modules ask for grants.
3. **Instruction scope by tag.** *Recommended*: yes, enforce program and tag lists, with Stake, Unstake,
   Withdraw and Challenge never in the standing relayer grant. The cost: a tag table kept next to the
   program's enum, a test per program build.
4. **Curator.** The UI promises an automatic Execute that does not exist. *Recommended*: fix the text
   now ("anyone may execute it once due; you do it from Pending"), and do not build automatic Execute in
   this feature: a missed one costs a timelock's wait, not funds. Build it later with a standing grant of
   one tag if operators ask.
5. **Fee budget.** *Recommended*: enforce a per-transaction cap and a total of declared fees per grant,
   shown on the sheet as text (not a field), with zXMR proposing the numbers from the gas measurements
   (`docs/gas.md`); the person's only choice stays how long, as in Monero. Value is bounded by scope and
   by what is funded in the account, which the sheet says.
