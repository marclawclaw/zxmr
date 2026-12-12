# zxmr: the LEZ programs

Two LEZ v0.4.1 actor programs, built from one guest crate. Clients use SPEL
v0.8.1's `spel` CLI or LEZ's wallet; the programs do not depend on SPEL.

* **`zxmr`, the bridge** (`zxmr_core::Program`: the `Bridge` state machine).
  It holds markets, vaults, deposits and redemptions, and moves zXMR and
  collateral through LEZ's token programs.
* **`attestation`, a state attestation program**: a Monero light client
  (`zxmr_monero::attestation::Attestation`). The heaviest chain wins;
  anyone prunes forks deeper than its bound. Headers are either submitted
  by anyone, unchecked (a devnet's), or claimed by staked relayers and
  final unless shown false by a fraud proof on RandomX
  ([fraud proofs](../docs/fraud-proofs.md)), chosen at `Initialize`. Each
  market names one attestation program when it opens, for good; the bridge
  reads the chain from it and from no other. Deploy as many as there are
  configurations curators want; see
  [the market's attestation](../docs/curated-markets.md#the-markets-attestation)
  for what a curator checks.

> **Prototype.** It differs from the design in the main README:
>
> * **Proof of work: unchecked, or by fraud proofs with no watcher yet.** An
>   attestation initialized `PowMode::Unchecked` does **not check** proofs
>   of work: anyone can forge a chain heavier than Monero's, with blocks
>   holding whatever transactions they like, and mint zXMR against payments
>   that never happened in every market that names it. Linkage, median
>   timestamps and difficulty are still checked. The bridge accepts an
>   `Unchecked` attestation only because its guest is built with
>   `zxmr-core`'s `devnet` feature; without it, `OpenMarket` refuses one
>   (`UncheckedPow`). An attestation initialized `PowMode::FraudProof` takes
>   headers as claims of staked relayers, which anyone may dispute down to
>   one RandomX step ([below](#fraud-proofs-stakes-bonds-and-disputes)); it
>   is only as safe as its watchers, and the watcher that follows Monero and
>   challenges forged claims does not exist yet (stage 4 of
>   [fraud proofs](../docs/fraud-proofs.md#stages)).
> * **Token programs chosen at `Initialize`.** zXMR and collateral are tokens
>   of LEZ's token program, and users hold them through the ATA program
>   (`lez-programs` at `73b901e`, branch `refactor/lez-v0.4.x`). The admin
>   names both programs once, and the program trusts them.

## Layout

| Path | What |
| --- | --- |
| `attestation_types/` | The attestation program's message, `Checkpoint`, claims, PDAs and dry run (`zxmr_attestation_types`). `no_std` + `alloc`. |
| `zxmr_program_types/` | The bridge's message, the root, the state and its records, the dry run (bridge and attestation together), and the token calls of the bridge's effects (`tokens`); re-exports `zxmr_attestation_types` as `attestation`. No LEZ or risc0 dependency (`no_std` + `alloc`; `std` adds the dry run), so a client such as the Logos core module builds and dry-runs messages with it alone. Its `devnet` feature (`zxmr-core/devnet`) accepts `Unchecked` attestations, as the guest does: a client must enable it to dry-run against this guest. |
| `zxmr_program_core/` | `zxmr_program_types` re-exported, and `devnet`, a synthetic Monero chain, for host tools and tests. |
| `methods/guest/src/bin/zxmr.rs` | The bridge's guest: `lee_core::actor_entrypoint!` over `Message`. |
| `methods/guest/src/bin/attestation.rs` | The attestation program's guest, over `AttestationMessage`. |
| `methods/` | Builds both guests with `risc0_build` (locally, no Docker). |
| `smoke/` | Deploys both guests with the token and ATA programs to a sequencer and drives them end to end, dry-running each message for its claims and token accounts. |
| `examples/` (`zxmr_devnet`) | Encodes checkpoints, headers and instructions; derives the root accounts; decodes the roots. |
| `cycles/` | Times the Monero checks and each instruction, state handling included, in the RISC Zero executor. |
| `zxmr-idl.json`, `attestation-idl.json` | SPEL IDLs of `Message` and `AttestationMessage` (`make idl`). |

## Interface

### Accounts

A program is addressed by its **program account**: the header account
`spel deploy` (or the program loader) prints, not its ImageID. Each deploy is
a new program with its own state.

Each program keeps its state in many accounts, all public PDAs of the
program, as `SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ [0u8; 8] ‖ program ‖ seed)`:

* the **root** (`state_account`, `zxmr_devnet state-account <program>`),
  seed `"state"` zero-padded to 32 bytes. The bridge's holds the small
  `Root`: the bridge's next identifier and id, the admin and the token
  programs. The attestation's holds its `AttestationHead`: the light
  client's tip and how far down its height index reaches, its config and its
  stall history. Every message from a transaction goes to the actor
  `(root, program)`: it is the transaction's **root**, so `root_mention` is
  its index in the account list.
* each **record** (`record_account`), seed `SHA-256(key)`, holds one record:
  a market, a vault, a deposit, a registered output (the bridge's); a
  header, the main chain's difficulty window, an orphan marker (the
  attestation's). Its data is the record's borsh; an absent record has none.
  A record's *stored key* is its table's tag byte then the borsh of its key
  (tags in `zxmr_monero::chain::tags`, below `0x10`, for the attestation;
  `zxmr_core::tags` and `zxmr_program_types::tags` for the bridge).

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
again until it asks for nothing new (`zxmr_program_types::dry_run`,
`attestation::dry_run`, over `zxmr_monero::store::run_loading`); the records
the last run used are the claims. The transaction declares the root, each
claimed record's account (without authority, with
`PublicAccountEvidence::Pda { program, seed }`) and the caller.

### The attestation program

| Tag | Message | Fields |
| --- | --- | --- |
| 0 | `Initialize` | `checkpoint: Vec<u8>` (borsh of `Checkpoint`: entries, seeds, `max_fork_depth: u64`, `network`), `now: u64`, `pow: PowMode` |
| 1 | `Submit` | `now: u64`, `header: Vec<u8>`, `tx_root: [u8; 32]`, `tx_count: u64`, `claims: Vec<Claim>`: `Unchecked` only |
| 2 | `Prune` | `blocks: Vec<[u8; 32]>`, `claims: Vec<Claim>` |
| 3 | `Expect` | `root: Vec<u8>` (borsh of `AttestationHead`), `claims: Vec<Claim>`: check, change nothing |
| 4 | `Apply` | `key`, `expect`, `write`: from the root to a record only |
| 5 | `Check` | `key`, `value`: from the root to a record only, for `Expect` |
| 6 | `Stake` | `relayer`, `now`, `claims`: the config's stake in (relayer signs, and its native actor) |
| 7 | `Unstake` | `relayer`, `now`, `claims`: stop claiming (relayer signs) |
| 8 | `Withdraw` | `relayer`, `now`, `claims`: the stake out, after the delay with no claim pending (anyone) |
| 9 | `ClaimCache` | `claimant`, `now`, `work: CacheWork` (seed key, `CacheCommit`, steps), `programs: Vec<u8>`, `claims` (claimant signs) |
| 10 | `ClaimHeader` | `claimant`, `now`, `header`, `tx_root`, `tx_count`, `work: HeaderWork` (`r`, steps, cache claim, parent claim), `claims` (claimant signs) |
| 11 | `Challenge` | `challenger`, `now`, `claim`, `claims`: the bond in (challenger signs, and its native actor) |
| 12 | `Bisect` | `caller`, `now`, `dispute: (claim, challenger)`, `roots: Vec<[u8; 32]>`, `claims` (claimant signs) |
| 13 | `Choose` | `caller`, `now`, `dispute`, `index: u64`, `claims` (challenger signs) |
| 14 | `OneStep` | `caller`, `now`, `dispute`, `witness: Vec<u8>` (borsh of `zxmr_randomx::Witness`), `claims` (claimant signs) |
| 15 | `Concede` | `caller`, `now`, `dispute`, `claims` (the party giving up signs) |
| 16 | `Timeout` | `now`, `dispute`, `claims` (anyone) |
| 17 | `CloseDispute` | `dispute`, `claims`: on a claim closed meanwhile, the bond back (anyone) |
| 18 | `Finalize` | `now`, `claim`, `claims` (anyone) |
| 19 | `DropClaim` | `claim`, `claims`: a claim on a rejected one, or of a slashed relayer (anyone) |
| 20 | `ProveStep` | `caller`, `now`, `dispute`, `from: [u8; 32]`, `witness`, `programs: Option<(CacheCommit, Vec<u8>)>`, `claims`: to the mover's **private** actor under this program, which checks the step and sends the root `StepVerdict` ([private messages](../docs/gas.md)) |
| 21 | `StepVerdict` | `caller`, `now`, `dispute`, `verdict: StepVerdict` (`machine`, `from`, `to`, `cache`), `claims`: settles as `OneStep` would; the root takes it only from another actor of its own program; valid for `MAX_PROVING_SKEW` (1 hour) |

It has no admin and no setting anyone can change. `Initialize` (anyone,
once) fixes everything into the **config**
(`zxmr_monero::attestation::AttestationConfig`): the network, the checkpoint
(height, hash, cumulative difficulty), `max_fork_depth`, the retention
(21,600 blocks, about 30 days), the proof-of-work mode (with, for
`FraudProof`, the step machine's id, which must be RandomX's, the windows,
stake, burnt share, withdrawal delay, challenger bond and split) and the
clock's unit. The config's hash
(`AttestationConfig::hash`, keccak of a tag and its borsh) is what a market
names; `zxmr_devnet decode-attestation <hex>` prints it from the root. Deploy
it immutable (`immutable` in the program header) and publish its image id:
LEZ v0.4.1 gives programs no way to check either, so a curator checks them
in the program loader (see the curated-markets document).

A header (`Submit`) needs only about four records: the main window, the new
entry, the height index slot and a seed. A header timestamped more than two
hours after the message's `now` is refused (`TimestampTooLate`), and `now`
is bounded by the transaction's validity window as for the bridge (see
Time). Each header that advances the tip records, in the root's stall
history, the LEZ time it did so and any catch-up after a stall, which is
what the bridge's deadlines read. Forks may start up to `max_fork_depth`
blocks below the tip; a header on a deeper fork is refused (`ForkTooDeep`).
Anyone may then delete the fork's blocks with `Prune`: it claims each
block's entry and branch record, deletes both and writes a small marker
record (its hash and height) for good, skips a hash already gone, and
refuses (`NotPrunable`) a main-chain block or a fork still within the
bound. Main-chain blocks are never pruned this way, and evidence must be in
the main chain, so nothing a deposit or a justification needs can go; the
marker keeps a pruned block reading as orphaned.

### Fraud proofs: stakes, bonds and disputes

In `FraudProof` mode (`zxmr_monero::fraud`; the design is
[fraud proofs](../docs/fraud-proofs.md)), `Submit` is refused
(`WrongPowMode`). A relayer stakes, then claims the seed epoch's cache
(`ClaimCache`, with the 31 KB of superscalar programs, checked against the
commitment and stored in a record of their own) and headers
(`ClaimHeader`). A claim is final (`Finalize`) once its challenge window has
run with no dispute open: a header then joins the chain from the entry the
claim computed, without its checks run again (only that its parent is
still in the chain and within the fork bound: everything else the checks
depend on is fixed by the header's ancestry). Anyone may `Challenge` a
pending claim; the claimant `Bisect`s, the challenger `Choose`s a part,
until one step is left, which the claimant proves with `OneStep` (a loop end
reads the programs from the cache claim's record). A party that misses its
deadline loses (`Timeout`).

* **Native token.** Stakes and bonds are LEZ's native token, held in the
  native balance of the root PDA (the vault). `Stake` and `Challenge` pay in
  by a native `Transfer` from the party's own balance: the party marks its
  native actor `(party, 0…0)` as a signer and the root lends that grant
  (`with_grants`), as LEZ's `sequencer_stake` funds stakes
  (`lez/programs/sequencer_stake/src/main.rs`, `stake`). Payouts leave the
  vault by `custody_transfer` under the root's seed
  (`lee/state_machine/core/src/native_token.rs`); the transfer credits the
  payee asynchronously, so the transaction declares the payee's native actor
  (else it fails, `UnboundAsyncDestination`).
* **Slashing and burning.** A challenger who wins takes its bond back and
  the unburnt share of the claimant's whole stake; every pending claim of
  the slashed relayer can then only be dropped. The burnt share goes to the
  native balance of the program's PDA with seed `"burn"`. LEZ has no burn
  primitive: the program never sends anything under that seed and a PDA has
  no key, so those funds can never move, as `sequencer_stake` slashes to a
  sink nothing debits (`slash_sink_account_id`, `lez/programs/
  sequencer_stake/core/src/lib.rs`). The first transaction that burns
  declares the sink's native actor with `PublicAccountEvidence::Pda {
  program, seed: "burn" }`, as LEZ's slasher does for its sink.
* **Who signs.** The relayer, the challenger and the party to move sign as
  their actor under the program, as the bridge's callers do. `Withdraw`,
  `Timeout`, `CloseDispute`, `Finalize` and `DropClaim` are open to anyone.
* **Refusals are cheap.** A message the attestation refuses (a
  `zxmr_monero::Error`: a witness that does not open the agreed root, a move
  out of turn, a deadline) halts the guest with exit code `1 +` the error's
  index; LEZ fails the transaction and charges only the cycles that ran
  (`charged_cycles`, `lee/state_machine/src/validated_state_diff/mod.rs`),
  where a panic pays the whole gas limit. Malformed messages and claims
  still panic.
* **Time.** Deadlines and windows are on the message's `now`, which the
  transaction's validity window bounds: a mover may understate the time by
  up to `MAX_CLOCK_SKEW` (two minutes) and so answer up to two minutes
  late, and nobody can time a party out early. Windows should be far longer.

`zxmr_smoke fraud` runs all of it on a sequencer ([measured](#fraud-proof-messages)).

### How the bridge reads an attestation

A bridge instruction that needs the chain (a proof's block, confirmations,
the stall clock of a deadline) runs on a read-only copy of the market's
attestation: `Execute.attestation` carries its root and the records the run
reads (`AttestationClaims`), and the bridge loads them strictly as it loads
its own. After the run, the bridge's root sends one synchronous message,
`AttestationMessage::Expect { root, claims }`, to the actor
`(state_account(p), p)`, where `p` is the program the **stored market**
names (`ChainSource::program`), never one the message names. The
attestation's root checks it holds `root`, then sends each claimed record a
`Check { key, value }` with its seed, which also admits an absent record.
Anything false fails the whole transaction. An instruction that did not
consult the attestation ignores the field; a run that would read two
attestations is refused (`MixedAttestations`).

The client finds what to send with the same dry run: `dry_run(root,
attestation_head, fetch, f)` routes keys below `0x10` to the attestation and
returns `consulted` (the program read) and the attestation's claims. The
transaction declares the attestation program's root and claimed records
(no authority, no evidence) besides the bridge's accounts.

The market's attestation is fixed: there is no instruction to change it.
`OpenMarket` names it (`AttestationChoice { program, config, image_id,
exposure_cap }`) and checks that the config it reads has that hash, that its
network is the market's and that its proof-of-work mode is acceptable. The
market's domain, which every operator's and user's signed or proven message
commits to (`reserve_message`, `deposit_message`, `spend_message`,
`surplus_message`), is a hash of the bridge's id (set at `Initialize` to its
own account), the network, the market id and the attestation program and
config (`zxmr_core::market_domain`); clients read a market's `domain` from
its record or compute it. A deposit is refused when it would take the zXMR
backed by the market's attestation program, over all markets, past the
market's `exposure_cap` (`OverExposure`).

### Messages

The bridge's message is borsh of `zxmr_program_types::Message`, a `u8` tag
then the fields:

| Tag | Message | Fields |
| --- | --- | --- |
| 0 | `Initialize` | `admin: AccountId`, `tokens: TokenPrograms` (the token program's account, then the ATA program's) |
| 1 | `Execute` | `caller: AccountId`, `now: u64` (ms), `ix: Vec<u8>` (borsh of `zxmr_core::Instruction`), `claims: Vec<Claim>`, `attestation: Option<AttestationClaims>` |
| 2 | `CreateToken` | `market: u64`, `holding: AccountId`: create the market's zXMR token (see Tokens) |
| 3 | `Apply` | `key: Vec<u8>`, `expect: Option<Vec<u8>>`, `write: Write`: from the root to a record only |
| 4 | `ProveChecks` | `checks: Vec<CheckRequest>`, then `Execute`'s fields: to the caller's **private** actor under this program, which makes the payment and key image proof checks and sends the root `ExecuteChecked` ([private messages](../docs/gas.md)) |
| 5 | `ExecuteChecked` | `Execute`'s fields, then `checked: Checked`: runs the instruction with the checked results in place of the checks they name; the root takes it only from another actor of its own program; valid for `MAX_PROVING_SKEW` (1 hour) |

`AccountId` is 32 bytes, `Vec<u8>` a `u32` LE length then the bytes, a
`Claim` its `key: Vec<u8>` then `value: Option<Vec<u8>>`, an
`AttestationClaims` its `root: Vec<u8>` then `claims: Vec<Claim>`. So
`Execute` is

```text
0x01 ‖ caller (32) ‖ now (u64 LE) ‖ len(ix) (u32 LE) ‖ ix ‖ count (u32 LE) ‖ claims ‖ (0x00 | 0x01 ‖ attestation)
```

`Initialize` declares the root, with its PDA evidence, and writes it alone.

### Signers

The `caller` of the bridge's `Execute` and the `admin` of its `Initialize` must
sign the transaction, and their actor under this program,
`(caller, program)`, must be in the access list as a signer
(`Authority::Signer`): the guest checks that this actor is among the root
grants. The root and the records are listed without authority.

A transaction may deliver a message to a public account that does not exist
yet only if the account is *admitted*: it signed, the transaction carries
evidence for it (`PublicAccountEvidence::Pda { program, seed }`), or the
program sending the message granted a seed that derives it. The root PDA is
the one account that needs evidence, once, in `Initialize`, because it is the
root of that transaction and nothing can grant its seed (the same holds for
the attestation's root, at its `Initialize`). Every record is
admitted by the root's `Apply`, which grants the record's seed
(`with_pda_seeds`), so a message that creates records needs them declared but
carries no evidence. The token accounts the program creates (a market's zXMR
definition, its escrows, users' associated holdings) are admitted the same
way, by the seed of the program that creates them. The `lez_core` module,
which cannot attach evidence, can therefore send every message except
`Initialize`; the smoke client sends all of them this way (checked on a local
v0.4.1 sequencer). An attestation's records are admitted the same way, by
its root's `Apply` or `Check`.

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
uses milliseconds throughout (`Program::new(1000)`): market timelocks,
deadlines and Monero header timestamps (seconds × 1000). The attestation
program takes `now` the same way, in `Initialize` and `Submit`, and its
config records the unit; a market refuses an attestation whose unit is not
the bridge's.

### State

The bridge's root actor state is borsh of `Root`, the attestation's borsh of
`AttestationHead`; each record's is borsh of the record. Read one with the
sequencer's JSON-RPC `getAccount` (params `["<account, base58>"]`) or
`getAccountView` on the actor `(account, program)`; `zxmr_devnet decode
<hex>` and `decode-attestation <hex>` summarize the roots.

## Measured (LEZ v0.4.1, local standalone sequencer)

The bridge's guest is deployed as 18 program-loader segments of 96 KiB, the
attestation's as 14 (7 before it carried the RandomX step machine). Gas for
execution is RISC Zero cycles, summed over the transaction's messages, the
records' `Apply` messages included; a transaction may use at most 10,000,000
(`MAX_GAS_EXEC`). Storage gas is the transaction's bytes; a block takes at
most 1,000,000 (`MAX_GAS_STOR`), so a transaction is under 1 MB. LEZ v0.4.1
sets no limit on an account's size or on the accounts a transaction declares
besides those.

With the token programs and the attestation program (the smoke run,
`lez-programs` `73b901e`, one transaction per row; token calls are the
root's synchronous messages to the token and ATA programs, each with the
messages they send on; "attestation read" is the `Expect` to the attestation
program's root and a `Check` per record it read):

| Message | Records | Attestation read | Token calls | Message bytes | Exec gas | Bridge with the light client | Before the split |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| attestation `Initialize` (735-block checkpoint) | 5 | — | 0 | 47,110 | 1,395,350 | 1,382,167 | 2,898,423 |
| attestation `Submit` (a header) | 4 | — | 0 | 11,996 | 891,919 | 946,935 | 3,750,754 |
| bridge `Initialize` | 0 | — | 0 | 97 | 15,948 | (in the above) | — |
| `CreateToken` | 0 | — | 1 | 41 | 77,898 | 81,181 | — |
| `Execute` `OpenMarket` (stake in) | 1 | root | 2 | 696 | 284,887 | 250,348 | 3,265,682 |
| `Execute` `Propose` (`ApproveOperator`) | 1 | — | 0 | 609 | 110,901 | 111,014 | 3,422,957 |
| `Execute` `Execute` (the change) | 1 | — | 0 | 633 | 117,172 | 115,830 | 3,273,094 |
| `Execute` `SetPrice` | 1 | — | 0 | 626 | 111,486 | 111,950 | 3,269,231 |
| `Execute` `RegisterVault` (collateral in) | 4 | — | 2 | 885 | 3,178,904 | 3,190,194 | over 10,000,000: reverted |
| `Execute` `RequestDeposit` (bond in) | 5 | — | 2 | 979 | 522,783 | 468,382 | — |
| `Execute` `ProveDeposit` | 7 | root + 2 | 2 | 2,156 | 3,344,124 | — | — |
| `Execute` `RegisterDepositKeyImage` (zXMR minted, bond back) | 6 | — | 2 | 1,378 | 3,435,543 | — | — |
| `Execute` `CancelDeposit` (bond out) | 5 | root | 2 | 1,443 | 487,779 | 396,649 | — |
| `Execute` `WithdrawCollateral` (collateral out) | 2 | — | 2 | 917 | 282,830 | 272,379 | — |

`ProveDeposit` and `RegisterDepositKeyImage` are from the later build with
private proof checks (`eee7c1b`), sent publicly, as measured for
[docs/gas.md](../docs/gas.md) (3,649,408 and 3,641,060 before it). That
document also puts `RegisterVault` at 3.04M in that build. The other rows
are from the earlier run and were not measured again.

Reading the attestation costs little: `CancelDeposit` reads only the
attestation's root (its stall clock) and claims one more record (the
exposure), about 90k more than when the bridge held the chain; `ProveDeposit`
reads the root and two records (the block's entry and the height index
slot) and spends about 0.4M beyond its 2.9M of checks, on its records, the
read and two token calls. `RequestDeposit` claims the exposure record
(about 55k). A header costs what it did, now in its own program.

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
and two fees: six calls, roughly 0.35M on top of its 3.1M of checks),
`RedeemLiquidated` (a burn and two payments: five), the default claims
(`ClaimDepositDefault`, `ClaimRedemptionDefault`: up to two payments), and
the settling of a spend that paid handovers (two calls per handover bond). All stay well under the 10M cap except the one-message
`JustifySpend`, which already needs 8.8M with a redemption and change before
any token call: each handover bond it pays adds about 0.15M, so a few push it
over. Use the split form (`OpenJustification` ... `SettleJustification`).

"Before the split" is the single-state program, without accelerated curve
arithmetic for `RegisterVault`; "bridge with the light client" is the
per-record program with the token programs, before the light client moved
to its own program (its `Initialize` took the checkpoint, and headers went
through `Execute`).
A message with one record costs about 100k in all, so an `Apply` costs some
tens of thousands of cycles. A header carries the main chain's difficulty
window (about 12 KB here, at most 14 KB) twice, in its claim and its write, so
most of its gas goes to moving those bytes.

### Fraud-proof messages

`zxmr_smoke fraud` on the same sequencer (blocks every 3 s), an attestation
in `FraudProof` mode on a synthetic checkpoint (difficulty 1), RandomX's
real cache and hashes, a split of 16. The payer pays every fee, so the
parties' native balances move only by stakes, bonds and payouts. One
transaction per row; the fee at the floor is 8 × (exec gas + storage gas,
the transaction's bytes).

| Message | Message bytes | Exec gas | Fee at the floor |
| --- | ---: | ---: | ---: |
| `Initialize` (`FraudProof`, 735-block checkpoint) | 47,205 | 1,274,899 | 10.6M |
| `Stake` (stake in) | 83 | 57,461 | 0.47M |
| `ClaimCache` (31 KB of programs stored) | 31,118 | 1,252,045 | 10.3M |
| `ClaimHeader` | 12,503 | 976,987 | 7.9M |
| `ClaimHeader` on a pending parent | 13,034 | 1,020,706 | 8.3M |
| `Challenge` a header claim / a cache claim (bond in) | 912 / 403 | 249,418 / 140,858 | 2.0M / 1.1M |
| `Bisect` (15 roots) | 970 | 114,487 | 0.93M |
| `Choose` | 974 | 123,925 | 1.0M |
| `OneStep`, hash chunk, convicting (slash, payout, burn) | 32,755 | 2,488,294 | 20.2M |
| `OneStep`, fill chunk | 9,799 | 1,812,627 | 14.6M |
| `OneStep`, loop end (programs from the cache claim's record) | 40,703 | 2,118,119 | 17.3M |
| `OneStep`, Argon2d block | 5,558 | 526,461 | 4.3M |
| `OneStep` refused (witness not opening the root: exit code, not panic) | 5,558 | 134,096 | 1.1M |
| `Timeout` (bond out) | 933 | 121,330 | 0.98M |
| `CloseDispute` (bond back) | 290 | 87,122 | 0.70M |
| `DropClaim` (a slashed relayer's header claim) | 12,475 | 574,481 | 4.7M |
| `Finalize` a cache claim | 309 | 91,054 | 0.74M |
| `Finalize` a header claim (joins the chain) | 24,460 | 1,266,098 | 10.3M |
| `Unstake` / `Withdraw` (stake out) | 108 / 116 | 55,426 / 54,642 | 0.45M / 0.44M |

What the run shows:

* **The dispute.** L claimed a sibling of H's header with a forged `R`, its
  run true up to step 4,237,441 of 4,237,560 (a hash chunk). W1 bisected
  honestly, 6 rounds, and L's own witness of that step convicted it: W1 took
  its bond back and half of L's 1,000,000 stake, 500,000 went to the burn
  sink, L's child claim was dropped and W4's dispute closed with its bond
  back. Steered disputes on true steps (a fill chunk, a loop end, an Argon2d
  block) went to the claimant, and a challenger who never answered H's
  bisection lost its bond by `Timeout`. H's header became the tip by
  `Finalize`, and H withdrew its stake. The vault ended empty.
* **A refused witness pays what ran.** The bad witness cost 134k, not the
  gas limit: the guest exits with a code instead of panicking.
* **Record bytes travel in the message.** A record a message reads is a
  claim carrying its value, which the record's `Check` or `Apply` compares.
  So a loop end's `OneStep` still carries the 31 KB of programs, as a claim
  instead of in its 9.5 KB witness: storing them on chain checks them once,
  at `ClaimCache`, but saves neither bytes nor cycles on a loop end.
* **Finalizing moves windows, not checks.** `Finalize` of a header reruns
  none of the header's checks; most of its 1.27M is moving two difficulty
  windows (about 12 KB each): the pending block's, read and deleted, and the
  main chain's, read and written. A claim carries one.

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
records a dry run claimed into a strict partial state (for a bridge
instruction that reads the chain, the attestation's root and records too),
running it, and collecting the changed records and the new head. The
attestation's `Submit` and `Prune` run in its own program. Before the first
split, the whole state (118 to 129 KB) was decoded and re-encoded instead:

| Instruction | Records claimed (+ attestation's read) | Load | Execute | Write back | Before: decode + encode |
| --- | ---: | ---: | ---: | ---: | ---: |
| attestation `Submit` | 4 (11.9 KB) | 68,222 | 123,419 | 52,133 | 2,408,823 (execute 502,499) |
| attestation `Prune` (3 fork blocks) | 12 (36.1 KB) | 207,614 | 50,255 | 6,375 | — |
| `OpenMarket` | 1 | 9,964 | 21,927 | 2,990 | 2,412,526 |
| `SetPrice` | 1 | 13,074 | 2,464 | 5,102 | 2,418,742 |
| `RegisterVault` | 4 | 15,394 | 2,817,095 | 3,774 | 2,569,976 |
| `RequestDeposit` | 5 | 20,968 | 79,836 | 7,357 | 2,424,646 |
| `ProveDeposit` | 7 + 2 | 34,563 | 2,923,719 | 9,670 | 2,519,831 |
| `RegisterDepositKeyImage` | 6 | 25,998 | 3,101,038 | 5,433 | 2,682,555 |
| `RequestRedemption` | 5 | 21,691 | 1,926,962 | 6,768 | 2,682,523 |
| `JustifySpend` (a redemption and change) | 12 + 2 | 44,575 | 8,815,644 | 14,209 | 2,620,844 |
| `OpenJustification` | 4 + 2 | 29,823 | 124,123 | 2,194 | — |
| `ClaimSpendOutput` (the redemption's payment proof) | 4 | 24,707 | 2,857,635 | 2,823 | — |
| `ClaimSpendOutput` (the change's receiver proof) | 3 | 22,600 | 2,880,307 | 2,987 | — |
| `RegisterChangeKeyImage` | 5 | 25,667 | 3,098,985 | 3,654 | — |
| `SettleJustification` | 12 + 2 | 47,669 | 30,542 | 14,762 | — |

A bridge instruction that reads the chain loads the attestation's root and
about two records (the block's entry and the height index slot): some
thousands of cycles more than when the bridge held the chain. `OpenMarket`
now reads the attestation's config and records the exposure, about 20k
more; `RequestDeposit` claims the exposure record too. The read's other
cost, the `Expect` message and a `Check` per record in the attestation
program, is in the gas measured on the sequencer.

`Prune` costs about 85k cycles a block, nearly all of it loading the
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

### Cycles of the RandomX one-step check (`cycles/`)

`cd cycles && cargo run --release -p zxmr-cycles --bin randomx` runs a real
cache and a real hash through `zxmr_randomx::prover`, takes 897 witnesses
across them (every kind of step, every VM instruction type in every
rounding mode, `CBRANCH` taken and not) and times
`zxmr_randomx::verified_step` on each in a third guest, built with risc0's
SHA-256 (`sha2` patched to `risc0/RustCrypto-hashes`
`sha2-v0.10.9-risczero.0`), which the step machine's Merkle trees and state
roots use. The most per kind, against the 10,000,000-cycle cap and a
transaction's 1,000,000 bytes (`MAX_GAS_STOR`; see
[the design](../docs/fraud-proofs.md#measured)):

| Step | Cycles | Of the cap | Witness bytes |
| --- | ---: | ---: | ---: |
| Argon2d block 0 or 1 (from `H0`) | 441,441 | 4.4% | 1,757 |
| Argon2d block, pass 0 / passes 1-2 | 357,198 / 400,528 | 4.0% | 4,445 / 5,181 |
| SuperscalarHash program generation | 975,596 | 9.8% | 650 |
| `Hash512` of the input | 34,180 | 0.3% | 710 |
| Fill chunk (256 lines) | 1,648,456 | 16.5% | 9,310 |
| VM program generation | 191,372 | 1.9% | 3,194 |
| Loop start | 148,311 | 1.5% | 4,220 |
| VM instruction on registers (`FMUL_R`, `CBRANCH`, ...) | 95,117 | 1.0% | 3,194 |
| `FSQRT_R` | 106,228 | 1.1% | 3,194 |
| VM instruction with a memory operand / `FDIV_M` / `ISTORE` | 121,551 / 124,085 / 130,656 | 1.3% | 3,739 |
| Loop end (dataset item; the 31 KB of programs decoded from the cache claim's record) | 1,071,081 | 10.7% | 9,507 |
| `Hash512` between programs | 114,286 | 1.1% | 3,194 |
| Hash chunk (256 lines) | 1,737,376 | 17.4% | 20,062 |
| Finalize | 87,196 | 0.9% | 3,194 |
| A halted state | 3,014 | 0.0% | 65 |

Every step fits with room for the attestation's own work in the same
transaction (loading the dispute and its claim, the message, the bonds), so
the chunks stay at 256 lines. The attestation guest runs the step machine
with the same `sha2` patch, which changed both guests' image ids; what a
whole `OneStep` transaction costs is [measured](#fraud-proof-messages).

## Build and run

Needs the RISC Zero toolchain (`rzup`; r0vm 3.x) for the guest. No Docker.

```sh
make guest   # target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/{zxmr,attestation}.bin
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

It deploys the four guests immutable and reads back their image ids from
the program loader, initializes the attestation from a synthetic checkpoint
whose tip is the wall clock and submits headers to it, initializes the
bridge, creates a collateral token and mints it to the payer through the
token program, creates market 1's zXMR token, opens the market on the
attestation (stake in, an exposure cap of 100 XMR), proposes and executes an
operator approval, sets a price and registers a vault (collateral in). Then
a full deposit: it requests one (bond in), pays the reserve on the simulated
chain, submits the block holding the payment and one more, proves the
payment (`ProveDeposit`, reading the attestation) and registers the key
image (zXMR minted). A second deposit lapses: once the attestation's clock
allows, it is cancelled (the bond out, to the operator), and collateral is
withdrawn (out). It checks the records and token balances on the way. Each
message is dry-run first for its claims, its attestation claims and token
accounts.
The fraud-proof run needs only the attestation guest:

```sh
cargo run --release -p zxmr-smoke -- fraud $ATTESTATION <payer> [<attestation>]
```

It deploys an attestation (or reuses one it initialized before), funds six
new accounts from the payer, and plays the stakes, claims and disputes of
[the table above](#fraud-proof-messages), checking every settlement and
printing the balances and gas. It takes about 15 minutes with 3-second
blocks (`block_create_timeout` in the sequencer home's config), most of it
deploying and waiting out the challenge window (4 minutes) and a response
window (2 minutes).

Private transactions ([docs/gas.md](../docs/gas.md)) need a private
account of the wallet with native balance (`wallet account new private`,
then `wallet auth-transfer send` from the payer to it, a shielding
transfer). Each proof takes about 10 GB of RAM and 15 to 26 minutes on a
laptop CPU:

```sh
cargo run --release -p zxmr-smoke -- private-step $ATTESTATION <payer> <private account> [<attestation>]
ZXMR_PRIVATE=<private account> make smoke PAYER=... LEZ_PROGRAMS=...
```

`private-step` deploys an attestation, has a relayer claim a forged header
and two challengers bisect it to a loop end and to the convicting hash
chunk; the claimant answers each with `ProveStep` from its private actor.
With `ZXMR_PRIVATE`, the main run sends `ProveDeposit` and
`RegisterDepositKeyImage` as `ProveChecks` from that account's private
actor. Both print the private transactions' gas, bytes, fee and proving
time.

`PROGRAMS="- - <token> <ata>"` reuses the token programs and deploys fresh
zxmr and attestation programs: a program initializes once, so with their
addresses the run stops at `Initialize`.

`zxmr_smoke setup <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer>
<checkpoint hex> [<token> <ata>]` does only what `zxmr_module` cannot send:
it deploys the programs, initializes the attestation from a given checkpoint
(borsh, as the module's `checkpoint` gives it) and the bridge, and creates
market 1's zXMR token; it prints the addresses and market 1's `OpenMarket`
as `setup: {json}`. `module/e2e/logosctl.sh` drives the rest through the
module.

`spel.toml` names the IDLs and the binaries for SPEL's `spel`; add the
deployed `address`es to it. Only `spel generate-idl` (`make idl`) has been
run against these programs so far. `zxmr-idl.json` and
`attestation-idl.json` are kept by hand to match `Message` and
`AttestationMessage` (SPEL is not installed here).
