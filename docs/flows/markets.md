# Opening a market and approving an operator

Back to the [overview](../protocol.md).

A market is one curator's rules, one zXMR token, and a set of vaults. This page
covers how a market opens, how an operator joins, how the curator changes the
rules, and what a vault's life looks like from registration to closing.

## Opening a market

Anyone may open a market and becomes its curator. The curator names:

* the **attestation** the market trusts for Monero's chain, by its program
  account and the hash of its config. This is fixed for the market's life.
  There is no instruction to change it. A market moves to another attestation
  by being replaced;
* the Monero **network** (mainnet, stagenet or testnet);
* the **parameters** (the 22 numbers in [market parameters](../market-parameters.md));
* one to sixteen **collateral tokens**, each with a price feed, a secure
  ratio, a liquidation ratio and a minimum collateral;
* which token holds the **first-loss stake**, and how much to lock now (zero
  is allowed).

```mermaid
sequenceDiagram
    autonumber
    actor C as Curator
    participant B as Bridge
    participant A as Attestation
    participant T as Token programs
    C->>B: OpenMarket with the attestation choice, params, collaterals, stake
    B->>A: Read the attestation config (checked by Expect)
    Note over B: The config hash must be the one named,<br/>its network must be the market's,<br/>its clock unit must be the bridge's,<br/>and it must check proofs of work<br/>(unchecked only in a devnet build)
    Note over B: params.validate_for the attestation:<br/>confirmations under the fork bound,<br/>periods within the header retention
    Note over B: 1 to 16 collaterals, ratios in order,<br/>no token listed twice
    B->>T: Lock the stake from the curator into the market escrow
    B-->>C: The market id, which also names its zXMR token
    Note over C,T: Anyone may later send CreateToken for the market,<br/>before its first deposit is minted
```

The program checks consistency, not policy. A market with one confirmation or
no timelock is allowed: holders see the rules and stay away. What the
parameters are checked against is on each section of
[market parameters](../market-parameters.md).

What the program does **not** check at opening: that the feeds exist (they are
checked at first use), and any minimum for the stake or the ratios.

Instructions: `OpenMarket`, and `CreateToken` (a message of the program, not
an instruction).

## Registering a vault and approving the operator

An operator does not need approval to register. The vault then **waits**: it
takes no deposit and no handover, and its operator may close it at once and
take all its collateral back. The curator's approval can come before or after
registration. Once the operator is approved, the vault takes deposits.

```mermaid
sequenceDiagram
    autonumber
    actor O as Operator
    actor C as Curator
    actor Any as Anyone
    participant B as Bridge
    O->>B: RegisterVault with collateral, reserve address, ownership signature, terms
    Note over B: The vault waits, nothing issued yet
    C->>B: Propose ApproveOperator with the operator
    Note over B: Pending until the market timelock passes
    Any->>B: Execute the change, once it is due
    Note over B: The operator is approved,<br/>the vault now takes deposits up to the market's cap per operator
```

`RegisterVault` checks, among others:

* the operator has no other open vault in this market;
* the collateral token is listed and not retired, and the amount reaches that
  token's `min_collateral`;
