# The zXMR devnet inside Basecamp

A plan, written 2026-12-12; nothing in it is built. Today's devnet
([demo.md](demo.md)) is a shell stack beside the app. The one this plan builds
runs in Basecamp alone: the app's Devnet page starts it, the modules do its
work, and nothing else is installed.

## The design

Basecamp loads the modules the app already needs, with four additions:

- `monerod_module` gets a **regtest** network: a Monero node in the Basecamp
  process, fixed difficulty, offline, mined on demand.
- `lez_core` gets a **devnet build**: its in-process LEZ sequencer
  (`start_sequencer`) with the mock Bedrock of LEZ's `standalone` feature.
- `zxmr_devnet_module` is new and zXMR's: it owns the bring-up and the clock
  of the devnet, calls the other modules and carries the program binaries.
- The app gets a **Devnet** page: start, stop, reset, mine, what is running.

| Today | In Basecamp |
|---|---|
| `monerod --regtest --offline --fixed-difficulty 1` | `monerod_module`, network `regtest` |
| `demo-mine.sh`, the mining `curl` | `zxmr_devnet_module` timer over `monero_node_module.generateblocks` |
| `sequencer_service` (standalone) process | `lez_core.setup_sequencer` / `start_sequencer` |
| the `wallet` CLI, wallet config edited in Python | the `lez_core` wallet the LEZ App opens; the devnet module writes the config |
| `zxmr_smoke setup`: deploy, `Initialize`, `CreateToken` | `lez_core` deploy; `initialize` and `create_token` calls on the modules |
| `lez-build.sh`: LEZ, four guests, smoke, 35 min | CI builds the binaries once, reproducibly; the devnet module carries them |
| logosctl daemon, `demo.json` | Basecamp; the devnet module's `status()` |
| `demo-relay.sh`'s `relay` | `monero_attestation_module` `autoRelay` |
| `demo-operator.sh` | a duties worker in `zxmr_module` |

The devnet module carries the **reviewed** binaries (the Docker builds whose
image ids `zxmr_module` and `monero_attestation_module` ship), so the programs
pass their image checks as they are and today's `expectedImageId` overrides
for machine-built guests go away; where an id differs, the module reads it
from the loader header and sets the override, as `setup` does now. Nothing on
a regtest Monero and a local LEZ has value, which is the condition under which
a hot, automated reserve wallet is fine (the duties worker, below).

## What exists, by question

### 1. monerod as a module

`monerod_module` 0.1.1 (`246ff75`, logos-co/logos-monerod-module) runs the
daemon in-process through `libmonerod_c` (logos-monero-nix `f8aa903`). It
cannot run regtest today, and the gap is small:

- Missing: `portsFor` knows `mainnet`, `testnet`, `stagenet` only
  (`src/monerod_module_impl.cpp`); `configure` refuses any key outside
  `defaultConfig`, so no `fixedDifficulty`; `offline` is a setting but defaults
  to false.
- Already there: `start` passes `--<network>` and `--offline`; `libmonerod_c`
  parses monerod's own options and reads `arg_regtest_on` to name the network
  (`shim/monerod_c.cpp`); Monero 0.18.5.4 defines `--regtest` and
  `--fixed-difficulty` in `cryptonote_core.cpp`, in the options
  `t_executor::init_options` pulls in. To confirm in the first spike.
