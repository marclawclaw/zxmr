# zxmr_module

The zXMR bridge client as a Logos core module, written in Rust. It turns what
a Monero wallet and node know into the evidence the zXMR program checks, and
submits instructions to the program on LEZ.

| Depends on | For |
|---|---|
| `monero_node_module` | transactions, blocks and headers from monerod (`raw_json_rpc`, `raw_endpoint`) |
| `monero_wallet_core_module` ([marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-core-module)) | transaction keys (`revealTxKey`), received outputs (`receivedOutputs`), signed key images (`exportSignedKeyImages`), the reserve's signature (`signMessage`) and its view key (`revealViewKey`), to prove change |
| `lez_core` | `send_generic_public_transaction` to the program, `get_account_public` for its root and records |

## Contract

Every method returns `{ "ok": true, "result": … }` or `{ "ok": false, "error": … }`.
Records, roots and evidence are serde's JSON of the Rust types written for
any client, JavaScript included (`rust-lib/src/view.rs`): `u128` amounts
(collateral, stake, supply, prices, difficulty) are decimal strings, bytes
(accounts, hashes, keys, blobs) hex, map keys included, and Monero addresses
their strings on the configured network. `u64`s stay numbers.

* Config: `configure({ network, programId, stateAccount, account, attestation })`
  (ids in hex; `stateAccount` may be empty; `attestation` is the attestation
  program `relay` feeds, empty if none), `get_config`, `wallet_support`.
* Monero evidence: `evidence(txid)`, `checkpoint(top, max_fork_depth)` (to
  start an attestation program: its tip and the borsh its `Initialize`
  carries), `relay(max_blocks)` (submit headers the configured attestation
  has not seen; anyone may), `reserve_message(market)` (the text the reserve
  wallet signs, which names the market's bridge, network, attestation and
  market).
* Attestations: `attestation()` (the configured one's tip, published config
  and stall history), `attestation_choice(program, image_id, exposure_cap)`
  (the `attestation` field of an `OpenMarket`: the program, the hash of the
  config it publishes, and the image id as its deployer published it, which
  no program can check).
* Operations that build evidence and submit: `register_vault`, `prove_deposit`,
  `register_deposit_key_image`, `register_handover_key_image`, `justify_spend`
  (finds which output pays each listed redemption or handover; the rest must be
  change, proven with the reserve's view key; sent as `OpenJustification`, one
  `ClaimSpendOutput` per output, one `RegisterChangeKeyImage` per change
  output and `SettleJustification`, each under LEZ's cycle cap), `report_spend`.
* Anything else: `submit(instruction)` with a `zxmr_core::Instruction` as JSON
  (`{ "op": "request_redemption", "vault": 1, … }`), and `encode` for its bytes.
  Each returns what the program returned (`{ "id": 3 }`, say). Instructions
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
* `token(market, holder)`: a market's zXMR token, `{ market, name,
  definition (the token id), tokenProgram, ataProgram, supply, holder,
  holding, holdingExists, balance }`, for `holder` (hex) or, if empty, the
  configured account. The holding is the ATA program's for (token program,
  holder, definition); the supply and balance are read from the token
  program's accounts (`token_core::TokenState`, mirrored as `TokenState`),
  `null` and `"0"` while they do not exist.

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
wallet's owner should give out, so the wallet module asks for its password:
the methods that use them (`register_vault`, `prove_deposit`,
`register_deposit_key_image`, `register_handover_key_image`, `justify_spend`)
take `wallet_password`. `register_vault`'s reserve must be one of the wallet
module's addresses: it signs for it. `prove_deposit` and `justify_spend` still
take `tx_key` too, for a payment made from another wallet (a depositor's own
`monero-wallet-cli`, say); empty means "ask the wallet module".

## The program it talks to

Two programs on LEZ v0.4.1 (`../program`, SPEL v0.8.1): the zXMR bridge and
the state attestation programs, Monero light clients that each market names
as its source of chain state. Each keeps its root on its PDA with seed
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
  actor signing when it locks collateral or burns zXMR.

Headers go to the configured attestation program the same way: a dry run of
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
(`program/README.md`; `checkpoint` gives what the attestation's `Initialize`
carries), then point the module at them.

The module builds `zxmr_program_types` with its `devnet` feature: the only
attestation program there is checks no proof of work, and markets can name
it only in a devnet build of the bridge.

Versions: LEZ v0.4.1, SPEL v0.8.1 and `lez_core` 0.8.1 (`5abb440`): 0.8.0
sends no account as authorizing, so no transaction of the module's has a
signer or a fee payer. The LEZ 0.2 `lez_core` cannot be built by the
current module builder.

## In a Logos core

`e2e/logosctl.sh` loads the module in a `logosctl` daemon (logoscore 0.4.0)
with `monero_node_module`, the wallet module and `lez_core`, and drives it
with `logosctl call` only: regtest monerod through the node module; a reserve
and a depositor wallet in the wallet module (view key, spend-key signature,
a payment, its transaction key, received outputs, signed key images); the
module's checkpoint and the payment's evidence. With `ZXMR_E2E_LEZ=1`, on a
local LEZ v0.4.1 sequencer: `zxmr_smoke setup` deploys and initializes the
programs from the module's checkpoint (what the module cannot send), then the
module opens market 1, approves an operator, sets a price, registers a vault
(the reserve wallet signs), requests a deposit, relays the headers, proves
the payment and registers its key image: zXMR is minted; `records`, `list`
and `token` then show the vault and the depositor's balance.

```sh
nix build .#e2e        # this module and its dependencies' portable installs, as one modules tree
MODULES=result e2e/logosctl.sh          # monerod on PATH; logosctl 0.4.0 is fetched
ZXMR_E2E_LEZ=1 SEQUENCER=... LEZ_WALLET=... LEZ_SRC=... SMOKE=... \
  ZXMR_BIN=... ATTESTATION_BIN=... TOKEN_BIN=... ATA_BIN=... MODULES=result e2e/logosctl.sh