* the vault's deposit **terms** (bond and operator fee) fit the market: the
  two fees together are at most the bond, and the bond is at most
  [`max_bond_bps`](../market-parameters.md#max_bond_bps);
* the reserve is a standard Monero address (not a subaddress), with canonical
  keys, and no other open vault uses its spend key;
* the **ownership signature**: the reserve wallet signs a fixed text with its
  spend key, naming the market and the operator, so nobody can claim an
  address it does not control or replay another operator's claim.

Approval is yes or no: it carries no amount. The most a vault may owe,
counting deposits in progress and handovers it accepted, is the market's **cap
per operator**, the same for every operator
([`max_per_operator`](../market-parameters.md#max_per_operator)), and in any
case what its collateral covers at the secure ratio. The curator changes the
cap through the timelock, like any parameter. A curator who distrusts one
operator removes it, at once.

Instructions: `RegisterVault`, `Propose` with `ApproveOperator`, `Execute`,
`CancelChange`, `SetDepositTerms`, `AddCollateral`,
`WithdrawCollateral`, `SetAcceptingDeposits`, `CloseVault`.

## Changes and the market timelock

Almost every change to a market waits for the **market timelock**
([`timelock`](../market-parameters.md#timelock)), so holders and operators who
disagree can leave first. Only the curator proposes. Anyone executes.

```mermaid
stateDiagram-v2
    [*] --> Pending: Propose, due at now plus timelock
    Pending --> Cancelled: CancelChange by the curator
    Pending --> Due: the due time is reached
    Due --> Executed: Execute by anyone, checked again
    Executed --> [*]
    Cancelled --> [*]
```

| Waits for the timelock (`Propose`, then `Execute`) | Takes effect at once |
|---|---|
| `ApproveOperator`: approve an operator | `RaiseMinStake`: raise the stake minimum (any pending `SetParams` becomes stale) |
| `SetParams`: replace all the parameters (the cap per operator included) | `LowerMaxPerOperator`: lower the cap per operator (any pending `SetParams` becomes stale) |
| `ListCollateral`: accept another collateral token | `RetireCollateral`: stop taking a collateral token (not the stake's) |
| `SetFeed`: point a collateral at another price feed | `RemoveOperator`: start winding an operator's vault down |
| `SetMinCollateral`: change a token's minimum collateral | `AddStake`: anyone adds to the stake |
| `Unstake`: withdraw stake | |

The rule behind the right-hand column: a change that only lowers risk applies
at once. Everything else waits, including changes that protect holders but
cost operators, such as higher penalties, so an operator can leave before they
apply.

Further rules:

* A change does not expire: once due it can be executed whenever, by anyone,
  and **stays executable until it is cancelled**. The curator should cancel
  the ones they no longer want: the app lists every pending change (the
  operators' approvals on the Operators page, the rest on Parameters and
  Balances), each with Cancel. Two `SetParams` waiting at once exclude each
  other: whichever is executed first makes the other stale, and the app says so. A `SetParams` carries all the parameters,
  so one proposed before they changed (another `SetParams` executed, the stake
  minimum raised or the cap per operator lowered at once) is refused as
  **stale** (`StaleParams`) and has to be cancelled and proposed again: an old
  proposal never undoes a newer value. Of two proposals for the same
  collateral's feed or minimum, executing the newer drops the older.
* A change is checked when proposed and again when executed.
* At most 16 changes wait at once.
* `Unstake` is refused if it would leave the stake below what the market's
  supply needs ([`min_stake_bps`](../market-parameters.md#min_stake_bps)).
* The curator cannot touch any reserve's XMR or any vault's collateral, mint
  zXMR, or pay itself a penalty.

## Removing an operator

`RemoveOperator` is immediate. The approval and any pending approval go. If
the operator has a vault, it stops taking deposits and must owe nothing
within [`removal_notice`](../market-parameters.md#removal_notice), under the
rules of that moment. Removal never moves XMR. The vault winds down by
holders redeeming, by a handover, or by settlement; what happens at the
deadline is on
[handover, leaving and removal](handover-and-exit.md).

## A vault's life

```mermaid
stateDiagram-v2
    [*] --> Waiting: RegisterVault, operator not approved
    [*] --> Active: RegisterVault, operator approved
    Waiting --> Active: ApproveOperator executed
    Waiting --> Closed: CloseVault, all collateral back at once
    Active --> Exiting: Leave or RemoveOperator
    Exiting --> Closed: CloseVault, once it owes nothing
    Active --> Closed: CloseVault, once it owes nothing
    Active --> Liquidated: Slash, SlashHandover, LiquidateUndercollateralized
    Exiting --> Liquidated: Slash, SlashHandover, LiquidateUndercollateralized, LiquidateExited, SettleExit
    Liquidated --> Finished: SweepLiquidated, once everything is settled
    Closed --> [*]
    Finished --> [*]
```

Waiting, Active and Exiting are all the program's "active" status. A vault is
**flagged** when it is under-collateralised
([liquidation](liquidation.md#the-liquidation-delay)).

## What makes it secure

For the bridge and its vaults, and for curators:

* **The curator cannot reach anyone's funds.** It cannot touch a reserve's XMR
  or a vault's collateral, mint zXMR, or pay itself a penalty. All it can do to
  holders is change the rules, and that waits for the market timelock.
* **Holders and operators can leave before a rule applies.** This needs the
  market timelock to be longer than a redemption and its justification, and a
  holder or operator to be watching. The program does not check the length: the
  curator chooses it and holders judge it
  ([`timelock`](../market-parameters.md#timelock)).
* **The market's chain source is fixed.** Nobody can swap the attestation under
  a market. A holder's trust in the market includes trusting that attestation
  ([headers and disputes](headers-and-disputes.md#what-makes-it-secure)).
* **A vault proves it controls its reserve.** The ownership signature ties an
  address to one operator in one market. This needs the reserve's spend key to
  stay with the operator.
* **Operators are the curator's choice.** The curator's stake pays in front of
  holders when a liquidation falls short, which gives it a reason to choose and
  watch operators well. It is a condition, not a guarantee: the stake may be
  set low or at zero, and holders can see that.

Code: [`market.rs`](../../crates/zxmr-core/src/market.rs),
[`vault.rs`](../../crates/zxmr-core/src/vault.rs). Specification:
[spec.md, Markets](../spec.md#markets) and [Vaults](../spec.md#vaults).
For the long form see [curated markets](../curated-markets.md).
