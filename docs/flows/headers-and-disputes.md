# Headers and disputes: how LEZ learns Monero's chain

Back to the [overview](../protocol.md).

Everything the bridge knows about Monero comes from the market's
**attestation**, a LEZ program that is a light client of Monero's chain. It is
a separate program, from
[logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation),
which also has the full design in
[its fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.3.1/docs/fraud-proofs.md).
This page says what it does and what the bridge relies on.

## What it checks on every header

* the header links to a known parent;
* its timestamp is at least the median of the previous 60 blocks;
* its difficulty is the one the difficulty rule gives from the previous 735
  blocks, and the cumulative work is the parent's plus that;
* the root of its transactions.

What is left is the **proof of work**, the header's RandomX hash. LEZ cannot
run RandomX (about a billion cycles per header, a hundred times a program's
cap). So the attestation has two modes, fixed when it is initialised, covered
by the config hash that a market names:

| Mode | How the proof of work is handled | Use |
|---|---|---|
| **Unchecked** | Not checked. Anyone submits headers (`Submit`). | A devnet only. Anyone can forge a chain, so nothing of value may rest on it. The bridge accepts it only when built with its `devnet` feature. |
| **Fraud proof** | Optimistic: a relayer **claims** the RandomX result on a stake. The claim is accepted if nobody shows it false in a challenge window. | The real mode. |

## Relaying: claims, the challenge window, finality

A **relayer** is any account that deposits the config's stake (in LEZ's native
token). It then claims headers in batches, and the seed's cache first (every
2048 blocks a new RandomX cache is needed, claimed once by any relayer).

```mermaid
sequenceDiagram
    autonumber
    actor R as Relayer
    participant A as Attestation
    actor W as Watcher
    participant B as Bridge
    R->>A: Stake
    R->>A: ClaimCache for the seed, if none is final yet
    R->>A: ClaimHeader or ClaimHeaders with the header and its RandomX result
    Note over A: Checks everything but the proof of work.<br/>The claim is pending.
    W->>W: Recompute RandomX against a Monero node
    Note over W: Equal: nothing to do. Different: the header is false.
    Note over A: The challenge window runs, paused while a dispute is open
    R->>A: Finalize or FinalizeAll, once the window has passed undisputed
    Note over A: The header is final and joins the chain
    B->>A: Reads only final headers (Expect)
```

```mermaid
stateDiagram-v2
    [*] --> Pending: ClaimHeader, on a stake
    Pending --> Final: the challenge window passes with no dispute open
    Pending --> Disputed: Challenge with a bond
    Disputed --> Pending: the claimant wins, the window resumes
    Disputed --> Rejected: the challenger wins, the stake is slashed
    Pending --> Stale: its branch fell past the fork bound before it was final
    Rejected --> [*]: claims built on it are dropped
    Stale --> [*]: nothing slashed
    Final --> [*]: usable as evidence
```

Things to know:

* **The chain the bridge sees holds only final headers.** Its tip, its
  confirmations and its idea of which blocks are orphaned are those of the
  final chain. A pending header reads as unknown.
* A header becomes final only after its **cache claim** and its **parent** are
  final, so a lie about the cache cannot make a header final.
* **Several claims can exist for one block**, because a claim is identified by
  its claimant and its content. A false claim never stands in the way of a true
  one: the first true claim to become final makes the block final.
* A header costs a relayer about 13.8 million fee units at the floor fee to
  claim and finalize, less in batches. Nothing pays relayers yet.
  Operators need headers to prove their own deposits and payments, and
  curators need them for their market's liveness, so they are the natural
  relayers.

## Disputes

Anyone may challenge a pending claim, on a **bond**. The dispute narrows the
claimed computation down to **one RandomX step**, which the program checks
itself:

