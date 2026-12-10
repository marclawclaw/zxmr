# zxmr: the LEZ program

The bridge (`zxmr_core::Program`: the `Bridge` state machine plus the Monero
light client) as a LEZ v0.4.1 actor program. Clients use SPEL v0.8.1's `spel`
CLI or LEZ's wallet; the program does not depend on SPEL.

> **Prototype.** It differs from the design in the main README:
>
> * **No proof of work: insecure.** Anyone may submit headers
>   (`SubmitHeader`), and the heaviest chain wins, but their proof of work is
>   **not checked** (`UncheckedPow` accepts any). So anyone can forge a chain
>   heavier than Monero's, with blocks holding whatever transactions they like,
>   and mint zXMR against payments that never happened. Linkage, median
>   timestamps and difficulty are still checked. The design target is header
>   verification by LEZ nodes (RandomX is far beyond a program's cycle
>   budget).
> * **Token programs chosen at `Initialize`.** zXMR and collateral are tokens
>   of LEZ's token program, and users hold them through the ATA program
>   (`lez-programs` at `73b901e`, branch `refactor/lez-v0.4.x`). The admin
>   names both programs once, and the program trusts them.

## Layout

| Path | What |
| --- | --- |
| `zxmr_program_types/` | The message, the root, the state and its records, the PDAs, the dry run, and the token calls of the bridge's effects (`tokens`). No LEZ or risc0 dependency (`no_std` + `alloc`; `std` adds the dry run), so a client such as the Logos core module builds and dry-runs messages with it alone. The guest uses it. |
| `zxmr_program_core/` | `zxmr_program_types` re-exported, and `devnet`, a synthetic Monero chain, for host tools and tests. |
| `methods/guest/src/bin/zxmr.rs` | The guest: `lee_core::actor_entrypoint!` over `Message`. |
| `methods/` | Builds the guest with `risc0_build` (locally, no Docker). |
| `smoke/` | Deploys the guest with the token and ATA programs to a sequencer and drives it end to end, dry-running each message for its claims and token accounts. |
| `examples/` (`zxmr_devnet`) | Encodes checkpoints, headers and instructions; derives the root account; decodes the root. |
| `cycles/` | Times the Monero checks and each instruction, state handling included, in the RISC Zero executor. |
| `zxmr-idl.json` | SPEL IDL of `Message` (`make idl`). |

## Interface

### Accounts

A program is addressed by its **program account**: the header account
`spel deploy` (or the program loader) prints, not its ImageID. Each deploy is
a new program with its own state.

The state is kept in many accounts, all public PDAs of the program, as
`SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ [0u8; 8] ‖ program ‖ seed)`:

* the **root** (`state_account`, `zxmr_devnet state-account <program>`),
  seed `"state"` zero-padded to 32 bytes, holds the small `Root`: the light
  client's tip and how far down its height index reaches, the bridge's next
  identifier and the light client's stalls, and the admin. Every message from
  a transaction goes to the actor `(root, program)`: it is the transaction's
  **root**, so `root_mention` is its index in the account list.
* each **record** (`record_account`), seed `SHA-256(key)`, holds one record:
  a market, a vault, a deposit, a registered output, a header, the main
  chain's difficulty window... Its data is the record's borsh; an
  absent record has none. A record's *stored key* is its table's tag byte then
  the borsh of its key (tags in `zxmr_monero::chain::tags`,
  `zxmr_core::tags`, `zxmr_program_types::tags`).

An actor reads only its own state, so a message carries **claims**, the
stored key and value of every record it uses, in key order. The root loads
them into a strict partial state, runs the message, and panics if the run
uses a record not claimed. It then sends each claimed record, in the same
transaction, a synchronous `Apply { key, expect, write }` with the record's
PDA seed: the record checks it holds `expect` and stores `write` (keep, put
or delete), and takes `Apply` from the root alone. A false claim fails the
transaction.

