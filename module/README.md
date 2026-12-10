# zxmr_module

The zXMR bridge client as a Logos core module, written in Rust. It turns what
a Monero wallet and node know into the evidence the zXMR program checks, and
submits instructions to the program on LEZ.

| Depends on | For |
|---|---|
| `monero_node_module` | transactions, blocks and headers from monerod (`raw_json_rpc`, `raw_endpoint`) |
| `monero_wallet_core_module` | the reserve's view key (`revealViewKey`), to prove change; the calls below once they exist |
| `lez_core` | `send_generic_public_transaction` to the program, `get_account_public` for its root and records |

## Contract

Every method returns `{ "ok": true, "result": … }` or `{ "ok": false, "error": … }`.
Large amounts cross as decimal strings, hashes and accounts as hex.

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
  Each returns what the program returned (`{ "id": 3 }`, say).
* `state()`: the program's root (the bridge's globals); `get(kind, id)` for a `market`, `vault`, `deposit`, `redemption`
  or `handover`, read from its record's account (null if absent).

## Stubbed: the wallet module's missing calls

`monero_wallet_core_module` keeps the keys but does not yet export the
transaction key (`get_tx_key`), received outputs with key images
(`incoming_transfers`), signed key images (`export_key_images`) or a spend-key
signature (`sign`). They are requested in
[logos-co/logos-monero-wallet-core-module#25](https://github.com/logos-co/logos-monero-wallet-core-module/issues/25).
Until then `wallet::Unsupported` answers for them with an error naming the
issue, and the builders take the values as arguments instead (`tx_key`,
`signature`), as `monero-wallet-cli` or `monero-wallet-rpc` prints them. Key
image registration has no such argument yet: it needs the wallet calls.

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

Versions: LEZ v0.4.1, SPEL v0.8.1 and the newest `lez_core` (`bffb708`). The
LEZ 0.2 `lez_core` cannot be built by the current module builder.

## Not done

* The module has not been loaded in `logoscore` or Basecamp.
* The module has not run against a sequencer: the end-to-end test runs the
  bridge and an attestation program in memory, as accounts, checking that
  every message declares the records it claims, the attestation state it
  reads and the token actors its effects reach.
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
