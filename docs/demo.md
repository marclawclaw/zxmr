# A local zXMR demo

A live local bridge to try the app against, before any public testnet:
regtest Monero, a standalone LEZ v0.4.1 sequencer, the bridge and
logos-monero-attestation's attestation deployed on it, two markets, each
with an operator's vault and a deposit already minted, a miner that keeps
adding Monero blocks, a relayer that claims their headers and a watcher
that checks the claims. The attestation verifies proofs of work
optimistically, by fraud proofs (`FraudProof`), with a devnet's windows: a
header claim can be challenged for 2 minutes, then is final; each move of
a dispute has 1 minute. A deposit mints about 3 minutes after its payment
is mined (measured below). Market 1 takes a
token or LEZ's native token as collateral (its vault is in the token);
market 2 takes LEZ's native token only, and its vault, stake and bonds are
in it.

Run in the development pod on 2026-12-12: `demo-up` took 8 min with the
builds done (`build/` kept), about 35 min from nothing (the builds, in
parallel by hand, 26 min: LEZ 16 min, the guests 8 min, `zxmr_smoke` 6 min;
`demo-up` alone builds them one after another).

```sh
tools/demo-up.sh [--dir DIR] [--fresh] [--bare] [--interval SECONDS]   # build, start, set up; leaves it running
tools/demo-forge.sh [--dir DIR]                               # one false header claim, to challenge
tools/demo-mine.sh [--dir DIR] [N] [ADDRESS]                  # mine N regtest blocks (confirmations)
tools/demo-down.sh [--dir DIR]                                # stop it all (by PID file)
tools/demo-accounts.sh WALLET_HOME PAYER_BASE58 [AMOUNT]      # one funded, labelled LEZ account per role
tools/demo-basecamp.sh [--dir DIR] [--demo DIR] [--start]      # released Basecamp + the nightly, set up for it
```

`demo-accounts.sh` adds an Oracle, Relayer, Curator, Operator and User
account to a LEZ wallet (run it on the wallet Basecamp opens), each labelled
with its role, which the LEZ App shows as its name, and sent 1000 LGO by
default. zXMR is not told about them: you pick each in the app.

`DIR` defaults to `${TMPDIR:-/tmp}/zxmr-demo`. `build/` in it keeps what was
built between runs; `run/` is the running demo's state and logs
(`monerod.log`, `sequencer.log`, `relay.log`, the logosctl daemon's
`session/logs/`), and `run/demo.json` says what is where.

## What `demo-up` does

It is CI's `lez-e2e` run left running: the same script, the same pieces.

1. Monero: `monerod` from `PATH`, or `tools/install-monero.sh` into
   `DIR/monero` (signature-checked).
2. `tools/lez-build.sh` builds, once, into `DIR/build`: LEZ v0.4.1's
   `sequencer_service` (`--features standalone`: no Bedrock node) and `wallet`
   from source, the five guests with risc0's local toolchain (the bridge and
   the manual price feed from `program/`, logos-monero-attestation v0.3.1's attestation, lez-programs'
   token and ATA), and `zxmr_smoke`. Needs cargo, rzup's toolchain (`rust`,
   `cpp`, `cargo-risczero`) and `r0vm` 3.1 on `PATH`; no Docker. Local image
   ids differ from CI's; the run reads them back from the program loader.
3. The modules: `zxmr_module` and `monero_attestation_module` as `.lgx`
   (`ZXMR_LGX`, `ATTESTATION_LGX`), else `nix build` where nix works, else
   the `e2e-lgx` artifact of the newest green `lez-e2e` run on master
   (`gh run download`; `LGX_RUN=<id>` picks one).
