# Timing: every window, derived from one principle

Back to the [overview](protocol.md).

**The attestation is secure because anyone can correct it in time, not because
a cheater loses a bond.** A cheater who is willing to lose its stake must
still fail: an honest party pushes the correct (most-work) chain, or
challenges the false claim, before it is final
([what makes it secure](flows/headers-and-disputes.md#what-makes-it-secure)).
So every window below is the answer to one question: *how long must a claim
stay open so that an honest party, who may be a person, who may be censored
for a while, can still correct it?*

The goal is a secure zXMR (Monero finality, a deep XMR chain on LEZ), not fast
in and out. Slow minting and redeeming is accepted. The numbers are long on
mainnet on purpose.

## Implemented in

* **zxmr-core** (`crates/zxmr-core/src/params.rs`): `MarketParams::with_defaults` is the mainnet column and
  `with_regtest_defaults` the regtest one. `validate_for` makes the checks the
  [table's section](#do-the-scaled-values-pass-the-programs-checks) says the program does not make, as floors:
  `max_chain_lag` over the attestation's challenge window plus 2 blocks (`ChainSource.pow` carries it),
  `redemption_period` and `payment_grace` over `(min_confirmations + 1)` blocks plus `max_chain_lag`, and
  `timelock` and `removal_notice` over a redemption and its justification (regtest skips these two so demos stay short, and
  holders on regtest may not be able to exit before a change applies; see [regtest](#regtest-skips-the-exit-floors)).
  Tests: `crates/zxmr-core/tests/timing.rs`.
* **zxmr_module** (`module/rust-lib/src/curate/params.rs`): `FORM_START` is the table's three columns, each tested
  against `validate_for` with the window it assumes (`FORM_WINDOW`); the wizard words the same rules. The form does
  not yet compute its values from the chosen attestation's windows (it starts from the network's column, and says in
  words when the window it reads is longer than the column assumes).
* **Devnet and e2e:** `zxmr_smoke setup` (windows 5 min and 1 min, withdraw delay 20 min, the regtest column for the
  market), `tools/demo-up.sh`, `module/e2e/logosctl.sh` (fork bound 30).
* **Not here:** the attestation's own defaults and its `withdraw_delay` check live in logos-monero-attestation
  (release notes of that repository). `justification_period` has no evidence floor, as the table has none.

## Who corrects, and why they do

Correcting is not a burden. The stake or bond is **set aside, not spent**: it
comes back when the correction holds, and the cheater's stake pays the
corrector. And everyone with value on the bridge wants the correct chain, so
all of them are natural watchers:

| Who | What a false header would do to them |
|---|---|
| **Curators** | Their market's deposits and liveness rest on it, and their first-loss stake answers for losses. |
| **Operators** | Their collateral answers for zXMR minted against a payment that never happened. |
| **Holders** | Their zXMR is backed by XMR that a fake deposit would have made up. |
| **Relayers** | A true claim beside a false one wins the block; a false header can drag their claims down with it. |

So the question is never "will someone volunteer": it is "will at least one of
these, who each protect their own value and are paid for being right, look in
time". The windows assume **one** does, and look **at least once a day**. A
daily look is a modest assumption: operators' nodes run all day and raise the
alert, curators and large holders have the most to lose, and the module
detects automatically, so a person only has to decide to press the button.

## What the inputs are

Facts and assumptions the derivations use. Facts say where they were read.

| Input | Value | Source or reason |
|---|---|---|
| Monero block | 2 min (1 min on our regtest) | Monero's target. The demo's miner defaults to 20 s (`tools/demo-up.sh --interval`): the formulas below take the block time as an input. |
| Deepest reorg seen | **18 blocks** (14 Sep 2025, 36 min of history, 118 transactions); 6 blocks on 12 Aug 2025 | Both from Qubic's selfish mining; see [sources](#sources). The attestation's `DEFAULT_MAX_FORK_DEPTH` comment says the same, 18. |
| Monero lock | 10 blocks on ordinary outputs, 60 on coinbase | Monero. Used for `redemptions_per_period` only. |
| Exchange norms | 10 confirmations before the 2025 reorgs; raised since (one exchange help page says 25; sources are secondary) | See sources. |
| LEZ block | about 10 s | The attestation's economics assume the testnet's 10-second `block_create_timeout`. |
| LEZ time | the sender's stated time, accepted within 2 min of the sequencer's | [overview](protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero). |
| LEZ finality | a zone block is final when the L1 channel message is, `security_param` blocks deep: 3 on the local stack (about 30 s), **120 on the testnet template**. The L1 template has 1 s slots and a 1/30 block chance per slot, so about **1 hour**. | LEZ guide, `integrate/finality.md`; `logos-blockchain` `deployment/ceremony/genesis/testnet/deployment-template.yaml`. The channel's `finality_depth` (35 local, 180 testnet) is a different number: it releases a sequencer's stake. |
| Sequencers | one on a local devnet. A committee of staked keys that take turns, 2/3 to slash. **No forced-inclusion path found**: a user transaction reaches the zone only through a sequencer. | LEZ guide, `understand/what-lez-is.md`. Not a full code audit. |
| Module duty tick | 20 s; `ClaimHeaders` batch 8 (at most 16) | module README. A batch of 8 adds up to 16 min of relay delay. |
| Detection | RandomX check of one header about 1 s | attestation `docs/fraud-proofs.md`. |
| Dispute size | header: 6 rounds at split 16 = 6 `Bisect` + 6 `Choose` + 1 `OneStep` = **13 moves**. Cache: 5 rounds = **11 moves**. | `docs/fraud-proofs.md`. |

Three numbers are **assumptions**, chosen here:

* **a = 24 h**: the longest a person goes without looking.
* **T_c = 12 h**: the longest *selective* censorship or outage of the LEZ
  sequencer the design claims security under. There is no forced inclusion, so
  this is a stated assumption, not a property. Beyond it, LEZ itself is
  considered failed, and so is any program on it.
* **margin = 1.25**: every window is the sum of its terms times 1.25.

## The derivations

### 1. The challenge window (attestation)

A challenge must be **in a LEZ block**, and stay there, before the window ends.
The code refuses a challenge once the claim's running time reaches the window
(`fraud.rs`, `challenge`), and `Finalize` needs the window run and no dispute
open. So the window must cover:

| Term | Value |
|---|---|
| detection: the watcher's node has the header and has checked it (a restart, a resync) | 1 h |
| a person's reaction: a daily look, then the bond and the first move | a = 24 h |
| the longest censorship or outage we tolerate | T_c = 12 h |
| LEZ finality of the challenge (an included transaction can still be undone until the L1 is deep) | 1 h |
| sum | 38 h |
| **times 1.25** | **48 h = 2 days** |

**Challenge window: 48 h.** Each extra hour of censorship the design should
tolerate adds 1.25 h. If nobody sees a false claim in two days, with the whole
bridge looking at it, the attestation has failed, as designed: that is the one
honest watcher assumption.

### 2. The response window, and a whole dispute

Every move of a dispute (a `Bisect`, a `Choose`, the `OneStep`) must land
within one response window, or the party that was to move loses (`Timeout`).
Once a person has started a challenge, the **module plays the rounds** and
needs a person only to restart a node that went down:

| Term | Value |
|---|---|
| node restart: someone is alerted and brings the node back | 6 h |
| censorship or outage | T_c = 12 h |
| LEZ finality | 1 h |
| sum | 19 h |
| **times 1.25** | **24 h** |

**Response window: 24 h.**

**Worst-case dispute: 13 moves = 13 days** for a header (11 days for a cache),
if both sides use every window. A dispute with honest machines takes minutes.
A griefer who challenges a true header can stretch it to about 6 days (it
controls its own 6 `Choose` moves) at the cost of a bond that goes to the
claimant. Griefing delays; it cannot make a false header final.

**Does a dispute have to end before the claim would have been final?** No, and
the code makes it impossible for a race to exist:

* the window **pauses** while any dispute is open (`clock.pause`) and resumes
  where it stopped;
* `Finalize` is refused while a dispute is open (`c.open > 0`);
* a challenge is accepted while the *running* time is under the window, **also
  during the pause**. So a second watcher can still open its own dispute on a
  claim that someone else already disputed.

The cost is on the other side: a disputed header holds back the whole final
chain behind it (a child is final only after its parent), so the attestation's
tip lags. That is what the chain-lag rule is for (below), and it is the safe
direction: deadlines wait.

### 3. The relayer's unstaking wait (attestation)

A relayer that has left can withdraw only when no claim of its is pending,
**and** after `withdraw_delay`. The delay should exceed a window plus the
longest dispute, so no false claim can be disputed after the stake is gone:
**48 h + 13 × 24 h = 360 h = 15 days.** The program does not check this
(`FraudProofParams::validate` only checks the split, non-zero windows and the
burn share); see [what differs](#what-differs-from-todays-code).

### 4. Monero confirmations, the fork bound, retention

**Confirmations (market, `min_confirmations`).** A deposit is undone only by a
heavier Monero chain that forks before it. Depth protects against an attacker
with *less* than the majority and buys time against one with the majority.
Qubic's campaign reached 6, then 18 blocks. The choice:

* 60 blocks = **2 h**, 3.3 times the deepest reorg seen;
* the same depth Monero itself uses for coinbase maturity;
* above exchanges' post-2025 norms (about 10 before, 25 and more after).

**Confirmations: 60.** An attacker needs the majority hashrate for 2 hours
*and* must keep it while the window below shows the attack to everyone.

**Fork bound (attestation, `max_fork_depth`).** The program requires
`min_confirmations < max_fork_depth` (`ConfirmationsPastForkDepth`). The
library's default is 50, so a market with 60 confirmations would be refused.
The bound should be well past the confirmations, so a natural reorg of the
kind seen in 2025 is followed and not stranded: **120** (2 × confirmations,
6.7 × the deepest reorg). A deeper bound lets a heavier private fork reorganise
deeper, but a fork heavier than Monero's already needs the majority.

**Retention (attestation).** 21,600 blocks, about 30 days: a constant
(`KEEP_HEADERS`) put into every config. Retention is counted from the *final*
tip, which trails real time by the lag below, so evidence has 30 days *plus*
the lag. Unchanged.

**`EVIDENCE_MARGIN_BLOCKS` (1,440 blocks, 2 days).** Time for confirmations,
a stall and a late report. A stalled attestation does not consume retention
(pruning is by height), and the lag adds room, so 2 days stays enough: the
mainnet values below need 14 + 2 = 16 of the 30 days. Unchanged.

### 5. Time to mint a deposit

A header counts only after its challenge window, so the **last** header the
deposit needs (the payment's block plus 60) is what waits:

```text
confirmations x 2 min   120 min
relay delay              20 min   (a batch of 8, a duty tick, a LEZ block)
challenge window       2,880 min
finalize                 10 min
                       ---------
                       3,030 min = 50.5 h, about 2.1 days
```

then `ProveDeposit` (anyone, minutes) and the operator's key image (a
duty, minutes, at most `key_image_period`). **A deposit mints in a little over
two days.** A redemption is not slow for the user: the operator pays on
Monero as soon as it sees the request; the 5 days below are the operator's
*deadline*.

### 6. `max_chain_lag`: what it must exceed

The bridge compares LEZ time with the attestation tip's **timestamp**
(`ChainClock.tip`, the last final block's Monero time). A block is final only a
challenge window after it was claimed, so even a perfect relayer leaves the
tip about this far behind:

```text
challenge window   48 h
relay + finalize   30 min
timestamp slack     1 h   (the existing doc's figure: the median of 60 blocks)
margin            2.5 h
                  ------
                   52 h
```

If `max_chain_lag` were under the window, the chain would **always** count as
behind: every deadline that waits for Monero (default claims, slashes,
cancels) would be refused for good, and the stall history would record a
"stall" at every advance, pushing each deadline back again and again.
**`max_chain_lag` must exceed the challenge window plus the relay delay.**
**Mainnet: 52 h.**

What it protects: a user or operator whose payment is on Monero but not yet
shown on LEZ. While the tip trails by more than the allowed lag, nobody
could show the evidence, so no such deadline is enforced and each is pushed to
`payment_grace` after the attestation catches up. A longer lag is therefore
not free: it is **part of the evidence delay** below.

### 7. The market's periods

Chain facts reach LEZ only after the **evidence delay**:

```text
E = confirmations x 2 min  +  max_chain_lag  +  proving
  =        2 h             +      52 h       +    1 h     =  55 h
```

An action that must be proven (a payment) has to be done `E` before its
deadline, because a default is claimed the moment the deadline passes while
the tip is within the lag, and the code adds no grace to a redemption
(`check_deadline`). So each period that waits for proof is the party's own
time plus `E`; each that does not is only the party's own time.

**The party's own time, an operator duty:** (a + T_c + 1 h finality) × 1.25 =
37 × 1.25 = 46 h, rounded to **48 h**.

| Parameter | Condition it must meet | Mainnet |
|---|---|---|
| `key_image_period` | a duty: only the operator's own time (the proof is a signature, no new chain evidence) | **48 h** |
| `justification_period` | a duty on a spend already reported, so its block is final already: only the operator's own time | **48 h** |
| `handover_period` | the old vault pays; the proof of payment is covered by `payment_grace` | **48 h** |
| `redemption_period` | operator's own time (37 h) + E (55 h), × 1.25 = 115 h | **120 h = 5 days** |
| `payment_grace` | a payment made at the last moment must be confirmed, shown and proven by the payer: (E + a) × 1.25 = 99 h | **120 h = 5 days** |
| `deposit_period` | only the user's time to send XMR; the evidence bound (period + grace + 2 days) must fit retention | **24 h** |
| `removal_notice` | two redemptions and their justifications: 2 × (120 + 48) h | **336 h = 14 days** |
| `timelock` | a holder who disagrees must see the change (a = 24 h) and redeem and have it justified before it applies: (120 + 48 + 24) × 1.25 | **240 h = 10 days** |
| `max_price_age` | not a Monero timing: the price's volatility and the poster's cadence. A stale price only makes deposits and liquidations wait | **1 h** |
| `liquidation_delay` | not a Monero timing: an operator's time to add collateral, and the price must be confirmed, so at least `max_price_age` | **1 h** |
| `redemptions_per_period` | not a time: one transaction pays at most 15 outputs and its change is locked 10 blocks (20 min): about 5,400 per 5 days from one output. 46% of that, which keeps today's spacing (a redemption due every 2.9 min) | **2,500** |

`max_price_age` and `liquidation_delay` stay as they are: they answer how fast
a price can go wrong, not how long a chain fact takes. The sequencer
assumption T_c still applies to them, in the safe direction: a poster or
operator who is censored makes deposits and liquidations wait, and does not make
them wrong.

## The table

Mainnet is derived above. **Testnet = mainnet / 100** wherever the thing
scales, with the exceptions marked `*`, which are recomputed from the *same*
formulas with the testnet's inputs. **Regtest** is a larger factor, with floors;
see [the factor](#the-factor-k). Columns marked `A` are in the attestation's
config, `M` in the market.

| | Parameter | Mainnet | Testnet (k = 100) | Regtest (1-min blocks) | Constraint it meets |
|---|---|---|---|---|---|
| A | `challenge_window` | 48 h | 28.8 min | 5 min | detection + a person + T_c + finality, x 1.25. Regtest floor: a person can challenge by hand (today's devnet default) |
| A | `response_window` | 24 h | 14.4 min | 1 min | node restart + T_c + finality, x 1.25. Regtest floor: three duty ticks and a LEZ block |
| A | `withdraw_delay` | 15 d | 3.6 h | 20 min | at least a window plus 13 response windows |
| A | `max_fork_depth` (blocks) | 120 | 30 | 30 | above `min_confirmations` and above the deepest natural reorg |
| A | retention (blocks) | 21,600 | 21,600 | 21,600 | a constant today; periods plus 1,440 blocks must fit |
| M | `min_confirmations` (blocks) | 60 | 3 `*` | 3 `*` | 3.3 x the deepest reorg seen. Blocks do not scale (2 min on testnet): floor of 3 |
| M | `max_chain_lag` | 52 h | 50 min `*` | 12 min `*` | window + relay + finalize + timestamp slack (+ margin). Relay, finalize and slack do not scale |
| M | `deposit_period` | 24 h | 14.4 min | 10 min | the user's time to send XMR |
| M | `payment_grace` | 120 h | 90 min `*` | 24 min `*` | (E + user time) x 1.25 |
| M | `key_image_period` | 48 h | 28.8 min | 5 min | the operator's own time |
| M | `redemption_period` | 120 h | 100 min `*` | 24 min `*` | (operator time + E) x 1.25 |
| M | `justification_period` | 48 h | 28.8 min | 5 min | the operator's own time |
| M | `handover_period` | 48 h | 28.8 min | 5 min | the operator's own time |
| M | `removal_notice` | 14 d | 4 h 18 min `*` | 58 min `*` | 2 x (redemption + justification) |
| M | `timelock` | 10 d | 3 h `*` | 10 min | (redemption + justification + a holder's look) x 1.25. Regtest: not derived, see [below](#regtest-skips-the-exit-floors) |
| M | `max_price_age` | 1 h | 5 min `*` | 5 min `*` | the feed poster's cadence; not scaled with chain time |
| M | `liquidation_delay` | 1 h | 5 min `*` | 5 min `*` | at least `max_price_age` |
| M | `redemptions_per_period` | 2,500 | 30 `*` | 15 `*` | 46% of what one output can pay in a period, with a 10-block lock |

Deposit mints in about: **50.5 h** mainnet, **about 45 min** testnet
(6 + 5 + 29 + 1), **about 10 min** regtest (3 + 1 + 5 + 1).

Not touched: the percentage parameters, `max_spend_fee`, `min_amount`.

### The factor k

* **k = 100.** At k = 10 the proportions all hold, but a deposit takes about
  5 hours of waiting and the challenge window is 4.8 hours, too long for a
  sitting. At k = 1000 a redemption period would be 7 minutes, shorter than the
  evidence delay (3 confirmations of 2 min, a relay delay and the lag are about
  an hour that cannot be shrunk). Exact proportionality holds up to about
  k = 25; at 100 five values are recomputed. A whole flow on testnet (a deposit
  about 45 min, a redemption's evidence about an hour, a dispute with a silent
  forger 14 min) fits in two or three hours.
* **Block counts follow their own rule.** Time scales, blocks do not: a
  Monero block is 2 min on testnet whatever the factor. So testnet and regtest
  take a small fixed number of confirmations (3), and every period that
  contains the confirmations is recomputed with the testnet's block time
  (6 min), not divided. `max_fork_depth` is a count too, set above the
  confirmations and the network's natural reorgs.
* **Regtest uses a larger factor, with floors.** Its windows are about 576 times
  shorter than mainnet (challenge) and 1,440 (response), the evidence-dependent
  periods about 300 times. A factor of 1,000 on the windows would put the
  challenge window at 2.9 min, too short to challenge by hand, so it is floored
  at 5 min; the periods that carry the confirmations and the relay delay cannot
  shrink further than the formulas allow. The bridge assumes a 2-min block for
  retention (`TARGET_SECONDS`), so on regtest's 1-min blocks the real retention
  is half of what the bridge computes; the values are far from the limit.

### Do the scaled values pass the program's checks?

`validate` (every period at most 2^48 units; ratios) passes trivially.
`validate_for` needs two things, and both pass in every column:

* `min_confirmations < max_fork_depth`: 60 < 120, 3 < 30, 3 < 30.
* the longest of `deposit_period + payment_grace`, `redemption_period`,
  `justification_period`, `handover_period`, `removal_notice`, plus 1,440
  blocks, within retention (21,600 blocks at the bridge's 2-min block = 30 d):
  mainnet 14 d + 2 d = 16 d; testnet 4.3 h + 2 d; regtest 58 min + 2 d.

The checks the program does **not** make, and the table meets by construction:
`payment_grace` over the confirmations' time, `max_chain_lag` over the normal
lag, `timelock` over a redemption and its justification, `withdraw_delay` over
a window plus a dispute.

### Regtest skips the exit floors

On **regtest only**, `validate_for` skips the two floors "timelock at least a redemption plus its justification"
(`TimelockUnderExit`) and "removal notice at least a redemption plus its justification" (`RemovalNoticeUnderExit`), so a
demo's changes take effect in minutes: the regtest column's timelock is 10 minutes, under its 29-minute exit. Holders on
regtest may not be able to exit before a change applies. Testnet, stagenet and mainnet keep both floors. The regtest
removal notice stays the table's 58 minutes (two redemptions and their justifications): it is the design's value,
not only the floor's.

How the program knows it is regtest: Monero's regtest has no network of its own (`monerod --regtest` uses mainnet's
address format, so its attestation says `Mainnet`), and the source's `network` cannot tell it from mainnet. The build does:
a source is taken for regtest only if **all three** hold (`ChainSource::is_regtest`):

* the bridge is built with its `devnet` feature (the build that also accepts an attestation that does not check proofs of
  work and holds nothing of value);
* the source says `Mainnet`;
* its attestation is not production-grade: it does not check proofs of work (`PowMode::Unchecked`), or it is a
  fraud-proof one whose challenge window is under an hour. The table's mainnet attestation has 48 hours, the devnet's 5
  minutes (`tools/demo-up.sh`, the e2e).

So a market on a real mainnet attestation keeps every floor even in a build with `devnet`, and a source that says testnet or
stagenet keeps every floor in any build. The guest built today has `devnet` on (`program/zxmr_actors/Cargo.toml`):
**a mainnet release must build the guest without `devnet`**, which also refuses an attestation that does not check
proofs of work. A client that knows its own network says it itself (`MarketParams::validate_with(source, regtest)`):
`zxmr_module` does, from the app's network; the program decides by the rule above.

## What differs from today's code

| Where | Today | Derived |
|---|---|---|
| Attestation windows | no mainnet default in code. Devnet 5 min and 1 min (`demo-up.sh`); `zxmr_smoke setup` 2 min and 1 min; fraud smoke 4 min and 2 min; the forge fixture 1 h and 30 min; docs speak of 6 h and 1 h | 48 h and 24 h |
| `withdraw_delay` | devnet 10 min, smoke 10 s; not checked | at least a window + 13 response windows (18 min on the devnet) |
| `max_fork_depth` | `DEFAULT_MAX_FORK_DEPTH` 50; the demo's checkpoint uses 100 | 120, because 60 confirmations need it |
| `min_confirmations` | 30 (about 1 h), 2 in the devnet | 60 |
| `max_chain_lag` | 2 h | 52 h on mainnet. **With a 48 h window, 2 h would freeze every deadline for good** |
| `payment_grace` | 6 h | 120 h |
| `redemption_period` | 24 h | 120 h. With a 48 h window a 24 h redemption could never be justified in time: every redemption would default |
| `key_image_period`, `justification_period`, `handover_period` | 24 h | 48 h |
| `removal_notice` | 96 h | 336 h |
| `timelock` | 72 h; the app's test-network form 10 min | 240 h; testnet 3 h; regtest 10 min, below a redemption, which regtest alone may do (see [above](#regtest-skips-the-exit-floors)) |
| `redemptions_per_period` | 500 for a 24 h period | 2,500 for 120 h (same spacing) |
| `autoDefend` | off by default: with it off a person answers each of 13 moves | the response window assumes the module plays the rounds, as the headers page says |

### Parameters and checks that should move

* **`max_chain_lag` is half an attestation fact.** Its floor is the attestation's
  challenge window, which the curator does not set and which differs between
  attestations. A curator who picks a market lag under the window breaks the
  market without any program check noticing. The bridge already reads the
  attestation's mode (`ChainSource.pow` carries `FraudProofParams`). Two ways:
  (a) `validate_for` refuses `max_chain_lag` at or under the window plus a
  relay allowance, or (b) better, the lag rule counts **the window as built in**:
  behind means `now - tip > challenge_window + max_chain_lag`, and the market's
  `max_chain_lag` is only its extra tolerance (2 h as today). Then the market's
  defaults do not depend on which attestation it names.
* **The evidence-dependent periods are not separable from the window either**
  (`payment_grace`, `redemption_period`). `validate_for` could refuse a
  `redemption_period` or `payment_grace` under `E` for the named attestation, and
  the form's per-network defaults should be computed from the chosen
  attestation's windows with the formulas here, not fixed numbers.
* **An alternative to making the operator pay `E` early.** Today the operator
  must pay `E` before the deadline, because a default is claimed at the
  deadline. The bridge could instead refuse a default until the attestation's
  tip has passed the deadline plus the confirmations, so the period stays "time
  to pay" and the default merely waits. The user waits the same total. The
  numbers above follow the code as it is; this would make `redemption_period`
  48 h instead of 120 h. It needs a change in `check_deadline`.
* **`withdraw_delay` belongs to the attestation and should be validated there**
  (at least a window plus 13 response windows).
* **Confirmations stay with the market**, bounded by the attestation's fork
  bound as today.

## The riskiest assumptions

1. **LEZ censorship or outage (T_c = 12 h).** LEZ has one sequencer today and
   no forced-inclusion path was found. A sequencer that drops a watcher's
   transactions for longer than the window, and keeps the relayer's `Finalize`,
   makes a false header final. This is the assumption the whole bridge shares
   with LEZ, but it enters the attestation directly. Each tolerated hour adds
   1.25 h to the window. Worse is an *outage*: if the sequencer stops for the
   window and resumes, the window has run on LEZ time and both a challenge and
   a `Finalize` wait for the first block, where the sequencer orders them. A
   cheap guard would be for the attestation to refuse `Finalize` unless LEZ
   blocks were produced recently through the window (not done today).
2. **Someone looks at least once a day (a = 24 h).** With the whole bridge's
   holders, operators and curators as watchers this is mild, but it is an
   assumption, not a mechanism. A person is also needed to *start* a
   challenge: the module detects and alerts, and never challenges alone.
3. **Majority hashrate is not held for 2 hours** (60 confirmations), the
   assumption of any Monero light client. A private fork with real work but
   Monero's majority cannot be shown false by a fraud proof.
4. **The L1's finality is as long as the testnet template says** (about an hour).
   If mainnet is slower, the finality term in the window and response window
   grows with it.

## Sources

Facts about Monero reorgs and confirmations (secondary reporting; check the
exchanges' own pages):

* [The Block, "Monero shaken by block reorg, reviving tensions with Qubic"](https://www.theblock.co/news/ecosystems/2025-09-15-monero-shaken-by-block-reorg-reviving-tensions-with-qubic-370628): 18 blocks, about 40 minutes, 117 to 118 transactions, 15 Sep 2025.
* [Decrypt, "Monero's 'Largest' Reorg Yet Erases 36 Minutes of Transaction History"](https://decrypt.co/339424/moneros-largest-reorg-erases-36-minutes-transaction-history): heights 3,499,659 to 3,499,676.
* [Coinspeaker on the August 2025 selfish-mining episode](https://www.coinspeaker.com/monero-goes-36-hours-safe-after-qubic-selfish-mining-attacks/amp) and [Halborn's analysis](https://www.halborn.com/blog/post/explained-the-monero-51-percent-attack-august-2025): a 6-block reorg on 12 Aug 2025, and why it was not a proven 51% attack.
* [Lee and Kim, "Inside Qubic's Selfish Mining Campaign on Monero"](https://arxiv.org/html/2512.01437v2).
* [StealthEX, "Monero (XMR) confirmations: why more are needed now"](https://intercom.help/stealthex/en/articles/12519146-monero-xmr-confirmations-why-more-are-needed-now-recent-network-risks): 25 confirmations at one service. Proposals for checkpoints (DNS checkpoints, rolling 10-block checkpoints) were reported, but no deployment was confirmed.

In this repository and its neighbours:

* [headers and disputes](flows/headers-and-disputes.md), [market parameters](market-parameters.md), `crates/zxmr-core/src/params.rs` (`with_defaults`, `validate_for`, `EVIDENCE_MARGIN_BLOCKS`), `state.rs` (`check_deadline`), `deposit.rs`, `redeem.rs`.
* The attestation at v0.3.12: `crates/monero-lightclient/src/fraud.rs` (`FraudProofParams`, `challenge`, `finalize`, `withdraw`), `docs/fraud-proofs.md` (13 moves, economics), `module/rust-lib/src/duties.rs` (20 s tick).
* LEZ: `docs/lez-guide/src/integrate/finality.md`, `understand/what-lez-is.md`; `logos-blockchain` `deployment/ceremony/genesis/testnet/deployment-template.yaml`.