- Mining on demand exists one module over: `monero_node_module` (`787cff1`)
  has `generateblocks(network, address, n)`, regtest only, which is monerod's
  own (`on_generateblocks`). The node module refuses `mode: local` on regtest,
  but `mode: remote` at `http://127.0.0.1:18081` (the module's loopback RPC)
  works unchanged. `start_mining` is not needed.

One node per process (`MONEROD_start` refuses a second): a Basecamp runs
regtest or a real network, not both.

### 2. A LEZ sequencer inside Basecamp

- `lez_core` **already starts one.** At `5abb440` (0.8.1, the pin of
  `module/flake.lock`) it has `setup_sequencer`, `start_sequencer`,
  `stop_sequencer` and `sequencer_is_healthy`, over `core_ffi`'s
  `sequencer_ffi_*` (LEZ v0.4.1, `lez/core_ffi`). The start comes up only once
  a Bedrock node answers (`bedrock_node_url`, `funding_public_key`, `channel_id`).
- The mode without Bedrock is a **compile-time** feature: `standalone =
  ["sequencer_bedrock_actor/mock"]` on `sequencer_service`
  (`lez/sequencer/service/Cargo.toml`). `core_ffi` does not forward it and the
  flake builds `-p core_ffi`, so `lez_core`'s sequencer needs a real Bedrock.
  This is why today's devnet builds `sequencer_service` by hand.
- A real Bedrock is not the answer: `logos-blockchain-module` runs a node but
  has no single-node devnet path (`generate_user_config` and
  `config/node_config.yaml` only), and a sequencer's channel and stake come on top.
  logos-scaffold's `lgs localnet` (`d4b15ff`) is the same standalone sequencer
  as a daemonized process: tooling, not a module.
- `core_ffi` has `default = ["prove"]`, which links the in-process executor
  (`lez/indexer/ffi/Cargo.toml`), so the in-module sequencer should not need
  `r0vm` on `PATH`, as today's demo does. To confirm.

A "lez_sequencer_module" is therefore not a new module: it is `lez_core` built
with `standalone`, from a `core_ffi` that forwards it.

### 3. Deploying programs from Basecamp

- `lez_core` 0.8.1 has `send_program_deployment_transaction(header, segments[],
  elf, immutable, payer, fee_params, dry_run)`: the program loader's header and
  one write-once segment per 96 KiB, immutable: `deploy()` of
  `program/smoke/src/main.rs`. The caller first makes the header and segment
  accounts with `create_account_public`; the payer must be funded.
- The LEZ App (`lez_wallet_ui` 1.5.0) has no deploy and no sequencer
  control. It offers a "Local sequencer" network, which the devnet wallet
  picks, and a shared devnet the same bring-up could target later.
- Sizes: the bridge is 18 segments, the attestation 14 (`program/README.md`),
  plus the token and ATA programs: some 40 transactions, minutes.
- **Spike result, `Initialize`.** `lez_core` cannot attach the root PDA's
  admission evidence (`PublicAccountEvidence::Pda`), which is why the bridge's
  and the attestation's `Initialize` failed through its generic send while
  `OpenMarket` and `RegisterVault` (whose accounts exist, or are signers)
  went through. The workaround is in our programs: the message goes first
  to the signer's own actor (admitted: it signs), which hands it to the root
  naming the root's seed (`with_pda_seeds`, the way `ProveChecks` hands
  to `ExecuteChecked`), and a delivery that names the receiver's seed is
  admitted. Tried on a bare devnet through `lez_core`'s generic send: the
  bridge's `Initialize` lands and the root holds its state. Both programs
  accept the old form (to the root) still. This changes the image ids, so it
  needs a release of each guest (`ZXMR_IMAGE_ID`, `ATTESTATION_IMAGE_ID`).
  An upstream generic send that took mentions with their identity kind would
  make the workaround unnecessary; the issue text is in the report.
- **Spike result, `CreateToken`.** `create_account_public` plus the generic
  send does it: `zxmr_module.create_token(market)` makes a fresh account,
  then sends `CreateToken` with it as the first holding; tried on a bare
  devnet.
- **Spike result, deploying.** `lez_core`'s `send_program_deployment_transaction`
  takes the program as bytes and does the whole upload in one call: no
  segment progress, no resume, and it serves nothing else while it runs
  (`zxmr_module` answers `deploy_status` from its last read meanwhile). It
  reports "the header's transaction ... was not included" although the header
  lands a moment later, so the chain, not the call's answer, says whether a
  program is deployed. A program binary passes as bytes over the module
  interface (`{"_bytes": base64url}`), so the module reads the file itself:
  the user gives a path. The reviewed bridge and attestation builds (Docker)
  are not embedded: the bridge is 20 segments and the attestation 15 (about
  2 MB each), and an embedded copy would pin the module to one build; the
  user picks the folder, and the check against `ZXMR_IMAGE_ID` and
  `ATTESTATION_IMAGE_ID` tells a reviewed build from a devnet's own.

### 4. `setup.rs`, step by step

| `zxmr_smoke setup` step | In the app or modules today | Missing |
|---|---|---|
| deploy bridge, attestation, token, ATA | `zxmr_module.deploy`, `deploy_status` (the Deploy page, under Settings) | the binaries: a folder the user names |
| check header: image id, immutable | `zxmr_module.verification`, `monero_attestation_module.program_check`, shown in Settings and Relay | nothing |
| collateral token, minted to the payer | nothing | dropped: devnet markets take LEZ's native token (market 2's shape); a token market returns later |
| attestation `Initialize` from a checkpoint | `monero_attestation_module.initialize(checkpoint, pow)` (the Deploy page) | nothing |
| bridge `Initialize` | `zxmr_module.initialize` (the Deploy page) | nothing |
| `CreateToken` per market | `zxmr_module.create_token`, which Curate's Open a market sends before `OpenMarket` (the token is named by the id the market will take) | nothing |
| open market | `zxmr_module.submit` (`open_market`), `attestation_choice` | Curate form; the backend allow-list already passes `submit` |
| approve operator (propose, timelock, execute), set price | `submit` (`propose`, `execute`, `set_price`) | Curate forms; an executor for ready changes |
| open vault, collateral in | `register_vault`, `submit add_collateral` | Operate form; `register_vault` is not in the allow-list (`ui/src/relay_logic.cpp`) |
| deposit, redeem | the Use role: `request_deposit`, `prove_deposit`, `request_redemption`, claims | nothing |

