# Liquidation and settlement

Back to the [overview](../protocol.md).

A vault is **liquidated** when it can no longer be trusted to back what it owes,
or when it has settled. Its collateral is frozen and pays everything the vault
owes at **one rate**. There is no auction: nobody buys the collateral. It is
paid to claimants pro rata.

## Five ways in

| Trigger | Instruction | Reason | Most paid per XMR | The rest of the collateral goes to |
|---|---|---|---|---|
| An unjustified spend, after its report | `Slash` | Theft | no cap | the reporter, as rounding, after all claims |
| A paid handover whose key image was never registered | `SlashHandover` | Unregistered handover | no cap | the caller of `SlashHandover`, after all claims |
| Collateral below the liquidation ratio | `LiquidateUndercollateralized` | Under-collateralised | the price plus [`penalty_bps`](../market-parameters.md#penalty_bps) | the operator, at the sweep |
| Exit deadline passed with obligations left | `LiquidateExited` | Expired | the price plus `penalty_bps` plus [`removal_penalty_bps`](../market-parameters.md#removal_penalty_bps) | the operator |
| The operator announced a settlement, then anyone settled | `SettleExit` | Settled | the price, no penalty | the operator |

In the three capped liquidations the operator **keeps the XMR** in its
reserve: the liquidation is in effect the vault's collateral buying the zXMR at
a premium (or at the price, for a settlement).

```mermaid
flowchart TD
    S["Slash or SlashHandover<br/>unjustified spend, unregistered handover"] --> LT["Liquidated for theft<br/>rate: collateral left over obligations, no cap"]
    F["FlagUndercollateralized, then after liquidation_delay<br/>LiquidateUndercollateralized"] --> LU["Liquidated, under-collateralised<br/>rate capped at price plus penalty"]
    RM["LiquidateExited<br/>exit deadline passed"] --> LR["Liquidated after its exit deadline<br/>rate capped at price plus penalty plus removal penalty"]
    SR["AnnounceSettlement, then SettleExit"] --> LS["Settled<br/>rate capped at the price"]
    LU -.->|"a report opened meanwhile ends in a slash"| LT
    LR -.->|"a report opened meanwhile ends in a slash"| LT
    LS -.->|"a report opened meanwhile ends in a slash"| LT
    LT --> ST["The vault's share of the first-loss stake covers any shortfall"]
    LU --> ST
    LR --> ST
    LS --> ST
    ST --> SET["Each claim is paid at the rate"]
    SET --> SW["SweepLiquidated, once all is settled"]
```

## The liquidation delay

One price print must not liquidate a vault. Anyone may **flag** a vault whose
collateral, at a fresh price, is below its liquidation ratio. It can be
liquidated from [`liquidation_delay`](../market-parameters.md#liquidation_delay)
after the flag until twice that, and only if a price **set since the flag**
still shows the breach. Meanwhile the operator can add collateral, which
clears the flag once the vault is healthy again. With a delay of zero no flag
is needed.

```mermaid
sequenceDiagram
    autonumber
    actor Any as Anyone
    actor O as Operator
    participant B as Bridge
    participant F as Feed
    Any->>B: FlagUndercollateralized
    B->>F: Reads the price (must be fresh)
    Note over B: Below the liquidation ratio, so flagged at time t
    alt the operator tops up in time
        O->>B: AddCollateral
        Note over B: Healthy at a fresh price, so the flag is cleared
    else it does not
        Note over B,F: A new price is posted after t and still shows the breach
        Any->>B: LiquidateUndercollateralized, between t plus delay and t plus twice the delay
        Note over B: Frozen rate, stake drawn if short
    end
```

A lapsed flag (more than twice the delay old) can be set again. An open
spend report does **not** stop a liquidation, or an operator could keep a
self-spend reported to stay unliquidated while the price runs away. The
liquidation's payouts wait for the report instead.
A liquidation is also refused while a handover paid to the vault is past its
key image deadline: a thief must be slashed, not bought out.

## Settlement: AnnounceSettlement, then SettleExit

This is how a leaving or removed operator exits without the removal penalty
when holders keep their zXMR and no other vault can take a handover.

```mermaid
sequenceDiagram
    autonumber
    actor O as Operator
    participant B as Bridge
    participant F as Feed
    actor Any as Anyone
    Note over O,B: The vault is exiting and owes something
    O->>B: AnnounceSettlement
    Note over B: Records the time. It cannot be taken back or repeated.<br/>Until settled, the vault works as before.
    Note over F: A price is observed more than 30 blocks of time later, about an hour
    Any->>B: SettleExit
    Note over B: Liquidated as Settled, rate capped at the price, no penalty
    Note over O,B: Spends of the reserve may still be reported for a while,<br/>and payouts wait for that
```

The delay exists so the operator does not choose its price: it commits before
the price is known, and from the first price that counts, any holder may
settle if the operator waits for a better one. A holder or watcher that wants
this protection must act: if nobody calls `SettleExit`, the operator settles
when it likes. The code has no deadline on `AnnounceSettlement`: it may be sent
after the exit deadline until someone calls `LiquidateExited`.

## Theft (slash)

When `Slash` converts or creates a theft liquidation, the **reporter reward** is
paid first: [`reporter_reward_bps`](../market-parameters.md#reporter_reward_bps)
of the vault's collateral. The collateral left pays holders pro rata at **no cap**. The
[funds page](../funds.md#a-vaults-collateral-after-a-theft) shows the split.

A liquidation for theft (`Slash`, `SlashHandover`, a capped liquidation converted by a slash) also
takes away the operator's **approval** in the market, and drops any approval of it waiting on the
timelock: the operator cannot register a new vault and take deposits unless the curator approves it
again, through the timelock. A vault that closes or leaves, or is liquidated for another reason,
leaves the approval as it was.

## Reports after a capped liquidation

A spend can be reported only once its block is final and deep enough, which
takes about an hour. Without more time, an operator could spend its reserve and
get its vault liquidated at a capped rate before anyone could report it, then
take the rest of its collateral back.

So after a capped liquidation (under-collateralised, expired or settled) at
time `at`, spends of the vault's live outputs can still be reported until:

```text
end = at + max_chain_lag + payment_grace
```

* **Nothing is paid out** of the vault until then: no `RedeemLiquidated`, no
  default claim, no late `ProveDeposit`, no sweep.
* If the attestation was more than `max_chain_lag` behind at `end`, reports
  stay open until `payment_grace` after it catches up.
* If it never catches up, they end at `end + removal_notice`, so a dead
  attestation does not lock collateral for good.
* A report opened in that time is handled as usual. Payouts wait for it, and a
  slash turns the liquidation into a theft liquidation.
* A theft liquidation has no wait: it pays at once.

See [`max_chain_lag`](../market-parameters.md#max_chain_lag),
[`payment_grace`](../market-parameters.md#payment_grace) and
[`removal_notice`](../market-parameters.md#removal_notice). The periods are the
ones in force when the vault was liquidated.

## How holders are paid

At liquidation the program freezes: the vault's collateral `L_C`, what it owes
`L_O` (zXMR issued, paid deposits awaiting a key image, redemptions not yet
paid, handovers it accepted), the rate cap if any, and the stake drawn `L_S`.
A claim of `a` piconero is then paid:

```text
collateral = min( a * L_C / L_O , a * cap , collateral left )
stake      = min( a * L_S / L_O , stake left )
```

Rounded down, so the sum never exceeds the pool. Every holder of the market's
zXMR, every pending redeemer and every depositor awaiting a key image is paid
at the same rate. Claims are made with:

| Who | Instruction |
|---|---|
| A holder of the market's zXMR (any holder, any liquidated vault) | `RedeemLiquidated` |
| A redeemer whose request was pending | `ClaimRedemptionDefault` |
| A depositor whose proven payment awaits its key image | `ClaimDepositDefault` |
| A depositor who proves a payment after the liquidation | `ProveDeposit` (whole bond back, and a share paid from what would go to the operator) |

`RedeemLiquidated` leaves out what the vault set aside for an accepted
handover, which may be paid already: it is free once somebody sends
`CancelHandover`, which anyone may at once on a liquidated vault.

When everything is settled, `SweepLiquidated` (anyone) pays out the rest:
collateral to the operator (to the reporter after a theft), unused stake back
to the market's stake, outputs released, the reserve's spend key freed. The
operator may then open a new vault in the market.

### Drawing the first-loss stake

If the collateral at the liquidation price is worth less than what the vault
owes, the market's stake covers the difference, converted at the two feeds'
prices, up to the vault's **share** of the stake:

```text
owed  = value of the vault's obligations at the price
short = (owed - collateral) in the stake token
share = stake * obligations / (obligations of the market's other operating vaults + obligations)
draw  = min( short , share )
```

So one vault's failure cannot drain the stake the other vaults' holders rely
on. A liquidation with a shortfall needs a fresh price of the stake token, so
whoever liquidates cannot skip the stake by picking a moment when its price is
stale. A slash never waits for a price: if the price is stale, the liquidation
is marked pending and anyone calls `DrawStake` later. Claims paid before that
get no share of the stake.

### Who bears a loss

A market's zXMR is fungible. A holder of a failed vault's zXMR may redeem from
a healthy vault first and be paid in XMR at par. Whoever redeems last is left
with the failed vault's rate. The loss is absorbed in this order: the failing
vault's collateral, then its share of the stake, then the market's zXMR
holders in proportion to what they have not redeemed.

## What makes it secure

* **Collateral covers what is owed.** A vault takes deposits only while its
  collateral at the secure ratio covers everything it owes. Between the secure
  ratio and the liquidation ratio there is a margin for price moves.
* **Someone flags and liquidates in time.** Nobody is paid to liquidate. The
  protocol relies on holders, redeemers, the curator (whose stake pays for a
  late liquidation) and watchers. At least one of them must act.
* **The price is right and fresh.** Liquidations wait for a fresh price. A dead
  feed blocks them until the curator replaces it
  ([price feeds](price-feeds.md#what-makes-it-secure)).
* **The collateral did not gap.** If the collateral's price falls further
  between the last healthy price and the liquidation than the margin plus the
  stake's share covers, holders absorb the rest.
* **The attestation is sound.** Reports and proofs read it
  ([headers and disputes](headers-and-disputes.md#what-makes-it-secure)).

Specification: [spec.md, Liquidation](../spec.md#liquidation). Code:
[`liquidation.rs`](../../crates/zxmr-core/src/liquidation.rs),
[`state.rs`](../../crates/zxmr-core/src/state.rs).
