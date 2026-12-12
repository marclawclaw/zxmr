# A local zXMR demo

A live local bridge to try the app against, before any public testnet:
regtest Monero, a standalone LEZ v0.4.1 sequencer, the bridge and
logos-monero-attestation's attestation deployed on it, two markets, each
with an operator's vault and a deposit already minted, and a relayer that
keeps mining Monero blocks and relaying their headers. Market 1 takes a
token or LEZ's native token as collateral (its vault is in the token);
market 2 takes LEZ's native token only, and its vault, stake and bonds are
in it.

Run in the development pod on 2026-12-12: `demo-up` took 8 min with the
builds done (`build/` kept), about 35 min from nothing (the builds, in
parallel by hand, 26 min: LEZ 16 min, the guests 8 min, `zxmr_smoke` 6 min;
`demo-up` alone builds them one after another).

```sh
tools/demo-up.sh [--dir DIR] [--fresh] [--interval SECONDS]   # build, start, set up; leaves it running
tools/demo-mine.sh [--dir DIR] [N] [ADDRESS]                  # mine N regtest blocks (confirmations)
tools/demo-down.sh [--dir DIR]                                # stop it all (by PID file)
```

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
   from source, the four guests with risc0's local toolchain (the bridge from
   `program/`, logos-monero-attestation v0.3.1's attestation, lez-programs'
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
   - `zxmr_smoke setup` deploys the four programs and initializes the
     attestation (Unchecked: no proof of work) from
     `monero_attestation_module`'s checkpoint, and the bridge;
   - through `zxmr_module`: market 1 opened on the attestation, listing the
     setup's token (index 0, the stake's) and LEZ's native token (index 1);
     market 2 opened beside it with the native token its only collateral,
     its stake (50 LGO) from the account's native balance into the market's
     native escrow; the operator approved in both (after the 30 s
     timelock), prices set (market 1's token 300000000 units per XMR; the
     native token 100 LGO per XMR in both);
   - market 1: a vault registered in the token (the reserve wallet signs;
     vault 5), a deposit of 1.5 XMR requested (deposit 7), paid from the
     depositor wallet, relayed, proven, and its key image registered: 1.5
     zXMR-1 minted;
   - market 2: a vault registered with 500 LGO of native collateral
     (reserve2 signs; vault 6), a deposit of 1 XMR (deposit 8) whose 1 LGO
     bond is locked from the native balance, paid to reserve2, proven (the
     bond paid back from the escrow), its key image registered: 1 zXMR-2
     minted;
   - a redemption of 0.5 XMR in each (redemptions 9 and 10: 0.5 zXMR-1 and
     0.5 zXMR-2 burned), paid from each reserve and justified by rounds of
     `tools/demo-operator.sh`; the depositor wallet holds both outputs;
   - vault 6 withdraws 100 LGO of collateral, paid back from market 2's
     native escrow (`zxmr_module.collateral` reads the escrow's balance
     before and after, through `lez_core`).
5. `tools/demo-relay.sh` in the background, every `--interval` seconds (20):
   a block to the depositor, `monero_attestation_module.relay`, then a round
   of the operator's duties for each vault in `demo.json`'s `vaults`
   (`tools/demo-operator.sh --demo <run> <n>`; `OPERATOR=0` turns it off),
   all in one process, as the relayer and the operator sign as the same LEZ
   account.

### The operator node

`tools/demo-operator.sh` does, each round, what a vault's operator node
would, through the demo daemon's `zxmr_module`, `monero_attestation_module`
and wallet module, with the vault's reserve wallet open (it opens it if
another is): `reserve` for vault 5, `reserve2` for vault 6, each with its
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

The LEZ account is one account in every role: it is the curator of both
markets, the operator of both vaults and the depositor that holds the zXMR.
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