`ui/README.md` (Gaps, 9) already says owner, curator and operator actions are
listed, not offered. A trap for a devnet that stays up: `with_defaults` gives
`max_price_age` one hour, after which deposits refuse the price (today's demo
has it too). The devnet's market preset sets a day, and a 30 s timelock.

### 5. The loops

| Loop | Belongs to | State |
|---|---|---|
| Mining a block every N s | `zxmr_devnet_module`, a timer over `generateblocks`; a person can mine N from the page | new, small |
| Relaying headers | `monero_attestation_module`: `autoRelay`, a worker every 20 s that submits headers on an `Unchecked` attestation (logos-monero-attestation v0.3.2, `module/README.md`) | exists; `up` sets it in `configure` |
| Watching for forged headers | the same module, `autoWatch`; it never challenges, a person does | exists; for the later `FraudProof` devnet |
| Registering deposits' key images | `zxmr_module`'s worker, every 15 s while the reserve wallet is granted and open | exists |
| Redemption payouts, justifying; executing ready changes; refreshing the price | `zxmr_module`, a duties worker | not built |

The duties worker is the largest piece. `demo-operator.sh` is its logic:
register the key image of a deposit awaiting one, pay a pending redemption from
the reserve once and remember it, justify it when the attestation places the
payment with the market's confirmations. In the module it is a loop over
`records`, its state in the instance directory. The wallet side is the
`monero_wallet_backend` fork's automation (`docs/automation.md`): a grant of
scope `duties+payouts` on the reserve wallet, then `prepare_payout` and
`confirm_send`. The person grants it in the Monero Wallet app; while granted the
reserve is a **hot** wallet, bounded by the grant's expiry, and only the
operator's reserve needs it. On regtest that costs nothing; on a real network it
is the operator's decision, shown on Operate. `module/README.md` says today the
module "sends no XMR"; that changes. The fork is in no catalogue yet (step 9).

### 6. CI without the scripts

CI keeps a headless runtime and drops the scripts that build infrastructure:

- **Module e2e** (each push to the relevant paths): `logosctl` 0.4.0, the
  headless runtime that replaced `logoscore`, loads the same `.lgx` set as the
  app, devnet `lez_core` included, calls `zxmr_devnet_module.up` and walks the
  scenario. `logosctl.sh` (595 lines) shrinks to that scenario: the `monerod`
  and sequencer spawns, wallet config, `zxmr_smoke setup` and operator rounds
  go to the modules; "wait until redemption N is `Paid`" replaces the rounds.
  The `lez`, `guests` and `smoke` jobs of `lez-e2e.yml` go; `guest-docker`
  publishes the bridge's binary, the attestation repository its own.
- **App e2e** (nightly, and before a release): Basecamp's `--test <file>.mjs`
  runs logos-qt-mcp tests headless with a fresh user dir; one opens the Devnet
  page, starts it, mints and redeems. `ci.yml`'s `regtest` job stays.

## The work, in order

Sizes are rough: S up to 2 days, M 3 to 6, L 1 to 2 weeks. "Own" is zXMR's;
"Upstream" names the repo, and zXMR pins a marclawclaw fork meanwhile, as it
does for the wallet core.

1. **Regtest in `monerod_module`.** Network `regtest` (the mainnet port pair,
   18081 and 18080, `--regtest`), a `fixedDifficulty` setting (default 1 on
   regtest), `offline` defaulting to true there. S. **Upstream:**
   logos-co/logos-monerod-module. Small extras: `monero_node_module` allows
   `mode: local` on regtest (logos-co/logos-monero-node-module); `monerod_ui`
   lists regtest (logos-co/logos-monerod-ui). Done when Basecamp starts regtest,
   mines 100 blocks through the node module, and the Monero wallet fork syncs.
2. **Standalone `lez_core`.** `core_ffi` forwards `standalone` to
   `sequencer_service`; LEZ's flake gets a `core-standalone` output;
   `lez_core`'s flake builds a devnet `.lgx` from it. M (a package and a build
   matrix; the code is a line). **Upstream:** logos-blockchain/logos-execution-zone,
   then logos-blockchain/logos-execution-zone-module. Done when `setup_sequencer`
   with a genesis funding the wallet's account, `start_sequencer` and a transfer
   work, with no Bedrock and no `r0vm`.