A client finds the claims with a **dry run**: it runs the message on a
partial state, fetching each record the run asks for from the sequencer, and
again until it asks for nothing new (`zxmr_program_types::dry_run`, over
`zxmr_monero::store::run_loading`); the records the last run used are the
claims. The transaction declares the root, each claimed record's account
(without authority, with `PublicAccountEvidence::Pda { program, seed }`) and
the caller. Anyone may thus submit headers, and a header needs only about
four records: the main window, the new entry, the height index slot and a
seed. The light client keeps 21,600 blocks (about 30 days) in its height
index and prunes what falls below. Forks may start up to `max_fork_depth`
blocks below the tip, set in the `Checkpoint` at `Initialize` and fixed for the
deployment (the devnet uses 50); a header on a deeper fork is refused
(`ForkTooDeep`). Anyone may then delete the fork's blocks with the
`PruneFork { blocks }` instruction, sent through `Execute` like any other: it
claims each block's entry and branch record, deletes both and writes a
small marker record (its hash and height) for good, skips a hash already gone,
and refuses (`NotPrunable`) a main-chain block or a fork still within the
bound. Main-chain blocks are never pruned this way, and evidence must be in
the main chain, so nothing a deposit or a justification needs can go; the
marker keeps a pruned block reading as orphaned, which is what undoing a
justified spend that a reorganisation replaced needs. A header timestamped
more than two hours after the message's `now` is refused
(`TimestampTooLate`).

The `Checkpoint` also names the Monero network; `OpenMarket` must declare the
same (`WrongNetwork` otherwise). At `Initialize` the program sets the bridge's
id to its own account, so every market's messages (`reserve_message`,
`deposit_message`, `spend_message`, `surplus_message`) commit to this
deployment, its network and the market (`zxmr_core::market_domain`); clients
read a market's `domain` from its record or compute it.

### Messages

The message is borsh of `zxmr_program_types::Message`, a `u8` tag then the
fields:

| Tag | Message | Fields |
| --- | --- | --- |
| 0 | `Initialize` | `checkpoint: Vec<u8>` (borsh of `Checkpoint`: entries, seeds, `max_fork_depth: u64`), `admin: AccountId`, `tokens: TokenPrograms` (the token program's account, then the ATA program's) |
| 1 | `Execute` | `caller: AccountId`, `now: u64` (ms), `ix: Vec<u8>` (borsh of `zxmr_core::Instruction`), `claims: Vec<Claim>` |
| 2 | `CreateToken` | `market: u64`, `holding: AccountId`: create the market's zXMR token (see Tokens) |
| 3 | `Apply` | `key: Vec<u8>`, `expect: Option<Vec<u8>>`, `write: Write`: from the root to a record only |

`AccountId` is 32 bytes, `Vec<u8>` a `u32` LE length then the bytes, a
`Claim` its `key: Vec<u8>` then `value: Option<Vec<u8>>`. So `Execute` is

```text
0x01 ‖ caller (32) ‖ now (u64 LE) ‖ len(ix) (u32 LE) ‖ ix ‖ count (u32 LE) ‖ claims
```

`Initialize` declares the root and the accounts of the records the
checkpoint starts with (`State::new(chain).records()`): the tip's entry and
height index slot, the main window and the seeds.

### Signers

The `caller` of `Execute` and the `admin` of `Initialize` must
sign the transaction, and their actor under this program,
`(caller, program)`, must be in the access list as a signer
(`Authority::Signer`): the guest checks that this actor is among the root
grants. The root and the records are listed without authority.

A transaction may deliver a message to a public account that does not exist
yet only if the account is *admitted*: it signed, the transaction carries
evidence for it (`PublicAccountEvidence::Pda { program, seed }`), or the
program sending the message granted a seed that derives it. The root PDA is
the one account that needs evidence, once, in `Initialize`, because it is the
root of that transaction and nothing can grant its seed. Every record is
admitted by the root's `Apply`, which grants the record's seed
(`with_pda_seeds`), so a message that creates records needs them declared but
carries no evidence. The token accounts the program creates (a market's zXMR
definition, its escrows, users' associated holdings) are admitted the same
way, by the seed of the program that creates them. The `lez_core` module,
which cannot attach evidence, can therefore send every message except
`Initialize`; the smoke client sends all of them this way (checked on a local
v0.4.1 sequencer).

### Tokens

The bridge's effects (`zxmr_core::Effect`) are carried out as synchronous
messages from the root to the token and ATA programs of `lez-programs` at
`73b901e` (`refactor/lez-v0.4.x`, LEZ v0.4.1), in the same transaction, after
the records' `Apply` messages. `zxmr_program_types::tokens` holds the mapping
(`TokenPrograms::effects`), the one place effects take hold, and mirrors the
two programs' messages (checked byte for byte against `token_core` and
`ata_core` in the tests).