## Basecamp against it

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
   account (the relayer's `relay`), so the two may race for a nonce: send
   from the app between the relayer's calls, or stop the relayer
   (`kill $(cat DIR/run/relay.pid)`) and mine with `demo-mine.sh`. Any `lez_core` client does; from a shell into
   Basecamp's core it is `lez_core.open(<dir>/wallet_config.json,
   <dir>/storage.json, "", true)`.
2. Monero: point `monero_node_module` at the demo's monerod
   (`set_node_config("regtest", {"url": "http://127.0.0.1:18081"})`), and give
   the wallet module the demo's wallets: copy `reserve`, `reserve.keys`,
   `reserve2`, `reserve2.keys`, `depositor` and `depositor.keys` from the
   demo daemon's wallets directory,
   `DIR/run/session/data/monero_wallet_core_module/<id>/wallets/`, into
   Basecamp's, or create new ones and mine to them with
   `tools/demo-mine.sh N <address>`.
3. zXMR's Settings: network `regtest`, the bridge program and your LEZ
   account (`zxmrModuleConfig`), the attestation
   (`attestationModuleConfig`), and the two devnet image ids (their
   `expectedImageId`s: the demo deploys its own builds, not the reviewed
   ones the modules ship). Settings writes both modules' configs. Relay
   and each market's header then say "Verified: a devnet's own build
   (expectedImageId), immutable".

What the run leaves, and so what the app should show by role (read from
`zxmr_module`'s `records` and `token` and `monero_attestation_module`'s
`attestation` after a run; not yet seen in Basecamp):

- **Use**: Markets has market 1, "zXMR market 1", collateral "token … ,
  LGO (native)", and market 2, collateral "LGO (native)", each with one
  approved operator (cap 1,000 XMR); market 1's token priced at 300000000
  units per XMR, the native token at 100 LGO per XMR. zXMR Balances, 1.0 zXMR-1
  and 0.5 zXMR-2; Mint, deposits 7 (1.5 XMR) and 8 (1 XMR),
  `Minted`, their key images registered. Minting in market 2 quotes the
  bond in LGO and shows the account's LGO balance. A new deposit from the
  mint form advances as the relayer (or `demo-mine.sh`) adds
  confirmations, and the operator registers its key image. Redeem:
  redemptions 9 and 10 `Paid`; a new one is paid to its address by the
  operator's next rounds.
- **Operate**: vault 5, `Active`, accepting deposits: collateral
  10000000000 units of the token, 1.0 XMR issued, about 1 XMR held (the
  change of the redemption's payment, its key image registered), the
  reserve's address, terms of 1 % bond and no fee. Vault 6 the same in
  market 2: collateral 400 LGO, 0.5 XMR issued, reserve2's address; its
  "Add or withdraw collateral" shows the account's LGO balance beside it.
- **Curate** (Dashboard, Operators, Parameters, Balances): market 1: the account as curator, two collaterals, the token
  and LGO (native) (liquidation at 120 %, secure at 150 %), the stake in
  the token, 1.0 XMR liable, the approved operator, no changes pending (the
  approval executed). Market 2: the stake 50 LGO, 0.5 XMR liable.
- **Relay**: the attestation's tip, one block behind monerod at most and at
  most an interval old (the relayer's log shows `relay` from height to
  height+1 every 20 s), proof of work Unchecked, config hash as printed.

Basecamp's relaying, operating and curating stay in the demo's own daemon
(`tools/demo-relay.sh`): the app shows their status.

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
3. **For disputes, a `FraudProof` attestation**, a second setup:
   * `zxmr_smoke setup` initializes with `PowMode::FraudProof` (its
     challenge window, response window, relayer stake and challenger bond;
     minutes, not hours, for a demo) and opens market 1 on it. The bridge
     takes a `FraudProof` attestation without its `devnet` feature.
   * The relayer stakes (`monero_attestation_module` `stake`, or
     `autoRelay` in its config with a batch size) and relays with
     `ClaimHeaders` and `FinalizeAll` in place of `relay`'s `Submit`;
     `demo-relay.sh`'s `relay` call becomes the module's own loop.
   * A second account runs the module with `autoWatch` on: it checks
     each pending claim against RandomX (regtest blocks carry real RandomX
     hashes) and lists a forged one in `suspicious_headers`. It never
     challenges by itself: the app's Challenge button does, and the module
     then plays the rounds, so that node must stay up for the dispute.
   * To have something to challenge, a forged claim: `attestation_smoke
     duties` in logos-monero-attestation shows how one is made.
   * Deposits wait for the challenge window of the last header they need
     before they can be proven, so the demo's minting slows by that much.
