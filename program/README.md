# zxmr: the LEZ program

The bridge (`zxmr_core::Program`: the `Bridge` state machine plus the Monero
light client) as a LEZ v0.4.1 actor program. Clients use SPEL v0.8.1's `spel`
CLI or LEZ's wallet; the program does not depend on SPEL.

> **Prototype.** It differs from the design in the main README:
>
> * **Trusted relay.** Headers (`SubmitHeader`) are accepted only from the
>   `relayer` account fixed at initialization, and their proof of work is
>   **not checked** (`TrustedRelay` accepts any). Whoever holds the relayer
>   key decides which Monero chain the bridge believes, so it can mint
>   against payments that never happened. This is not the design target: that
>   is header verification by LEZ nodes (RandomX is far beyond a program's
>   cycle budget). Linkage, median timestamps and difficulty are still checked.
> * **Internal ledger, not tokens.** zXMR and collateral are balances inside
>   the program's state (`Ledger`), and `Fund` mints collateral to anyone, as a
>   devnet faucet. The bridge's `Effect`s (mint, burn, lock, pay) move those
>   balances. Real token-program calls are not wired.
> * **One state blob.** Everything lives in one actor state, and the light
>   client is never pruned (each header adds 160 bytes).

## Layout

| Path | What |
| --- | --- |
| `zxmr_program_core/` | The message, the state, the ledger, the PDA; `devnet` builds a synthetic Monero chain. Host and guest share it. |
| `methods/guest/src/bin/zxmr.rs` | The guest: `lee_core::actor_entrypoint!` over `Message`. |
| `methods/` | Builds the guest with `risc0_build` (locally, no Docker). |
| `smoke/` | Deploys the guest to a sequencer and drives it end to end. |
| `examples/` (`zxmr_devnet`) | Encodes checkpoints, headers, instructions and messages; derives the state account; decodes state. |
| `zxmr-idl.json` | SPEL IDL of `Message` (`make idl`). |

## Interface

### Accounts

A program is addressed by its **program account**: the header account
`spel deploy` (or the program loader) prints, not its ImageID. Each deploy is
a new program with its own state.

All state is one actor state held by the **state account**, the program's
public PDA with seed `"state"` zero-padded to 32 bytes:

```text
state_account = AccountId::for_public_pda(program, PdaSeed::new(*b"state\0\0…\0"))
              = SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ [0u8; 8] ‖ program ‖ seed)
```

(`zxmr_program_core::state_account`, `zxmr_devnet state-account <program>`.)
Every message goes to the actor `(state_account, program)`: that is the
transaction's **root**, so `root_mention` is its index in the account list.
The guest refuses a message sent to any other actor.

### Messages

The message is borsh of `zxmr_program_core::Message`, a `u8` tag then the
fields:

| Tag | Message | Fields |
| --- | --- | --- |
| 0 | `Initialize` | `checkpoint: Vec<u8>` (borsh of `Checkpoint`), `relayer: AccountId`, `admin: AccountId` |
| 1 | `Execute` | `caller: AccountId`, `now: u64` (ms), `ix: Vec<u8>` (borsh of `zxmr_core::Instruction`) |
| 2 | `Fund` | `caller: AccountId`, `token: AccountId`, `amount: u128` (devnet faucet) |

`AccountId` is 32 bytes, `Vec<u8>` a `u32` LE length then the bytes. So
`Execute` is

```text
0x01 ‖ caller (32) ‖ now (u64 LE) ‖ len(ix) (u32 LE) ‖ ix
```

For example, caller `7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain`, now
1765281600000, and `Instruction::Execute { market: 1, change: 2 }` (borsh
`05 0100000000000000 0200000000000000`):

```text
01
6060d0087b51759e8a0c646ad897664728f32dbc1acde8f339e64c81d085890b
0092fb029b010000
11000000
050100000000000000 0200000000000000
```

`zxmr_devnet message '{"op":"execute","market":1,"change":2}' <caller> <now>`
prints it. (JSON instructions that carry a `u128` do not parse yet: serde
cannot buffer one in `Instruction`'s internally tagged JSON. Borsh is
unaffected.)

### Signers

The `caller` of `Execute` and `Fund`, and the `admin` of `Initialize`, must
sign the transaction, and their actor under this program,
`(caller, program)`, must be in the access list as a signer
(`Authority::Signer`): the guest checks that this actor is among the root
grants. The state actor itself is listed without authority. The first
transaction (`Initialize`) creates the state account, so it carries the
PDA's admission evidence (`PublicAccountEvidence::Pda { program, seed }`).
Later ones need none.