```

Or, as CI's `logosctl` job does, with only this module built: the script
installs `monero_node_module` and `tor_module` from the official catalogue,
the wallet fork (0.0.1) and `lez_core` 0.8.1 from
[fryorcraken's catalogue](https://github.com/fryorcraken/logos-modules)
(downloaded with `logosctl package download --catalog fryorcraken-modules`,
since the official catalogue has upstream's wallet module and `lez_core`
0.8.0 under the same names), then this one:

```sh
nix build .#lgx-portable -o zxmr-lgx
CATALOGS=https://raw.githubusercontent.com/fryorcraken/logos-modules/main/logos-repo.json \
CATALOG_DOWNLOADS="fryorcraken-modules:monero_wallet_core_module:0.0.1 fryorcraken-modules:lez_core:0.8.1" \
PACKAGES= ZXMR_LGX=$(echo zxmr-lgx/*.lgx) e2e/logosctl.sh
```

`PACKAGES` takes local `.lgx` files too (a wallet fork or `lez_core` built
with `nix build github:...#lgx-portable`).

CI runs the Monero part (see the script's header for the inputs of the LEZ
part).

`flake.nix` adds `tor_module` to the module's dependencies for bundling
(`configFor`; `tor_module` follows `monero_node_module`'s): the node module
needs it but its flake publishes no config, so a bundle of this module (the
app's `nix run ./ui`, say) would leave Tor out. `metadata.json` still lists
only what the module calls.

## Not done

* Basecamp loads it with the zXMR app (`nix run ../ui`), but the app has
  not run against a deployed bridge in Basecamp: that needs a sequencer.
* CI does not run the LEZ part: it needs a sequencer and the guests built.
* The relaying and evidence calls (`relay`, `checkpoint`, `evidence`,
  `attestation`) are moving to `monero_attestation_module` in
  [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation);
  this module will call it.
* The programs are a prototype (the attestation checks no proof of work): see
  `program/README.md`.

## Build and test

```sh
# The pure core, without the Logos SDK:
nix build github:logos-co/logos-module-builder#rust-sdk-src -o logos-rust-sdk-src
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features
# End to end against regtest monerod and monero-wallet-rpc (on PATH), with
# the programs' roots and records held in memory in place of LEZ:
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features --test regtest -- --ignored
# The module:
nix build
```

The crate depends on `zxmr-core`, `zxmr-monero` and `zxmr_program_types` by git revision: the builder
compiles only `rust-lib/`, so a path dependency on `../../crates` would not
resolve. Bump the `rev` in `rust-lib/Cargo.toml` after changing the library.
