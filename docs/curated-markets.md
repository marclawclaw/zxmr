# Curated markets: one zXMR token per curator

**Status: design investigation, not implemented.** It proposes a layer between
the bridge and its vaults. Terms are those of the [README](../README.md#terms).

Today every vault mints the same zXMR, so every holder carries a share of every
operator's risk, and one admin sets the parameters for all. This document looks
at splitting the bridge into **markets**. Each market has a **curator**, its
own zXMR token and its own policy. Most of it is about the part that is hard on
Monero: adding and removing operators.

## Decisions

* **Permissionless.** Anyone may open a market by posting a first-loss stake;
  nobody approves curators. The protocol has no admin: the bridge-wide floors
  below are constants of the program, and every other setting belongs to a
  market and its curator.
* **Several collateral tokens per market,** to spread risk across assets. Each
  has its own price feed and ratios, and each vault posts one of them.
* **The curator sets its first-loss minimum.**
* **A removed operator that misses its deadline pays a removal penalty,** on
  top of the default premium, to holders.

## Roles

| Role | Does | Cannot |
|---|---|---|
| **Curator** | Opens a market (anyone may), approves operators and their caps, sets the market's parameters, stakes first-loss collateral, starts operator removals, earns a share of fees | Touch any reserve's XMR or any vault's collateral; change a parameter without the timelock, except to lower risk |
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
    collaterals: [ Collateral { token, price_feed, secure_ratio_bps,
                                liquidation_ratio_bps } ],
    params,                // penalty, periods, max bond, as Params today
    removal_penalty_bps,   // paid by a removed vault that misses its deadline
    curator_share_bps,     // the curator's share of each operator fee
    stake,                 // the curator's first-loss collateral, per token
    min_stake_bps,         // the stake the curator commits to, per unit of supply
    timelock,              // delay before risk-raising changes take effect
    operators: { operator -> Approval { cap, status } },
    pending: [ (change, executable_at) ],
}
```

* **The token.** Each market mints its own zXMR, so holders choose a curator
  and carry only its operators' risk. Liquidity splits across markets; a few
  large curators would keep that manageable, as with stETH and rETH.
* **Collateral.** A market accepts several collateral tokens, each with its own
  price feed and ratios (a volatile token needs a higher ratio). Each vault
  posts one of them, chosen at registration, as interBTC vaults do. A crash of
  one token then hits only the vaults backed by it, and their liquidation
  stays simple: one price, one asset. A basket per vault would spread risk
  further but needs a combined valuation and a liquidation order; one token per
  vault is enough to start.
* **Price feeds.** The curator names each token's price feed when adding it:
  an oracle program's price account, read by the program. Holders trust the
  curator's choice of feed as they trust its choice of operators. A token's
  feed cannot be changed: the curator adds the token again with a new feed and
  retires the old entry.
* **Adding and retiring collateral.** Adding a token is timelocked. Retiring
  one takes effect at once: vaults backed by it take no more deposits and wind
  down as in [Removing an operator](#removing-an-operator).
* **Bridge-wide floors** are constants of the program, since nobody may change
  them: the minimum confirmations, the shortest and longest periods, the
  smallest timelock. A curator can be stricter, never looser.
* **No protocol treasury.** After a theft, what is left of a slashed vault
  once every obligation is settled is rounding dust; it joins the market's
  stake.
* **Fees.** The operator fee (see the README) is split at mint:
  `curator_share_bps` of it to the curator, the rest to the operator.

### First-loss stake

Opening a market takes a stake: the curator locks collateral, in any of the
market's tokens. When a liquidation leaves holders short, because a vault's
collateral was worth less than what it owed when it was liquidated, the stake
pays the shortfall before holders lose anything:

```text
shortfall = value(obligations at the liquidation price) - value(collateral)
from_stake = the stake, up to the shortfall's value at the feeds' prices
```

The stake is what makes the curator monitor: it pays for a liquidation that
came too late.

The curator chooses `min_stake_bps`, the stake it commits per unit of supply,
and holders judge a market partly by it. A market whose stake is below that
minimum takes no deposits. The curator may raise the minimum at once, lower it
only through the timelock, and withdraw stake only through the timelock and
never below the minimum while the market has supply.

### Timelock

Changes that raise holders' risk wait `timelock` before anyone may execute
them: approving an operator, raising a cap, loosening a ratio, the penalty or a
period, raising `curator_share_bps`, withdrawing stake. The timelock must be
longer than a redemption takes (`redemption_period` plus the confirmations),
so a holder who disagrees can redeem first.

Changes that only lower risk take effect at once: lowering a cap, stopping a
vault's deposits, starting a removal, retiring a collateral token, adding
stake, raising the stake minimum.

The timelock also protects operators. Changes that cost them are timelocked even
when they lower holders' risk, so an operator can leave before they apply:
tightening a ratio (it can make vaults liquidatable overnight), raising the
removal penalty or the curator's share.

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
is paid in collateral at the price plus the default penalty plus
`removal_penalty_bps`, and what is left goes back to the operator. The
operator keeps the XMR in its reserve: in effect it is bought out at a premium,
and the removal penalty makes waiting for the deadline cost more than winding
down. The penalty goes to holders, through the liquidation rate, never to the
curator, so a curator gains nothing by removing operators.

## What changes in the library

* A `Market` type and `MarketId`; `Vault` gains `market`, its collateral token
  and the approval status. `Params` moves into the market, with bridge-wide
  floors as constants. The admin, the single oracle account and the treasury
  go: each collateral entry reads its own price feed.
* Collateral amounts and effects name their token:
  `LockCollateral { token, from, amount }`, and so on.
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

* **Price feeds on LEZ.** The only oracle program today derives prices from LEZ
  AMM pools; there is no feed for XMR. Each collateral token needs one.
* **One token per market, or a wrapper** that turns several markets' zXMR into
  one token for exchanges, at the cost of sharing their risk again?