3. **Admission evidence in `lez_core`.** A second generic send taking mentions
   as JSON (account, authorizes, and for a PDA its authority and seed), so a
   root's `Initialize` goes. M. **Upstream:**
   logos-blockchain/logos-execution-zone-module. Done when the attestation's
   `Initialize` is accepted on the standalone sequencer from Basecamp.
4. **`initialize` and `create_token`.** `zxmr_module`: `initialize`,
   `create_token(market)`, and `open_market`, which creates the token for the
   id the market will take, then opens it. `monero_attestation_module`:
   `initialize(checkpoint, pow)`. M. **Own** (marclawclaw/zxmr and
   marclawclaw/logos-monero-attestation). Needs 3.
5. **`zxmr_devnet_module`.** `up`, `down`, `reset`, `status`, `mine(n)`,
   `set_interval`. `up` does what `demo-up.sh` does, in order: start regtest
   monerod and mine the first blocks; write the genesis (funding the wallet's
   account, from `get_public_account_initial_key`) and the wallet config (1 s
   poll); start the sequencer; deploy the four programs from the embedded
   binaries and check their headers; initialize both; configure
   `zxmr_module` and `monero_attestation_module` (`autoRelay` on); open the
   first market. Each step is resumable; `status` says where `up` stopped.
   L. **Own.** Needs 1 to 4.
6. **The Devnet page.** The steps as rows with their state, Start, Stop, Reset,
   Mine N, the block interval; the backend allow-list gains the devnet module
   and `monero_node_module.generateblocks`; `nix run ./ui` loads the devnet
   profile (`monerod_module`, devnet `lez_core`, the devnet module). M. **Own.** Needs 5.
7. **Owner forms.** Curate: open a market (the devnet preset and a general
   form), approve an operator, set a price. Operate: register a vault (its
   reserve signing through automation, never a typed password), collateral in
   and out; the allow-list gains `register_vault` and the rest. M. **Own.**
   Real networks need these too (Gap 9 of `ui/README.md`).
8. **The duties worker in `zxmr_module`.** Payouts (key images are done), justify, execute
   ready changes, refresh a feed's price; state persisted; an `autoOperate`
   setting per account; status for Operate and Curate. L. **Own.** Needs 9.
9. **Package the wallet backend's automation.** `monero_wallet_backend` (the
   `automation` fork) and `monero_wallet_core_module` 0.0.2 in a catalogue;
   `zxmr_module` depends on them by type. M. **Own**, with an **upstream** path:
   logos-co/logos-monero-wallet-backend taking automation grants.
10. **CI moves over.** The module e2e and the app e2e above; delete
    `tools/demo-*.sh`, `tools/lez-build.sh`, `zxmr_smoke setup` and the three
    jobs; `docs/demo.md` describes the Devnet page. M. **Own.** The module e2e
    starts at step 5, with the operator's rounds scripted until 8.
11. **Later: a `FraudProof` devnet.** `demo.md`'s second setup (stake, a second
    account on `autoWatch`, a forged claim) as a Devnet option. M. **Own**.

## Recommended order

1. File the upstream changes (1, 2, 3) first: they are the lead time, each is
   small in code, and the fork pins keep zXMR moving. Risk goes first: 2 and 3
   decide whether the sequencer can live in a module, in another team's repos.
2. Spike before building: regtest in a patched `monerod_module`, a standalone
   `core_ffi` through `lez_core`, one program deployed, a `CreateToken` through
   a fresh signing account, and a restarted sequencer resuming its chain
   (today's demo "cannot be resumed": the logosctl session, not necessarily the
   sequencer). The "to confirm" lines above are this list.
3. Then 4 and 5: the devnet comes up without operator duties. Start the module
   e2e of 10 at once, so CI proves the design while the rest is built.
4. Then 6 and 7 (page, forms), 9 and 8 (duties), the app e2e of 10, and 11.

## Biggest blocker

The sequencer: `lez_core` runs one only against a Bedrock node (its standalone
mode is a compile-time feature `core_ffi` does not forward), and cannot send the
programs' `Initialize` messages. Both are upstream changes in logos-blockchain.
The largest work of our own is step 8, the duties worker.

## Read for this plan

zxmr `11f7581`; logos-monerod-module `246ff75`, logos-monerod-ui `634637d`,
logos-monero-nix `f8aa903`, logos-monero-node-module `787cff1`,
logos-execution-zone v0.4.1 and main, logos-execution-zone-module `5abb440`
(a fresh clone; the local ones predate it), lez_wallet_ui `1e5362e`,
logos-monero-attestation v0.3.2, logos-monero-wallet-backend `395ae83`,
logos-scaffold `d4b15ff`, logos-basecamp, logos-logoscore-cli.