| Account | What | Created by |
| --- | --- | --- |
| zXMR definition of market `m` | `pda(program, SHA-256("zxmr/definition" ‖ m LE))`, its own mint authority, no initial supply | `CreateToken` |
| escrow of market `m`, token `t` | `pda(program, SHA-256("zxmr/escrow" ‖ m LE ‖ t))`: the market's stakes, vault collateral and bonds in `t` | the first lock |
| a user's holding of `t` | the ATA program's `pda(ata, SHA-256(token program ‖ user ‖ t))` | the user, or the program before crediting it |

| Effect | Calls |
| --- | --- |
| `MintZxmr { market, to, amount }` | ATA `Create` for `to` (keeps an existing holding); token `Mint` to the market's definition with its seed, crediting `to`'s holding |
| `BurnZxmr { market, from, amount }` | ATA `Burn` at `(from, ATA)`, lending it `from`'s grant |
| `LockCollateral { market, token, from, amount }` | token `InitializeHolding` at the escrow with its seed (creates it once, then pins it into the transaction); ATA `Transfer` at `(from, ATA)` to the escrow, lending `from`'s grant |
| `PayCollateral { market, token, to, amount }` | ATA `Create` for `to`; token `Transfer` from the escrow with its seed to `to`'s holding |

A market pays only from its own escrows: the effects name the market, and the
bridge's accounting never moves collateral between markets (the core tests
run every flow on a ledger that keeps one escrow per market and token).

Taking tokens from a user (a stake, collateral, a bond, zXMR to burn) needs
the user's grant: the transaction marks `(user, ATA program)` as a signer
(`Authority::Signer`) and the user signs, the root receives that grant, and
lends it to the ATA's `Transfer` or `Burn`, which the ATA forwards to the
user's holding on its own seed. The root lends it only to the calls of the
transaction's effects, which take only from the caller. Crediting a user first
creates their holding if missing (`Create` is open to anyone), so a credit to
a third party (an operator's fee, a curator's stake, a reporter's reward)
cannot fail for want of a holding; the tokens' async credits land in the same
transaction because the transaction declares the recipient.

`CreateToken { market, holding }` creates market `market`'s zXMR token. The
token program creates a definition only with a first holding that authorizes
it, and no program can authorize a PDA other than the one it addresses, so
the sender names an empty account, `holding`, that signs with
`(holding, token program)` marked as a signer: it becomes an empty zXMR
holding. Anyone may send it, before the market's first deposit is minted; the
token program refuses a second definition, and the definition's terms (no
supply, its own mint authority, the name `zXMR market <m>`) are fixed by the
program, so a market's identifier is all there is to choose.

A client finds the token accounts to declare from the effects of its dry run:
`TokenPrograms::effects(program, &outcome.effects).actors()`, each with
whether it signs. With the root, the records and `(caller, program)`, that is
the whole access list.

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

The root's actor state under the program is borsh of `Root`; each record's
is borsh of the record. Read one with the sequencer's JSON-RPC `getAccount`
(params `["<account, base58>"]`) or `getAccountView` on the actor
`(account, program)`; `zxmr_devnet decode <hex>` summarizes the root.

## Measured (LEZ v0.4.1, local standalone sequencer)

The guest is deployed as 18 program-loader segments of 96 KiB. Gas for
execution is RISC Zero cycles, summed over the transaction's messages, the
records' `Apply` messages included; a transaction may use at most 10,000,000
(`MAX_GAS_EXEC`). Storage gas is the transaction's bytes; a block takes at
most 1,000,000 (`MAX_GAS_STOR`), so a transaction is under 1 MB. LEZ v0.4.1
sets no limit on an account's size or on the accounts a transaction declares
besides those.

With the token programs (the smoke run, `lez-programs` `73b901e`, one
transaction per row; token calls are the root's synchronous messages to the
token and ATA programs, each with the messages they send on):

