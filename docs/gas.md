# Gas: which zXMR messages to send privately

LEZ runs a transaction in one of two ways. A **public** transaction is
executed by the sequencer, which meters every cycle. A
**privacy-preserving** ("private") transaction is executed and proven by
whoever sends it; the sequencer checks a succinct proof and runs only the
public part the proof hands it. A zXMR message whose cost is mostly checking
(curve arithmetic, a RandomX step) can move that checking into the proof.
This document measures when that pays, says how to do it soundly, and
recommends public or private for each message.

Everything here is measured on a local LEZ v0.4.1 sequencer (blocks every
3 s) with zXMR's programs and `zxmr_smoke`, unless marked as an estimate.
The fee model is the same on LEZ `dev` as at v0.4.1.

## How LEZ charges

From `lez/programs/fee/core/src/market.rs`, `lez/chain_state/src/apply.rs`
(`settle_private_transaction`) and `lez/chain_state/src/classify.rs`:

* **Public:** exec gas (RISC Zero cycles, all messages of the
  transaction) × the exec base fee, plus storage gas (the transaction's
  borsh bytes) × the storage base fee, plus a tip.
* **Private:** exec gas is a flat `PRIVATE_VERIFY_GAS` = **409,764** for
  verifying the proof, plus the cycles of the public part the sequencer
  runs at settlement (messages the private part sends to public actors).
  Storage gas is the transaction's bytes with the proof always counted at
  `PROOF_BYTES` = **223,047** bytes, whatever it proves. Paying the fee
  from a private account inside the proof, or by a public signer, is
  priced the same.
* **Base fees:** floors of 8; each moves by at most an eighth per block
  toward 5,000,000 cycles and 500,000 bytes per block. A block holds at most
  10,000,000 cycles (`MAX_GAS_EXEC`, also the per-transaction cap) and
  1,000,000 bytes (`MAX_GAS_STOR`).
* At most 8 private actions per transaction (`MAX_PRIVATE_ACTIONS`); a
  private refund under 1,000,000 is kept as tip (`MIN_PRIVATE_REFUND`).

So a private transaction starts at about **409,764 cycles and 236,000
bytes** before it does anything: a private native transfer (shielding)
measured 409,764 cycles and 235,694 bytes (223,047 proof + 12,647 of
commitments, ciphertexts and nullifiers), **5.16M** fee units at the floor,
where a public transfer costs about 7,000.

## The break-even rule

Let a message's public form use `C` cycles and `B` bytes. Sent privately,
the sequencer still runs the public part (`C_pub` cycles, the root's state
change and payouts) and still stores what it publishes (`B_pub` bytes: the
public part's message, the accounts' new states, the private outputs). With
exec base fee `e` and storage base fee `s`:

```
private is cheaper  iff  (C − C_pub)·e + (B − B_pub)·s  >  409,764·e + 223,047·s + B_note·s
```

`B_note` is the private transaction's own bytes besides the proof (about
12.6 KB in the smallest one). At equal base fees (both at the floor, or both
congested alike) this is: **the message must move more than about 0.65M of
cycles plus bytes off chain**. Cycles the proof absorbs count one for one
with bytes it keeps off chain.

When the fees differ the rule tilts:

* **Storage congested** (`s` ≫ `e`): the proof's fixed 223 KB dominates.
  At `s = 4e` the overhead is about 1.4M cycles' worth; a message must move
  that much more. Private transactions are the main thing that congests
  storage: four of them fill a block's 1 MB, two of them reach the 500 KB
  target, so a stream of private transactions raises the storage fee by
  itself.
* **Exec congested** (`e` ≫ `s`): the proof's bytes are nearly free and
  every cycle moved saves; anything above 0.41M cycles moved pays.

## Measured

Machine: AMD Ryzen 9 7940HS (8 cores, 16 threads), 60 GB of RAM, of which
about 12 GB was free, on a shared host (load average 10 to 40 during the
runs, so the times are upper bounds). Proving is RISC Zero 3.1.0's `r0vm`
on the CPU, as LEZ's wallet library runs it; peak memory is the resident
set of the wallet process and its `r0vm` children, sampled every second.

Fees are in fee units at the floor (both base fees 8): `8 × (exec gas +
storage gas)`. The public one-step rows are `program/README.md`'s
measurements; the public deposit rows are the same build as the private
ones, sent publicly (`program/README.md`'s table now carries them; before
this build it had `ProveDeposit` at 3.65M).

