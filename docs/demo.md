# A local zXMR demo

**Status: work in progress.** The pieces build in this pod (see below), but
`demo-up` has not yet run to the end here: it needs the `e2e-lgx` artifact of
a green `lez-e2e` run.

A live local bridge to try the app against, before any public testnet:
regtest Monero, a standalone LEZ v0.4.1 sequencer, the bridge and
logos-monero-attestation's attestation deployed on it, market 1 with an
operator's vault and a deposit already minted, and a relayer that keeps
mining Monero blocks and relaying their headers.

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
   `program/`, logos-monero-attestation v0.1.0's attestation, lez-programs'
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
   - Monero wallets `reserve` (the operator's vault reserve) and `depositor`
     (the user, mined to), password `pw`;
   - the sequencer from LEZ's `local.json` genesis, blocks every 2 s; the
     LEZ wallet imports the genesis-funded test account
     `7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain`;
   - `zxmr_smoke setup` deploys the four programs and initializes the
     attestation (Unchecked: no proof of work) from
     `monero_attestation_module`'s checkpoint, and the bridge;
   - through `zxmr_module`: market 1 opened on the attestation, the operator
     approved (after the 30 s timelock), a price set, a vault registered (the
     reserve wallet signs), a deposit of 1.5 XMR requested, paid from the
     depositor wallet, relayed, proven, and its key image registered: 1.5
     zXMR-1 minted.
5. `tools/demo-relay.sh` in the background: a block to the depositor every
   `--interval` seconds (20), then `monero_attestation_module.relay`.

The LEZ account is one account in every role: it is the curator of market 1,
the operator of the vault and the depositor that holds the zXMR. Monero's
side has separate wallets for the operator (reserve) and the user
(depositor).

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
   from `run/lez-wallet/`. Any `lez_core` client does; from a shell into
   Basecamp's core it is `lez_core.open(<dir>/wallet_config.json,
   <dir>/storage.json, "", true)`.
2. Monero: point `monero_node_module` at the demo's monerod
   (`set_node_config("regtest", {"url": "http://127.0.0.1:18081"})`), and give
   the wallet module the demo's wallets: copy `reserve*` and `depositor*` from
   the demo daemon's wallets directory (`find DIR/run/home -name '*.keys'`)
   into Basecamp's, or create new ones and mine to them with
   `tools/demo-mine.sh N <address>`.
3. zXMR's Settings: network `regtest`, the bridge program and your LEZ
   account (`zxmrModuleConfig`), and the attestation
   (`attestationModuleConfig`). Settings writes both modules' configs.

What the app should then show, by role (expected from the records the run
leaves; not yet seen in Basecamp):

- **Use**: Markets lists market 1 (zXMR-1, on the demo attestation) with its
  one operator; My zXMR shows 1.5 zXMR-1; My deposits shows the minted
  deposit with all five steps done. A new deposit from the mint form
  advances as `demo-mine.sh` adds confirmations and the relayer relays them.
  Redeem takes a payout address, but the operator's payout is not automated
  in the demo.
- **Operate**: the vault: its collateral, ratio, the 1.5 XMR it owes, its
  reserve address.
- **Curate**: market 1: supply 1.5 zXMR-1, its stake, the vault, the
  executed approval, the approved operator.
- **Relay**: the attestation's tip a block behind monerod at most an
  interval old, Unchecked proof of work, its config hash.

Basecamp's relaying, operating and curating stay in the demo's own daemon
(`tools/demo-relay.sh`): the app shows their status.