```mermaid
sequenceDiagram
    autonumber
    actor S as Claimant
    participant A as Attestation
    actor C as Challenger
    C->>A: Challenge the claim, with a bond
    Note over A: Agreed: the start state, computable on LEZ.<br/>Disputed: the claimed final state.
    loop until the range is one step
        S->>A: Bisect with the state roots that split the range into parts
        C->>A: Choose the first part whose end it disagrees with
    end
    S->>A: OneStep with the witness for that step
    Note over A: Runs the step. Does it give the claimed next state?
    alt the step gives another state
        A-->>C: The challenger's bond back and a share of the claimant's stake
        Note over A: The claim is rejected and every pending claim of that relayer
    else it does
        A-->>S: The challenger's bond
        Note over A: The claim goes on, its window resumed
    end
```

* **Rounds.** At a split of 16, a whole header takes 6 rounds, a cache 5. At a
  split of 2 it would take 22.
* **Deadlines.** Each move has a response window counted from the last move.
  After it, anyone calls `Timeout` and the party that was to move loses. Either
  party may `Concede`.
* **Several disputes** may run on one claim, one per challenger, so nobody can
  block honest challengers by occupying a single slot. The claim's window is
  **paused**, not restarted, while any dispute is open.
* **A lost claim takes others with it.** A rejected header drops the claims
  built on it, and a rejected cache claim drops every header that names it.
  Anyone drops them (`DropClaim`), one at a time. Every pending claim of a
  slashed relayer is rejected. Claims of other relayers built on a rejected one
  are dropped **without slashing**.
* **Stale claims.** A pending branch must hang from a final block within the
  fork bound. If the final chain moves past that before the branch is final, it
  closes stale when its window has run. Nobody was shown wrong.
* **A bond that was not needed.** If a claim closes through another dispute
  first, the challenger takes its bond back (`CloseDispute`).

### Who gets what