| Message | Sent as | Exec gas | Storage gas (bytes) | Fee at the floor | Saved | Proving |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Shielding transfer (the smallest private transaction) | private | 409,764 | 235,694 | 5.16M | — | about 5 min |
| `OneStep`, loop end (claimant wins; 31 KB of programs) | public | 2,118,119 | 41,700 | 17.3M | | — |
| | **private** (`ProveStep` → `StepVerdict`) | 556,111 | 239,089 | **6.36M** | **63%** | 890 s |
| `OneStep`, hash chunk convicting (slash, payout, burn) | public | 2,488,294 | 34,100 | 20.2M | | — |
| | **private** | 1,048,132 | 251,353 | **10.40M** | **49%** | 967 s |
| `ProveDeposit` (reads the attestation; 2 token calls) | public | 3,344,124 | 3,587 | 26.8M | | — |
| | **private** (`ProveChecks` → `ExecuteChecked`, a payment check) | 992,047 | 241,312 | **9.87M** | **63%** | 1,546 s |
| `RegisterDepositKeyImage` (zXMR minted; 2 token calls) | public | 3,435,543 | 2,468 | 27.5M | | — |
| | **private** (a key image check) | 747,724 | 239,951 | **7.90M** | **71%** | 1,245 s |

What the private rows are made of:

* **Exec gas** is 409,764 for the proof plus the public part: 582,283
  cycles for `ProveDeposit`'s (its records, the attestation read, the
  mint's two token calls; the 2.7M-cycle payment proof is in the proof),
  337,960 for `RegisterDepositKeyImage`'s (the 3.07M-cycle key image proof
  in the proof), 146,347
  cycles for the loop end's verdict (the dispute resolved, the claimant's
  bond back), 638,368 for the hash chunk's (the stake slashed, a payout, a
  burn, the claim and its 12 KB record rejected). The step itself, 1.07M
  cycles for a loop end with the programs decoded and 1.74M for a hash
  chunk, is in the proof.
* **Storage gas** is the 223,047-byte proof plus the rest: 16,042 bytes for
  the loop end, 28,306 for the hash chunk, whose verdict message carries the
  claim records (the header claim's 12 KB among them) the root checks. The
  witness (9.3 KB and 20 KB) and, for the loop end, the 31 KB of programs
  never reach the chain: the root message goes to the private actor.
* **Proving** took 15 to 26 minutes per transaction (wall clock in the
  wallet library: simulating, proving every program the transaction runs,
  and composing) with `r0vm` peaking at **9.4 GB** resident (10.1 GB with
  the wallet process). The host was shared (load average 20 to 30 for the
  one-steps, about 40 for the deposit); the
  shielding transfer alone took about 5 minutes at 9.4 GB, so the floor of
  any private transaction here is minutes and about 10 GB of RAM. A GPU
  prover would cut the time; nothing here measured one.

The runs: `zxmr_smoke private-step` (L claims a forged header, two
challengers bisect it to a loop end and to the convicting hash chunk, and L,
the claimant, answers each privately: it wins the first and is slashed by
its own verdict in the second), and the main smoke run with
`ZXMR_PRIVATE` set (the deposit's two proofs sent privately, the zXMR
minted), both at zXMR 912de61. The attestation program and its private-step
run have since moved to [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation)
(`attestation_smoke private-step`), unchanged but for the config hash's
domain tag.

### Native-token collateral

A market's collateral may be LEZ's native token instead of a token
(`program/README.md`, Tokens). Measured in one `zxmr_smoke` run on a local
LEZ v0.4.1 sequencer, the same messages in a token market and a native one
(public, exec gas; fee at the floor is `8 × (exec + storage)`):

| Message | Token | Native | Native − token |
| --- | ---: | ---: | ---: |
| `OpenMarket` (stake in) | 225,454 | 133,894 | −91,560 |
| `RegisterVault` (collateral in) | 3,048,593 | 2,971,880 | −76,713 |
| `RequestDeposit` (bond in) | 357,692 | 296,743 | −60,949 |
| `ProveDeposit` (bond back) | 3,347,695 | 3,290,888 | −56,807 |
| `RegisterDepositKeyImage` (zXMR minted) | 3,437,091 | 3,433,364 | −3,727 |
| `CancelDeposit` (bond out) | 320,368 | 256,823 | −63,545 |
| `WithdrawCollateral` (collateral out) | 199,771 | 135,754 | −64,017 |

A native lock or payout is one or two native transfers where a token's is
an `InitializeHolding` or ATA `Create` and a transfer through the ATA: 55k
to 90k fewer cycles, and fewer bytes (no holdings). The heavy messages are
the Monero proofs either way, so the recommendations below hold for both;
a native market's small messages are cheaper still to send publicly.

## The design: check privately, settle publicly

A heavy check is a pure function of its inputs: whether a witness moves
the RandomX step machine from one root to another, whether a payment
proof shows an output paying an address. The pattern:

1. The caller sends a message to **its own private actor under the zXMR
   program** (the attestation program for a step, the bridge for proof
   checks). The private handler makes the check and, if it passes, sends
   the program's **root** (public) a message carrying the **result**, not
   the evidence, lending the caller's grant.
2. The root accepts a result **only from an actor of its own program that is
   not the root** (`from.program_account_id == self && from != root`), never
   from the transaction's author (`from` is `None` for the author's
   message). LEZ checks every program-image claim in a private
   transaction's proof against live state (a disclosed claim's image must be
   the program account's image), so a message from an actor of program `P`
   was sent by `P`'s code: only code that made the check sends the result.
   Another deployment of the same image has a different program account and
   is refused.
