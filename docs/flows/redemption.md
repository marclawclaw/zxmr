# Redemption: zXMR in, XMR out

Back to the [overview](../protocol.md).

Redeeming turns zXMR back into XMR. The holder burns zXMR and names a Monero
address. The operator pays that address from its reserve and proves it. If the
operator does not, the holder is paid in collateral instead, at a premium.

A market's zXMR is **fungible**: a holder may redeem against any vault of the
market that has issued enough, not only the vault that minted its tokens.
Holders therefore share the risk of all the market's operators
([funds](../funds.md#who-bears-a-loss)).

```mermaid
sequenceDiagram
    autonumber
    actor U as Redeemer
    participant B as Bridge
    actor O as Operator
    participant X as Monero chain
    U->>B: RequestRedemption with the vault, amount and a Monero address
    B-->>U: The zXMR is burned at once
    Note over B: The vault owes the amount, due in redemption_period
    O->>X: Pay exactly the amount to that address, change back to the reserve
    Note over X: Wait for min_confirmations
    O->>B: JustifySpend, or the multi-message form, with a Redemption claim
    Note over B: The output pays the address exactly,<br/>every other output is the reserve's change,<br/>the fee is within max_spend_fee
    Note over B: The redemption is Paid, the spent outputs are Spent,<br/>the change is registered
```

## The steps

### 1. `RequestRedemption`

The holder gives a vault, an amount and a Monero address. The program checks:

* the vault is active and has issued at least that much (beyond what it is
  handing over);
* the amount is at least [`min_amount`](../market-parameters.md#min_amount),
  unless it is **all** the vault has left to redeem, so no dust can keep a
  vault from closing;
* the address is valid and is not any vault's reserve (a payment to a reserve
  would look like a deposit). It must be a normal, safe address: a wallet
  refuses to pay an unsafe one, and accepting one would let a user force a
  default.

The zXMR is burned immediately. No fee is charged by the operator or the
curator, and no price is needed.

**The deadline.** The operator has
[`redemption_period`](../market-parameters.md#redemption_period) to pay. If
many redemptions queue at one vault, each is due at least
`redemption_period / redemptions_per_period` after the vault's previous one:

```text
deadline = max( now + redemption_period ,
                previous redemption's deadline + redemption_period / redemptions_per_period )
```

This is because one Monero transaction pays at most 15 outputs and its change
is locked for 10 blocks, so only a bounded number can be paid per period from
one output. See
[`redemptions_per_period`](../market-parameters.md#redemptions_per_period).

### 2. The operator pays

The operator sends **exactly** the amount to the address, from the reserve. It
then **justifies** the spend with `JustifySpend`, which marks the redemption
paid. A payment proof for a redemption satisfies only that redemption. Every
other output of the transaction must be change back to the reserve, with its
key image registered. How justification works, and why payments must be exact,
is on [spends of reserve outputs](spends.md).

The operator may also pay from a wallet outside the reserve. Then the
transaction spends no registered output and only needs to claim its redemption
outputs.

### 3. When the operator does not pay

```mermaid
stateDiagram-v2
    [*] --> Pending: RequestRedemption, zXMR burned
    Pending --> Paid: JustifySpend with a Redemption claim
    Pending --> Defaulted: ClaimRedemptionDefault after the deadline
    Paid --> Pending: a reorganisation orphans the paying block
    Defaulted --> LateSettled: a late payment justified once
    LateSettled --> Defaulted: a reorganisation orphans the late payment
    Paid --> [*]
    Defaulted --> [*]
    LateSettled --> [*]
```

After the deadline, anyone may call `ClaimRedemptionDefault` (subject to the
[chain-lag rule](../protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero)).
The redeemer is paid from the vault's collateral:

* the amount's value at the price **plus**
  [`penalty_bps`](../market-parameters.md#penalty_bps), capped at the vault's
  collateral;
* at the current price, or the last price if the feed is stale, so a dead feed
  cannot let an operator ignore what it owes;
* the market's first-loss stake is not used.

The operator **keeps the XMR**: a default is a forced sale of that XMR to the
vault's collateral at a premium. The operator may release the left-over
outputs (`ReleaseOutput`). A late payment can still be shown once, so that
the Monero transaction carrying it is justified. It does not undo the
default: the redeemer keeps both. That is the operator's penalty for being
late.

If the vault was **liquidated**, redemption works differently: holders burn
zXMR with `RedeemLiquidated` and are paid at the liquidation's frozen rate
([liquidation](liquidation.md#how-holders-are-paid)).

## What makes it secure

* **The redeemer is paid in XMR or in collateral.** If the operator pays, the
  payment is proven exact. If not, anyone claims the default and the redeemer
  gets collateral worth more than the XMR. This needs the vault's collateral to
  cover it at the secure ratio, and someone to claim (the redeemer will).
* **The address is the redeemer's.** The payment proof is tied to the address
  named in the request, and to the amount.
* **Deadlines wait for Monero.** A payment made on time is not lost because
  relayers lagged: the chain-lag rule holds the default off
  ([overview](../protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero)).

See also [spends](spends.md#what-makes-it-secure).

## Instructions

`RequestRedemption`, `ClaimRedemptionDefault`, `JustifySpend` (and its
multi-message form), `ReleaseOutput`.

Code: [`redeem.rs`](../../crates/zxmr-core/src/redeem.rs),
[`spend.rs`](../../crates/zxmr-core/src/spend.rs). Specification:
[spec.md, Redemption](../spec.md#redemption-burn).
