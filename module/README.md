# zxmr_module

The zXMR bridge client as a Logos core module, written in Rust. It turns what
a Monero wallet and node know into the evidence the zXMR program checks, and
submits instructions to the program on LEZ.

| Depends on | For |
|---|---|
| `monero_node_module` | transactions, blocks and headers from monerod (`raw_json_rpc`, `raw_endpoint`) |
| `monero_wallet_core_module` | the reserve's view key (`revealViewKey`), to prove change; the calls below once they exist |
| `lez_core` | `send_generic_public_transaction` to the program, `get_account_public` for its state |

## Contract

Every method returns `{ "ok": true, "result": … }` or `{ "ok": false, "error": … }`.
Large amounts cross as decimal strings, hashes and accounts as hex.

* Config: `configure({ network, programId, stateAccount, account })` (ids in hex; `stateAccount` may be empty), `get_config`,
  `wallet_support`.
* Monero evidence: `evidence(txid)`, `checkpoint(top)` (to start the program's
  light client), `relay(max_blocks)` (submit headers the program has not seen),
  `reserve_message(market)`.
* Operations that build evidence and submit: `register_vault`, `prove_deposit`,
  `register_deposit_key_image`, `register_handover_key_image`, `justify_spend`
  (finds which output pays each listed redemption or handover; the rest must be
  change, proven with the reserve's view key), `report_spend`.
* Anything else: `submit(instruction)` with a `zxmr_core::Instruction` as JSON
  (`{ "op": "request_redemption", "vault": 1, … }`), and `encode` for its bytes.
* `state()`: the program's state decoded from its account.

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

The zXMR program on LEZ v0.4.1 (`../program`, SPEL v0.8.1) keeps
`zxmr_core::Program` at the start of one actor state, on the program's PDA with
seed `"state"` (`state_account`, derived from `programId` when `stateAccount`
is left empty). The module sends every instruction as the program's `Execute`
message: borsh of tag 1, the caller, the time in milliseconds and the borsh of a
`zxmr_core::Instruction` (`execute_message`). It goes to the actor
(state account, program) with the caller signing as (caller, program), and the
first funded signer pays the wallet's default fees. The program takes the
time from the message and makes the transaction valid only in blocks stamped
within two minutes after it, so the module dates it five seconds back.

`Initialize` creates the PDA and needs evidence that `lez_core`'s public send
cannot attach: start the program with the program's own client
(`program/README.md`), then point the module at it.

Versions: LEZ v0.4.1, SPEL v0.8.1 and the newest `lez_core` (`bffb708`). The
LEZ 0.2 `lez_core` cannot be built by the current module builder.

## Not done

* The module has not been loaded in `logoscore` or Basecamp.
* The module pins `zxmr-core` at `9545d6d`, before the program kept each
  record in its own account. The program now needs every `Execute` to carry
  the records it uses as claims, found by a dry run on records fetched from
  LEZ, and the record accounts declared; `submit` and `state` do not do that
  yet. Records a message creates need no admission evidence (the program
  grants their seeds), so `lez_core`'s public send suffices for everything
  but `Initialize`. See `program/README.md`.
* The program now moves zXMR and collateral with LEZ's token and ATA
  programs: an `Execute` whose effects take tokens needs the caller's
  `(caller, ATA program)` actor marked as a signer, and every token account
  the effects reach declared. `zxmr_program_types` (no LEZ dependency) gives
  the claims (`dry_run`) and those accounts
  (`TokenPrograms::effects(..).actors()`); the module does not use it yet.
* The program is a prototype (no proof-of-work check): see
  `program/README.md`.

## Build and test

```sh
# The pure core, without the Logos SDK:
nix build github:logos-co/logos-module-builder#rust-sdk-src -o logos-rust-sdk-src
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features
# End to end against regtest monerod and monero-wallet-rpc (on PATH), with
# the program running in memory in place of LEZ:
cargo test --manifest-path rust-lib/Cargo.toml --no-default-features --test regtest -- --ignored
# The module:
nix build
```

The crate depends on `zxmr-core` and `zxmr-monero` by git revision: the builder
compiles only `rust-lib/`, so a path dependency on `../../crates` would not
resolve. Bump the `rev` in `rust-lib/Cargo.toml` after changing the library.