3. The root then does everything that depends on **live state** itself:
   the caller signed (its grant, lent by the private handler, comes from
   the transaction's public signer); the dispute, claim and stake records
   are the claimed ones (every record is a claim the record's `Apply`
   checks); the result applies to what is on chain now.

Two prototypes, both integrated in the programs (not throwaway):

* **Private one-step** (attestation, tags 20 and 21). `ProveStep {caller,
  now, dispute, from, witness, programs, claims}` to the claimant's private
  actor runs `StepVerdict::check` (the RandomX step, and for a loop end the
  programs against the cache claim's commitment) and sends the root
  `StepVerdict {caller, now, dispute, verdict, claims}` with
  `verdict = {machine, from, to, cache}`. The root's
  `Attestation::one_step_verdict` refuses a verdict whose `machine` is not
  the claim's, whose `from` is not the dispute's current lower root
  (`StaleStep`), whose `cache` is not the cache claim's commitment, or that
  is not the mover's turn or past the deadline, and otherwise resolves the
  dispute exactly as `OneStep` would with `to`.
* **Private proof checks** (bridge, tags 4 and 5). `ProveChecks {checks,
  caller, now, ix, claims, attestation}` to the caller's private actor
  under the bridge makes the requested checks (`zxmr_core::Checked::check`:
  payment proofs and key image proofs) and sends the root `ExecuteChecked`
  with the same fields and the results. The root runs the instruction
  (`Program::execute_checked`) with the results standing in for the checks
  they name, and only those: a `CheckedPayment` binds the transaction's
  hash, the output proof, the address and the message; a `CheckedKeyImage`
  binds the one-time key and the key image. The bridge checks everything
  else itself: the transaction's inclusion and confirmations, the address
  being the vault's, the message being this deposit's, the key image being
  free. Any instruction may use it; a result it does not ask for is ignored.

### Pitfalls, and what the public side must still check

* **Who may send.** Only an actor of the program's own image under the
  program's own account, never the author's message and never the root
  itself (the root sending itself a verdict would skip the check). Lending
  on the grants it came with (`with_grants`) is what lets the root check
  `signer(caller)`: the private handler cannot lend a grant it was not
  given, and the private root's grants are the public signers'.
* **Bind the result to its inputs.** A verdict names the machine, the root
  it starts from and the cache commitment; a payment result names the
  transaction hash, the address, the message. The root compares each with
  live state. A result that bound less (say only "a payment of 1 XMR was
  proven") could be replayed against another deposit.
* **Staleness.** A private transaction carries the records it reads as
  claims, fixed when it is built, and is proven over minutes. Any change
  to them in between fails it at settlement: the claim records' `Apply`
  sees a different value. For a one-step that includes the claim record,
  whose count of open disputes changes when any other dispute on the same
  claim opens or closes, and the vault's balance. An adversary can make
  the prover start again by opening another dispute on the same claim (it
  costs them a challenge and a bond). For a deposit, the vault record
  changes with every other deposit on the vault.
* **The attestation read goes stale: the single-phase private
  `ProveDeposit` is not usable as is.** A bridge instruction that reads the
  chain (`ProveDeposit`, `JustifySpend`, `OpenJustification`) carries the
  attestation's root bytes and the records it read, and the attestation's
  `Expect` refuses unless the live root equals them byte for byte
  (logos-monero-attestation's
  [`attestation.rs`](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.1.0/program/methods/guest/src/bin/attestation.rs), `M::Expect`). The root
  (`AttestationHead`) holds the tip and the stall history, so it changes
  each time a header joins the main chain: about every 2 minutes on a live
  chain (each `Submit` in `Unchecked` mode, each `Finalize` under fraud
  proofs). Proving took 26 minutes here, so on a live chain a private
  `ProveDeposit` would nearly always fail at settlement, and be charged. It
  passed in the measurement only because no relayer was running. A public
  `Execute` has the same exact read but lands within seconds of its dry
  run. The instructions that do not read the chain
  (`RegisterDepositKeyImage`, `ClaimSpendOutput`, `RegisterChangeKeyImage`)
  are exposed only to their bridge records changing; the one-step is not
  exposed to this at all, as the attestation reads its own root live.

  Two fixes:

  1. **Two phases (recommended).** The private transaction only checks and
     stores the result as an immutable fact record under the bridge (keyed
     by the hash of what it binds: transaction hash, output proof, address,
     message, or one-time key and key image), touching no live state. The
     public `ProveDeposit` then names the fact instead of the proof, lands
     in seconds, and reads the attestation and the bridge records as it
     does now. This fixes the bridge records' staleness too, which a
     monotone read alone would not. Estimated at the floor: about 6M for
     the fact (the proof's 409,764 cycles and about 240 KB, one record
     written) plus about 5.5M for the public `ProveDeposit` without its
     2.7M-cycle check, about 11.5M against 26.8M public: still less than
     half.
  2. **A monotone attestation read.** `ExpectAtLeast { config,
     min_tip_height, main: [(height, hash)], records }`: valid while the
     live tip is at least `min_tip_height` and each named block is still on
     the main chain at its height (a reorg below it fails it), instead of
     an exact root. Confirmations only grow with the tip, so an inclusion
     read stays true. It cannot serve a read of the clock or the stall
     history, which deadlines use, and it leaves the bridge records' own
     staleness, so on its own it makes the single-phase private path work
     only on quiet vaults.

  Neither is built; the prototype is single-phase.
* **Time.** `now` is fixed before proving; the root accepts the run in
  `[now, now + MAX_PROVING_SKEW)` (one hour) instead of `MAX_CLOCK_SKEW`.
  Deadlines are checked against that `now`, so a mover could prove at the
  last moment with an old `now` and land after the deadline: the window
  must not be longer than the response window allows, and a response
  window must leave room for proving (minutes). So a private move can land
  up to an hour after its deadline, racing a `Timeout`, which wins if it
  lands first. The two-phase form has no such extension: its public message
  keeps `MAX_CLOCK_SKEW`.
* **Replay.** A verdict for root `r` applies only while the dispute's
  lower root is `r` and the dispute exists; resolving removes it. A
  checked payment is consumed by the deposit's state change (a deposit is
  proven once). Single-phase results are not stored, so nothing outlives
  the transaction; a two-phase fact is a pure statement ("this witness
  moves `from` to `to`", "this output pays that address"), true forever, so
  reusing it is harmless: what consumes it checks the live state.
* **Failure costs.** If the public part fails at settlement (stale claims,
  a refused verdict) the whole transaction fails and its fee is charged:
  the prover pays 5M+ for nothing.

**Recommended for production: two phases.** Instead of carrying the live
records, the private transaction writes a pure **fact** record under the
program (`(machine, from, to, cache)` for a step; the checked result for a
proof), keyed by its hash, and touches no other state. A later cheap public
message consumes it (`OneStep` naming the fact instead of the witness). The
private part then depends on nothing that changes, so it cannot go stale
or be griefed into proving again, and it can be proven by anyone (a
challenger can prove the fact that convicts). The proving still has to fit
in the response window, since the step is known only when the last choice
lands, but the public message that uses the fact is about 1 KB and lands in
seconds. It costs
one more public transaction (about 0.1M to 0.2M cycles) and a record. The
prototypes are single-phase, which measures the proof's cost with nothing
else; the two-phase form proves the same check and adds the public
transaction and the record write.

### Privacy side effects

The result is applied to a named account, so what it does is public even when
that account is private: [private accounts](private-accounts.md) says what
that hides. What a private message
hides is its evidence (the witness, the payment proof), and nothing in
zXMR needs that hidden. The fee is paid from a private account, which must
be funded by shielding first (a 5M-unit private transaction itself); a
public signer can pay instead, at the same price. The private actor's note
links the caller's private account to the zXMR program in the commitment
tree only as an opaque commitment.

## Recommendations

"Private" means: send it privately when you can prove (a machine with
about 10 GB of free RAM and minutes to spare) and the storage base fee is
not far above the exec base fee. "Public" means the private form would cost
more, or the message's bytes must be published anyway. Public fees are at
the floor from `program/README.md`; private ones are measured where marked,
otherwise estimated as 409,764 cycles + the public part's cycles (the
message less its checks) and about 236 KB + the public part's bytes.

### Attestation (fraud proofs)

| Message | Public: exec gas / bytes / fee | Private (fee) | Recommend | Why |
| --- | --- | --- | --- | --- |
| `Stake`, `Unstake`, `Withdraw` | 0.06M / ~1 KB / 0.45M | ~5.6M (est.) | public | nothing to move |
| `ClaimCache` | 1.25M / 32 KB / 10.3M | ~10M+ (est.) | public | its 31 KB of programs must be stored; its cycles are mostly moving them |
| `ClaimHeader` | 0.98M / 13.8 KB / 7.9M | ~8M+ (est.) | public | the header and its difficulty window must be stored; no proof-of-work check to move |
| `Challenge` | 0.25M / 2.2 KB / 2.0M | ~5.7M (est.) | public | small |
| `Bisect`, `Choose` | 0.11M / 1.8 KB / 0.9M to 1.0M | ~5.6M (est.) | public | small, and a mover has a response window to land in |
| `Timeout`, `CloseDispute`, `Concede` | ~0.1M / ~1 KB / 0.7M to 1.0M | ~5.6M (est.) | public | small |
| `Finalize` a header (a cache) | 1.27M / 25 KB / 10.3M (0.09M / 0.74M) | ~10M (est.) | public | moves records that must stay public; no check to move |
| `DropClaim` | 0.57M / 12.5 KB / 4.7M | ~9M (est.) | public | moves records |
| `OneStep`, hash chunk | 2.49M / 34 KB / 20.2M | **10.4M (measured, single-phase)** | **private** (two-phase for production) | 1.74M-cycle step and 20 KB witness moved; single-phase works but a new dispute on the same claim makes it stale |
| `OneStep`, loop end | 2.12M / 41.7 KB / 17.3M | **6.4M (measured)** | **private** | 1.07M-cycle step and 31 KB of programs moved |
| `OneStep`, fill chunk | 1.81M / 10.8 KB / 14.6M | ~6.4M (est.) | **private** | 1.65M-cycle step moved |
| `OneStep`, SuperscalarHash program generation | ~1.2M / ~2 KB / ~9.6M (est.) | ~6.4M (est.) | private, marginally | 0.98M cycles moved; public is cheaper once storage costs 2.7 times exec |
| `OneStep`, Argon2d block | 0.53M / 6.5 KB / 4.3M | ~6.4M (est.) | public | 0.44M cycles moved is under the 0.65M overhead |
| `OneStep`, any other VM step | 0.2M to 0.4M (est.) | ~6.4M (est.) | public | steps of 0.1M to 0.2M cycles |
| `ProveStep` / `StepVerdict` | — | — | — | the private form of `OneStep` |

### Bridge

| Message | Public: exec gas / fee | Private (fee) | Recommend | Why |
| --- | --- | --- | --- | --- |
| `OpenMarket`, `Propose`, `Execute`, `RequestDeposit`, `CancelDeposit`, `WithdrawCollateral`, `CreateToken` | 0.08M to 0.52M / 0.6M to 4.2M | ~6M+ (est.) | public | no heavy check |
| `RegisterVault` | 3.04M / 24.3M | ~9M (est.) | private (not built) | address decode 1.9M and reserve signature 0.85M; needs a `CheckRequest` for both |
| `ProveDeposit` | 3.34M / 26.8M | **9.87M (measured, single-phase)**; ~11.5M two-phase (est.) | **private, two-phase** | 2.7M of payment proof moved. The single-phase form measured here goes stale on a live chain (it reads the attestation's root exactly; see the pitfalls) |
| `RegisterDepositKeyImage` | 3.44M / 27.5M | **7.90M (measured)** | **private** | 3.07M of key image proof moved; no chain read, so single-phase works while the vault's records hold still; two-phase otherwise |
| `RequestRedemption` | ~2.4M (est.) / ~19M | ~8M (est.) | private (not built) | the user's address decode, 1.9M; needs a `CheckRequest` for it |
| `OpenJustification`, `SettleJustification`, `CancelJustification` | ~0.2M to 0.6M (est.) | ~6M (est.) | public | no heavy check |
| `ClaimSpendOutput` (payment or receiver proof) | ~3.3M (est.) / ~26M | ~9M (est.) | **private** | 2.7M of proof moved; `ProveChecks` with a `Payment` check works now on a quiet vault (no chain read; its bridge records can still go stale), two-phase for production |
| `RegisterChangeKeyImage` | ~3.6M (est.) / ~29M | ~9M (est.) | **private** | 3.07M of proof moved; `ProveChecks` with a `KeyImage` check, as `ClaimSpendOutput` |
| `JustifySpend`, one message, a redemption and change | 8.8M of execution, over the 10M cap with a few handover bonds | ~15M single-phase, ~18M two-phase (est.) | **private, two-phase**, in place of the split | its 8.5M of proofs moved; one fact transaction and one public `JustifySpend` instead of `OpenJustification` + `ClaimSpendOutput` × 2 + `RegisterChangeKeyImage` + `SettleJustification` (about 11M cycles, ~90M at the floor). It reads the chain, so the single-phase form goes stale like `ProveDeposit` |
| Default claims, `RedeemLiquidated`, reports, liquidation | small to ~0.6M | ~6M+ (est.) | public | no heavy check |
| Attestation `Submit` (`Unchecked` mode), `Prune` | 0.89M / 12 KB; ~85k per block pruned | — | public | the header's bytes must be stored |

`ProveChecks` covers every instruction whose heavy part is a payment proof,
a receiver proof or a key image proof (`ProveDeposit`,
`RegisterDepositKeyImage`, `ClaimSpendOutput`, `RegisterChangeKeyImage`,
`JustifySpend`): the bridge consults the checked results wherever it would
check such a proof. Address checks (`RegisterVault`, `RequestRedemption`)
and reserve signatures would need two more kinds of `CheckRequest`.

### The rule of thumb

* A message is worth sending privately when it spends **more than about
  0.65M cycles on a pure check** (or carries that many bytes of evidence
  only the check reads), at equal base fees. In zXMR that is every Monero
  proof (2.7M to 3.1M each) and the big RandomX steps (the chunks, the loop
  end), and nothing else. A message that also reads state others change
  (the attestation's tip, a vault) must take the two-phase form.
* Keep public everything whose bytes must be stored anyway (claims,
  headers, programs, finalization) and every small move of a dispute.
* Fall back to public when the storage base fee is several times the exec
  base fee (above about 6.6 times for a one-step, 8 for a loop end, 10
  to 11 for a Monero proof), when no prover is at hand, or when the message must land
  within minutes (a response window close to its end).

## Effect on fraud-proof economics

logos-monero-attestation's [fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.1.0/docs/fraud-proofs.md#economics) sizes the challenger
bond to repay a griefed claimant's defence: 6 bisections (about 5.5M at the
floor) and a one-step of up to 20.2M, about 26M. With the one-step sent
privately the defence is about 16M (10.4M for the costliest step,
measured), so the bond can be about 3.2G instead of 5.2G at a fee ceiling
of 100 times the floor. Both forms' costs grow with either base fee, so the
worst case for the cheaper of the two is both fees at the ceiling, where
the private form wins. Taking it assumes claimants can prove, the
two-phase form (so a griefer cannot force a second proof) and a response
window with room for proving. The relayer stake does not change: it repays
the challenger, who never sends a one-step.
