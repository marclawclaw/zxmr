# Price feeds: create, post, age

Back to the [overview](../protocol.md).

The bridge needs the price of XMR in each collateral token, to size
collateral, bonds, fees and liquidations. It reads it from a **feed**: an
account of an oracle program, holding a price in one fixed format. The bridge
does not produce prices and holds no oracle of its own.

## The price account

A feed holds an `OraclePriceAccount` (the price format of the Logos
ecosystem, RFP-019), with the fields the bridge uses:

| Field | What the bridge needs |
|---|---|
| `base_asset` | XMR's id (SHA-256 of `logos:asset:XMR`) |
| `quote_asset` | The listed collateral token's id, or all zeros for LEZ's native token. Compared by id, never by symbol. |
| `price` | Quote raw units per piconero, in a fixed-point format with 64 fractional bits. Zero means no price. |
| `timestamp` | When the price was observed, in LEZ milliseconds |
| `source_id` | Who produced it. The bridge does not interpret it. |
| `confidence_interval` | Not read by the bridge |

The bridge turns it into collateral units per XMR. Details and a test vector:
[spec.md, Prices](../spec.md#prices).

## Naming a feed

The curator names a feed for each collateral token when it opens the market,
as the feed's **account** and the **program** that owns it. It can replace
them later with `SetFeed`, through the
[market timelock](markets.md#changes-and-the-market-timelock), for example when
a feed has stopped. A feed exists before any market, and several markets may
name it.

The bridge cannot read another program's account. So each message that uses a
price **carries a copy** of the feed's bytes, and the bridge sends the feed's
program an `Expect` with those bytes in the same transaction. If they differ,
or the account belongs to another program, the whole transaction fails. The
curator's choice of feed and program is the trust decision.

## The manual testnet feed: create and post

This repository has one oracle program, for testnets: the **manual feed**. A
person types in its prices. A market that holds anything of value must name a
real feed instead.

```mermaid
sequenceDiagram
    autonumber
    actor P as Poster
    participant F as Feed program
    participant Root as Feed root
    participant Acc as Feed account
    actor C as Curator
    participant B as Bridge
    P->>F: Create with the base, the quote and the poster as creator
    F->>Root: Lists the new feed
    Root->>Acc: Init, price zero, source set to the poster
    P->>Acc: Post a price and a time, signed by the poster
    Note over Acc: The price is above zero.<br/>The time is not older than the one held.<br/>The transaction is valid only for two minutes after that time.
    C->>B: OpenMarket naming the feed account and the feed program
    B->>F: Expect, with the feed's bytes, on every use of the price
```

* One feed exists per creator, base and quote.
* Only the poster signs `Post`. The poster is the feed's `source_id`.
* The app's Relay page, Oracle section, can create a feed, post prices and
  keep one fresh (post again before it goes stale).

## Staleness

Every read checks that the price is **fresh**: the observation's time is within
[`max_price_age`](../market-parameters.md#max_price_age) of LEZ time, **in either
direction** (a price dated too far ahead is stale too).

| Needs a fresh price | Needs no fresh price |
|---|---|
| `RequestDeposit`, `AcceptHandover`, `WithdrawCollateral` (if the vault owes anything), `FlagUndercollateralized`, `LiquidateUndercollateralized`, `LiquidateExited`, `SettleExit`, `DrawStake`, clearing a flag by `AddCollateral`. Also the stake token's price, for a deposit, an `Unstake`, and any liquidation with a shortfall. | `RequestRedemption`, `RequestHandover`, `ProveDeposit`, `RegisterDepositKeyImage`, the spend flow, `ReportSpend`, `Slash` (a slash never waits for a price), `CloseVault`, `RedeemLiquidated`, `SweepLiquidated`, cancellations |

```mermaid
stateDiagram-v2
    [*] --> Fresh: a price is posted
    Fresh --> Stale: older than max_price_age
    Stale --> Fresh: a new price is posted
    Stale --> Replaced: the curator proposes SetFeed and it executes
    Replaced --> Fresh: the new feed has a fresh price
```

While a price is stale:

* deposits, handovers, withdrawals and liquidations **wait**;
* default claims against an active vault (`ClaimDepositDefault`,
  `ClaimRedemptionDefault`) use the feed's **last** price, still capped at the
  vault's collateral, so a dead feed cannot let an operator ignore what it owes;
* handover bonds need no price, so a vault with a dead feed can still hand over;
* if the feed stays dead, only the curator can fix it, through the timelock.

A "price set since the flag" in a liquidation compares the feed's timestamp with
the flag's time.

## What is not a drop-in feed

An account must have XMR as base and **the collateral token as quote**, or the
bridge refuses it (`WrongFeed`). A time-weighted-average-price (TWAP) account
from a LEZ pool quotes that pool's pair. There is no XMR pool on LEZ, so no such
account has XMR as base. Pointing `SetFeed` at one does not work. A real feed
needs a **composer** that reads, say, XMR in dollars and the collateral in
dollars, and writes XMR in the collateral in the same format
([oracle feeds](../oracle-feeds.md#4-what-it-means-for-zxmr)).

## What makes it secure

* **The curator's feed is honest and live.** The bridge trusts the feed
  exactly as much as holders trust the curator's choice of it, as they trust its
  choice of operators. A wrong price can liquidate healthy vaults or let
  unhealthy ones take deposits. The manual feed is one person's word, which is
  why it is for testnets.
* **The feed is the one the market named.** The bridge checks the copy against
  the pinned program in the same transaction. A forged copy, or a copy another
  program holds, fails the transaction.
* **The feed is fresh when it matters.** Deposits and liquidations refuse a
  stale price. A feed that dies blocks liquidations until the curator replaces
  it, which costs the timelock. Holders and operators judge a market by its
  `max_price_age` and its feed.
* **The collateral does not gap faster than liquidation.** The secure ratio and
  the first-loss stake are the margin for the time between a price change and
  its liquidation.

Code: [`feed.rs`](../../crates/zxmr-core/src/feed.rs),
[`program_types/src/feed.rs`](../../program/zxmr_program_types/src/feed.rs).
Longer discussion: [oracle feeds](../oracle-feeds.md) (its TWAP sections are
partly out of date: see above).