Through the `lez_core` module's
`send_generic_public_transaction(account_ids, root_mention, signing_requirements, message, …)`:

| | `account_ids` | `signing_requirements` | `actor_state_program_account_ids_hex` |
| --- | --- | --- | --- |
| 0 | state account | `false` | program account |
| 1 | caller | `true` | program account |

with `root_mention = 0` and `message` the borsh above. The module's
public path does not pass PDA admission evidence, so `Initialize` must be
sent another way (the smoke client, or `spel send`); everything after it
works through the module.

### Time

The program does not read LEZ's clock. LEZ v0.4.1 exposes the time only
through the clock program (`CLOCK_PROGRAM_ACCOUNT_ID`), which an actor reads
with a synchronous `ReadTimestamp` message and a reply, a round trip that
would need the raw entrypoint. Instead the sender puts `now` (milliseconds
since the Unix epoch) in `Execute`, and the program sets the transaction's
validity window to blocks stamped in `[now, now + 120 s)`. The sequencer
rejects the transaction outside it, so `now` is at most two minutes behind
the block's time. Pick `now` a few seconds behind the wall clock. The bridge
uses milliseconds throughout (`Program::new(chain, 1000)`): market
timelocks, deadlines and Monero header timestamps (seconds × 1000).

### State

The state account's actor state under the program is borsh of
`zxmr_program_core::State`:

```rust
struct State {
    program: zxmr_core::Program, // first: decode a Program from the prefix
    relayer: [u8; 32],
    admin: [u8; 32],
    ledger: Ledger,
}
```

Read it with the sequencer's JSON-RPC `getAccount` (params
`["<state account, base58>"]`):

```json
{"nonce": 0, "data": {"actor_states": {"<program account, base58>": [1, 0, 0, 0, …]}}}
```

`actor_states` is keyed by program account; this program's entry is the
borsh above, as an array of byte values. `getAccountView` on the actor
`(state_account, program)` returns the same account with only that actor
state. Borsh decoding a `Program` from the start of those bytes ignores the
rest. `zxmr_devnet decode <hex>` prints a summary.

## Measured (LEZ v0.4.1, local standalone sequencer)

The guest binary is 1.35 MB, deployed as 14 program-loader segments of
96 KiB. Gas for execution is RISC Zero cycles; a transaction may use at most
10,000,000 (`MAX_GAS_EXEC`); storage gas is bytes written.

| Message | Message bytes | Exec gas (cycles) | Storage gas |
| --- | ---: | ---: | ---: |
| `Initialize` (735-block checkpoint) | 47,157 | 2,898,423 | 47,727 |
| `Execute` `SubmitHeader` | 133 | 3,750,754 | 638 |
| `Fund` | 81 | 3,253,798 | 586 |
| `Execute` `OpenMarket` | 284 | 3,265,682 | 789 |
| `Execute` `Propose` (`ApproveOperator`) | 95 | 3,422,957 | 600 |
| `Execute` `Execute` (the change) | 62 | 3,273,094 | 567 |
| `Execute` `SetPrice` | 72 | 3,269,231 | 577 |
| `Execute` `RegisterVault` | 209 | **over 10,000,000: reverts** | 714 |

The fresh state is 117,800 bytes. Most of each message's cost is decoding
and re-encoding the whole state, about 3.2M cycles at this size. So the cost
grows with the state: the light client adds 160 bytes per header and is
never pruned.

**`RegisterVault` did not fit** in the build measured above, whose curve
arithmetic was not accelerated. The guest now links risc0's accelerated
`curve25519-dalek` and `crypto-bigint`, as LEZ's own guests do, with a copy
of `monero-ed25519` that builds with them (`vendor/monero-ed25519`), and the
Monero checks skip work they repeated. These numbers have not been taken on
the sequencer again yet; `cycles/` measures them in the RISC Zero executor.

### Cycles of the Monero checks (`cycles/`)

`cd cycles && cargo run --release -p zxmr-cycles` builds real evidence with
the simulator and a vault's whole lifecycle, and times each check and each
instruction in two guests: one with risc0's accelerated curve arithmetic,
as the program is built, and one without.

