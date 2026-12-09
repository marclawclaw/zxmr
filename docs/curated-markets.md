# Curated markets: one zXMR token per curator

**Status: design investigation, not implemented.** It proposes a layer between
the bridge and its vaults. Terms are those of the [README](../README.md#terms).

Today every vault mints the same zXMR, so every holder carries a share of every
operator's risk, and one admin sets the parameters for all. This document looks
at splitting the bridge into **markets**. Each market has a **curator**, its
own zXMR token and its own policy. Most of it is about the part that is hard on
Monero: adding and removing operators.

## Roles

| Role | Does | Cannot |
|---|---|---|
| **Curator** | Opens a market, approves operators and their caps, sets the market's parameters, stakes first-loss collateral, starts operator removals, earns a share of fees | Touch any reserve's XMR or any vault's collateral; change a parameter without the timelock, except to lower risk |
| **Operator** | Runs one vault in one market: reserve wallet, collateral, deposit terms | Take deposits beyond its cap, or in a market that has not approved it |
| **Holder** | Holds one market's zXMR; redeems against that market's vaults | Redeem against another market |
| **Anyone** | Reports spends, slashes, liquidates, executes timelocked changes | |

Prior art for this split: [Morpho Vaults V2](https://docs.morpho.org/curate/concepts/roles/)
separates a curator, whose changes are timelocked except those that lower risk
(cap decreases), from an emergency sentinel; zXMR folds the sentinel's powers
into the curator because they only ever lower risk.

## A market

```text
Market {
    id, curator,
    token,                 // this market's zXMR (mint authority: a program PDA)
    collateral_token, oracle,   // fixed at creation
    params,                // ratios, penalty, periods, max bond, as Params today
    curator_share_bps,     // the curator's share of each operator fee
    stake,                 // the curator's first-loss collateral
    timelock,              // delay before risk-raising changes take effect
    operators: { operator -> Approval { cap, status } },
    pending: [ (change, executable_at) ],
}
```

* **The token.** Each market mints its own zXMR, so holders choose a curator
  and carry only its operators' risk. Liquidity splits across markets; a few
  large curators would keep that manageable, as with stETH and rETH.
* **Collateral and oracle** are fixed when the market opens. Changing them under
  live vaults would revalue every position at once.
* **Bridge-wide floors** stay with the protocol: the minimum confirmations,
  the longest periods and the smallest timelock. A curator can be stricter,
  never looser.
* **Fees.** The operator fee (see the README) is split at mint:
  `curator_share_bps` of it to the curator, the rest to the operator.

### First-loss stake

The curator locks collateral in the market. When a liquidation leaves holders
short, because a vault's collateral was worth less than what it owed when it was
liquidated, the stake pays the shortfall before holders lose anything:

```text
shortfall = value(obligations at the liquidation price) - collateral
from_stake = min(shortfall, market.stake)
```

The stake is what makes the curator monitor: it pays for a liquidation that
came too late. A market below `min_stake_bps` of its supply takes no deposits,
and the curator withdraws stake only through the timelock, and never below the
minimum while the market has supply.

### Timelock

Changes that raise holders' risk wait `timelock` before anyone may execute
them: approving an operator, raising a cap, loosening a ratio, the penalty or a
period, raising `curator_share_bps`, withdrawing stake. The timelock must be
longer than a redemption takes (`redemption_period` plus the confirmations),
so a holder who disagrees can redeem first.

Changes that only lower risk take effect at once: lowering a cap, stopping a
vault's deposits, starting a removal, adding stake. Tightening a ratio is
timelocked even so, since it can make vaults liquidatable overnight.

## Adding an operator

```mermaid
sequenceDiagram
    actor C as Curator
    participant M as Market on LEZ
    actor O as Operator
    C->>M: approve_operator(operator, cap)
    Note over M: pending until the timelock passes
    O->>M: execute(change)
    O->>M: register_vault(market, reserve address, collateral, terms)
    Note over M: deposits up to the cap
```

1. The curator proposes `approve_operator(operator, cap)`. The cap bounds what
   the vault may issue, deposits in progress included.
2. After the timelock, anyone executes it. Holders had the timelock to object
   by redeeming.
3. The operator registers its vault in the market, as today, plus the market
   id. Its deposit terms must fit the market's bond limit.
4. The curator may later lower the cap at once, or raise it through the
   timelock.

An operator can run vaults in several markets, each with its own reserve
wallet: a reserve's spend key may belong to only one vault, as today.

## Removing an operator

Removal is the hard part. The operator holds the XMR that backs part of the
market's supply, and nobody else can move it. Removal therefore never takes
XMR away: it stops new deposits and winds the vault down until it owes
nothing, by one of three routes.

```mermaid
stateDiagram-v2
    [*] --> Approved: approve_operator, after the timelock
    Approved --> Active: register_vault
    Active --> Exiting: operator leaves, or curator removes it
    Exiting --> Closed: owes nothing
    Exiting --> Liquidated: removal deadline passes while it still owes
    Active --> Liquidated: slash, or under-collateralised
    Exiting --> Liquidated: slash, or under-collateralised
    Liquidated --> Closed: sweep_liquidated
    Closed --> [*]
```

### Exiting

Either the operator (`leave`) or the curator (`remove_operator`) moves the
vault to **Exiting**, at once:

* it takes no new deposits (its cap drops to what it already owes);
* redemptions, spends, justifications and default claims work as before;
* a curator removal sets a **removal deadline**, at least
  `2 × (redemption_period + justification_period)` away, so the operator has
  time to wind down; a voluntary exit has none.

### Winding down

1. **Redemptions.** Holders redeem against the vault as usual. Its obligations
   fall with each one. To speed this up, a market could route redemptions that
   name no vault to Exiting vaults first.
2. **Buy-back.** The operator buys the market's zXMR and redeems it against its
   own vault, to an address of its own other than the reserve. This is an
   ordinary redemption.
3. **Handover** to another vault of the same market, below.

### Handover

A handover moves a vault's obligations, and the XMR behind them, to another
vault of the same market. It follows interBTC's
[replace protocol](https://spec.interlay.io/spec/replace.html) and tBTC's
[moving funds](https://docs.threshold.network/app-development/tbtc-contracts-api/tbtc-v2-api/movingfunds):

```mermaid
sequenceDiagram
    actor A as Old operator
    participant M as Market on LEZ
    actor B as New operator
    participant XMR as Monero chain
    A->>M: request_handover(amount), locking a griefing bond
    B->>M: accept_handover(id), holding capacity on the new vault
    break old operator never pays
        B->>M: cancel_handover(id) after the handover period
        M-->>B: griefing bond
    end
    A->>XMR: pay exactly the amount to the new reserve, change to the old reserve
    A->>M: justify_spend(old vault, tx, claims) with a Handover claim
    Note over M: old vault owes the amount less, new vault owes it more,<br/>pending the new key image
    M-->>A: griefing bond returned
    break new operator never registers the key image
        Note over M: anyone may slash the new vault
    end
    B->>M: register_handover_key_image(id, key image, signature)
```

* **Request.** The old operator asks to hand over an amount, up to what it has
  issued and not yet redeemed, and locks a **griefing bond** in collateral. If
  it never pays, the bond compensates the new vault, whose capacity sat idle.
* **Accept.** An operator of the same market accepts with its own vault. That
  vault must be Active, under its cap, and hold collateral for the amount at the
  secure ratio, as for a deposit. Holding that capacity is what lets the old
  vault pay without risk of the XMR landing in a vault that cannot back it.
  The curator may restrict who can accept from a removed operator.
* **Pay and justify.** The old operator pays the new reserve exactly the
  amount, in a transaction that `justify_spend` accepts with a new claim,
  `Handover(id)`: the output pays the new vault's reserve address, proven for
  the old vault's spend message. Exact, as for redemptions, so a handover cannot
  carry extra XMR out of a reserve. At that point the obligation moves: the old
  vault owes the amount less and the new vault owes it more.
* **Register.** The new operator registers the output's key image, which makes
  the XMR count in the new reserve. If it does not within `key_image_period`,
  it holds XMR that backs zXMR without letting anyone watch it: anyone may slash
  the new vault, as for an unjustified spend.
* **Cancel.** If the old operator has not paid within the handover period, the
  new operator cancels, frees its capacity and takes the griefing bond.

A handover is also how a curator **rebalances**: moving obligations from a
vault whose collateral runs low to one with room, without waiting for
redemptions.

### Closing

When a vault owes nothing (no zXMR issued, no deposits, redemptions or
handovers in progress, no open spend report), its operator closes it:

* all its collateral comes back;
* its remaining registered outputs are released, so later spends of them are
  no longer watched;
* its reserve's spend key is freed.

### When the deadline passes

If a removed vault still owes something at its removal deadline, anyone may
liquidate it, as for an under-collateralised vault: everything it still owes
is paid in collateral at the price plus the penalty, capped as today, and what
is left goes back to the operator. The operator keeps the XMR in its reserve: in
effect it is bought out at a premium. The curator gains nothing from a removal,
so it has no reason to remove operators to profit from them.

## What changes in the library

* A `Market` type and `MarketId`; `Vault` gains `market` and the approval
  status. `Params` moves into the market, with bridge-wide floors beside it.
* Token effects name the market: `MintZxmr { market, to, amount }`, and so on.
  On LEZ each market's token definition is a PDA seeded by the market id.
* New operations: `open_market`, `approve_operator`, `set_cap`,
  `remove_operator`, `leave`, `request_handover`, `accept_handover`,
  `cancel_handover`, `register_handover_key_image`, `close_vault`, `stake`,
  `unstake`, `propose` and `execute` for timelocked changes.
* `OutputUse::Handover(id)` in `justify_spend`.
* Redemption and `redeem_liquidated` check that the vault is in the token's
  market. Liquidation draws on the curator's stake.
* A vault's obligations gain handovers in progress, on both sides.

## Open questions

* **Who may open a market?** Anyone with the minimum stake (permissionless
  curation, as on Morpho), or only curators the protocol admin approves?
* **Collateral per market or one for the bridge?** Per market lets a curator
  pick a sounder asset, but every asset needs a price feed on LEZ.
* **How large must the first-loss stake be?** A share of the market's supply,
  fixed by the protocol or by the curator?
* **Does a removed operator pay a penalty** when it misses the removal deadline,
  or only the default premium holders already get?
* **One token per market, or a wrapper** that turns several markets' zXMR into
  one token for exchanges, at the cost of sharing their risk again?
