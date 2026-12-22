# Funds: where value sits and what moves it

Back to the [overview](protocol.md).

Value in zXMR sits in a few places. This page maps them, shows what moves value
from one to another, and splits the amounts that are fixed by parameters. The
numbers in the pie charts are **illustrative**: they use the default
parameter values from [market parameters](market-parameters.md) and example
amounts, to show how a split works. A real market sets its own values.

## The two kinds of value

* **XMR** sits in operators' **reserves** on Monero. LEZ cannot move it. It
  moves only when an operator pays a redemption or a handover, and only a
  legitimate spend ([spends](flows/spends.md)) leaves the vault's collateral
  untouched.
* **LEZ tokens** sit in **escrow accounts** held by the bridge, and in the
  attestation's own accounts. The programs move them by rule.

zXMR is the link. Each zXMR is a claim on one XMR held by one of the market's
vaults, backed by that vault's collateral and, in front of the holders, by the
curator's first-loss stake.

```mermaid
flowchart LR
    U["User"] -->|"pays XMR to a reserve"| RES["Reserve wallets on Monero<br/>XMR held by operators"]
    RES -->|"ProveDeposit then RegisterDepositKeyImage<br/>mint"| Z["zXMR<br/>one per XMR held"]
    Z -->|"RequestRedemption<br/>burn"| OP["Operator pays XMR from its reserve"]
    OP --> U2["Redeemer receives XMR"]
    Z -.->|"backed by"| COLL["The vault's collateral"]
    COLL -.->|"then"| STAKE["The curator's first-loss stake"]
```

## Accounts that hold LEZ tokens, and what moves them

Each market has an **escrow** for each token it uses. In it the program keeps
four separate sums: the curator's stake, vault collateral, depositors' bonds
(with the fees held from them), and handover bonds. A market pays only from its
own escrows.

```mermaid
flowchart TD
    Cur["Curator"]
    Op["Operator"]
    Dep["Depositor"]
    Rep["Reporter"]
    Hold["Holders and claimants"]
    subgraph esc["Market escrow, one per token"]
        ST["First-loss stake"]
        VC["Vault collateral"]
        BD["Deposit bonds, with the fees held from them"]
        HB["Handover bonds"]
        LP["Frozen liquidation pool<br/>collateral and stake drawn"]
    end
    Cur -->|"OpenMarket, AddStake"| ST
    ST -->|"Unstake, after the timelock"| Cur
    Op -->|"RegisterVault, AddCollateral"| VC
    VC -->|"WithdrawCollateral, CloseVault"| Op
    Dep -->|"RequestDeposit locks the bond"| BD
    BD -->|"ProveDeposit returns the bond less the fees"| Dep
    BD -->|"RegisterDepositKeyImage pays the operator fee"| Op
    BD -->|"RegisterDepositKeyImage pays the curator fee"| Cur
    BD -->|"CancelDeposit pays the whole bond"| Op
    Op -->|"RequestHandover locks the bond"| HB
    HB -->|"paid or withdrawn returns it"| Op
    HB -->|"unpaid pays the accepting operator"| Op2["Accepting operator"]
    VC -->|"default claim, premium over the XMR value"| Hold
    VC -->|"liquidation freezes it"| LP
    ST -->|"liquidation draws a share if short"| LP
    VC -->|"Slash, reporter reward"| Rep
    LP -->|"RedeemLiquidated and claims at the frozen rate"| Hold
    LP -->|"SweepLiquidated, what is left"| Op
    LP -->|"SweepLiquidated, unused stake"| ST
```

### What moves value