| Message | Records | Token calls | Message bytes | Exec gas | Internal ledger | Before the split |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `Initialize` (735-block checkpoint) | 5 | 0 | 47,198 | 1,382,167 | 1,362,769 | 2,898,423 |
| `Execute` `SubmitHeader` | 4 | 0 | 12,033 | 946,935 | 924,843 | 3,750,754 |
| `CreateToken` | 0 | 1 | 41 | 81,181 | — | — |
| `Execute` `OpenMarket` (stake in) | 1 | 2 | 303 | 250,348 | 213,977 | 3,265,682 |
| `Execute` `Propose` (`ApproveOperator`) | 1 | 0 | 526 | 111,014 | 101,207 | 3,422,957 |
| `Execute` `Execute` (the change) | 1 | 0 | 550 | 115,830 | 106,065 | 3,273,094 |
| `Execute` `SetPrice` | 1 | 0 | 543 | 111,950 | 101,153 | 3,269,231 |
| `Execute` `RegisterVault` (collateral in) | 4 | 2 | 802 | 3,190,194 | 3,182,856 | over 10,000,000: reverted |
| `Execute` `RequestDeposit` (bond in) | 4 | 2 | 858 | 468,382 | — | — |
| `Execute` `CancelDeposit` (bond out) | 4 | 2 | 975 | 396,649 | — | — |
| `Execute` `WithdrawCollateral` (collateral out) | 2 | 2 | 802 | 272,379 | — | — |

The token programs on their own, each the root of a transaction:

| Message | Exec gas |
| --- | ---: |
| token `NewDefinition` (and its first holding) | 33,242 |
| ATA `Create` (a new holding: ATA, holding, definition, holding) | 55,684 |
| token `Mint` through the authority's actor | 40,562 |
| ATA `Transfer` (ATA, holding, credit) | 44,528 |
| token `Transfer` (holding, credit) | 27,747 |
| ATA `Burn` (ATA, holding, definition) | 42,703 |