When a challenger wins, the relayer's **whole stake** is slashed: the
challenger takes a share, the rest is **burnt** (sent to an account nobody can
spend from), and the challenger's bond comes back. The burn exists so that a
relayer about to be caught cannot challenge itself from another account and win
its stake back: a caught lie always costs at least the burnt part. The share is
the config's `burn_bps`. When the claimant wins, it takes the challenger's
bond. See [funds](../funds.md#a-relayers-stake-when-it-is-slashed).

## Which chain wins

* The attestation follows the chain with the **most cumulative difficulty**.
  A heavier fork reorganises the main chain. A fork may start at most
  `max_fork_depth` blocks below the tip. Deeper forks cannot become the main
  chain and anyone may prune them (`Prune`).
* A market's `min_confirmations` must stay under that bound
  ([`min_confirmations`](../market-parameters.md#min_confirmations)). A reorg
  deeper than it would break the evidence the bridge acted on.
* The attestation can place a transaction only in a main-chain block within
  its **retention** (about 30 days by default) below the tip. Main-chain
  blocks are never pruned, so nothing a deposit or a justification needs can
  go while it is placeable. The market's periods are checked against that
  retention ([`deposit_period`](../market-parameters.md#deposit_period) and
  others).

## What the bridge sees

The bridge reads a **read-only copy** of the attestation and checks it with
`Expect` in the same transaction ([overview](../protocol.md#one-transaction-in-detail)).
It uses: the config hash (fixed in the market), the network, the fork bound,
the retention, the proof-of-work mode, inclusion proofs (a block and its
confirmations), a block's status (main, orphaned or unknown), the tip's
timestamp and the **stall history**.

A dispute holds the tip back, and a tip that lags pauses the bridge's deadlines
through the chain-lag rule
([overview](../protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero)).

## In the app

The Relay page and the module do the off-chain work (they run on a Logos core
module, `monero_attestation_module`, from the same repository):

* **Relaying** (automatic when set up): stakes once, a person's call, then
  claims the node's next headers, finalizes them when their windows have run,
  and defends them if disputed. The account signs on its own, so it is a hot
  wallet holding the stake at risk.
* **Detection** (automatic): every pending claim is checked against the module's
  own RandomX run and the node's chain. A false claim gets a reason and an
  event: an invalid proof of work or cache is challengeable. A header with a
  true hash that is not on the node's chain (an orphan or a private fork)
  **cannot be shown false by a fraud proof**, so it is not challengeable.
* **Challenging is a person's decision.** The module never challenges on its
  own. A person starts it in the app, which posts the bond, and the module then
  plays every round to the end, across restarts. A missed round forfeits the
  bond, so starting a challenge is agreeing to keep the module running.

## What makes it secure

**The attestation is secure because anyone can correct it in time, not because
a cheater loses a bond.** A cheater who is willing to lose its stake still
fails, if someone else pushes the correct chain or challenges the false claim
before it is final. The stake and bond only make cheating costly and pay the
corrector.

What that needs, as conditions:

1. **At least one honest watcher or relayer is online during each challenge
   window.** A watcher runs a Monero node and the RandomX step machine. A relayer
   claims the true header. Either corrects. Everyone with value on the bridge
   wants the correct chain and is a natural watcher: curators for their
   markets, operators for their collateral, holders for their zXMR.
2. **That party can set aside the stake or the bond.** In the fraud-proof mode
   only an account that holds the stake may claim, and a challenge needs a
   bond, both in LEZ's native token. Anyone may stake or challenge. The stake
   or bond is set aside, not spent: a relayer's stake stays theirs while
   their headers are true, and a challenger who wins gets the bond back and
   takes the cheater's stake, less the share the attestation burns
   (`burn_bps`, [funds](../funds.md#a-relayers-stake-when-it-is-slashed)).
   Correcting protects the corrector's own value, and challenging pays.
3. **LEZ includes their transactions within the window.** A sequencer that
   censors a watcher for a whole response window could let a false header go
   final. So windows are chosen against the longest censorship LEZ is believed
   to allow.
4. **The window is long enough for a person to act.** Challenges are started by
   a person in the app, so the challenge window and the response window must fit
   a person's reaction time, not only a machine's. Slow minting and redeeming
   is acceptable: the goal is security, not speed. Both windows are in the
   attestation's config, fixed at initialisation and covered by the hash a
   market names, so a curator chooses them by choosing the attestation, and
   holders can read them.
5. **Monero's proof of work holds.** A proof of work shows work was done, not
   that transactions are valid. A deep `min_confirmations` means faking a chain
   to confirm a payment takes **majority hashrate for that many blocks**. This
   is the same assumption as any Monero light client.

What the code does, to be exact about "anyone can correct":

* A correct header can be claimed **beside** a false one by any staked relayer,
  and the first true claim to become final makes the block final. The attestation
  then follows the chain of most cumulative difficulty, so the correct heavier
  chain wins within the fork bound.
* A header with a **forged proof of work** or cache is corrected by a
  challenge, or by the true claim becoming final first.
* A header whose work is **real but which is not Monero's chain** (a private
  fork) cannot be shown false by a fraud proof. It is corrected only by the
  true chain being pushed and being heavier. A fork heavier than Monero's
  would need majority hashrate (assumption 5).
* Once a header is **final**, it can be replaced only by a heavier fork within
  `max_fork_depth`. Nothing else corrects a final header. So the window is the
  time to challenge.
* In **unchecked** mode, anyone can submit but nothing checks the work, so
  it is for devnets only.
* A fraud-proof attestation is not yet deployed: the demo and the end-to-end
  runs use a devnet attestation. The module's relaying and watching have been
  tested in process with the real program, and not yet on a live sequencer.

Specification: [spec.md, What the bridge reads from an attestation](../spec.md#what-the-bridge-reads-from-an-attestation).
Design and costs: the
[attestation's fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.3.1/docs/fraud-proofs.md).
How the program reads it: [program/README.md](../../program/README.md#how-the-bridge-reads-an-attestation).