4. `module/e2e/logosctl.sh` with `ZXMR_E2E_LEZ=1 ZXMR_E2E_DEMO=1`, monerod on
   port 18081 and the sequencer on 3040 (`MONEROD_PORT`, `SEQ_PORT`):
   - a logosctl daemon (logoscore 0.4.0) with `zxmr_module`,
     `monero_attestation_module`, `monero_node_module` (+ `tor_module`), the
     wallet fork and `lez_core` 0.8.1;
   - Monero wallets `reserve` and `reserve2` (the reserves of the operator's
     two vaults: a reserve backs one vault) and `depositor` (the user, mined
     to), password `pw`;
   - the sequencer from LEZ's `local.json` genesis, blocks every 2 s; the
     LEZ wallet (polling every second: the debug config's 30 s made each
     transaction take 30 s) imports the genesis-funded test account
     `7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain` (hex
     `6060d0087b51759e8a0c646ad897664728f32dbc1acde8f339e64c81d085890b`);
   - monerod with Monero's own proof of work (no `--fixed-difficulty`): its
     first 800 blocks come from block templates stamped two minutes apart
     in the past (`tools/regtest-history.py`), so the difficulty stays at
     1; later blocks, mined at the wall clock, meet a difficulty that rises
     slowly (2 after 50 blocks in a burst) and monerod grinds them. A
     `FraudProof` attestation computes each header's difficulty itself and
     checks the claimed RandomX hash against it, so the node's must be
     Monero's: with `--fixed-difficulty 1`, blocks mined in a burst give a
     difficulty in the thousands that their hashes do not meet;
   - `zxmr_smoke setup` deploys the five programs (immutable) and
     initializes the attestation from `monero_attestation_module`'s
     checkpoint in `FraudProof` mode (challenge window 2 min, 5 min from
     `demo-up`, response
     window 1 min, relayer stake 10 LGO, challenger bond 1 LGO; flags
     `--challenge-window`, `--response-window`, and `--unchecked` for a
     test attestation that takes headers as relayed), and the bridge; it
     creates and funds (10 LGO) a second account, the watcher's;
   - `monero_attestation_module` stakes the account as a relayer and
     relays on its own (`autoRelay`, batches of 16): every 20 s it claims
     the node's new headers (`ClaimHeaders`, its seed's cache claimed
     first) and finalizes them (`FinalizeAll`) once their challenge window
     has run; payments are proven once the headers they need are final;
   - through `zxmr_module`, the price feeds first (the testnet's manual
     feed, the account their poster): XMR in the setup's token and XMR in
     LGO (`feed_create`), checked against their tokens by id
     (`feed_check`); then market 1 opened on the attestation, listing the
     setup's token (index 0, the stake's) and LEZ's native token (index 1);
     market 2 opened beside it with the native token its only collateral,
     its stake (50 LGO) from the account's native balance into the market's
     native escrow, each collateral with a least collateral of 1,000,000,000
     units (the setup's `DEVNET_MIN_COLLATERAL`); the vaults registered first,
     where they wait for approval (the second is closed at once and
     registered again), then the operator approved in both (after the 30 s
     timelock: the vaults then take deposits), prices posted to the feeds (`feed_post`: the token
     300000000 units per XMR; LGO 100 per XMR, the one feed both markets'
     native collateral names) and kept fresh by the daemon's module
     (`oracle_keep_fresh`: it posts again at half of `max_price_age`);
   - market 1: a vault registered in the token (the reserve wallet signs;
     vault 3), a deposit of 1.5 XMR requested (deposit 8), paid from the
     depositor wallet, relayed, proven, and its key image registered: 1.5
     zXMR-1 minted;
   - market 2: a vault registered with 500 LGO of native collateral
     (reserve2 signs; vault 5), a deposit of 1 XMR (deposit 9) whose 1 LGO
     bond is locked from the native balance, paid to reserve2, proven (the
     bond paid back from the escrow), its key image registered: 1 zXMR-2
     minted;
   - a redemption of 0.5 XMR in each (redemptions 10 and 11: 0.5 zXMR-1 and
     0.5 zXMR-2 burned), paid from each reserve and justified by rounds of
     `tools/demo-operator.sh`; the depositor wallet holds both outputs;
   - vault 5 withdraws 100 LGO of collateral, paid back from market 2's
     native escrow (`zxmr_module.collateral` reads the escrow's balance
     before and after, through `lez_core`).
   - a watcher: a second logosctl daemon (`run/watcher/`) signing as the
     watcher's account, with `monero_attestation_module`'s `autoWatch` on
     (and `autoDefend`, v0.3.7: the demo's watcher plays its disputes on its
     own; a module's default sends no dispute move without a person's
     Respond);
     `tools/demo-forge.sh` makes a false claim, the watcher lists it in
     `suspicious_headers`, is told to challenge it and wins (below).
5. `tools/demo-relay.sh` in the background, every `--interval` seconds (20):
   a block to the depositor, then a round of the operator's duties for each
   vault in `demo.json`'s `vaults` (`tools/demo-operator.sh --demo <run>
   <n>`; `OPERATOR=0` turns it off). Relaying is the daemon's own loop
   (`autoRelay`); on an `Unchecked` attestation (`ZXMR_E2E_POW=unchecked`)
   this loop calls `relay` before the operator's rounds instead.

### Deposit to mint, measured

On the development pod on 2026-12-12 (`demo-up` on a second stack, the
FraudProof attestation, challenge window 2 min): the deposit's payment was
mined, its headers were claimed and final 151 s later, the deposit proven
161 s and minted 170 s after the payment was mined. Most of it is the
challenge window; the rest is the relayer's 20 s round, the claim and the
`FinalizeAll`. A redemption's justification waits the same for its
payment's headers.

### A dispute: `tools/demo-forge.sh`

`tools/demo-forge.sh [--dir DIR]` makes one false header claim, as
logos-monero-attestation's `attestation_smoke duties` forges its claims:
`zxmr_smoke forge` funds a new account (the forger) from the demo's
account with the stake and its fees, stakes it, claims its own (true)
cache of the seed, then claims the node's next block above the attested
tip with its nonce changed (a block the node never had) and a RandomX
hash of zero. That hash meets any difficulty but is not the block's, so
every watcher lists the claim in `suspicious_headers` as `invalid_pow`,
challengeable. Then, in Basecamp's Relay pages (Disputes), press
Challenge on it within the challenge window (5 minutes from the claim;
its `windowEndsAt`): the module posts the bond (1 LGO) from its account
and plays the rounds (the demo's watcher has `autoDefend` on; without it,
Respond on Headers or Disputes makes each move). The forger never answers,
so one response window (1 minute) later the challenger's module claims the
win by `Timeout`:
the bond back, half the forger's stake, the other half burnt; the
forger's stake is `slashed`. The module must stay running until then.

The e2e (and so `demo-up`) does the same once with the watcher's daemon in
place of the button: the claim was listed within a round of the watcher
(20 s), and won about a minute after the challenge.

### `--bare`: the chains and the programs only

`tools/demo-up.sh --bare` stops after the programs: monerod and the
sequencer, the five programs deployed immutable (the price feed's with no
feed in it), the FraudProof
attestation and the bridge initialized, the account (LEZ genesis funds
it) and the second one funded with native tokens, regtest XMR in the
depositor wallet (800 blocks) and the reserve wallet (70), and a block
every `--interval` seconds. No relaying, no price feed, market, vault or
deposit: the user does those from the app, in this order: Relay →
Headers (stake and push headers, or turn on automatic pushing); Relay →
Oracle (create a feed of XMR in LGO or in a token, post its price, keep it
fresh: testnet only); Curate → Open a market (a wizard: the collaterals,
each a token and its feed; rates and fees; the first-loss stake and the
attestation exposure cap, shown in XMR at the feed's price); Operate: open
a vault; Use: mint and redeem). It prints the program ids, both image ids and where the
wallet files are; `demo.json`'s `attestationModuleConfig` is the
account's, with nothing automatic on.

### The operator node

`tools/demo-operator.sh` does, each round, what a vault's operator node
would, through the demo daemon's `zxmr_module`, `monero_attestation_module`
and wallet module, with the vault's reserve wallet open (it opens it if
another is): `reserve` for vault 3, `reserve2` for vault 5, each with its
own state file (`run/operator-state.json`, `run/operator-state-2.json`):

- a deposit of the vault awaiting its key image: `register_deposit_key_image`
  (the reserve wallet's signed key image), once the wallet has the output;
- a pending redemption of the vault: pay exactly its amount to its address
  from the reserve wallet (`create_transaction`, `commit_transaction`),
  remembered in `run/operator-state.json`; then, once the attestation places
  the payment with the market's `min_confirmations` (2),
  `justify_spend(vault, txid, [{redemption}], "", password)`:
  `OpenJustification`, a `ClaimSpendOutput` for the payment and for the
  change, `RegisterChangeKeyImage`, `SettleJustification`.

So a redemption asked for in the app is paid in the next round (within an
interval), or, while the reserve's last change is younger than Monero's 10
blocks, once it unlocks (up to about 3 minutes at 20 s a block; the log says
"not enough money"); the XMR is in the payout wallet a block later and
spendable after 10, and the redemption is `Paid` about three rounds (a
minute) after the payment. Measured on a second stack: asked at 11:10:54,
paid at 11:13:06 (the change unlocking), justified at 11:14:14. A failed duty is logged in
`run/relay.log` and tried again next round. The reserve must have an
unlocked output that covers the payment and the fee: the run leaves one of
about 1 XMR.

To add the operator to a demo started before it (its relayer only relays),
from a checkout that has it, without stopping anything else:

```sh
D=DIR/run
kill "$(cat "$D/relay.pid")"
setsid tools/demo-relay.sh "$D" 20 >> "$D/relay.log" 2>&1 < /dev/null &
echo $! > "$D/relay.pid"
```

The demo's daemon is headless, so it has no page to choose on: its `zxmr_module` is configured with the
LEZ account as the account of every role (`accounts`), and it is the curator of both markets, the operator
of both vaults and the depositor that holds the zXMR. In Basecamp nothing is chosen for you: each role
has its own account, selected in the app on that role's pages (Select account), from the LEZ wallet's
public accounts; a config with only `account` leaves every role with none.
Monero's side has separate wallets for the operator (reserve, reserve2) and
the user (depositor).

A demo started before market 2 (its `demo.json` has no `vaults`) keeps
working with these scripts: the relayer's operator rounds serve its one
vault.

`demo-up` prints what a client needs (`run/demo.json` has it as JSON): the
sequencer URL, the LEZ account and wallet directory, the program ids, the
monerod URL, the Monero wallets and their password, and the two modules'
configs.

## Stopping

`tools/demo-down.sh` stops the relayer, the logosctl daemon (`logosctl
daemon stop`), the sequencer and monerod, each by the PID in `run/*.pid`,
after checking the PID is still that program. A run cannot be resumed: the
next `demo-up --fresh` replaces `run/` (the builds stay).

## Basecamp from the nightly, set up for the devnet

To dogfood without building anything: a released Basecamp, zXMR's
[nightly](../ui/README.md#install-the-nightly-without-building) installed in
it, and every setting the devnet needs already made. Start the devnet first,
bare or not:

```sh
tools/demo-up.sh --fresh --bare --interval 60     # the devnet (DIR: ${TMPDIR:-/tmp}/zxmr-demo)
tools/demo-basecamp.sh --start                    # Basecamp, set up for it
```

`demo-basecamp.sh` downloads Basecamp's release (0.4.2; `BASECAMP_VERSION`)
and checks it against the release's sha256, then runs it extracted, so no
FUSE is needed. It installs **φ zXMR**, **φ Monero Wallet** and **φ LEZ App**
from the nightly catalogue with `logosctl`, with the same dependency
resolution Basecamp's installer uses: `lez_core`, `monero_node_module` and
`tor_module` come from Logos's catalogue. It keeps its own data directory,
`${TMPDIR:-/tmp}/zxmr-basecamp/data` (`--user-dir`). From the devnet's
`run/demo.json` it writes:

- **zXMR**: regtest, the bridge and feed programs and the devnet's image ids
  (`expectedImageId`: the devnet deploys its own builds). No account is
  chosen for any role.
- **The attestation**: the devnet's, with no account, automatic watching on,
  and automatic relaying and defending off.
- **Monero**: the devnet's `monerod` as your own regtest node, the Monero
  Wallet on regtest, and the `depositor` and `reserve` wallets (password `pw`).
- **LEZ**: a new LEZ wallet (empty password) with the devnet's funded account
  imported, and an Oracle, Relayer, Curator, Operator and User account,
  labelled and funded from it (`demo-accounts.sh`; `ROLE_AMOUNT`), and the LEZ
  App pointed at it. The LEZ App's settings file is per user, not per data
  directory: `~/.config/Logos/ExecutionZoneWalletUI.conf`, the previous one
  kept as `.bak`.

Then in Basecamp, do three things:
1. Unlock the LEZ App.
2. In zXMR, use *Select account* on each role's pages.
3. Open `depositor` or `reserve` in the Monero Wallet.

On a bare devnet, continue as in [`--bare`](#--bare-the-chains-and-the-programs-only).

Notes:

- **Run it again** after a `demo-up --fresh`, once you have deleted
  `data/lez-wallet` (or all of `data/`). The release and the installed apps
  are kept. Delete `data/plugins` to install a newer nightly, or update it from
  Basecamp.
- **The LEZ wallet is new, not a copy of the devnet's.** The devnet's wallet
  lists dozens of accounts. In a copy trimmed to a few, the next account you make
  takes the id of the bridge program, because a wallet derives a new account at
  the first index it does not hold. The new wallet has its own seed, so you can
  make more accounts in it. It lists 7 public accounts: its root, the devnet's
  funded account and the five roles. If `data/lez-wallet` comes from an earlier
  version of the script, delete it and run the script again.
- **`lez_core` is replaced.** Logos's catalogue has a `lez_core` 0.8.1 that
  cannot sign zXMR's program calls, so every send fails with "wallet FFI error
  99" ([#46](https://github.com/marclawclaw/zxmr/issues/46)). The script puts the
  devnet's own build of 0.8.1 in its place. It leaves any later version as it is.
- **Each new wallet costs the devnet 5,000 LGO**, 1,000 for each role. The
  devnet's account starts with 10,000 and the setup spends some, so it cannot
  fund a second wallet on the same devnet. The script checks the balance first
  and says so. Set `ROLE_AMOUNT` lower, or start a new devnet.
- **A module's data folder.** A module keeps its data in
  `data/module_data/<module>/<instance id>/`, and reuses the folder it finds
  there. So the script makes that folder before the module's first start,
  and the module uses it.
- **The first start is slow.** When Basecamp first starts, `lez_core` syncs the
  wallet copy with the devnet, and blocks every call while it does
  (logos-execution-zone-module#96). zXMR may report "did not answer" until the
  sync is done.

## Basecamp against it (the dev build)

Basecamp runs its own Logos core, so it loads its own copies of the modules
and points them at the demo's services. Once nix works (in this pod it
cannot read the host's store yet), from the repository:

```sh
nix run ./ui        # Basecamp's dev build with zxmr_ui, zxmr_module and their dependencies
```

Then, with the values `demo-up` printed:

1. LEZ: open the demo's LEZ wallet in `lez_core` (its `wallet_config.json`
   names the demo's sequencer, its `storage.json` holds the funded account),
   from `run/lez-wallet/`. The demo's own daemon signs with the same
   account (its relaying loop every 20 s, and the operator's rounds), so
   the two may race for a nonce: a refused send can be sent again. Any `lez_core` client does; from a shell into
   Basecamp's core it is `lez_core.open(<dir>/wallet_config.json,
   <dir>/storage.json, "", true)`.
2. Monero: point `monero_node_module` at the demo's monerod
   (`set_node_config("regtest", {"url": "http://127.0.0.1:18081"})`), and give
   the wallet module the demo's wallets: copy `reserve`, `reserve.keys`,
   `reserve2`, `reserve2.keys`, `depositor` and `depositor.keys` from the
   demo daemon's wallets directory,
   `DIR/run/session/data/phi_monero_wallet_core_module/<id>/wallets/`, into
   Basecamp's, or create new ones and mine to them with
   `tools/demo-mine.sh N <address>`.
3. zXMR's Settings: network `regtest`, the bridge program (`zxmrModuleConfig`;
   its `account` is no role's: select each role's account on its pages), the attestation
   (`attestationModuleConfig`), and the two devnet image ids (their
   `expectedImageId`s: the demo deploys its own builds, not the reviewed
   ones the modules ship). Settings writes both modules' configs. Relay
   and each market's header then say "Verified: a devnet's own build
   (expectedImageId), immutable".
4. The attestation module's account: `demo.json`'s
   `attestationModuleConfig` is the watcher's account with `autoWatch` on
   (the daemon relays as the main account), so the Relay pages list false
   claims and Challenge posts the watcher's bond. Settings keeps a
   configured account; set it once from a shell into Basecamp's core:
   `monero_attestation_module.configure(<attestationModuleConfig>)`.
   With `--bare`, it is the main account with nothing automatic.

What the run leaves, and so what the app should show by role (read from
`zxmr_module`'s `records` and `token` and `monero_attestation_module`'s
`attestation` after a run; not yet seen in Basecamp):

- **Use**: Markets has market 1, "zXMR market 1", collateral "token … ,
  LGO (native)", and market 2, collateral "LGO (native)", each with one
  approved operator (cap per operator 1,000 XMR); market 1's token priced at 300000000
  units per XMR, the native token at 100 LGO per XMR, by their feeds. zXMR Balances, 1.0 zXMR-1
  and 0.5 zXMR-2; Mint, deposits 7 (1.5 XMR) and 8 (1 XMR),
  `Minted`, their key images registered. Minting in market 2 quotes the
  bond in LGO and shows the account's LGO balance. A new deposit from the
  mint form advances as the relayer (or `demo-mine.sh`) adds
  confirmations, and the operator registers its key image. Redeem:
  redemptions 10 and 11 `Paid`; a new one is paid to its address by the
  operator's next rounds.
- **Operate**: vault 3, `Active`, accepting deposits: collateral
  10000000000 units of the token, 1.0 XMR issued, about 1 XMR held (the
  change of the redemption's payment, its key image registered), the
  reserve's address, terms of 1 % bond and no fee. Vault 6 the same in
  market 2: collateral 400 LGO, 0.5 XMR issued, reserve2's address; its
  "Add or withdraw collateral" shows the account's LGO balance beside it.
- **Curate** (Dashboard, Operators, Parameters, Balances): market 1: the account as curator, two collaterals, the token
  and LGO (native) (liquidation at 120 %, secure at 150 %), the stake in
  the token, 1.0 XMR liable, the approved operator, no changes pending (the
  approval executed). Market 2: the stake 50 LGO, 0.5 XMR liable.
- **Relay**: Oracle lists the two feeds (XMR / the token, XMR / LGO),
  fresh, kept fresh, posted by the account, and the markets naming each;
  the attested tip about a challenge window and a round behind
  monerod (2 to 3 minutes; newer headers are claimed and in their window),
  proof of work verified optimistically, by fraud proofs, the challenge
  window 2 min; one won dispute in the watcher's daemon; a claim made with
  `tools/demo-forge.sh` listed to challenge.

Basecamp's relaying, operating and curating stay in the demo's own daemon
(the relaying loop, `tools/demo-relay.sh`'s operator rounds): the app shows
their status. With `--bare` they are the app's to do.

## For the program checks (logos-monero-attestation v0.3.1)

Since logos-monero-attestation v0.3.1, `monero_attestation_module` and
`zxmr_module` check their program once it is configured: its header in
LEZ's program loader must have the reviewed build's image id and be
immutable, or the module sends nothing to it (README, the Logos core
module). What the demo needs, all of it already in `module/e2e/logosctl.sh`
and `zxmr_smoke setup`, so `tools/demo-up.sh` needs no change:

1. **Immutable deploys.** Both programs are deployed immutable, as they
   were; `zxmr_smoke setup` now fails if either is not.
2. **The demo's own image ids.** The demo builds its guests on the machine,
   so their image ids are not the reviewed (Docker) builds'. `setup`
   prints `zxmrImageId` beside `attestationImageId`, and `logosctl.sh`
   configures both modules with them as `expectedImageId`; `demo.json`'s
   `zxmrModuleConfig` and `attestationModuleConfig` carry them, so
   `demo-up`'s summary prints them, and Basecamp's Settings takes them
   (step 3 above).
3. **A restart.** The daemon's modules come from `module/flake.lock`, now
   at v0.3.1: a running demo keeps its v0.3.0 modules until restarted.
   `--fresh` is not needed: the attestation guest is v0.3.0's.

## For logos-monero-attestation v0.3.0

zXMR pins logos-monero-attestation v0.3.0 since the commit that adds this
section: the crates, `module/flake.lock`, `tools/lez-build.sh`'s
`ATTESTATION_TAG` and `module/e2e/logosctl.sh`'s default. What
`tools/demo-up.sh` needs (its owner's to change; this file only lists it):

1. **A redeploy.** v0.2 changed the attestation's record layout, so a v0.1
   attestation's state does not decode under v0.3: `demo-up --fresh`.
   `lez-build.sh` stamps each piece with what it was built from (the tags;
   for the bridge's guest and `zxmr_smoke`, this repository's `program/`
   and `crates/` trees), so the attestation guest, the bridge's guest and
   `zxmr_smoke` rebuild by themselves. The lgx comes from
   `module/flake.lock`, so it follows too.
2. **Unchecked keeps working as it is.** `zxmr_smoke setup` initializes
   the attestation `Unchecked` and `demo-relay.sh` calls `relay`, which
   v0.3 keeps. The Relay page's Disputes section stays empty: an
   `Unchecked` attestation takes no challenges.
3. **Done: a `FraudProof` attestation** is the demo's and CI's default
   since the commit that marks this item; see "What `demo-up` does", "A
   dispute" and "Deposit to mint, measured" above. Relaying on a sequencer
   needs logos-monero-attestation v0.3.3 (the module paid no fees for
   `FinalizeAll` and `Timeout`, which no account signs), and a dispute
   v0.3.6 (a module asked for a dispute's status while its own duties were
   sending locked up for good).