A plain transfer costs about 28k, 45k through the ATA. Inside a zxmr
transaction an effect costs more, about 100k to 150k: `OpenMarket`'s stake
(the escrow's `InitializeHolding`, which creates it, and the ATA transfer)
adds about 140k to a one-record message, and a payment (the recipient's ATA
`Create`, which keeps the holding, and the escrow's transfer) about 145k.
The effects that carry the most calls are `RegisterDepositKeyImage` (a mint
and two fees: six calls, roughly 0.45M on top of its 3.1M of checks),
`RedeemLiquidated` (a burn and two payments: five), the default claims
(`ClaimDepositDefault`, `ClaimRedemptionDefault`: up to two payments), and
the settling of a spend that paid handovers (two calls per handover bond). All stay well under the 10M cap except the one-message
`JustifySpend`, which already needs 8.8M with a redemption and change before
any token call: each handover bond it pays adds about 0.15M, so a few push it
over. Use the split form (`OpenJustification` ... `SettleJustification`).

"Before the split" is the single-state program, without accelerated curve
arithmetic for `RegisterVault`; "internal ledger" is the split program before
the token programs, when stakes and collateral were balances in records (and
before markets recorded their network and domain, which made their records
about 90 bytes longer).
A message with one record costs about 100k in all, so an `Apply` costs some
tens of thousands of cycles. A header carries the main chain's difficulty
window (about 12 KB here, at most 14 KB) twice, in its claim and its write, so
most of its gas goes to moving those bytes.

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

Each instruction as the root runs it (accelerated guest): loading the
records a dry run claimed into a strict partial state, `Program::execute`,
and collecting the changed records and the new head. Before the split, the
whole state (118 to 129 KB) was decoded and re-encoded instead:

| Instruction | Records claimed | Load | Execute | Write back | Before: decode + encode |
| --- | ---: | ---: | ---: | ---: | ---: |
| `SubmitHeader` | 4 (11.9 KB) | 68,086 | 102,223 | 52,043 | 2,408,823 (execute 502,499) |
| `PruneFork` (3 fork blocks) | 9 (36.0 KB) | 204,236 | 45,133 | 4,031 | — |
| `OpenMarket` | 1 | 5,218 | 2,724 | 2,976 | 2,412,526 |
| `SetPrice` | 1 | 10,708 | 2,445 | 4,042 | 2,418,742 |
| `RegisterVault` | 4 | 13,040 | 2,804,828 | 4,274 | 2,569,976 |
| `RequestDeposit` | 4 | 17,656 | 78,543 | 6,418 | 2,424,646 |
| `ProveDeposit` | 9 | 26,119 | 2,927,942 | 8,571 | 2,519,831 |
| `RegisterDepositKeyImage` | 6 | 23,057 | 3,100,088 | 5,933 | 2,682,555 |
| `RequestRedemption` | 4 | 18,089 | 1,925,347 | 6,008 | 2,682,523 |
| `JustifySpend` (a redemption and change) | 14 | 40,333 | 8,803,975 | 14,959 | 2,620,844 |
| `OpenJustification` | 6 | 25,544 | 123,702 | 3,072 | — |
| `ClaimSpendOutput` (the redemption's payment proof) | 4 | 25,346 | 2,866,720 | 3,701 | — |
| `ClaimSpendOutput` (the change's receiver proof) | 3 | 23,244 | 2,861,463 | 3,865 | — |
| `RegisterChangeKeyImage` | 5 | 26,321 | 3,098,940 | 4,532 | — |
| `SettleJustification` | 14 | 43,423 | 30,225 | 15,512 | — |

`PruneFork` costs about 85k cycles a block, nearly all of it loading the
block's branch record (its 12 KB difficulty window) to read where the branch
starts, so a call within the cap can prune about a hundred blocks.

So `RegisterVault` spends about 17k cycles on storage and 2.8M on curve
arithmetic (the reserve address's checks and its signature), where it spent
2.57M on storage before. A header no longer walks the light client: it loads
the main chain's difficulty window (one record, about 14 KB at most) and
writes it back. Each claimed record also costs the transaction one `Apply`
message to its actor, measured on the sequencer below.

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

`JustifySpend` with a redemption and change does not fit: each payment
proof costs 2.7M and the change's key image proof 3.1M, 8.8M in all. The same
justification therefore also goes over several messages, each under about
3.2M of cycles (accelerated):

1. `OpenJustification { vault, tx, inclusion }` (operator): checks the
   transaction is in the main chain with the market's confirmations and
   records a `PendingJustification` (its block, output count, fee and key
   images) under `(vault, tx hash)`.
2. `ClaimSpendOutput { vault, tx, output, used_for }` (operator), one per
   claimed output: the transaction again (checked against the hash), one
   payment or receiver proof made for `spend_message`, and what it pays
   (`SpendOutputUse::Redemption(id)`, `Handover(id)` or `Change`). The proven
   output is added to the record.
3. `RegisterChangeKeyImage { vault, tx_hash, index, key_image, proof }`
   (anyone; only the operator can make the proof), one per change output, as
   a deposit's key image is registered.
4. `SettleJustification { vault, tx_hash }` (operator): once every output
   is claimed (if the spend uses registered outputs) and every change key
   image registered, checks it all against the current state exactly as
   `JustifySpend` would and applies it; the block must still be on the main
   chain. `CancelJustification` drops a pending record to start again.

A justification in progress answers no report: a report's
`justification_period` runs as before, and only `SettleJustification`
within it closes the report. `JustifySpend` stays for spends that fit (a
single payment); it is refused while the same justification is pending.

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

The token and ATA guests, from `logos-blockchain/lez-programs` at
`73b901efa04129614f659b60445b2a787d6b6e6a` (`refactor/lez-v0.4.x`), built
locally (its `make build-programs` needs Docker):

```sh
cargo build --release -p token-methods -p ata-methods
```

Then, from here:

```sh
make smoke PAYER=7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain LEZ_PROGRAMS=<lez-programs checkout>
```

It deploys the three guests (about six minutes: one segment per 15 s block),
initializes from a synthetic checkpoint whose tip is the wall clock, submits
two headers, creates a collateral token and mints it to the payer through
the token program, creates market 1's zXMR token, opens the market (stake
in), proposes and executes an operator approval, sets a price, registers a
vault (collateral in), requests a deposit (bond in), cancels it once it lapses
(the bond out, to the operator), withdraws collateral (out), and checks the
records and token balances. Each message is dry-run first for its claims and
token accounts.
`PROGRAMS="- <token> <ata>"` reuses the token programs and deploys a fresh
zxmr: a program initializes once, so with its address the run stops at
`Initialize`.

`spel.toml` names the IDL and the binary for SPEL's `spel`; add the deployed
`address` to it. Only `spel generate-idl` (`make idl`) has been run against
this program so far. `zxmr-idl.json` is kept by hand to match `Message`
(SPEL is not installed here).
