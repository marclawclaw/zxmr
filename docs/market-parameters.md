# Market parameters

Back to the [overview](protocol.md).

When a curator opens a market ("Open a market" in the app) it sets 22 numbers.
They are the market's rules. This page explains each one: what it controls, its
default, its unit, what the program refuses, and where in the flows it matters.
The app links each field to its section here.

How to read it:

* **Default** is the program's own default
  (`MarketParams::with_defaults` in [`params.rs`](../crates/zxmr-core/src/params.rs)),
  which the app's form starts with on mainnet. Every field can be edited.
  Each default is derived in [Timing](timing.md) from one principle (every
  window lets an honest party correct in time). **On test networks** the form
  starts with that page's other columns: **testnet and stagenet** are mainnet
  divided by 100 where a time scales (3 confirmations, since a Monero block is
  still 2 minutes), and **regtest** is the same formulas with floors, for a
  devnet whose attestation has a 5-minute challenge window. Each parameter
  below gives the three as *mainnet / testnet / regtest*.
* **Unit** is how the app asks for it. Percentages are typed with up to two
  decimals and stored in **basis points** (100 basis points = 1%). Periods are
  typed in hours or days and stored in milliseconds. XMR amounts are stored in
  piconero (1 XMR = 10^12 piconero).
* **Program checks** are what the program refuses. `validate` is the check on
  the numbers alone. `validate_for` also checks them against the market's
  attestation. The program imposes no policy on the numbers, only floors that
  keep them consistent with each other and with the attestation (below): a
  market with one confirmation is allowed, and holders judge it, but not one
  whose timelock is shorter than a redemption.
