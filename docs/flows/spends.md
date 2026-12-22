# Spends of reserve outputs: justification, reports and theft

Back to the [overview](../protocol.md).

Monero has no scripts, so whoever holds the reserve's key can move its XMR.
zXMR does not stop that. It makes an **unauthorised** spend provable and
costly. This page is the heart of that: how the operator shows a spend was
legitimate, how anyone reports one that was not, and what happens next.

## The idea

Every output in a reserve has a key image, which Monero publishes when the
output is spent. The operator registers the key image of each output it
receives (a deposit, change, a handover, a surplus). So when a registered
output is spent, anyone can see it on Monero and prove it to LEZ.

A spend is **legitimate** only if the operator can show, for **every output of
the transaction**, one of three uses:

1. a payment to a redemption of this vault, of **exactly** the amount owed, to
   the address the redeemer named;
2. a payment of **exactly** an accepted handover's amount to the accepting
   vault's reserve address;
3. **change** returned to this vault's own reserve address, with its key image
   registered in the same justification.

The fee must be at most [`max_spend_fee`](../market-parameters.md#max_spend_fee),
the transaction must have no `unlock_time`, and it must be confirmed with
[`min_confirmations`](../market-parameters.md#min_confirmations).
Payments are exact so that an operator cannot open a small redemption for
itself and overpay it to empty the reserve.

```mermaid
flowchart TD
    S["A confirmed Monero transaction spends<br/>a live registered output of a vault"] --> J{"Does the operator justify it?"}
    J -->|"yes: every output is claimed"| OK["Spent outputs are marked spent<br/>Paid redemptions are marked paid<br/>Change is registered"]
    J -->|"no"| R{"Did anyone report it?"}
    R -->|"no report"| N["Nothing happens yet.<br/>The operator can still justify later."]
    R -->|"report: ReportSpend"| D["A challenge opens<br/>for justification_period"]
    D -->|"operator justifies in time"| OK
    D -->|"deadline passes"| SL["Slash: the vault is liquidated for theft"]
    SL --> P["Reporter gets reporter_reward_bps of the collateral<br/>The rest pays holders pro rata<br/>The first-loss stake covers any shortfall"]
```

## Justifying a spend

`JustifySpend` shows the whole spend in one message: the transaction, its
inclusion proof, and one claim per output with a payment proof made for this
spend. The program checks every claim and applies the result: the spent
outputs become **spent**, paid redemptions become **paid**, change outputs are
registered **live**, and an open report on this spend becomes **justified**.

A justified spend with a handover claim also moves the obligations to the
accepting vault ([handover](handover-and-exit.md#handover-between-vaults)).

### In several messages

A spend with several outputs costs more than one LEZ transaction can run
(each payment proof is about 2.7 million cycles and each key image proof about
3.1 million, against a cap of 10 million). So the same justification can go
over several messages:

```mermaid
sequenceDiagram
    autonumber
    actor O as Operator
    participant B as Bridge
    O->>B: OpenJustification with the transaction and its inclusion proof
    Note over B: Checks the transaction, stores it as pending
    loop one per claimed output
        O->>B: ClaimSpendOutput with a payment proof and what it is for
    end
    loop one per change output
        O->>B: RegisterChangeKeyImage with the key image and its proof
    end
    O->>B: SettleJustification
    Note over B: Checks everything again against the current state,<br/>and the block must still be in the main chain.<br/>Then applies it as JustifySpend would.
```

`CancelJustification` drops a pending justification to start again. A
justification in progress answers no report: only the final
`SettleJustification`, within the report's period, closes one.

## Reporting a spend

`ReportSpend` is open to anyone. The caller is recorded as the **reporter**.
The program checks that the transaction is confirmed, was not justified, was
not reported before, and spends a live registered output of this vault. It
then opens a **challenge** with the deadline
[`justification_period`](../market-parameters.md#justification_period).

```mermaid
stateDiagram-v2
    [*] --> Open: ReportSpend, deadline is now plus justification_period
    Open --> Justified: JustifySpend or SettleJustification of that transaction
    Open --> Slashed: Slash after the deadline
    Justified --> [*]
    Slashed --> [*]
```

An open report has consequences for the vault: it cannot withdraw collateral,
close, or release an output, and it cannot accept a handover. These keep
the collateral in place while the question is open.

A justification **still counts after the deadline**, until `Slash` is called:
evidence of a legitimate spend is not overruled by a missed deadline.

## Slashing

After the deadline, anyone calls `Slash`, subject to the
[chain-lag rule](../protocol.md#deadlines-run-on-lez-time-and-some-wait-for-monero).
The vault is **liquidated for theft**:

* the **recorded reporter**, not the caller, receives
  [`reporter_reward_bps`](../market-parameters.md#reporter_reward_bps) of the
  vault's collateral;
* the rest settles the vault's obligations **pro rata**, with **no cap** on the
  rate;
* if the collateral is worth less than what the vault owed, the market's
  first-loss stake covers the shortfall, up to the vault's share of it;
* what is left after everything is settled (rounding) goes to the reporter.

Details and the pie chart of the split: [liquidation](liquidation.md#theft-slash)
and [funds](../funds.md#a-vaults-collateral-after-a-theft).

A vault that was already liquidated at a capped rate (under-collateralised, or
past its exit deadline) can still be **reported for a while** after that, for
spends of outputs that were live. Without that, a thief could spend its
reserve and have its vault liquidated at a capped rate before anyone could
report, and get the rest of its collateral back. A slash in that window turns
the capped liquidation into a theft liquidation
([liquidation](liquidation.md#reports-after-a-capped-liquidation)).

`SlashHandover` is the same punishment for a vault that never registered the
key image of a handover paid into its reserve. There is no report in that
case, so the **caller** receives the reporter's reward.

## Reorganisations

A justified spend is recorded with the block it was in. If that block is later
orphaned by a Monero reorganisation, and the operator spends the same output
again differently, anyone can report the new spend. Reporting it **undoes**
the old justification: the outputs it spent become live again, the
redemptions it paid become pending again (due `redemption_period` after the
report), and the new spend must justify them. Handovers it paid stay paid.
This applies only to a vault that is not liquidated, and only if the
attestation says the old block is orphaned (an unknown block proves nothing).

## Output states, and surplus outputs

```mermaid
stateDiagram-v2
    [*] --> Live: key image registered by a deposit, change, handover or surplus
    Live --> Spent: JustifySpend of a transaction that spends it
    Live --> Released: ReleaseOutput, CloseVault or SweepLiquidated
    Spent --> Live: a report shows the justifying block was orphaned
    Released --> [*]
```

* `RegisterSurplusOutput` registers an output paying the reserve that is not a
  deposit, such as XMR the operator adds to cover Monero fees. Nothing is
  minted.
* `ReleaseOutput` stops watching an output the vault does not need. It is
  allowed only if the vault's other live outputs still hold at least what it
  owes. It is how an operator takes back XMR left behind by a redemption that
  was paid in collateral.

## What makes it secure

* **A theft leaves a public trace.** The operator cannot spend a registered
  output without publishing its key image, and the bridge acts on a transaction
  **included in Monero's chain**. No vote is needed.
* **Someone reports it.** The protocol relies on at least one honest party
  (a holder, a watcher, the curator) noticing a spend of a registered output and
  calling `ReportSpend`, then `Slash` once the deadline passes. Reporting is open
  to anyone and pays the reporter reward. Registering every output's key image
  is what makes a spend visible: an operator that does not register a deposit's
  key image is punished by the deposit default instead.
* **The operator has a fair chance to justify.** It has `justification_period`
  and the justification still counts after the deadline until someone slashes.
* **Collateral is still there.** A vault with an open report cannot withdraw,
  close or release outputs. The collateral exceeded the XMR's value at entry
  (the secure ratio), so theft costs more than it takes, unless the operator
  also reports its own theft (see the
  [reporter reward](../market-parameters.md#reporter_reward_bps)).
* **The attestation is sound,** and the confirmation depth is deep enough that
  the spend cannot be undone
  ([headers and disputes](headers-and-disputes.md#what-makes-it-secure)).
* **The operator's wallet is its own custody.** The XMR is as safe as the
  reserve wallet. Operators who let a node make payouts without a person
  confirming keep the wallet unlocked, which is a **hot wallet**: a compromise
  of the node can spend it ([automation](../protocol.md#automation-and-hot-wallets)).

## Instructions

`JustifySpend`, `OpenJustification`, `ClaimSpendOutput`,
`RegisterChangeKeyImage`, `SettleJustification`, `CancelJustification`,
`ReportSpend`, `Slash`, `SlashHandover`, `RegisterSurplusOutput`,
`ReleaseOutput`.

Code: [`spend.rs`](../../crates/zxmr-core/src/spend.rs),
[`vault.rs`](../../crates/zxmr-core/src/vault.rs). Specification:
[spec.md, Spends, justifications and theft](../spec.md#spends-justifications-and-theft).