| Movement | Trigger | Amount | Parameter |
|---|---|---|---|
| Bond locked | `RequestDeposit` | the deposit's value times the vault's bond share | vault terms, at most [`max_bond_bps`](market-parameters.md#max_bond_bps) |
| Operator fee | `RegisterDepositKeyImage` | the deposit's value times the vault's fee | vault terms |
| Curator fee | `RegisterDepositKeyImage` | the deposit's value times the curator fee | [`curator_fee_bps`](market-parameters.md#curator_fee_bps) |
| Unpaid deposit | `CancelDeposit` | the whole bond, to the operator | |
| Default penalty | `ClaimDepositDefault`, `ClaimRedemptionDefault` | the XMR's value plus a premium, from the vault's collateral | [`penalty_bps`](market-parameters.md#penalty_bps) |
| Reporter reward | `Slash`, `SlashHandover` | a share of the vault's collateral | [`reporter_reward_bps`](market-parameters.md#reporter_reward_bps) |
| Liquidation premium | `LiquidateUndercollateralized` | up to the price plus the premium, to claimants | [`penalty_bps`](market-parameters.md#penalty_bps) |
| Removal premium | `LiquidateExited` | extra premium, to claimants | [`removal_penalty_bps`](market-parameters.md#removal_penalty_bps) |
| Stake draw | any liquidation with a shortfall | the shortfall, up to the vault's share of the stake | [`min_stake_bps`](market-parameters.md#min_stake_bps) sizes the stake |
| Handover bond | `RequestHandover` | a share of the collateral backing the amount | [`handover_bond_bps`](market-parameters.md#handover_bond_bps) |

Nothing goes to a protocol treasury. After a theft, what is left of a slashed
vault once every claim is settled goes to whoever proved it.

### The attestation's accounts

The attestation holds **relayer stakes** and **challenger bonds**, in LEZ's
native token, in its own accounts.

```mermaid
flowchart TD
    Rel["Relayer"] -->|"Stake"| RS["Relayer stake"]
    RS -->|"Unstake then Withdraw, after the delay and with no claim pending"| Rel
    Ch["Challenger"] -->|"Challenge locks a bond"| CB["Challenger bond"]
    RS -->|"challenger wins, whole stake slashed"| Sp{"Split by burn_bps"}
    Sp -->|"the rest"| Ch
    Sp -->|"the burnt share"| Burn["Burn sink<br/>nobody can spend it"]
    CB -->|"challenger wins, bond back"| Ch
    CB -->|"claimant wins"| Rel
```

Fees on LEZ (gas) are paid by senders and are not shown here.

## Splits fixed by parameters

### A deposit's bond

The depositor's bond pays two fees and the rest comes back. Example: a deposit
worth 1,000 units of collateral, a bond of 10% (the default highest bond), an
operator fee of 0.5% and a curator fee of 0.2%. (The default curator fee is 0%.
The operator's fee and bond are the vault's choice.)

```mermaid
pie showData title Bond of 100 on a deposit worth 1000
    "Back to the depositor" : 93
    "Operator fee" : 5
    "Curator fee" : 2
```

If the payment is less than requested, the bond's share for the unpaid part
goes to the operator, and the fees shrink in proportion. If the operator never
registers the key image, the fees go back to the depositor too.

### A vault's collateral after a theft

On a slash, the reporter is paid first. The rest of the collateral pays
holders pro rata, with no cap. With the default
[`reporter_reward_bps`](market-parameters.md#reporter_reward_bps) of 5%:

```mermaid
pie showData title Collateral of a slashed vault, in percent
    "Reporter reward" : 5
    "Pool that pays holders pro rata" : 95
```

If the pool is worth less than what the vault owed, the first-loss stake pays
the shortfall, up to the vault's share of it. Anything left after every claim
(rounding) goes to the reporter. If the operator is also the reporter, it
recovers the reward, so a market's liquidation ratio should stay above
`1 / (1 - reporter share)` of the XMR's value, or theft could pay.

### An under-collateralised vault

At liquidation, claimants are paid at most the price plus
[`penalty_bps`](market-parameters.md#penalty_bps) per XMR, and the operator
gets the rest. Example: the vault owes XMR worth 100 and is just below its
liquidation ratio (which the curator sets per token) with 118 of collateral,
and the default penalty is 10%:

```mermaid
pie showData title 118 of collateral, under-collateralised
    "Holders, the XMR value" : 100
    "Holders, the penalty" : 10
    "Back to the operator" : 8
```

If the collateral were worth less than 110, claimants would take all of it (and
the stake would cover any shortfall against 100).

### A vault past its exit deadline

When a leaving or removed vault still owes at its deadline, the cap also adds
[`removal_penalty_bps`](market-parameters.md#removal_penalty_bps). Example:
the vault owes XMR worth 100, holds 150 of collateral, and the defaults apply
(10% and 5%):

```mermaid
pie showData title 150 of collateral, exit deadline missed
    "Holders, the XMR value" : 100
    "Holders, the penalty" : 10
    "Holders, the removal penalty" : 5
    "Back to the operator" : 35
```

Both penalties go to holders through the rate. The curator receives nothing.

A **settled** exit has no penalty: holders get 100 and the operator gets the
rest, 50.

### A relayer's stake when it is slashed

When a challenger wins, the whole stake is slashed. The challenger takes the
share that is not burnt, and gets its own bond back as well. The burnt share
is set by the attestation's config (`burn_bps`) and is not a market parameter.
The attestation's design uses half as its example:

```mermaid
pie showData title Slashed relayer stake, with half burnt
    "To the challenger" : 50
    "Burnt" : 50
```

## Who bears a loss

A market's zXMR is fungible, so a loss that a failed vault leaves is shared by
the market's holders. The loss is absorbed in this order:

1. the failing vault's **collateral**, after the reporter's reward in a theft;
2. the failing vault's **share of the first-loss stake**: the shortfall, up to
   the stake times the vault's obligations over those of the market's operating
   vaults and its own. One vault cannot drain the stake the others rely on;
3. the **holders** of the market's zXMR, pro rata with what they have not
   redeemed. A holder who redeems from a healthy vault first is paid in XMR at
   par. Whoever is left holding zXMR when only the failed vault's reserve
   remains receives its rate.

Nothing else absorbs a loss: not another vault's collateral, not the curator's
other assets, not a protocol fund.

A holder is made whole **in value**, paid in collateral and stake tokens at the
prices of the liquidation, not in XMR. That holds under the conditions each
flow page lists under "What makes it secure".

Specification: [spec.md, Value flows](spec.md#value-flows) lists every transfer
with its rounding, and
[Incentives and economics](spec.md#incentives-and-economics) works an example.