* A market's parameters change later only through the
  [market timelock](#timelock), except that the stake minimum can be raised at
  once.

Checks that apply to the whole set:

* Every period is at most 2^48 time units (about 8,900 years in milliseconds).
* **Evidence bound** (`validate_for`): the longest of `deposit_period` plus
  `payment_grace`, `redemption_period`, `justification_period`,
  `handover_period` and `removal_notice`, plus 1,440 Monero blocks (about two
  days), must fit within what the attestation keeps (its retention, 21,600
  blocks or about 30 days by default). Evidence older than that can no longer
  be proven. The 1,440 blocks leave time for confirmations, a stalled
  attestation and a late report.
* **Chain lag** (`validate_for`, error `ChainLagUnderWindow`): if the
  attestation checks proofs of work by fraud proofs, `max_chain_lag` must be at
  least its challenge window plus 2 Monero blocks. Its tip trails by the
  window even when relayed at once.
* **Evidence delay** (`validate_for`, error `PeriodUnderEvidence`):
  `redemption_period` and `payment_grace` must each be at least
  `min_confirmations + 1` blocks plus `max_chain_lag`: the confirmations, the
  lag allowed and a proof must fit before they end.
* **Exit** (`validate_for`, errors `TimelockUnderExit` and
  `RemovalNoticeUnderExit`): `timelock` and `removal_notice` must each be at
  least `redemption_period` plus `justification_period`, so a holder can leave,
  and have its redemption justified, before a change applies or a removal's
  notice ends.
* The checks run when the market opens, when a change is proposed and when it
  is executed.
* **Regtest** skips the two exit rules, so demos stay short, and holders on regtest may not be able to exit before a
  change applies. (Regtest says `Mainnet`: the bridge takes a `Mainnet` source for regtest only in a build for devnets, and only when its
  attestation is not production-grade, a 5-minute challenge window against a real one's 48 hours.
  [Timing](timing.md#regtest-skips-the-exit-floors) says how. A mainnet release must build the guest without `devnet`.)

These are floors, not the derivation: [Timing](timing.md) says what to choose
above them, and the form's starting values do.

## The 22 parameters

| Group | Parameter | Key |
|---|---|---|
| Fees and bonds | Curator fee | [`curator_fee_bps`](#curator_fee_bps) |
| Fees and bonds | Highest bond | [`max_bond_bps`](#max_bond_bps) |
| Fees and bonds | Handover bond | [`handover_bond_bps`](#handover_bond_bps) |
| First-loss stake | Stake minimum | [`min_stake_bps`](#min_stake_bps) |
| Penalties | Default penalty | [`penalty_bps`](#penalty_bps) |
| Penalties | Removal penalty | [`removal_penalty_bps`](#removal_penalty_bps) |
| Penalties | Reporter reward | [`reporter_reward_bps`](#reporter_reward_bps) |
| Periods | Time to pay a deposit | [`deposit_period`](#deposit_period) |
| Periods | Payment grace | [`payment_grace`](#payment_grace) |
| Periods | Time to register a key image | [`key_image_period`](#key_image_period) |
| Periods | Time to pay a redemption | [`redemption_period`](#redemption_period) |
| Periods | Time to justify a spend | [`justification_period`](#justification_period) |
| Periods | Time to pay a handover | [`handover_period`](#handover_period) |
| Periods | Removal notice | [`removal_notice`](#removal_notice) |
| Periods | Oldest price accepted | [`max_price_age`](#max_price_age) |
| Periods | Monero lag allowed | [`max_chain_lag`](#max_chain_lag) |
| Periods | Liquidation delay | [`liquidation_delay`](#liquidation_delay) |
| Periods | Market timelock | [`timelock`](#timelock) |
| Confirmations and sizes | Monero confirmations | [`min_confirmations`](#min_confirmations) |
| Confirmations and sizes | Redemptions per period | [`redemptions_per_period`](#redemptions_per_period) |
| Confirmations and sizes | Highest Monero fee on a spend | [`max_spend_fee`](#max_spend_fee) |
| Confirmations and sizes | Smallest amount | [`min_amount`](#min_amount) |
| Confirmations and sizes | Most one operator may back | [`max_per_operator`](#max_per_operator) |

## Fees and bonds

<a id="curator_fee_bps"></a>
### Curator fee

Key: `curator_fee_bps`

**What it controls.** What the curator earns on each deposit, as a share of the deposit's value. It comes out of the depositor's bond, beside the operator's fee, and is paid when the zXMR is minted. It goes back to the depositor if the operator defaults.

**Default.** 0% (no curator fee).

**Unit.** Percent of a deposit's value (stored as basis points: 100 = 1%).

**Program checks.**

* At most the highest bond ([`max_bond_bps`](#max_bond_bps)), because both fees come out of the bond (`validate`).
* Every vault's own bond must cover its operator fee plus this fee. If the curator raises it, vaults whose bond no longer covers both take no deposits until their operators change their terms.
* A depositor states the curator fee it accepts when it requests a deposit. If it changed since, the request is refused.
* A change takes effect only after the [market timelock](#timelock).

**Where it matters.** [Deposit: where the fee is paid](flows/deposit.md#5-registerdepositkeyimage); [Funds: the bond's split](funds.md#a-deposits-bond).

<a id="max_bond_bps"></a>
### Highest bond

Key: `max_bond_bps`

**What it controls.** The most a depositor can be asked to bond, as a share of the deposit's value. The operator's fee and the curator fee both come out of the bond, and the rest is returned.

**Default.** 10%.

**Unit.** Percent of a deposit's value (basis points).

**Program checks.**

* At most 1,000,000 basis points (10,000%), a bound on the arithmetic (`validate`).
* At least the curator fee ([`curator_fee_bps`](#curator_fee_bps)) (`validate`).
* Each vault's bond must be at most this, and at least its operator fee plus the curator fee. If this is lowered below a vault's bond, that vault takes no deposits until its operator changes its terms.

**Where it matters.** [Registering a vault: the terms](flows/markets.md#registering-a-vault-and-approving-the-operator); [Deposit: the bond](flows/deposit.md#1-requestdeposit); [Funds: the bond's split](funds.md#a-deposits-bond).

<a id="handover_bond_bps"></a>
### Handover bond

Key: `handover_bond_bps`

**What it controls.** What an operator locks when it asks to hand obligations over to another vault, as a share of the collateral backing the amount. It is returned once the handover is paid, or if it is withdrawn before anyone accepts. If someone accepts and the old vault never pays, it goes to the accepting operator for the capacity it held idle.

**Default.** 1%.

**Unit.** Percent of the collateral backing the amount (basis points).

**Program checks.**

* At most 1,000,000 basis points (`validate`).
* It needs no price, so a vault whose feed has stopped can still hand over.

**Where it matters.** [Handover: the bond](flows/handover-and-exit.md#the-bond); [Funds](funds.md).

## First-loss stake

<a id="min_stake_bps"></a>
### Stake minimum

Key: `min_stake_bps`

**What it controls.** How much first-loss stake the market needs for each unit of zXMR in circulation. Below it, the market takes no deposits (redemptions, defaults and liquidations still work). The stake pays holders first when a liquidated vault's collateral falls short.

**Default.** 10%.

**Unit.** Percent of the market's zXMR supply, valued at the stake token's price (basis points).

**Program checks.**

* At most 1,000,000 basis points (`validate`).
* A deposit is taken only if the stake covers the supply plus the deposit at this share, at a fresh price of the stake token. A withdrawal of stake (`Unstake`) is refused if it would leave the stake below what the supply needs.
* The curator can **raise** it at once (`RaiseMinStake`, which makes every pending replacement of the parameters stale, so one cannot quietly undo it). Lowering it goes through the [market timelock](#timelock).

**Where it matters.** [Liquidation: drawing the stake](flows/liquidation.md#drawing-the-first-loss-stake); [Deposit: the stake check](flows/deposit.md#1-requestdeposit); [Funds: who bears a loss](funds.md#who-bears-a-loss).

## Penalties

<a id="penalty_bps"></a>
### Default penalty

Key: `penalty_bps`

**What it controls.** The premium over the XMR's value that a user is paid, in collateral, when an operator defaults on a redemption or on registering a key image, or when the vault is liquidated for being under-collateralised. The operator keeps the XMR.

**Default.** 10%.

**Unit.** Percent over the XMR's value (basis points).

**Program checks.**

* At most 1,000,000 basis points (`validate`).
* On a default the payout is capped at the vault's collateral.
* A liquidation for an exit deadline pays this plus [`removal_penalty_bps`](#removal_penalty_bps). A settlement pays no penalty.

**Where it matters.** [Redemption: when the operator does not pay](flows/redemption.md#3-when-the-operator-does-not-pay); [Deposit: when someone does not act](flows/deposit.md#when-someone-does-not-act); [Liquidation](flows/liquidation.md#five-ways-in); [Funds: the split of a liquidated vault](funds.md#an-under-collateralised-vault).

<a id="removal_penalty_bps"></a>
### Removal penalty

Key: `removal_penalty_bps`

**What it controls.** Extra premium paid to holders when a leaving or removed vault still owes zXMR at its exit deadline and is liquidated. It makes waiting for the deadline cost more than winding down. It goes to holders through the rate, never to the curator.

**Default.** 5%.

**Unit.** Percent over the XMR's value, on top of the default penalty (basis points).

**Program checks.**

* At most 1,000,000 basis points (`validate`).
* The code applies it to any vault that left or was removed, not only a removed one.

**Where it matters.** [Handover, leaving and removal](flows/handover-and-exit.md#leaving-and-removal); [Liquidation](flows/liquidation.md#five-ways-in); [Funds: a vault past its exit deadline](funds.md#a-vault-past-its-exit-deadline).

<a id="reporter_reward_bps"></a>
### Reporter reward

Key: `reporter_reward_bps`

**What it controls.** The share of a slashed vault's collateral paid to whoever reported the spend (or, for an unregistered handover, to whoever calls `SlashHandover`). The rest pays holders.

**Default.** 5%.

**Unit.** Percent of the slashed vault's collateral (basis points).

**Program checks.**

* At most 10,000 basis points, which is 100% (`validate`). This is lower than the other percentage limits.
* It is a security setting, not a cosmetic one. If the operator can also be the reporter, it recovers this share, so a market's liquidation ratio should stay above 1 over (1 minus this share). At 100% an operator could steal and report itself and lose nothing.

**Where it matters.** [Spends: slashing](flows/spends.md#slashing); [Liquidation: theft](flows/liquidation.md#theft-slash); [Funds: a vault's collateral after a theft](funds.md#a-vaults-collateral-after-a-theft).

## Periods

<a id="deposit_period"></a>
### Time to pay a deposit

Key: `deposit_period`

**What it controls.** How long a user has to pay a deposit after requesting it. A payment can still be proven until the request is cancelled, which anyone may do once [`payment_grace`](#payment_grace) more has passed.

**Default.** 1 day (24 hours) / 14.4 minutes / 10 minutes: the user's own time to send XMR.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units, so that `now + period` cannot overflow (`validate`).
* Part of the evidence bound (`validate_for`): `deposit_period + payment_grace`, with the other long periods, plus 1,440 Monero blocks (about two days) must fit in what the market's attestation keeps. With the usual attestation (about 30 days kept) the longest period can be about 28 days.

**Where it matters.** [Deposit: the steps](flows/deposit.md#1-requestdeposit); [Deposit: when someone does not act](flows/deposit.md#when-someone-does-not-act).

<a id="payment_grace"></a>
### Payment grace

Key: `payment_grace`

**What it controls.** Extra time after a deposit's or a handover's payment deadline before anyone may cancel it, so a payment made just before the deadline can gather its confirmations and be proven. It also sets how long after an attestation catches up the deadlines that wait for Monero resume, and how long spends can be reported after a capped liquidation.

**Default.** 5 days (120 hours) / 90 minutes / 24 minutes: a payment made at the last moment must be confirmed, shown on an attestation that may trail by `max_chain_lag`, and proven, by a payer who may not look for a day.

**Unit.** Hours (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Part of the evidence bound with [`deposit_period`](#deposit_period) (`validate_for`).
* At least the evidence delay (`validate_for`, `PeriodUnderEvidence`): `min_confirmations + 1` blocks plus `max_chain_lag`.
* It should be longer than the time [`min_confirmations`](#min_confirmations) take (about two minutes each). The program does not check this.

**Where it matters.** [Overview: the chain-lag rule](protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero); [Deposit: when someone does not act](flows/deposit.md#when-someone-does-not-act); [Liquidation: reports after a capped liquidation](flows/liquidation.md#reports-after-a-capped-liquidation); [Handover: states and who may cancel](flows/handover-and-exit.md#states-and-who-may-cancel).

<a id="key_image_period"></a>
### Time to register a key image

Key: `key_image_period`

**What it controls.** How long an operator has to register the key image of a deposit's output (counted from the proof of payment), or of a handover's output (counted from its justification). After it, the user is paid from the operator's collateral, or the accepting vault can be slashed.

**Default.** 2 days (48 hours) / 28.8 minutes / 5 minutes: the operator's own time (a day's look, 12 hours of sequencer censorship and a block's finality, with a margin). The proof is a signature, with no new chain evidence to wait for.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Not part of the evidence bound.

**Where it matters.** [Deposit: ProveDeposit and the key image](flows/deposit.md#5-registerdepositkeyimage); [Handover: if the new operator stays silent](flows/handover-and-exit.md#if-the-new-operator-stays-silent).

<a id="redemption_period"></a>
### Time to pay a redemption

Key: `redemption_period`

**What it controls.** How long an operator has to pay a redemption, from the request. If many redemptions queue at one vault, each is due at least this period divided by [`redemptions_per_period`](#redemptions_per_period) after the previous one.

**Default.** 5 days (120 hours) / 100 minutes / 24 minutes: the operator's own time plus the evidence delay (confirmations, the chain lag allowed and a proof), with a margin. A default is claimed the moment the deadline passes, and the program adds no grace to a redemption, so the operator must pay that much earlier.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Part of the evidence bound (`validate_for`).
* At least the evidence delay (`validate_for`, `PeriodUnderEvidence`): `min_confirmations + 1` blocks plus `max_chain_lag`.
* The market timelock and the removal notice must each be at least this plus `justification_period` (`TimelockUnderExit`, `RemovalNoticeUnderExit`), so a holder who disagrees with a change can redeem first.

**Where it matters.** [Redemption: the deadline](flows/redemption.md#1-requestredemption); [Redemption: when the operator does not pay](flows/redemption.md#3-when-the-operator-does-not-pay).

<a id="justification_period"></a>
### Time to justify a spend

Key: `justification_period`

**What it controls.** How long an operator has to justify a spend of its reserve once someone has reported it. After it, anyone may slash the vault for theft.

**Default.** 2 days (48 hours) / 28.8 minutes / 5 minutes: the operator's own time, on a spend already reported, whose block is final already.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Part of the evidence bound (`validate_for`).

**Where it matters.** [Spends: reporting a spend](flows/spends.md#reporting-a-spend); [Spends: slashing](flows/spends.md#slashing).

<a id="handover_period"></a>
### Time to pay a handover

Key: `handover_period`

**What it controls.** How long the old vault has to pay an accepted handover into the new vault's reserve. After it, plus [`payment_grace`](#payment_grace), anyone may cancel the handover and the old operator's bond goes to the accepting operator.

**Default.** 2 days (48 hours) / 28.8 minutes / 5 minutes: the old vault's own time; the proof of the payment is covered by `payment_grace`.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Part of the evidence bound (`validate_for`).
* The old vault's own rules apply: the copy frozen when it started to wind down, if it did.

**Where it matters.** [Handover between vaults](flows/handover-and-exit.md#handover-between-vaults); [Handover: states and who may cancel](flows/handover-and-exit.md#states-and-who-may-cancel).

<a id="removal_notice"></a>
### Removal notice

Key: `removal_notice`

**What it controls.** How long an operator that leaves, or is removed, has to wind its vault down before anyone may liquidate it. The default is meant to cover two redemptions and their justifications.

**Default.** 14 days (336 hours) / 4.3 hours / 58 minutes: two redemptions and their justifications.

**Unit.** Days (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Part of the evidence bound (`validate_for`).
* At least `redemption_period` plus `justification_period` (`RemovalNoticeUnderExit`). Not on regtest, which skips this rule so demos stay short.
* It also bounds how long reports stay open after a liquidation if the attestation never catches up.

**Where it matters.** [Handover, leaving and removal](flows/handover-and-exit.md#leaving-and-removal); [Markets: removing an operator](flows/markets.md#removing-an-operator); [Liquidation: reports after a capped liquidation](flows/liquidation.md#reports-after-a-capped-liquidation).

<a id="max_price_age"></a>
### Oldest price accepted

Key: `max_price_age`

**What it controls.** How old a price feed's price may be and still be used (and how far ahead of LEZ time). Past it, deposits, handovers, withdrawals and liquidations wait for a new price. Default claims fall back to the last price.

**Default.** 1 hour / 5 minutes / 5 minutes: not a Monero timing but how fast a price can go wrong and how often the feed's poster posts. A stale price only makes deposits and liquidations wait.

**Unit.** Hours (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* Not part of the evidence bound.

**Where it matters.** [Price feeds: staleness](flows/price-feeds.md#staleness); [Liquidation: the liquidation delay](flows/liquidation.md#the-liquidation-delay).

<a id="max_chain_lag"></a>
### Monero lag allowed

Key: `max_chain_lag`

**What it controls.** How far the market's attestation may trail LEZ time before its chain counts as behind. While it is behind, no deadline that waits for Monero evidence is enforced, and once it catches up each such deadline is pushed back to [`payment_grace`](#payment_grace) after that moment.

**Default.** 52 hours / 50 minutes / 12 minutes: the attestation's challenge window (48 hours / 28.8 minutes / 5 minutes), a relay and finalize, the median of the last 60 timestamps, and a margin.

**Unit.** Hours (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* If the market's attestation checks proofs of work by fraud proofs, at least its challenge window plus 2 Monero blocks (`validate_for`, `ChainLagUnderWindow`). A lag under the window would leave the chain behind for good, and every deadline that waits for Monero would be refused.
* It should be longer than how far Monero block timestamps normally trail the clock (the median of the last 60 blocks, about an hour). The program does not check this.
* `redemption_period` and `payment_grace` must be at least this plus the confirmations' time (`PeriodUnderEvidence`).
* A longer lag is not free: it is part of the delay before a chain fact reaches LEZ, so the periods that wait for evidence grow with it.

**Where it matters.** [Overview: the chain-lag rule](protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero); [Liquidation: reports after a capped liquidation](flows/liquidation.md#reports-after-a-capped-liquidation); [Headers and disputes](flows/headers-and-disputes.md).

<a id="liquidation_delay"></a>
### Liquidation delay

Key: `liquidation_delay`

**What it controls.** Time between flagging an under-collateralised vault and liquidating it, so its operator can add collateral and the price can confirm the breach. A flag can be used from this delay to twice it after being set. Zero liquidates at once, with no flag.

**Default.** 1 hour / 5 minutes / 5 minutes: an operator's time to add collateral, and the price must be confirmed, so at least `max_price_age`.

**Unit.** Hours (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).

**Where it matters.** [Liquidation: the liquidation delay](flows/liquidation.md#the-liquidation-delay).

<a id="timelock"></a>
### Market timelock

Key: `timelock`

**What it controls.** The delay before one of the curator's changes takes effect, so holders and operators who disagree can leave first. A change can be executed once it is due, however long after: it does not expire, and stays until it is executed or cancelled. A change of the parameters is refused (`StaleParams`) if the parameters changed after it was proposed, so a later value is never overwritten by an older proposal. (The key is `timelock`. The app is renaming its label from "Timelock" to "Market timelock".)

**Default.** 10 days (240 hours) / 3 hours / 10 minutes: a redemption, its justification and a holder's look, with a margin. Regtest's 10 minutes is below a redemption and its justification: regtest alone skips that rule, so demos stay short, and holders on regtest may not be able to exit before a change applies.

**Unit.** Days on mainnet, hours or minutes on test networks (stored in milliseconds).

**Program checks.**

* At most 2^48 time units (`validate`).
* At least `redemption_period` plus `justification_period` (`validate_for`, `TimelockUnderExit`), so a holder can redeem before a change applies. No timelock at all is refused. **Not on regtest**, which skips this rule so demos stay short.
* The timelock in force when a change is executed decides its expiry.

**Where it matters.** [Markets: changes and the market timelock](flows/markets.md#changes-and-the-market-timelock); [Handover, leaving and removal: frozen rules](flows/handover-and-exit.md#leaving-and-removal).

## Confirmations and sizes

<a id="min_confirmations"></a>
### Monero confirmations

Key: `min_confirmations`

**What it controls.** How many blocks must sit on top of a Monero block before a transaction in it counts as evidence, for deposits, spends and reports. More confirmations protect against reorganisations; they also make deposits slower.

**Default.** 60 (2 hours) / 3 / 3. 3.3 times the deepest reorganisation seen (18 blocks, September 2025), the depth Monero uses for coinbase maturity. Blocks do not scale with the test networks' shorter times, so they take a small fixed count.

**Unit.** Blocks (a whole number).

**Program checks.**

* Below the attestation's fork bound, the deepest reorganisation it follows (`validate_for`, error `ConfirmationsPastForkDepth`). Deeper confirmations would protect against reorganisations the attestation never follows. The light client's default bound is 50 blocks, which would refuse the default of 60: an attestation for it is configured with a larger one ([Timing](timing.md): 120 on mainnet, 30 on a test network).
* `redemption_period` and `payment_grace` must leave room for it (`PeriodUnderEvidence`).
* A value of 1, or even 0, is allowed. Holders see it and stay away.

**Where it matters.** [Overview: what reads Monero, and how deep](protocol.md#what-reads-monero-and-how-deep); [Deposit: headers and confirmations](flows/deposit.md#3-headers-the-challenge-window-and-confirmations); [Headers and disputes: what makes it secure](flows/headers-and-disputes.md#what-makes-it-secure).

<a id="redemptions_per_period"></a>
### Redemptions per period

Key: `redemptions_per_period`

**What it controls.** How many redemptions a vault must pay per redemption period. More queue up, each due the redemption period divided by this number after the one before. It exists because one Monero transaction pays at most 15 outputs and its change is locked for 10 blocks.

**Default.** 2,500 / 30 / 15: 46% of what one output can pay in a redemption period (one transaction pays at most 15 outputs and its change is locked for 10 blocks), which keeps a redemption due every 2.9 minutes on mainnet.

**Unit.** A whole number.

**Program checks.**

* At least 1 (`validate`).
* The spacing is the redemption period divided by this, in whole time units, so a number larger than the period in milliseconds gives a spacing of zero.

**Where it matters.** [Redemption: the deadline](flows/redemption.md#1-requestredemption).

<a id="max_spend_fee"></a>
### Highest Monero fee on a spend

Key: `max_spend_fee`

**What it controls.** The highest Monero fee a justified spend of reserve outputs may pay. It keeps an operator from draining the reserve through the fee.

**Default.** 0.01 XMR (typical fees are well under 0.001 XMR).

**Unit.** XMR (stored in piconero: 1 XMR = 10^12 piconero).

**Program checks.**

* Any whole number of piconero that fits 64 bits (no other bound).
* Applies only to a transaction that spends registered outputs of the vault. A spend of the vault's reserve with a higher fee cannot be justified.

**Where it matters.** [Spends: the idea](flows/spends.md#the-idea); [Spends: justifying a spend](flows/spends.md#justifying-a-spend).

<a id="min_amount"></a>
### Smallest amount

Key: `min_amount`

**What it controls.** The smallest deposit, redemption or handover. A redemption or handover of **everything that is left** is exempt, so dust cannot keep a vault from closing. The deposit minimum has no such exception.

**Default.** 0.001 XMR.

**Unit.** XMR (stored in piconero).

**Program checks.**

* At least 1 piconero (`validate`), because a zero amount would divide by zero when a fee is prorated.

**Where it matters.** [Deposit: RequestDeposit](flows/deposit.md#1-requestdeposit); [Redemption: RequestRedemption](flows/redemption.md#1-requestredemption); [Handover](flows/handover-and-exit.md#handover-between-vaults).

<a id="max_per_operator"></a>
### Most one operator may back

Key: `max_per_operator`

**What it controls.** The market's cap per operator: the most any one operator's vault may owe, counting the zXMR issued, deposits in progress, redemptions not yet paid and handovers it accepted. It is the same for every approved operator: the curator's approval of an operator is yes or no, with no amount of its own. A vault's effective limit is the least of this cap and what its collateral covers at the secure ratio; collateral beyond the cap adds safety (it keeps the vault further from liquidation if the price drops) but no capacity. It spreads the market's risk over several operators: one operator's failure can cost holders at most this much.

**Default.** 1,000 XMR in the program. A market must declare one: there is no "no limit" value.

**Unit.** XMR (stored in piconero).

**Program checks.**

* At least [`min_amount`](#min_amount) (`validate`), so a deposit can fit under it.
* Checked at each deposit and each accepted handover (`OverCap`), together with the collateral check, on top of what the vault is committed to.
* Raising it goes through the timelock, like every parameter. The curator can **lower** it at once (`LowerMaxPerOperator`, which makes every pending replacement of the parameters stale (`StaleParams`), so one cannot quietly undo it; the value must be below the current one and at least `min_amount`), or on the timelock. A vault that is over a lowered cap keeps what it owes and keeps its collateral duties, but takes no deposit or handover until it is under the cap again. A curator who distrusts a single operator removes it (`RemoveOperator`, at once); an operator slashed for theft loses its approval.

**Where it matters.** [Deposit: RequestDeposit](flows/deposit.md#1-requestdeposit); [Markets: registering and approving an operator](flows/markets.md); [Handover](flows/handover-and-exit.md#handover-between-vaults).

## Not on this list

* **The exposure cap.** The program still has an optional cap on the zXMR all
  markets on one attestation may have in circulation, named when a market opens.
  The market wizard no longer sets it, so it is unused. A limit at the
  attestation level, tied to that attestation's security, is planned.
* **Per collateral token settings** (token, price feed, secure ratio,
  liquidation ratio, minimum collateral) and **per operator settings** (deposit
  terms) are not market parameters. They are set when a token is listed
  or an operator registers ([markets](flows/markets.md)). An operator's approval
  is yes or no; what each may back is the market's
  [`max_per_operator`](#max_per_operator). The program checks that
  the liquidation ratio is at most the secure ratio, which is at most 1,000,000
  basis points.

Full table with allowed ranges and the people who change each value:
[spec.md, Parameters](spec.md#parameters).