| Check | Unaccelerated | Accelerated |
| --- | ---: | ---: |
| Point decompression | 206,724 | 33,750 |
| Point compression | 181,426 | 29,476 |
| `a·P`, constant time | 3,164,546 | 920,765 |
| `a·G` (basepoint table) | 902,309 | 337,566 |
| `a·P + b·G`, variable time | 2,723,353 | 681,950 |
| `a·P + b·Q`, variable time | 2,928,611 | 743,825 |
| Torsion check | 3,170,649 | 922,848 |
| Keccak, 1 KB | 133,529 | 133,529 |
| Hash to point | 1,309,172 | 510,480 |
| Address decode (canonical, torsion-free, not identity) | 6,770,646 | 1,919,622 |
| Reserve signature (SigV2), address already checked | 3,487,324 | 848,367 |
| Payment proof, address already checked | 10,127,305 | 2,693,175 |
| Receiver (change) proof, address already checked | 10,184,347 | 2,707,266 |
| Key image proof | 11,190,162 | 3,067,922 |
| Transaction parse | 80,654 | 80,654 |
| Inclusion proof | 37,363 | 37,363 |

`Program::execute` alone, from the state before each instruction:

| Instruction | Unaccelerated | Accelerated |
| --- | ---: | ---: |
| `RegisterVault` | 10,294,409 | 2,801,659 |
| `RequestDeposit` | 73,492 | 73,492 |
| `ProveDeposit` | 10,621,883 | 2,922,456 |
| `RegisterDepositKeyImage` | 11,283,363 | 3,094,837 |
| `RequestRedemption` | 6,772,701 | 1,921,447 |
| `JustifySpend` (a redemption and change) | 32,267,826 | 8,768,043 |

Decoding and re-encoding the whole state (118 to 129 KB here) adds 2.4M to
2.6M cycles to each, until the state is split. Before these changes, with
acceleration, a payment proof cost 8.9M and a key image proof 5.3M.

What changed besides acceleration:

* Point encodings are checked for canonicity on the bytes instead of by
  re-compressing (a field inversion each).
* `verify_payment_to_checked` and `MessageSignature::verify_to_checked` skip
  the torsion checks (a scalar multiplication per key) for addresses the
  bridge validated when it stored them; the bridge uses them.
* Verification uses variable-time double-scalar multiplication (all its
  inputs are public), and the commitment check multiplies `H` by the amount's
  bits only.
* The key image proof is checked directly as the one-member ring signature
  it is, checking the key image's torsion once instead of twice.
* Basepoint tables (`precomputed-tables`) for fixed-base multiplications.

`JustifySpend` still does not fit with the state around it: each payment
proof costs 2.7M and the change's key image proof 3.1M. Splitting it into
one message per claimed output, with the change key image registered on its
own as a deposit's is, would keep every message under about 3.2M of checks.

A message that panics (a refused instruction) is charged the transaction's
whole gas limit, not the cycles it used.

## Build and run

Needs the RISC Zero toolchain (`rzup`; r0vm 3.x) for the guest. No Docker.

```sh
make guest   # target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/zxmr.bin
make test
make idl     # needs SPEL v0.8.1's `spel` on PATH
```

A local LEZ v0.4.1 sequencer, from a checkout of
`logos-blockchain/logos-execution-zone` at `v0.4.1`:

```sh
cargo build --release --features standalone -p sequencer_service
cargo build --release -p wallet
target/release/sequencer_service setup /tmp/seq \
  --config lez/sequencer/service/networks/local.json \
  --funding-public-key 2e03b2eff5a45478e7e79668d2a146cf2c5c7925bce927f2b1c67f2ab4fc0d26 \
  --create-channel
target/release/sequencer_service start /tmp/seq      # RPC on 127.0.0.1:3040

export LEE_WALLET_HOME_DIR=/tmp/wallet LEE_WALLET_PASSWORD=
mkdir -p $LEE_WALLET_HOME_DIR
cp lez/wallet/configs/debug/wallet_config.json $LEE_WALLET_HOME_DIR/
# A test account the local genesis funds:
target/release/wallet account import public \
  --secret 10a26a9aec7d34b82364eeae45c5294dbb0a764b000b94eeb9b58511dc487c4d
```

Then, from here:

```sh
make smoke PAYER=7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain
```

It deploys the guest (about four minutes: one segment per 15 s block),
initializes from a synthetic checkpoint whose tip is the wall clock, relays
two headers, funds collateral, opens a market, proposes and executes an
operator approval, sets a price, tries to register a vault (it runs out of
cycles: see Measured), and checks the state.
`PROGRAM=<address>` skips the deploy, but a program initializes once, so
the run then stops at `Initialize`.

`spel.toml` names the IDL and the binary for SPEL's `spel`; add the deployed
`address` to it. Only `spel generate-idl` (`make idl`) has been run against
this program so far. SPEL cannot describe `State` in the IDL: it does not
model the ledger's `BTreeMap`.
