# Curated markets: one zXMR token per curator

**Status: implemented in `zxmr-core`** (see [In the library](#in-the-library)
for the operations and where the code settled what this left open). Terms are
those of the [README](../README.md#terms).

Before markets, every vault minted the same zXMR, so every holder carried a
share of every operator's risk, and one admin set the parameters for all. This
document splits the bridge into **markets**. Each market has a **curator**, its
own zXMR token and its own policy. Most of it is about the part that is hard on
Monero: adding and removing operators.

## Decisions

* **Permissionless.** Anyone may open a market, with a first-loss stake of
  any size; nobody approves curators. The protocol has no admin and no policy: every
  setting belongs to a market and its curator, and the program only bounds
  them so its arithmetic stays in range. Holders judge markets by their rules.
* **Several collateral tokens per market,** to spread risk across assets. Each
  has its own price feed and ratios, and each vault posts one of them. LEZ's
  native token is one of the options, beside tokens of LEZ's token program.
* **The curator sets its first-loss minimum.**
* **The curator charges its own fee,** a share of each deposit's value, kept
  from the depositor's bond beside the operator's fee.
* **An operator that leaves, or is removed, has a deadline,** and the
  market's rules are frozen for its vault until then. Past the deadline it
  pays a removal penalty, on top of the default premium, to holders. Before
  it, it may settle at the price instead, with no penalty.

## Roles

| Role | Does | Cannot |
|---|---|---|
| **Curator** | Opens a market (anyone may), approves operators, sets the market's parameters, stakes first-loss collateral, starts operator removals, charges the curator fee | Touch any reserve's XMR or any vault's collateral; change a parameter without the timelock, except to lower risk |
| **Operator** | Runs one vault in one market: reserve wallet, collateral, deposit terms | Take deposits beyond the market's cap per operator, or before the market has approved it |
| **Holder** | Holds one market's zXMR; redeems against that market's vaults | Redeem against another market |
| **Anyone** | Reports spends, slashes, liquidates, executes timelocked changes | |

Prior art for this split: [Morpho Vaults V2](https://docs.morpho.org/curate/concepts/roles/)
separates a curator, whose changes are timelocked except those that lower risk
(for instance a higher stake minimum), from an emergency sentinel; zXMR folds the sentinel's powers
into the curator because they only ever lower risk.

## A market

```text
Market {
    id, curator,           // the id also names the market's zXMR token
    source: ChainSource { program, config, image_id, exposure_cap, network,
                          max_fork_depth, retention, block_time, pow },
                           // its attestation, fixed when it opens
    domain,                // what its signed and proven messages commit to
    params: MarketParams { min_confirmations, penalty_bps, removal_penalty_bps,
                           reporter_reward_bps, curator_fee_bps, min_stake_bps,
                           max_bond_bps, handover_bond_bps, the periods,
                           removal_notice, max_price_age, timelock,
                           max_chain_lag, liquidation_delay,
                           redemptions_per_period, max_spend_fee, min_amount,
                           max_per_operator },
    collaterals: [ { spec: CollateralSpec { token, feed, feed_program,
                                            secure_ratio_bps,
                                            liquidation_ratio_bps,
                                            min_collateral },   // least collateral a vault registers with
                     retired } ],
    stake_index,      // which listed token the stake is in
    stake,                 // the curator's first-loss collateral
    approvals: { operator },   // approved: yes or no, no amount
    params_version,        // how many times the parameters changed; a SetParams executes only at the one it was proposed at
    pending: { id -> (change, executable_at, params_version) },  // stays until executed or cancelled
    supply,                // its zXMR issued or being issued, over its vaults
    operating_liable,      // what its active vaults owe: the base of stake shares
}
```

* **The token.** Each market mints its own zXMR, so holders choose a curator
  and carry only its operators' risk. Liquidity splits across markets; a few
  large curators would keep that manageable, as with stETH and rETH.
* **Collateral.** A market accepts several collateral tokens, each with its own
  price feed and ratios (a volatile token needs a higher ratio). Each vault
  posts one of them, chosen at registration, as interBTC vaults do. A crash of
  one token then liquidates only the vaults backed by it, and their
  liquidation stays simple: one price, one asset. Holders still share the
  loss: the market's zXMR is fungible, so a holder of the failed vault's zXMR
  may redeem at par from a healthy vault, and whoever redeems last is left
  with the failed vault's rate. A basket per vault would spread risk
  further but needs a combined valuation and a liquidation order; one token per
  vault is enough to start.
* **LEZ's native token as collateral.** A curator may list the chain's own
  token as a collateral, alone or beside tokens, with its own feed and ratios
  like any other. It is named by the native token program's id (all zeros),
  so the library treats it as any other collateral id: stakes, vault
  collateral, bonds, handover bonds, liquidations, slashing and fees all work
  the same. What differs is on LEZ: every account already holds it, so
  posting it needs no token program and no associated token account, only a
  transfer from the balance the account pays its fees from, under its
  signature; the market's escrow of it is a PDA of the bridge whose native
  balance is the escrow. Its price risk is LEZ's own, so a curator who wants
  collateral that does not fall with LEZ lists a token (a stablecoin, for
  instance) beside it, and each operator picks.
* **Price feeds.** The curator names each token's price feed when adding it:
  a feed that follows LEZ's oracle standard (`OraclePrice`, read with `ReadPrice`;
  [oracle-feeds.md](oracle-feeds.md)), by its account and the program that
  owns it (`CollateralSpec.feed`, `feed_program`). The bridge asks it at
  every use of the price, takes the reply of that actor only, and checks it: base XMR (`XMR_ASSET_ID`), quote the
  listed token (by id: the definition account, or `[0; 32]` for the native
  token; never by symbol), a price, and a timestamp within the market's
  `max_price_age` of the clock. A feed is not part of a market: it exists
  first, and several markets may name it. Holders trust the curator's
  choice of feed as they trust its choice of operators. A token's feed, the
  stake's included, can be replaced through the timelock (`Change::SetFeed
  { index, feed, feed_program }`), for one that has stopped. Its ratios
  cannot be changed: the curator lists the token again with new ratios and
  retires the old entry, and the operators move their vaults by handing
  their obligations over. While a feed is quiet, default claims use its last
  price (capped at the vault's collateral), and handover bonds need no
  price, so its vaults are not stranded; liquidations wait for a fresh
  price.

  **A testnet's feed.** This repository's manual feed program (`feed.bin`)
  holds feeds whose prices one person types in. `zxmr_module` drives it
  (Relay → Oracle in the app): it creates a feed of XMR in LGO or in a
  token, posts a price, and, if asked, posts it again before it goes stale
  (at half of the smallest `max_price_age` of the markets naming it). It is
  **testnet only**: the price is one person's word, not a market's, and a
  market that holds anything of value needs a real oracle (see the open
  question below). The flow on a devnet: relay headers, create the feed,
  then open a market (Curate → Open a market, a wizard: collaterals and
  their feeds, rates and fees, stake and exposure cap) naming it.
* **Listing and retiring collateral.** Listing a token is timelocked. Retiring
  one takes effect at once: vaults backed by it take no more deposits, and no
  new vault may post it. It sets no deadline; to force those vaults to wind
  down, the curator removes their operators.
* **No policy in the protocol.** Confirmations, ratios, penalties, periods, the
  removal notice and the timelock are all the curator's. The program refuses
  only what would break its own accounting: a reporter reward above 100%, a
  curator fee above the largest bond, a zero minimum amount, a secure ratio
  below the liquidation ratio, and values large enough to overflow. A market
  that waits one confirmation, or has no timelock, is allowed; holders can see
  it and stay away.
* **No protocol treasury.** After a theft, what is left of a slashed vault
  once every obligation is settled (rounding, and the share of claims that
  ended otherwise) goes to whoever proved the theft. (Joining the market's stake would not work when the vault's token
  is not the stake's.)
* **Fees.** The curator sets `curator_fee_bps`, a share of each deposit's
  value, as operators set theirs. Both are kept from the depositor's bond, so an
  operator's bond must cover its own fee plus the curator's; both are paid at
  mint, and both go back to the depositor if the operator defaults. A depositor
  states the curator fee it accepts, as it does the operator's terms, so a
  change at the last moment gets a refusal, not a higher fee. When the curator
  raises its fee, vaults whose bond no longer covers both take no deposits
  until their operators change their terms.

### First-loss stake

Opening a market takes a stake: the curator locks collateral in one of the
market's tokens, chosen when it opens. Anyone may add to it; only the curator
withdraws. When a liquidation leaves holders short, because a vault's
collateral was worth less than what it owed when it was liquidated, the stake
pays the shortfall before holders lose anything:

```text
shortfall = value(obligations at the liquidation price) - value(collateral)
from_stake = the shortfall's value at the feeds' prices,
             up to stake × obligations / (obligations of the operating vaults + obligations)
```

The cap is the vault's share of the stake: one vault's failure cannot drain
the stake the other vaults' holders count on.

The stake is what makes the curator monitor: it pays for a liquidation that
came too late.

The curator chooses `min_stake_bps`, the stake it commits per unit of supply,
and holders judge a market partly by it. A market whose stake is below that
minimum takes no deposits. The curator may raise the minimum at once, lower it
only through the timelock, and withdraw stake only through the timelock and
never below the minimum while the market has supply.

### Timelock

Changes that raise holders' risk wait `timelock` before anyone may execute
them: approving an operator, raising the cap per operator, lowering the penalty, changing a
period, raising the curator fee, listing a collateral token, withdrawing
stake. In the library every change except `raise_min_stake` and `lower_max_per_operator` goes through it,
whether it raises risk or not. A change does not expire: it stays until it
is executed or cancelled, and a replacement of the parameters proposed before
they last changed is refused (`StaleParams`), so an old one cannot undo a
newer value. A timelock longer than a redemption takes
(`redemption_period` plus the confirmations) lets a holder who disagrees redeem
first; the curator chooses it, and holders judge it.

Changes that only lower risk take effect at once: starting a removal (it
stops the operator's deposits),  retiring a collateral
token, adding stake (anyone may), raising the stake minimum. Raising the
minimum (and lowering the cap per operator) makes every pending `SetParams`
stale, which would otherwise undo it.

The timelock also protects operators. Changes that cost them are timelocked even
when they lower holders' risk, so an operator can leave before they apply:
raising the penalties or the curator fee. Leaving does protect it: `leave`
freezes the market's parameters for its vault as they are then (the vault's
`Exit` keeps a copy, and every rule applied to the vault reads it), so a
change executed afterwards, even one proposed before, does not reach it; and
it can settle what it owes at the price with `settle_exit`. Without that, an
operator could not leave while holders keep their zXMR, and a curator holding
some could raise the penalty and shorten the redemption period, then redeem a
little and claim the whole vault.

## The market's attestation

A market trusts one *state attestation* for everything it learns about
Monero: a program, separate from the bridge, that runs a Monero light client
([logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation): its guest
`program/methods/guest/src/bin/attestation.rs` and
`monero_lightclient::attestation`).
Anyone submits headers to it and the heaviest chain wins; anyone prunes forks
deeper than its fork bound. The curator names it in `OpenMarket`, for the
market's life:

```text
AttestationChoice {
    program,       // the attestation program's account
    config,        // the hash of the config the curator checked
    image_id,      // its code's image id, as the curator checked it (declared)
    exposure_cap,  // optional: the most zXMR all markets on it may back
}
```

The market opens only if the program's published config has that hash and
follows the market's network. Its fork bound and retention must suit the
market's parameters (`validate_for`), and its proof-of-work mode must be one
this bridge accepts: `Unchecked` only in a bridge built with the `devnet`
feature.

### What an attestation can do to a market

**Everything.** Every piece of Monero evidence the market accepts is a claim
that some block is on the attestation's main chain: deposits, spend
justifications, handovers, spend reports, orphaning, and the stall clock that
holds deadlines. An attestation that lies (or that anyone can make lie, as one
that does not check proofs of work) can:

* mint zXMR against payments that never happened, leaving holders unbacked;
* show an honest operator's outputs "spent" by a transaction it never made
  (a pruned transaction's inputs carry no signature check), and have the
  operator slashed;
* orphan a justified redemption payment, so it is owed again;
* hold every deadline open by looking stalled, or close it by looking current.

So the attestation's failure is a total loss for the market's holders **and
its operators**. That is why an operator's reserve signature
(`reserve_message`, through the market's domain) names the attestation
program and config: an operator joins a market knowing what will judge its
reserve, and the market cannot move it elsewhere afterwards.

### What the bridge does to contain it

* **One market, one attestation, fixed.** The choice is part of the market
  (`ChainSource`) and of its domain; it never changes (see
  [Changing the attestation](#changing-the-attestation)).
* **The bridge reads the right one.** A message carries the attestation's
  root and the records an instruction reads, as claims. The bridge runs on
  them read-only, then sends the attestation program the market names (taken
  from the stored market, never from the message) an `Expect` that checks
  them all in the same transaction. Claims of another program's state, even
  one with the same config, fail.
* **No contagion.** Key images seen spent and outputs counted are recorded
  per attestation program: a market on a weak attestation cannot mark another
  market's outputs spent or its payments counted.
* **The stall guard always runs.** A deadline that waits for Monero evidence
  needs the market's attestation's clock: its tip, when the tip last advanced
  and its catch-up history. Without it the instruction is refused; the
  caller cannot leave it out to skip the guard.
* **Exposure.** The bridge counts the zXMR in circulation or in progress over
  all markets on each attestation program (`Bridge::exposure`). A market may
  cap it: it takes no deposit that would push the attestation's exposure past
  its `exposure_cap`. A careful curator caps it below what it would cost to
  attack the attestation, so a crowd of other markets on the same program
  cannot make it worth attacking.

### What to check before naming one

A curator, and an operator before registering a vault, checks:

1. **The code.** The program's image id, from LEZ's program loader (the
   program header holds it), matches a build of reviewed source; the header
   is **immutable**. Immutability is permanent, so the check stays valid.
   The image id is a LEZ thing: the hash of the program's compiled RISC
   Zero code as deployed, computed by the loader. Check it off-chain before
   naming the program, by rebuilding it reproducibly (risc0's Docker build,
   as logos-monero-attestation's CI does) or comparing with the id its
   release publishes; anyone can re-check it at any time, since the header
   (image id and immutable flag) is the program loader's actor state on
   the program's account, readable through the node's account read.
   `monero_attestation_module` and `zxmr_module` make the same check
   themselves at startup and refuse to send to a program that fails it, and
   `zxmr_module` flags a market whose attestation or recorded image id is
   not the one `monero_attestation_module` verified. The bridge records the
   image id as you declare it; enforcing it on-chain would need a message
   LEZ v0.4.1's loader lacks, such as `AssertHeader { image_id, immutable:
   true }` beside its `AssertMutable`, sent in the (public) market-opening
   transaction: defence in depth, a one-message addition to the loader.
2. **No admin.** The program has no owner and no parameter anyone can change:
   everything is fixed at `Initialize`. (The zXMR attestation program has
   none.)
3. **The config.** Its hash is the one named; the network is the market's;
   the checkpoint is a real block of that network (compare its hash and
   cumulative difficulty with your own node); the fork bound is above the
   market's `min_confirmations` and the deepest reorgs seen; the retention
   outlasts the market's evidence periods; the proof-of-work mode is one you
   accept (`Unchecked` is not, outside a devnet).
4. **The initialization.** Anyone may send `Initialize`, once; a deployer
   whose initialization was taken by someone else's checkpoint deploys again.
   The config hash tells them apart.
5. **Its live state.** The tip follows the network's within minutes, it has
   relays, and its stall history is short.
6. **Its exposure.** What other markets already have on it.

### What a market discloses

A front end shows, for each market:

* the attestation program's account, its image id (declared, and whether it
  matches the loader's) and whether it is immutable;
* the config: network, checkpoint height, hash and cumulative difficulty,
  fork bound, retention, proof-of-work mode, and the config hash;
* the live state: tip height and time, how far it trails LEZ time, when it
  last advanced, its stalls;
* the exposure on the attestation over all markets, and this market's cap;
* that the attestation never changes for this market, and the market's
  domain (what operators' and users' signatures commit to);
* any mismatch: an image id that differs from the loader's, a mutable
  header, a network other than the market's, a proof-of-work mode that is
  not checked.

### Changing the attestation

There is no `Change::SetAttestation`. Switching a live market safely would
need all of: a timelock; every deposit, output, justification and report
keeping the attestation it started under (so the old and new chains are not
mixed in one judgement); the new attestation's checkpoint proven to sit on
the old one's main chain; and a way to rescue items whose evidence the new
attestation cannot place. The bridge has no way to prove one program's
checkpoint against another's chain, and items do not record their
attestation, so these cannot all be met. The attestation is fixed per
market instead, and a market moves by being replaced: the curator opens a
new market on the new attestation, operators register vaults there (their
signatures name the new attestation), and holders redeem in the old market
and deposit in the new one while the old market's operators wind down
(handovers are within one market, so they cannot carry XMR across).

## Adding an operator

```mermaid
sequenceDiagram
    actor C as Curator
    participant M as Market on LEZ
    actor O as Operator
    O->>M: register_vault(market, collateral index, reserve address,<br/>ownership signature, collateral, terms)
    Note over M: the vault waits: no deposit yet
    C->>M: propose(market, ApproveOperator { operator })
    Note over M: pending until the timelock passes
    O->>M: execute(market, change id)
    Note over M: deposits up to the market's cap per operator
```

1. The operator registers its vault in the market, naming the collateral token
   it posts (at least the curator's minimum for that token) and proving with
   the reserve's spend key that it controls the reserve address. Its deposit
   terms must fit the market's bond limit. The vault **waits for approval**: it
   takes no deposit, and the operator may close it at once and take all its
   collateral back, since nothing was issued.
2. The curator sees the waiting vaults, the largest collateral first, and
   proposes `ApproveOperator { operator }`: yes or no, with no amount. What
   the vault may owe, deposits in progress and handovers accepted included, is
   bounded by the market's `max_per_operator`, the same for every operator,
   and by what its collateral covers. Only the
   curator proposes changes, or cancels them. The approval may as well come
   before the operator registers: the vault then takes deposits at once.
3. After the timelock, anyone executes it. Holders had the timelock to object
   by redeeming. The vault takes deposits from then on.
4. The curator may change the cap per operator, for all operators, through
   the timelock (a parameter of the market), and may remove an operator at
   once.

An operator can run vaults in several markets, each with its own reserve
wallet: a reserve's spend key may belong to only one vault, as today.

## Removing an operator

Removal is the hard part. The operator holds the XMR that backs part of the
market's supply, and nobody else can move it. Removal therefore never takes
XMR away: it stops new deposits and winds the vault down until it owes
nothing, by one of three routes.

```mermaid
stateDiagram-v2
    [*] --> Waiting: register_vault, the operator not approved yet
    [*] --> Active: register_vault, the operator approved
    Waiting --> Active: ApproveOperator, after the timelock
    Waiting --> Closed: close_vault, at once, all the collateral back
    Active --> Exiting: leave, or remove_operator
    Exiting --> Closed: close_vault, once it owes nothing
    Exiting --> Liquidated: liquidate_exited after the deadline,<br/>or settle_exit once announced
    Active --> Liquidated: slash, slash_handover, or under-collateralised
    Exiting --> Liquidated: slash, slash_handover, or under-collateralised
    Liquidated --> Finished: sweep_liquidated, once all is settled
    Closed --> [*]
    Finished --> [*]
```

### Exiting

Either the operator (`leave`) or the curator (`remove_operator`) moves the
vault to **Exiting**, at once:

* it takes no new deposits and accepts no handovers;
* redemptions, spends, justifications and default claims work as before;
* the market's parameters are frozen for the vault as they are now;
* it gets a **deadline**, the market's `removal_notice` away (four days by
  default: two redemptions and their justifications), so the operator has
  time to wind down. A removal of a vault already leaving keeps its deadline
  and frozen parameters.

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
    A->>M: request_handover(old vault, amount), locking a griefing bond
    B->>M: accept_handover(id, new vault), setting the amount aside on both vaults
    break old operator never pays
        B->>M: cancel_handover(id) after the handover period and payment_grace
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
  issued and not set aside, and locks a **griefing bond** in collateral:
  `handover_bond_bps` of the collateral backing the amount, which needs no
  price, so a vault whose feed has stopped can still hand over. If it never
  pays, the bond compensates the new vault, whose capacity sat idle. A
  request sets nothing aside: redemptions go on until someone accepts.
* **Accept.** An operator of the same market accepts with its own vault. That
  vault must be Active and not exiting, have no spend report open, post a token
  that is not retired, be under the market's cap per operator, and hold collateral for the amount at
  the secure ratio, as for a deposit. Holding that capacity is what lets the
  old vault pay without risk of the XMR landing in a vault that cannot back
  it. The amount is then set aside on the old vault, so redemptions cannot
  take it, and counted on the new one.
* **Pay and justify.** The old operator pays the new reserve exactly the
  amount, in a transaction that `justify_spend` accepts with a new claim,
  `Handover(id)`: the output pays the new vault's reserve address, proven for
  the old vault's spend message. Exact, as for redemptions, so a handover cannot
  carry extra XMR out of a reserve. At that point the obligation moves: the old
  vault owes the amount less and the new vault owes it more. If the new vault
  was liquidated meanwhile, the payment still justifies and the obligation
  still moves: the liquidation counted accepted handovers, so its collateral
  settles them, and its operator keeps the XMR.
* **Register.** The new operator registers the output's key image, which makes
  the XMR count in the new reserve. If it does not within `key_image_period`,
  it holds XMR that backs zXMR without letting anyone watch it: anyone may slash
  the new vault, as for an unjustified spend.
* **Cancel.** Before acceptance, the old operator may withdraw its request at
  any time, and anyone may once the old vault stops operating; the bond goes
  back to the old operator. After acceptance:
  * the old operator may cancel at once, keeping its bond, if the new vault
    stopped operating or has a spend report open: it should not pay a vault
    that may be slashed;
  * otherwise anyone may cancel once the handover period and `payment_grace`
    have passed (the grace lets a payment made in time confirm), or at once if
    the old vault stopped operating. The bond goes to the new operator, or
    back to the old one if the new vault stopped operating.

A handover is also how operators **rebalance**: moving obligations from a
vault whose collateral runs low to one with room, without waiting for
redemptions. The curator cannot force one; it can only remove an operator.

### Closing

When a vault owes nothing (no zXMR issued, no deposits, redemptions or
handovers in progress, no open spend report), its operator closes it:

* all its collateral comes back;
* its remaining registered outputs are released, so later spends of them are
  no longer watched;
* its reserve's spend key is freed.

### When the deadline passes

A leaving or removed operator may announce that it settles
(`announce_settlement`), and anyone then calls `settle_exit`: everything it owes is paid in collateral at the price, with no penalty, and it
keeps its reserve's XMR. This makes an exit neutral for an operator that
accepts it, which matters when the other routes are blocked: a curator could
otherwise set the market's cap per operator low, so nobody can accept a handover, and wait to
collect the removal penalty on zXMR it holds.

The price is one observed more than an hour after the announcement, so the
operator does not know it when it commits, and any holder may settle at the
first such price rather than let the operator wait for a better one. Spends of the
reserve can still be reported for `max_chain_lag` plus `payment_grace` after a
settlement, or any other liquidation at a capped rate, and nothing is paid out
before that: an operator cannot steal the reserve and settle before the spend
can be shown. It leaves the reserve alone until then.

If an exiting vault still owes something at its deadline, anyone may
liquidate it (`liquidate_exited`), as for an under-collateralised vault:
everything it still owes is paid in collateral at the price plus the default
penalty plus `removal_penalty_bps`, and what is left goes back to the
operator. The operator keeps the XMR in its reserve: in effect it is bought
out at a premium, and the removal penalty makes waiting for the deadline cost
more than winding down. The penalty goes to holders, through the liquidation
rate, never to the curator. Neither liquidation is possible while a handover
paid to the vault is past its key image deadline: a thief must be slashed,
not bought out. A spend report open against the vault does not block them,
but nothing is paid out until it is settled, and a slash turns the
liquidation into a theft liquidation, with no cap.

## In the library

* `Market` and `MarketId`; `Vault` gains `market`, `collateral_index`, `exit`,
  and the handovers in progress on both sides (`to_be_received`,
  `handing_over`). `MarketParams` belong to the market, with no floors:
  `MAX_PERIOD`, `MAX_RATIO_BPS` and `MAX_COLLATERALS` bound them, for overflow
  and state size, and `validate` refuses only what breaks the accounting (see
  [No policy in the protocol](#a-market)). There is no admin, oracle account or treasury: each
  `CollateralSpec` names its own feed (account and program).
* Effects name their market and token: `LockCollateral { market, token, from,
  amount }`, `MintZxmr { market, to, amount }`, and so on. On LEZ each market's
  zXMR definition is a PDA seeded by the market id, and each market keeps its
  collateral in escrow holdings of its own, so a market pays only from what it
  locked (`program/README.md`, Tokens). `token` is `NATIVE_TOKEN` (`[0; 32]`)
  for LEZ's native token; `CollateralSpec::asset` and `CollateralAsset` give it
  as `Native` or `Token { definition }` for clients.
* Curator: `open_market` (anyone), `propose` and `cancel_change` (the curator
  only) and `execute` (anyone, after the timelock, whenever after that: a change does not expire) for a
  `Change`: `ApproveOperator` (yes or no),
  `SetParams` (the cap per operator included), `ListCollateral`, `SetFeed`, `SetMinCollateral` and `Unstake`. Immediate:
  `raise_min_stake`, `lower_max_per_operator`, `retire_collateral` and `remove_operator`. Anyone:
  `add_stake`. Prices are not instructions: each token's feed is read.
* Operator: `register_vault` needs a spend-key signature of
  `reserve_message(domain, operator)` (the market's domain) and at least the
  collateral's `min_collateral` (the curator's, changed by `SetMinCollateral`),
  and allows one open vault per market; it needs no approval, but the vault
  takes deposits only once its operator is approved, and until then
  `close_vault` returns all its collateral at once;
  `leave`, `close_vault`, `announce_settlement`; `settle_exit` (anyone); `request_handover`, `accept_handover`,
  `cancel_handover`, `register_handover_key_image`, with
  `OutputUse::Handover(id)` in `justify_spend` (or
  `SpendOutputUse::Handover(id)` in `claim_spend_output`, when the
  justification goes one output per call: `open_justification`,
  `claim_spend_output`, `register_change_key_image`, `settle_justification`).
* Enforcement: deposits check the market's cap per operator (over obligations plus handovers
  accepted) and the stake minimum; `liquidate_exited` after a missed exit
  deadline; `slash_handover` when the new vault does not register the key image
  within `key_image_period`; `flag_undercollateralized`, then
  `liquidate_undercollateralized` from `liquidation_delay` to twice that after
  the flag, with a price set since. No deadline that waits for Monero evidence
  is enforced while the market's attestation trails LEZ time by more than
  `max_chain_lag`, nor until `payment_grace` after it caught up (its
  `StallHistory`, which the attestation keeps on each header and the bridge
  reads with the deadline: `Bridge::set_clock`, which `Program` sets from the
  attestation's state). Redemptions
  queue past `redemptions_per_period`. Liquidations draw the shortfall from
  the stake, up to the vault's share (`Liquidation::stake_drawn`), pay it out
  pro rata with the collateral, and
  return what is not needed to the stake at the sweep. A liquidation with a
  shortfall needs a fresh price of the stake's token. A slash never waits on a
  price: with a stale feed it draws nothing at once, and anyone draws the stake
  later with `draw_stake`.
* Settled in code: a handover's amount is set aside when it is accepted, not
  when it is requested; the griefing bond (`handover_bond_bps`) is in the old
  vault's token and goes back to the old operator once it pays; a payment to a
  vault liquidated since is `HandoverStatus::Stranded`, justified, with the
  obligations in that vault's liquidation. Retiring a token stops its vaults'
  deposits and new vaults on it, but sets no deadline: the curator removes
  their operators to force a wind-down. `request_deposit` takes the curator fee
  the depositor accepts beside the operator's terms.

## Open questions

* **Price feeds on LEZ.** The only oracle program today derives prices from LEZ
  AMM pools; there is no feed for XMR. Each collateral token needs one, in
  LEZ's standard price shape, answered to `ReadPrice` (a composer of XMR/USD and
  the token's USD price, for instance: [oracle-feeds.md](oracle-feeds.md)).
  (For a testnet, this repository's manual feed posts a typed-in price; it
  is not an answer to this.)
* **One token per market, or a wrapper** that turns several markets' zXMR into
  one token for exchanges, at the cost of sharing their risk again?
