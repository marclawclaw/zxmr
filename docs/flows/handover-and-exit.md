# Handover, leaving and removal

Back to the [overview](../protocol.md).

An operator that wants out, or that the curator removes, cannot just take its
collateral: its vault backs zXMR holders. The vault **winds down** until it
owes nothing. One of the ways to do that is a **handover**: moving obligations,
and the XMR behind them, to another vault of the same market.

## Handover between vaults

The old operator asks to hand over an amount. Another operator of the same
market accepts with its vault. The old reserve then pays the new reserve on
Monero, the old operator justifies that payment, and the new operator
registers the key image of the output it received.

```mermaid
sequenceDiagram
    autonumber
    actor A as Old operator
    participant B as Bridge
    actor N as New operator
    participant X as Monero chain
    A->>B: RequestHandover with an amount, locking a handover bond
    Note over B: Nothing is set aside yet, redemptions go on
    N->>B: AcceptHandover with its own vault
    Note over B: The amount is set aside on both vaults.<br/>The new vault holds the capacity,<br/>the old vault cannot redeem it away.
    A->>X: Pay exactly the amount to the new reserve, change to the old reserve
    Note over X: Wait for min_confirmations
    A->>B: JustifySpend with a Handover claim
    B-->>A: Handover bond returned
    Note over B: The obligation moves: the old vault owes less, the new owes more
    N->>B: RegisterHandoverKeyImage
    Note over B: The new reserve's XMR is now watched
```

### The bond

The old operator locks a **handover bond**: [`handover_bond_bps`](../market-parameters.md#handover_bond_bps)
of the collateral backing the amount, in the vault's collateral token. It needs
no price, so a vault whose feed has stopped can still hand over. If the old
operator never pays, the bond goes to the accepting operator for the capacity
it held idle.

### What the acceptor must have

The accepting vault must be in the same market, active and not winding down,
with no spend report open, a collateral token that is not retired, an approved
operator whose vault stays within the market's cap per operator with the amount, and collateral that covers everything it
owes plus the amount at the secure ratio at a fresh price.

### States and who may cancel

```mermaid
stateDiagram-v2
    [*] --> Requested: RequestHandover, bond locked
    Requested --> Accepted: AcceptHandover by another vault
    Requested --> Cancelled: CancelHandover, bond back to the old operator
    Accepted --> Paid: JustifySpend with a Handover claim, bond back to the old operator
    Accepted --> Stranded: JustifySpend, the accepting vault is no longer active
    Accepted --> Cancelled: CancelHandover
    Paid --> Done: RegisterHandoverKeyImage
    Paid --> Paid: SlashHandover after key_image_period, the accepting vault is liquidated
    Done --> [*]
    Cancelled --> [*]
    Stranded --> [*]
```

| State | Who may cancel | When | The bond goes to |
|---|---|---|---|
| Requested | the old operator | any time | the old operator |
| Requested | anyone | the old vault stopped operating | the old operator |
| Accepted | the old operator | the accepting vault stopped operating or has a spend report open: it should not pay a vault that may be slashed | the old operator |
| Accepted | anyone | `handover_period` plus `payment_grace` passed, subject to the chain-lag rule, or at once if the old vault stopped operating | the accepting operator, or the old operator if the accepting vault stopped operating |

The old vault has [`handover_period`](../market-parameters.md#handover_period)
to pay, plus [`payment_grace`](../market-parameters.md#payment_grace) for the
payment to confirm.

### If the new operator stays silent

Once the payment is justified, the new reserve holds XMR that backs zXMR but
whose key image is unregistered, so nobody can watch it. If the new operator
does not register the key image within
[`key_image_period`](../market-parameters.md#key_image_period), anyone calls
`SlashHandover`: the accepting vault is forfeited as for a theft, and the
**caller** receives the reporter reward
([spends](spends.md#slashing)).

### If the acceptor is liquidated meanwhile

A liquidation already counted accepted handovers. If the payment arrives, it
still justifies and the obligation still moves (the handover is **stranded**):
the liquidated vault's collateral settles it, and its operator keeps the XMR.

A handover is also how operators rebalance: moving obligations from a vault
whose collateral runs low to one with room.

## Leaving and removal

```mermaid
stateDiagram-v2
    [*] --> Active
    Active --> Exiting: Leave by the operator, or RemoveOperator by the curator
    Exiting --> Closed: redeemed or handed over, then CloseVault
    Exiting --> Exiting: AnnounceSettlement
    Exiting --> Liquidated: SettleExit, anyone, after the announcement
    Exiting --> Liquidated: LiquidateExited, anyone, after the deadline
    Closed --> [*]
    Liquidated --> [*]
```

Either the operator (`Leave`) or the curator (`RemoveOperator`) moves the
vault to **exiting**, at once:

* it takes no new deposits and accepts no handovers;
* redemptions, spends, justifications and default claims work as before;
* a **deadline** is set at [`removal_notice`](../market-parameters.md#removal_notice)
  from now;
* the market's parameters are **frozen** for the vault as they are now. A
  curator's change executed later, even one proposed earlier, does not reach
  it. Without that, a curator holding zXMR could raise the penalty and shorten
  the periods, redeem a little, and claim the whole vault.

A removal of a vault that is already leaving keeps its deadline and frozen
rules. The removal never takes XMR away from the operator.

The vault can wind down by:

1. **Redemptions.** Holders redeem against it as usual.
2. **Buy-back.** The operator buys zXMR and redeems it against its own vault, to
   an address of its own other than the reserve.
3. **Handover** to another vault (above).
4. **Settlement** (`AnnounceSettlement`, then `SettleExit`): everything it owes
   is paid in collateral at the price, with no penalty. See
   [liquidation](liquidation.md#settlement-announcesettlement-then-settleexit).

When it owes nothing, and has no report open, the operator calls
`CloseVault`: all its collateral comes back, its registered outputs are
released, its reserve's spend key is freed, and it can register again. There
is no delay.

If it still owes something at the deadline, anyone calls `LiquidateExited`
(subject to the chain-lag rule): holders are paid at the price plus
`penalty_bps` plus `removal_penalty_bps`, and the operator keeps the rest of
its collateral and the XMR. The removal penalty goes to holders through the
rate, never to the curator. A leaving operator that misses its deadline pays
it too, not only a removed one.

Neither liquidation is possible while a handover paid to the vault is past its
key image deadline.

## What makes it secure

* **A removed operator has a way out.** It has
  `removal_notice` and three routes (redeem, hand over, settle). The removal
  penalty is for operators that let the deadline pass.
* **The curator cannot profit from a removal.** The penalty goes to holders.
  The exit rules are frozen when it starts. Settlement gives the operator a way
  out even if the curator blocks every handover by lowering the market's cap per operator.
* **Someone calls the permissionless steps.** Cancelling stuck handovers,
  `SlashHandover`, `SettleExit` and `LiquidateExited` need at least one honest
  holder, watcher or the curator to act. Nobody is paid for these.
* **The attestation is sound**, since every payment in a handover is proven
  against it ([headers and disputes](headers-and-disputes.md#what-makes-it-secure)).

Code: [`handover.rs`](../../crates/zxmr-core/src/handover.rs),
[`vault.rs`](../../crates/zxmr-core/src/vault.rs). Specification:
[spec.md, Handover](../spec.md#handover) and
[Exit and closing](../spec.md#exit-and-closing). Longer discussion:
[curated markets](../curated-markets.md#removing-an-operator).
