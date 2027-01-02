<p><img src="docs/logo/zxmr.svg" width="96" height="96" alt="zXMR: the Monero symbol with a Logos badge"></p>

# zXMR: a bonded-vault Monero bridge for LEZ

**Status: a design, with a Rust library, a prototype LEZ program, a Logos
core module and a Basecamp app implementing it.** Monero's light client, the
state attestation program and the module that relays to it are
[logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation)'s, at v0.3.1. They are tested against
synthetic Monero transactions, real mainnet blocks and real Monero wallets,
and run end to end on a local LEZ sequencer, but nothing is audited and
none of it is safe for real funds. Monero's proof of work is verified
optimistically, by fraud proofs, as an optimistic rollup verifies its
state; the watcher that challenges a forged header is still being built,
so the runs so far use a devnet attestation that skips it
([how Monero is verified](#how-monero-is-verified-optimistically-with-fraud-proofs)). See [Implementation](#implementation) and [Costs](#costs).

zXMR brings XMR to LEZ (Logos Execution Zone) as tokens issued by
**curators**. There is no single zXMR: each curator runs a **market** with its
own zXMR token, and anyone may open one. The curator decides which operators
may mint its token, which collateral they post and on what terms, and stakes
its own collateral against their failures. A holder picks a curator's token as
it would pick an issuer, and carries only that market's risk. The protocol has
no admin and sets no policy.

Within a market, each vault is run by one **operator** who posts collateral on
LEZ and holds the XMR in the vault's reserve, an ordinary Monero wallet. LEZ
verifies what happens on Monero and punishes an operator by rule. The shape
follows XCLAIM / interBTC.

## The constraint

LEZ can verify that something happened on Monero, but its verdict cannot control
the Monero side. Monero has no script, so whoever holds the spend key can move
the XMR.

The [Strata bridge](https://docs.alpen.org/how-alpen-works/bitcoin-bridge)
holds deposits in an N-of-N multisig of its operators, so a single honest
operator keeps them safe. What stops one missing operator from freezing the
funds is the rest of its design: every operator signs the deposit's whole
transaction graph before the deposit is made, and Bitcoin's timelocks and
scripts then settle withdrawals, reimbursements and challenges without the
missing signer.

Monero can hold XMR under an N-of-N key too, with the same safety. It cannot
run the graph: it has no script and no relative timelocks, so pre-signed
transactions cannot be ordered in time or made to settle a dispute. On Monero
a shared key is therefore:

* **N of N:** Strata's safety, one honest signer blocks theft, without its
  liveness: one missing signer freezes the funds;
* **t of N:** it survives outages, but any t colluders can take the XMR.

zXMR keeps one key per reserve and makes theft **provable** and **costly**
instead. Every Monero spend publishes a key image, fixed by the output it
spends. If the operator has registered the key image of each output in the
reserve, any unauthorised spend can be proven on LEZ. (A reserve could still
be an N-of-N wallet of several operators; collateral would then punish a
signer that withholds its share, but not unfreeze the XMR.)

## Terms

Only terms the protocol introduces. Monero's (outputs, key images, payment
proofs) are explained where they are used.

| Term | Meaning |
|---|---|
| **zXMR** | A market's token on LEZ. Each market has its own; each of its tokens is a claim on one XMR held by one of the market's vaults. |
| **Market** | A set of vaults that mint the same zXMR, under one curator's rules: which operators, which collateral tokens and price feeds, which ratios, penalties, periods and fees. |
| **Curator** | The LEZ account that opened a market. It approves operators, sets the market's rules, stakes first-loss collateral, starts operator removals and charges the curator fee. It cannot touch any reserve's XMR or any vault's collateral. |
| **Curator fee** | The curator's reward: a share of each deposit's value that it sets, kept from the depositor's bond and paid when the zXMR is minted. |
| **First-loss stake** | Collateral the curator locks in its market. When a liquidation leaves holders short, the stake pays first. The curator sets its own minimum, and a market below it takes no deposits. |
| **Market timelock** | The delay before a curator's change takes effect, so a holder can redeem, or an operator leave, first. Changes that only lower risk apply at once. |
| **Cap per operator** | The most any one operator's vault may owe in a market: a parameter every market declares (`max_per_operator`), the same for each operator it approves. |
| **Vault** | One operator's position in one market, recorded on LEZ: its collateral, its reserve's address, and what it owes. It backs the zXMR minted against it. |
| **Reserve** | The Monero side of a vault: an ordinary Monero wallet, run by the operator, that holds the deposited XMR. Its address, outputs and spends are the **reserve address**, **reserve outputs** and **reserve spends**. |
| **Escrow** | The program-owned LEZ accounts that hold vaults' collateral, curators' stakes and depositors' bonds until the program pays them out: a token account per token, and for LEZ's native token an account whose own native balance is the escrow. |
| **Operator** | The LEZ account that opened a vault. It holds the reserve wallet's keys, registers key images, pays redemptions and justifies spends. |
| **Collateral** | The LEZ asset an operator locks in escrow for its vault, worth more than the XMR the vault owes at the price from the feed the curator chose for it: a token of LEZ's token program, or LEZ's native token. Users are paid from it if the operator fails them. A market accepts several collateral tokens, to spread risk, and each vault posts one of them. |
| **Obligations** | Everything a vault's collateral backs: zXMR issued, deposits in progress and redemptions not yet paid. |
| **Secure ratio** | Collateral value over obligations a vault needs to take a deposit or withdraw collateral. Each market sets it per collateral token. |
| **Liquidation ratio** | Below this, anyone may liquidate the vault. Also per collateral token. |
| **Deposit request** | A request to deposit XMR into a vault's reserve and mint zXMR. It holds part of the vault's capacity, with a bond from the depositor. |
| **Bond** | Collateral a depositor locks with a deposit request, a share of the deposit's value set by the vault's operator. Returned, less the operator and curator fees, once the payment is proven; paid to the operator in full if the user never pays. |
| **Operator fee** | The operator's reward: a share of each deposit's value that it sets, kept from the bond and paid when the zXMR is minted. |
| **Deposit terms** | A vault's bond and operator fee, which its operator sets and may change. A deposit keeps the terms it was requested under. |
| **Redemption** | zXMR burned so that a vault's reserve pays the XMR to a Monero address. |
| **Default** | The operator missed a deadline. The user is paid the XMR's value plus a **penalty** in collateral. |
| **Registered output** | A reserve output whose key image is recorded on LEZ, so its spend can be proven. |
| **Surplus output** | XMR an operator adds to its reserve that is not a deposit (to cover fees, say). It is registered, and nothing is minted. |
| **Challenge** | A reported spend of a registered reserve output. The operator has a set time to justify it. |
| **Justification** | The operator's proof that a spend only paid redemptions or a handover and returned change to the reserve, with a bounded fee. |
| **Slash** | Forfeiting a vault's collateral after an unjustified spend. The reporter gets a share. |
| **Liquidation** | Winding up a vault after a slash, when under-collateralised (flagged, and still so after a delay), or when it misses its exit deadline: everything it owes is paid in collateral at one fixed rate, topped up from its share of the first-loss stake if the collateral falls short. |
| **Exit** | An operator leaving a market, or being removed by the curator. Its vault stops taking deposits, the market's rules are frozen for it, and it winds down by redemptions or a handover, or its operator settles what it owes in collateral at the price; if it still owes zXMR at its deadline, it is liquidated and pays a **removal penalty** to holders. |
| **Handover** | Moving a vault's obligations, and the XMR behind them, to another vault of the same market: the old reserve pays the new one, and the new operator registers the key image. |
| **Relay** | Anyone who submits Monero block headers to LEZ, so deposits and spends can be checked against them. |
| **Watcher** | Anyone who watches Monero for spends of registered outputs and reports them. |

## Markets and curators

With a single zXMR, every holder would carry a share of every operator's risk,
and someone would have to set one policy for all. Markets split both:

* **Anyone opens a market**, with a first-loss stake of any size, zero
  included. Nobody approves curators, and the protocol sets no policy: confirmations, ratios, penalties,
  periods, fees and the timelock are all the curator's, bounded only so the
  program's arithmetic stays in range. Holders judge a market by its rules.
* **Each market mints its own zXMR.** A holder chooses a curator and carries
  only the risk of that curator's operators. The cost is liquidity split across
  markets' tokens, as between stETH and rETH.
* **The curator picks the collateral tokens** the market accepts, with a price
  feed and ratios for each: tokens of LEZ's token program, LEZ's native
  token, or both side by side (below). Several tokens spread the operators' risk: a crash
  of one liquidates only the vaults backed by it. Holders share the loss all
  the same, because a market's zXMR is fungible: a holder of a failed vault's
  zXMR may redeem at par from a healthy vault first, and whoever redeems last
  is left with the failed vault's rate. What a failed vault may draw from the
  stake is capped at its share (its obligations over the market's), so the
  rest stays for the other vaults' holders.
* **The curator has money at stake.** Its first-loss stake pays holders when a
  liquidation falls short, which happens when a vault was liquidated too late.
  That makes it the party with most reason to watch its operators, report
  spends and liquidate early.
* **The curator charges a fee:** a share of each deposit's value that it sets,
  beside the operator's own fee. Both come out of the depositor's bond and are
  paid when the zXMR is minted.
* **Changes wait for the market's timelock:** approving an operator, changing the market's parameters (penalties, periods, fees),
  listing a collateral token, pointing one at a new price feed, withdrawing
  stake. Holders and operators have that long to leave. An operator that
  leaves freezes the market's rules for its vault as they are, so a change
  proposed before it left never reaches it, and it can settle what it owes at
  the price. A change does not expire: it stays until executed or cancelled, and a
  replacement of the parameters made before they last changed is refused (`StaleParams`).
  Changes that only lower risk apply at once: raising the
  stake minimum, retiring a collateral token, removing an operator.

* **LEZ's native token is a collateral option** beside tokens, under the
  same rules: price, ratios, caps, retirement. It is the chain's own asset:
  every LEZ account holds it, so an operator, curator or depositor posts it
  from the balance it pays fees with, with no token program and no
  associated token account to create; the market's escrow of it is an
  account of the bridge whose native balance the program moves. A token
  instead lets the curator take an asset whose price risk is not LEZ's own
  (a stablecoin, for instance); a market may list both, and each vault
  picks one. The program names the native token by the native token
  program's id (all zeros), so markets, vaults and every payout treat it as
  any other collateral id.

The design, including how operators are added and removed, is in
[Curated markets](docs/curated-markets.md).

For diagrams of every flow (opening a market, deposit, redemption, spends,
liquidation, handover, headers and disputes, price feeds), of where the funds
sit, and of each market parameter, start at the
[protocol overview](docs/protocol.md): [funds](docs/funds.md) and
[market parameters](docs/market-parameters.md).

## Vaults and operators

An operator opens a vault in a market, and the market's curator approves the
operator, before or after:

* **Approval.** The curator proposes the operator: yes or no, with no amount.
  After the timelock, anyone executes the approval. What a vault may owe is the
  market's cap per operator (`max_per_operator`, one parameter for all
  operators, changed through the timelock like the others) and what its
  collateral covers, whichever is less. A vault takes deposits only once its
  operator is approved. A curator who distrusts an operator removes it.
* **Opening.** An operator registers first and needs no approval for it: the
  vault then waits for the curator's approval, taking no deposit, and the operator
  may close it at once and take all its collateral back. The curator sets the
  least collateral a vault registers with, for each listed token
  (`min_collateral`, changed through the timelock). `register_vault` takes the market, one of the market's
  collateral tokens, the reserve's Monero standard address (an ordinary
  wallet's), a signature of a fixed message with the reserve's spend key (the
  wallet RPC's `sign`), the collateral, locked in escrow, and the deposit
  terms. The signature names the market and the caller, so nobody can claim
  an address it does not control, nor replay another operator's claim. The
  caller becomes the vault's operator. It can add collateral, withdraw what the secure ratio does not
  need, and open or close the vault to deposits.
* **Capacity.** A vault takes a deposit only if its collateral, at the current
  price, covers all its obligations, the handovers it accepted and the new
  amount at the secure ratio.
  With a 150% secure ratio and XMR worth 100 units of collateral, 15,000 units back
  up to 100 XMR.
* **Finding a vault.** Vaults and their free capacity are public program
  state, so a UI lists them and the user picks one. There is no off-chain
  advertising, and no price to agree: one XMR deposited mints one zXMR.
* **Minting.** The program mints zXMR, not the operator. Once the payment is
  proven, an operator that does not register the key image cannot keep the XMR
  for free: the depositor is paid from its collateral.
* **Afterwards.** The operator registers key images, pays the redemptions that
  users direct at its vault, and justifies every spend. A market's zXMR is
  fungible, so zXMR minted by one of its vaults can be redeemed against any of
  its vaults that has issued enough. Holders therefore share the risk of all
  the market's operators, and the curator's stake stands in front of them.
* **Reward.** The operator sets its vault's deposit terms, and may change
  them at any time with `set_deposit_terms`:
  * the **bond**, as a share of each deposit's value, up to the market's
    `max_bond_bps` (10% by default);
  * the **operator fee**, as a share of the deposit's value. With the
    market's curator fee, it must fit in the bond.

  The fees are kept from the bond: once the payment is proven, the user gets
  the bond back less both fees (and less the bond's share of any XMR requested
  and not paid, which is the operator's), and the operator and the curator receive theirs
  when the zXMR is minted. An operator that never registers the key image
  earns nothing, nor does the curator, and the user gets the whole bond back
  with the default payout. A depositor states the terms and the curator fee it
  accepts when it requests a deposit, so a change at the last moment gets a
  refusal, not a higher fee. Deposits already requested keep their terms.
* **Leaving.** An operator that leaves, or that the curator removes, stops
  taking deposits at once and has `removal_notice` to wind down, under the
  market's rules as they were when it started: a curator's change executed
  later does not apply to its vault. Holders redeem against it, it buys zXMR
  back and redeems it, or it hands its obligations over to another vault of
  the market. Once it owes nothing, it closes the vault and takes its
  collateral back. It may instead announce that it settles
  (`announce_settlement`), and anyone then settles it with `settle_exit` at a
  price set more than an hour later, so it does not pick the price:
  holders are paid in collateral at the price, with no penalty, and it keeps
  its reserve's XMR, which it leaves alone for a few hours more: spends can
  still be reported for a while after any settlement or liquidation, and
  holders are paid after that. One that still owes zXMR at its deadline is liquidated
  and pays the removal penalty to holders; it too keeps the XMR, so in effect
  it is bought out at a premium.
* **Risk.** The operator loses collateral if it misses a deadline, spends
  without justification, lets its collateral stay below the liquidation ratio,
  or lets its exit deadline pass.

## Flows

The diagrams name the operations of [`zxmr-core`](crates/zxmr-core). Every
Monero fact LEZ acts on is a transaction with a proof that it is in a
confirmed block.

### Deposit (mint)

1. The user picks a vault and requests a deposit, which holds capacity against
   its free collateral.
2. The user sends XMR to the reserve address and proves the payment to LEZ.
3. The operator registers the output's key image, with a proof that it is
   correct.
4. zXMR is minted to the user.

**Why reserve first, and why a bond.** The user must know the vault can back
the XMR before sending it. Otherwise the XMR could land in a vault whose
collateral is already used up, and nothing could be minted for it. So a
deposit request holds part of the vault's capacity, and for as long as it is held
(the payment period plus a grace period, 30 hours by default) nobody else can
use that capacity. Without a cost, anyone could hold a vault's whole capacity
and never pay, shutting it to deposits for free. The bond makes that cost
something. The user locks it in the collateral token, at the share of the
deposit's value at the current price that the vault's operator chose. It comes
back, less the operator and curator fees, as soon as the payment is proven. If the user
never pays, the operator gets all of it for the capacity it held idle.

Step 3 needs the operator's spend key, so an operator could receive XMR and stay
silent. If the key image is not registered by a deadline, the user is paid from
the operator's collateral.

The program must check that the output pays the reserve, that the amount matches
its commitment, that `unlock_time` is zero, and that neither the transaction
output nor the one-time output key has been counted before. Change outputs from
the reserve's own spends must not be claimable as deposits.

```mermaid
sequenceDiagram
    actor U as User
    participant UW as User's wallet
    participant XMR as Monero chain
    participant Z as zXMR program on LEZ
    actor O as Operator
    actor C as Curator
    U->>Z: request_deposit(vault, amount, terms, curator fee), locking the bond
    Z-->>U: deposit id
    break user never pays
        U->>Z: anyone calls cancel_deposit(id) after the grace period
        Z-->>O: bond paid to the operator
    end
    UW->>XMR: pay the amount to the reserve address
    Note over XMR: wait min_confirmations
    U->>Z: prove_deposit(id, tx, inclusion proof, payment proof)
    Note over Z: the output pays the reserve, opens its commitment,<br/>was never counted, and the proof is bound to this deposit
    Z-->>U: bond returned, less the operator and curator fees
    break operator misses the key image deadline
        U->>Z: claim_deposit_default(id)
        Z-->>U: collateral worth the XMR, plus a penalty, plus both fees
    end
    O->>Z: register_deposit_key_image(id, key image, signature)
    Z-->>U: mint zXMR
    Z-->>O: operator fee
    Z-->>C: curator fee
```

The main line is the normal path; each `break` box is where it stops when
someone fails to act. The payment proof is built from the user wallet's
`get_tx_key`, and the key image signature from the reserve wallet's
`export_key_images`.

### Redemption (burn)

1. The user burns zXMR and gives a Monero address.
2. The operator pays that address and proves it by a deadline:
   `redemption_period`, or later when more than `redemptions_per_period`
   are queued at the vault. A Monero transaction pays at most 15 outputs and
   its change is locked for 10 blocks, so a flood of small redemptions would
   otherwise force an honest operator to default.
3. If the operator does not, the user takes collateral instead.

A payment proof can satisfy only one redemption. Change must return to the reserve,
and its key image must be registered.

```mermaid
sequenceDiagram
    actor U as User
    participant Z as zXMR program on LEZ
    actor O as Operator
    participant VW as Reserve wallet
    participant XMR as Monero chain
    U->>Z: request_redemption(vault, amount, address)
    Z-->>U: burn zXMR
    break operator misses the redemption deadline
        U->>Z: claim_redemption_default(id)
        Z-->>U: collateral worth the XMR, plus a penalty
    end
    O->>VW: transfer exactly the amount to the address
    VW->>XMR: tx spends registered outputs, change back to the reserve
    Note over XMR: wait min_confirmations
    O->>Z: justify_spend(vault, tx, inclusion proof, claims)
    Note over Z: every output is claimed: the exact payment to the redemption,<br/>or change with its key image. The fee is within max_spend_fee.<br/>Redemption Paid, inputs Spent, change registered
```

### Theft

A spend of a registered key image is legitimate only if the same transaction is
shown, within a set window, to pay queued redemptions or an accepted handover
(or only the reserve itself), with a bounded fee and all change returned to
the reserve. A spend with an `unlock_time` is still a spend, and is reported
like any other. Otherwise the collateral
is forfeited. This needs no vote: the evidence is a transaction included in the
Monero chain.

```mermaid
sequenceDiagram
    actor O as Operator
    participant XMR as Monero chain
    actor W as Watcher
    participant Z as zXMR program on LEZ
    O->>XMR: tx spends a registered output, publishing its key image
    W->>XMR: sees a registered key image spent
    W->>Z: report_spend(vault, tx, inclusion proof)
    Note over Z: challenge open for justification_period
    break not justified by the deadline
        W->>Z: slash(vault, tx)
        Z-->>W: reporter_reward_bps of the collateral
        Note over Z: vault liquidated for theft
    end
    O->>Z: justify_spend(vault, tx, inclusion proof, claims)
    Note over Z: challenge Justified
```

An honest operator justifies each spend as soon as it confirms, as in a
redemption, and a later report of it is refused.

Every step rests on a proof that something **was** included in the Monero chain.
Where the protocol needs to act on something not happening, the party that should
have acted has to show it did before a deadline.

### Liquidation

A vault that is slashed (for a theft, or for a handover whose key image it never
registered), whose collateral stays below the liquidation ratio, that misses
its exit deadline, or whose leaving or removed operator settles stops
operating. Its collateral then settles everything it owes at one fixed rate
per XMR. If the collateral is worth less than what the vault owes, the
market's first-loss stake makes up the difference, up to the vault's share of
the stake: its obligations over those of the market's operating vaults and its
own. One vault's failure cannot drain the stake the others' holders count on.

* **One price print cannot liquidate.** Anyone flags a vault below its
  liquidation ratio (`flag_undercollateralized`); it may be liquidated from
  `liquidation_delay` after the flag to twice that, and only if a price set
  since still shows the breach. Meanwhile its operator may add collateral,
  which clears the flag once the vault is healthy.
* **A report does not block a liquidation.** An operator could otherwise keep
  a self-spend reported at all times and stay unliquidated while the price
  runs away. A liquidated vault with a spend report open pays nothing out
  until the report is settled; if it ends in a slash, the liquidation turns
  into a theft liquidation, with no cap and the reporter rewarded, so a thief
  cannot escape through a capped liquidation. A handover paid to the vault
  whose key image is past its deadline still blocks a capped liquidation:
  anyone may slash it at once.
* **The stake's price.** A liquidation with a shortfall waits for a fresh
  price of the stake's token, so whoever liquidates cannot skip the stake by
  picking a moment when that price is stale. A slash does not wait: its stake
  is drawn later, with `draw_stake`.

```mermaid
flowchart TD
    S["slash or slash_handover:<br/>an unjustified spend or an unregistered handover"] --> LT["Liquidated for theft<br/>rate: collateral left / obligations"]
    F["flag_undercollateralized, then after liquidation_delay<br/>liquidate_undercollateralized: still below the liquidation ratio"] --> LU["Liquidated, under-collateralised<br/>rate capped at price + penalty"]
    RM["liquidate_exited:<br/>exit deadline passed"] --> LR["Liquidated after its exit deadline<br/>rate capped at price + penalty + removal penalty"]
    SR["announce_settlement, then settle_exit:<br/>the leaving or removed operator settles at a later price"] --> LS["Settled<br/>rate capped at price"]
    LU -.->|an open report ends in a slash| LT
    LR -.->|an open report ends in a slash| LT
    LS -.->|an open report ends in a slash| LT
    LT --> ST["its share of the first-loss stake covers any shortfall"]
    LU --> ST
    LR --> ST
    LS --> ST
    ST --> SET{{"each obligation is paid at the rate"}}
    SET --> H["zXMR holders: redeem_liquidated"]
    SET --> R["pending redeemers: claim_redemption_default"]
    SET --> D["depositors awaiting a key image: claim_deposit_default"]
    H --> SW["sweep_liquidated, once all are settled"]
    R --> SW
    D --> SW
    SW -->|collateral left, after a theft| TR["reporter"]
    SW -->|collateral left, otherwise| OP["operator"]
    SW -->|stake not needed| MS["market stake"]
```

## What the user trusts

| | THORChain | zXMR |
|---|---|---|
| Who confirms a deposit | The nodes that also hold the keys | LEZ, checking Monero |
| Signing | Threshold signatures ([exploited in May 2026](https://www.cryptotimes.io/2026/05/17/10-8-million-drained-inside-the-thorchain-exploit-that-froze-cross-chain-defi-for-13-hours/)) | One ordinary wallet per vault |
| Theft | Needs a threshold of a vault's signers | The operator alone can, and loses collateral |
| What the user relies on | Honest supermajority and bonds | Collateral worth more than the XMR, the curator's stake, and the curator's choice of operators and price feeds |

zXMR is better on **who judges**, not on whether the XMR can be stolen. A user
protected against theft gets collateral, not XMR.

No network-wide key holds XMR, and nothing is pooled beyond a market: each
operator risks its own capital, each curator its stake, and a holder carries
only the risk of the market whose token it holds.

## Compared with RFP-003 atomic swaps

[RFP-003](https://github.com/logos-co/rfp/blob/master/RFPs/RFP-003-atomic-swaps.md)
asks for trustless atomic swaps between LEZ and Monero (among other chains).
They use the h4sh3d/COMIT protocol: the XMR is locked to a key split between the
two parties, and an adaptor signature on LEZ hands over the missing key share
when the LEZ side is claimed. A maker advertises offers over Logos Delivery and
negotiates over Logos Chat.

The two solve different problems. A swap **exchanges** XMR for an LEZ asset
with a counterparty; zXMR **brings XMR onto LEZ** and lets it come back.

| | RFP-003 atomic swap | zXMR |
|---|---|---|
| What the user ends with | An LEZ asset the maker offers (LEZ or a token) | zXMR: XMR exposure on LEZ, redeemable 1:1 |
| Counterparty | A maker with the opposite asset, per trade, at a negotiated price | Any vault of the chosen market with free capacity, at par |
| Who could take the funds | Nobody: both legs complete, or both refund | The vault operator, who then forfeits collateral |
| What LEZ must verify about Monero | Nothing: the LEZ program checks a signature, and each party checks the Monero leg with its own wallet | Every deposit and spend, through a Monero light client whose proof of work is checked by a header zone or fraud proofs |
| Price oracle and collateral | Not needed | Needed, over-collateralised, plus a curator's stake |
| Risk after the trade | None: the user holds a native asset | Until redemption: theft is repaid in collateral, not XMR, and a collateral crash leaves zXMR under-backed |
| Liveness | Both parties stay online (or run a daemon) until the swap completes or refunds | The user can go offline after minting; the operator must meet every deadline |
| Monero privacy | The Monero leg looks like an ordinary transaction | The reserve's outputs, amounts and spends become public |
| LEZ cost | A signature or key-share check, with no Monero data | Several Ed25519 operations per deposit or spend, plus header tracking |
| Maturity | Published, formally analysed, in production between BTC and XMR since 2021 | A new design, resting on Monero verification on LEZ that nobody has prototyped |

**Where swaps win.** For moving value between XMR and an LEZ asset, a swap is
the better tool: it needs no oracle, no collateral and no Monero verification on
LEZ, and leaves no one holding the user's XMR. RFP-003 asks for exactly this
property ("without bridges, custodians, or wrapped tokens"), and zXMR does not
have it.

**Where zXMR wins.** zXMR is worth its extra trust only where users need XMR
itself on LEZ, as a token any LEZ program accepts:

* **Holding XMR value on LEZ**: in a pool, as loan collateral, or moved
  privately between LEZ accounts, with no Monero transaction each time.
* **No counterparty per trade**: a vault is standing capacity. A user who
  deposits needs no maker holding the asset they want, no negotiation, and no
  timelock to watch.
* **Trades stay on LEZ**: once minted, zXMR can change hands any number of
  times without a Monero transaction, until someone redeems it.

They can also combine: an LEZ exchange pool of zXMR against other tokens
offers XMR prices on LEZ, and RFP-003 makers could use it to rebalance.

## What could sink it

* **Monero verification on LEZ.** The whole supply depends on it. zXMR
  verifies Monero's proof of work optimistically, through fraud proofs: a
  forged header is rejected as long as one honest, funded watcher challenges
  it within its window and LEZ does not censor that watcher for a whole
  response window ([how Monero is verified](#how-monero-is-verified-optimistically-with-fraud-proofs)).
  Compare a committee of sequencers that signs that a deposit happened,
  where 2/3 of them can mint unbacked zXMR. Like any light client, header
  verification does not check that transactions are valid, so it assumes,
  as Monero itself does, that the majority of hash power is honest.
* **Reorgs.** A reorg deeper than the confirmation wait leaves zXMR unbacked;
  it takes a large share of Monero's hash power.
  Monero reorganised
  [18 blocks in September 2025](https://github.com/monero-project/monero/issues/10064),
  so a market's wait should be at least 20 to 30 blocks. The protocol does not
  enforce it: a curator that waits less exposes its own holders. A reorg can
  also replace a justified redemption payment with another spend of the same
  outputs. That spend can be reported: the bridge stores the block of each
  justified spend, and once the market's attestation shows that block orphaned the
  justification is undone, its redemptions are owed again and the new spend
  must be justified. Only proof of orphaning undoes it: a block the client
  has forgotten (older than its retention) proves nothing, so the report is
  refused. A pruned fork block leaves a marker that keeps reading as
  orphaned. Handovers it paid stay paid; the accepting vault answers for XMR
  it never received.
* **The attestation's liveness.** Deadlines run on LEZ time, while Monero
  evidence can only be shown once relays have submitted the headers. If
  relaying stalls, an honest party could miss a deadline with its payment
  already on Monero. So while the market's attestation's tip trails LEZ time by more
  than `max_chain_lag`, no deadline that waits for Monero evidence is
  enforced (cancellations, default claims, slashes, exit liquidations), and
  once it catches up each is pushed back to `payment_grace` after that. A
  long stall delays users' default claims by as long. The attestation keeps
  this stall history itself, on each header, and the bridge reads it with
  every such deadline, so nobody can enforce one without it.
* **The market's attestation.** Everything a market knows about Monero comes
  from the one state attestation program its curator named when it opened
  it. An attestation that lies, or that anyone can make lie, takes the
  market's holders and operators down with it; markets on other
  attestations are walled off from it. See
  [the market's attestation](docs/curated-markets.md#the-markets-attestation).
* **Collateral and price feeds.** Both are needed on LEZ. The collateral
  tokens' market value caps the bridge, and a price crash leaves the vaults
  backed by that token under-backed. Several tokens per market spread this, but
  each needs a price feed, and LEZ has none for XMR today. This is probably the
  biggest obstacle. A feed that stops does not strand its vaults: default
  claims fall back on the last price (capped at the vault's collateral),
  handover bonds need no price, and the curator can point the token at a new
  feed through the timelock. Liquidation still needs a fresh price.
  A feed is a price account in RFP-019's format, read by the bridge
  ([docs/oracle-feeds.md](docs/oracle-feeds.md)). For a testnet, this
  repository's manual feed program holds prices one person types in
  (testnet only, not a market price).
* **Cost.** With risc0's accelerated curve arithmetic, a payment proof costs
  about 2.7M cycles in the RISC Zero executor and a key image proof 3.1M,
  against a cap of 10M per transaction (`program/README.md`, "Cycles of the
  Monero checks"). Each fits in its own message; a spend with several outputs
  does not fit in one. What each party pays in fees is in [Costs](#costs).
* **Privacy.** Vault amounts and spends become public.
* **Curators.** A curator that admits careless operators, or names a bad price
  feed, puts its market's holders at risk. Its stake and the timelock limit the
  damage, but holders still have to judge curators.
* **FCMP++.** The key image proof will need rechecking against Monero's coming
  proof system.

## How Monero is verified: optimistically, with fraud proofs

Everything a market knows about Monero comes from its attestation program.
On every header, as it arrives, that program checks:

* the links between blocks;
* median timestamps;
* the difficulty rule and cumulative work;
* transaction roots.

Monero's proof of work, each header's RandomX hash, is verified
**optimistically**, the way an optimistic rollup verifies its state: a
header is claimed on a bond and becomes final once its challenge window
passes undisputed; anyone who finds the hash wrong challenges it, and the
dispute ends with one RandomX step checked on LEZ and the loser's bond
forfeited. One honest, funded watcher that LEZ does not censor keeps a
market safe. The app detects a forged header for its users, and a person
starts the challenge.

Optimistically, because the direct check cannot run where it would be
needed: `monero-lightclient`'s `randomx` feature verifies RandomX with the
reference library (tested on mainnet blocks), but a light-mode check needs
a 256 MiB cache and roughly a billion cycles or more per header (an
estimate), 100 to 1,000 times a LEZ program's 10M cap, and LEZ sequencers
will not verify Monero headers.

Where it stands: both halves are built. The on-chain half (claims,
bisection disputes, the one-step check, slashing) has run on a sequencer.
The off-chain half is logos-monero-attestation v0.3.12's module, which zXMR
depends on: it relays on a stake, defends its claims, flags a forged
header, and plays a dispute to the end once a person has started it from
the app's Relay page; it is tested in process with the real program. No
`FraudProof` attestation is deployed yet: the demo and the e2e run use a
devnet attestation (`PowMode::Unchecked`, published in its config), which
skips the proof of work and holds nothing of value, and the bridge accepts
one only when built with its `devnet` feature.

The design is in
[logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation#how-headers-are-verified-optimistically-with-fraud-proofs),
where the attestation program lives: claims on a stake, a challenge
window, a bisection of the header's RandomX computation (written as a step
machine) down to one step the program checks, and the loser's stake or
bond forfeited. Its attacks and stages are in
[its fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.3.0/docs/fraud-proofs.md);
which of its messages to send privately, in [docs/gas.md](docs/gas.md).

**How the bridge sees it.** A market names its attestation like any other
program. The attestation shows markets only final headers, so a dispute
holds its tip back, and a tip that lags pauses the market's deadlines like
any other stall, through the stall history the attestation keeps.

**Potential alternatives**, not the current implementation and not being
built ([logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation#potential-alternatives)
says what would make each worth revisiting). Either would be another
attestation program a curator names, and would not change the bridge.

* **A Monero header zone:** a zone on the Logos blockchain whose sequencers
  check RandomX natively would send the headers it accepts to an
  attestation program on LEZ. It needs cross-zone messaging into LEZ,
  removed in
  [logos-execution-zone#1147](https://github.com/logos-blockchain/logos-execution-zone/pull/1147)
  and being redesigned, and markets on it would trust the zone's
  sequencers, with `exposure_cap` as their main defence. It would be
  cheaper per header and add no challenge window.
* **Validity proofs of headers (zk):** each header's RandomX proven in a
  zkVM and the proof checked on LEZ, with no disputes. Billions of cycles
  per header (about 6.5G in SP1 by randomx-sp1's own account) against a
  block every two minutes.

## Costs

LEZ charges a transaction for its execution (RISC Zero cycles, "exec gas")
and its bytes, each times a base fee. Both base fees have a floor of 8 and
rise by up to an eighth per full block. The figures below are **fee units at
the floor**, `8 × (exec gas + bytes)`, measured on a local LEZ v0.4.1
sequencer unless marked "est."; at other fee levels multiply by base fee ÷ 8.
The details, and the measurements behind them, are in
[docs/gas.md](docs/gas.md), logos-monero-attestation's
[fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.3.0/docs/fraud-proofs.md#economics)
and [program/README.md](program/README.md#measured-lez-v041-local-standalone-sequencer).
The relaying and dispute messages are the attestation program's, measured
here before it moved; the move changed only its config hash's domain tag.

### Per message

A **private** transaction (LEZ's privacy-preserving kind) is proven by its
sender: the heavy check runs in the proof and the sequencer settles only the
result. It costs a fixed 409,764 cycles and 223 KB for the proof, about 5.2M
at the floor before it does anything, and 15 to 26 minutes of proving with
about 10 GB of RAM (a laptop CPU, measured).

| Message | Sent by | Public | Private |
|---|---|---:|---|
| `RequestDeposit` (bond in) | depositor | ~4.2M | not worth it |
| `ProveDeposit` (payment proof, reads the attestation) | depositor | 26.8M | 9.87M single-phase (goes stale, see below); ~11.5M two-phase (est.) |
| `RegisterDepositKeyImage` (zXMR minted) | operator | 27.5M | 7.90M |
| `RegisterVault` (address and reserve signature) | operator | 24.3M | ~9M (est., not built) |
| `RequestRedemption` (address decode) | redeemer | ~19M (est.) | ~8M (est., not built) |
| Justifying a redemption with change | operator | ~90M, as five messages (est.) | ~18M, as one `JustifySpend`, two-phase (est.) |
| `OpenMarket`, `WithdrawCollateral` | curator, operator | ~2.3M | not worth it |
| `Propose`, `Execute` | curator | ~0.9M | not worth it |
| `ClaimHeader` + `Finalize` (one header) | relayer | 7.9M + 10.3M = 18.2M | not worth it: the bytes must be stored |
| `ClaimCache` (once per 2048 blocks, about 2.8 days) | relayer | 10.3M | not worth it |
| `Stake`, `Challenge`, `Bisect`, `Choose` | relayer, watcher | 0.47M to 2.0M | not worth it |
| `OneStep`, the costliest (a hash chunk) | relayer in a dispute | 20.2M | 10.4M |

**Rule of thumb.** At equal base fees, a message is worth sending privately
when it spends more than about 0.65M cycles on a pure check. In zXMR that is
every Monero proof (2.7M to 3.1M cycles each) and the large RandomX steps,
and nothing else. Keep public what must be stored anyway (headers, claims,
programs) and every small move. Fall back to public when storage costs
several times more than execution, when no prover is at hand, or when the
message must land within minutes.

### Relaying

Under fraud proofs a relayer (`monero_attestation_module`'s `relay`) claims
each header and later finalizes it:
about **18.2M per header** (claim 7.9M, finalize 10.3M), so **about 13.1G a
day** for Monero's 720 blocks, plus 10.3M per seed epoch for the cache
claim. That is about 4% of LEZ's target throughput per relayer. Nothing pays
relayers yet.

### Who pays what

| Party | Pays | Locks | Earns |
|---|---|---|---|
| Depositor | `RequestDeposit` and `ProveDeposit`: about 31M per deposit, about 16M with a two-phase private proof (est.) | a bond, returned less both fees once the payment is proven | |
| Operator | `RegisterVault` once; `RegisterDepositKeyImage` per deposit (27.5M, or 7.9M privately); a justification per Monero spend | collateral above the secure ratio | the operator fee, from each deposit's bond |
| Curator | `OpenMarket` and each change (about 1M to 2.3M) | the first-loss stake | the curator fee, from each deposit's bond |
| Relayer | 18.2M per header, about 13.1G a day | a stake, slashed on a lie (about 3.2G, sized for fees 100 times the floor) | nothing yet: operators and curators need headers, so they are the natural relayers; a share of the operator fee could pay them |
| Watcher | in a dispute, about 8M of moves | a challenger bond (about 5.2G, or 3.2G once claimants answer privately) | part of a lying relayer's stake |

Redeemers pay `RequestRedemption`. A party that misses a deadline pays in
collateral, not fees: see [Flows](#flows).

**In dollars, as an assumption.** LEZ fees have no price yet. If a
transaction of 0.45M fee units (a `Stake`, about the smallest program call)
cost **$0.01** (an assumption, not a price), a header would cost about
$0.40, relaying about $290 a day, and a public deposit about $0.70 for the
depositor and $0.60 for the operator. Priced off a public native transfer
(about 7,000 fee units) instead, every figure would be about 64 times
higher.

### Known limits

* **Private reads go stale.** A bridge message that reads Monero
  (`ProveDeposit`, `JustifySpend`, `OpenJustification`) carries the
  attestation's root, and the attestation's `Expect` refuses unless the
  live root matches it byte for byte. The root changes with every header
  that joins the chain, about every 2 minutes, and proving takes 15 to 26,
  so the measured single-phase private `ProveDeposit` would nearly always
  fail at settlement on a live chain, and still be charged. It passed only
  because no relayer was running. The fix is two phases: prove the check
  privately into a fact record that touches no live state, then consume it
  in a cheap public message. **It is not built**, nor is the alternative,
  a monotone attestation read (`ExpectAtLeast`), which would be
  logos-monero-attestation's
  ([Known limits](https://github.com/marclawclaw/logos-monero-attestation#known-limits)).
* Private messages that read only bridge records (`RegisterDepositKeyImage`)
  go stale too when another message changes those records first, such as
  another deposit on the same vault. The two-phase form fixes this as well.

### Not measured yet

* **Header batching, and difficulty windows stored as deltas.** Most of a
  header's cost is moving its 12 KB difficulty window, twice when it is
  finalized. Claiming several headers per message and storing each window as
  a delta to its parent's are planned, and **estimated** at roughly 3 times
  cheaper per header. Neither is built or measured.
* **On-demand range claims**, relaying a range of headers only when someone
  needs one: the research found they save little, because checking the
  difficulty needs every header in the range anyway.
* Spend justifications, `RequestRedemption` and the private `RegisterVault`
  on a sequencer: the figures above are estimates from the RISC Zero
  executor. Proving on a GPU.

## Open questions

* Which collateral tokens and price feeds will exist on LEZ? The only oracle
  program today derives prices from LEZ exchange pools, and nothing prices XMR.
* How large must the collateral ratio and liquidation margin be for XMR
  volatility?
* Can private execution hide deposit amounts while the vault's accounting stays
  checkable?
* Is the operator fee, charged on deposits, enough to pay operators for
  locking collateral, or do redemptions need a fee too, as in interBTC?
* Should several markets' zXMR be wrapped into one token for exchanges, at
  the cost of sharing their risk again?

## Implementation

One crate here, [`zxmr-core`](crates/zxmr-core), on logos-monero-attestation's
crates (v0.1.0, by git tag). Built without default features, it is `no_std`
(with `alloc`) and builds for the RISC Zero guest target with Rust 1.88, as
they do:

* [`monero-lightclient`](https://github.com/marclawclaw/logos-monero-attestation/tree/v0.3.0/crates/monero-lightclient)
  (with `monero-evidence`, which it re-exports) checks Monero evidence:
  * **Transactions** are submitted pruned (prefix and RingCT base) with the
    hash of their prunable part. The transaction hash commits to both, so the
    verifier never parses CLSAG or Bulletproofs+ data.
  * **Payment proofs** show that an output pays an address without revealing
    the transaction secret key `r`. The prover gives `D = rA` and proves
    `log_base(R) = log_A(D)`, like Monero's `OutProofV2`. Anyone can then
    recompute the one-time key, the view tag, the amount and its commitment.
    The proof commits to a message (a deposit id, say), so whoever sees it
    cannot replay it for another purpose. Revealing `r` would let them claim
    the payment. The proof is built from what `get_tx_key` returns. Standard
    addresses and subaddresses are supported, with or without additional
    transaction keys. The recipient can prove the same with its view key
    instead (`D = aR`, as Monero's `InProofV2`), which is how a reserve proves
    its change: when a wallet pays a single subaddress it publishes `R = rD`,
    and the change back to its own standard address is then out of reach of
    the transaction key. Like wallets, the verifier ignores additional keys in a
    transaction that has no main key.
  * **Message signatures** are Monero's (`sign_message`, version 2) with the
    spend key: an operator proves it controls a reserve address with the
    wallet RPC's `sign`.
  * **Key image proofs** are a one-member ring signature over the key image:
    the format of the signed key images that `wallet2` exports
    (`export_key_images`), so an operator running a stock Monero wallet can
    produce them. Key images must be canonical, torsion-free and not the
    identity.
  * **Inclusion proofs** are a Merkle branch through the block's transaction
    tree plus the block header and transaction count.
  * **A header-chain light client** starts from a trusted checkpoint of 735
    blocks and follows the heaviest chain. It checks linkage, the
    60-block median timestamp, the difficulty (recomputed by Monero's
    algorithm) and RandomX proof of work, the last through a `PowVerifier`
    trait. It does not check transaction validity. Monero's future-timestamp
    limit (two hours) is checked against LEZ time: a far-future tip would
    otherwise make a stalled client look current and lift the stall guard.
    A fork may start at most `max_fork_depth` blocks below the tip, a bound
    fixed when the client starts (50 by default; Monero's deepest reorg was
    18). Deeper forks are refused, and anyone may delete their blocks
    (`prune_fork`), so fake forks cost storage only until someone prunes them
    (each leaves a small marker, so it still reads as orphaned).
  * **A state attestation** (`attestation::Attestation`) is the light client
    as a deployment runs it: a config fixed at its start (network,
    checkpoint, fork bound, retention, proof-of-work mode, clock unit) whose
    hash names it, and a stall history (when the tip last advanced, and the
    catch-ups after stalls) that the bridge's deadlines read. It is its own
    LEZ program, logos-monero-attestation's, separate from the bridge; its
    messages and records are `monero-attestation-types`, which
    `zxmr_program_types` re-exports as `attestation`.
* [`zxmr-core`](crates/zxmr-core) is the bridge as a state machine. Every
  operation takes the caller and the time, checks everything before changing
  anything, and returns token effects (mint or burn zXMR, lock or pay
  collateral) for the LEZ program to execute in the same transaction. Monero
  evidence is checked against the state attestation the market names. A
  market names it, when it opens and for good, in its `ChainSource`: the
  attestation program, the hash of its config, its image id as checked, an
  optional exposure cap, and the market's Monero network. An instruction runs
  on a read-only copy of that one attestation (`Program::execute(ctx, ix,
  attestation)`); another program's state, another config or another
  network is refused (`WrongAttestation`, `WrongNetwork`,
  `MixedAttestations`), and an attestation whose proofs of work are not
  checked is accepted only in a `devnet` build (`UncheckedPow`). What
  evidence shows (key images spent, outputs counted) is recorded per
  attestation program, so a market on an unsound source cannot mark another
  market's outputs spent or payments counted, and the zXMR backed by each
  attestation program over all markets is counted, capped by a market's
  `exposure_cap` (`OverExposure`). Signed and proven messages
  (`reserve_message`, `deposit_message`, `spend_message`, `surplus_message`)
  commit to the market's domain, a hash of the bridge's id (on LEZ, the
  program's account), the network, the market id and the attestation
  program and config.
  It implements [curated markets](docs/curated-markets.md#in-the-library):
  anyone opens a market with a first-loss stake; its curator approves
  operators, lists collateral tokens with their own price feeds, and changes
  its rules through a timelock; operators leave, are removed, hand obligations
  over and close their vaults.
  Its `checked` module lets a proof check run elsewhere, in a private
  transaction's proof: a checked payment or key image result binds everything
  the check covered, and the bridge takes it in place of that check only
  (see [Costs](#costs)).
* [`monero-randomx`](https://github.com/marclawclaw/logos-monero-attestation/tree/v0.3.0/crates/monero-randomx) (logos-monero-attestation)
  is RandomX light mode as a step machine with software floats, bit-exact
  with the reference library, and the one-step check a fraud-proof dispute
  ends in ([its fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.3.0/docs/fraud-proofs.md#stages), stages 1 and 2). zXMR uses it
  only to measure the step's cycles (`program/cycles`).

### Architecture

`zxmr-core`, the bridge program that wraps it (see
[below](#the-lez-program-prototype)), the core module and the Basecamp app
are in this repository; the light client, the attestation program and
`monero_attestation_module` are logos-monero-attestation's. The dashed box is
still missing.

```mermaid
flowchart LR
    subgraph Monero
        UW["User wallet<br/>monero-wallet-rpc"]
        VW["Reserve wallet<br/>monero-wallet-rpc, run by the operator"]
        MD["monerod"]
    end
    subgraph Host["Off-chain"]
        UI["UI"]
        CM["zxmr_module<br/>builds proofs from wallet output"]
        RL["monero_attestation_module<br/>relays headers, permissionless;<br/>inclusion evidence"]
    end
    subgraph LEZ
        subgraph PR["zXMR program"]
            CORE["zxmr-core<br/>Bridge state machine"]
            MON["monero-lightclient<br/>payment, key image and inclusion proofs"]
        end
        AT["State attestation program<br/>Monero light client, one per config,<br/>named by each market"]
        TK["Token programs<br/>zXMR and collateral"]
        OR["Price feeds<br/>one per collateral token"]
    end
    UW -->|transfers| MD
    VW -->|transfers| MD
    UI --> CM
    CM -->|get_tx_key, export_key_images| UW
    CM -->|get_tx_key, export_key_images| VW
    MD -->|blocks, through monero_node_module| RL
    RL -->|Submit, Prune| AT
    RL -->|evidence| CM
    CM -->|operations with proofs| CORE
    CORE -->|proof checks| MON
    CORE -->|Expect: the chain state it read| AT
    CORE -->|effects to mint, burn, lock, pay| TK
    OR -->|prices| CORE
    classDef planned stroke-dasharray: 5 5
    class OR planned
```

The program runs `zxmr-core`, which returns token effects for the program to
execute and checks Monero evidence through `monero-lightclient` against the chain
state of the market's attestation program, which it checks in the same
transaction. Checking the proof of work is left to the attestation program, which
verifies it optimistically, by fraud proofs (see
[how Monero is verified](#how-monero-is-verified-optimistically-with-fraud-proofs)); the light client is the
logic it runs.

### Choices the design left open

* **Deposits:** the credit is the amount paid, capped at the request: an
  overpayment is not minted, and the unused part of an underpayment's
  request is released, as is the same share of the operator fee. A payment
  proof is accepted until someone cancels the expired request. A transaction
  that spends any registered key image cannot pay a deposit, which keeps
  reserve change out.
* **Counting outputs once:** every counted output's one-time key is recorded.
  A one-time key identifies its transaction output, so this also covers the
  `(transaction, index)` check. The key images spent by a deposit, a justified
  or a reported transaction are also recorded, and can never be registered
  afterwards. Otherwise the operator could spend a deposit output before
  registering its key image, in a transaction proven as a second deposit or
  justified as a redemption, and then register the first as held.
* **Spends:** `justify_spend` is both the redemption proof and the theft
  defence, and only the vault's operator may call it. If the transaction spends
  live registered outputs, every output must be claimed, all in one call. Each
  claim is either a payment of exactly the amount owed to one of the vault's
  redemptions, or change to the reserve with its key image registered in the same
  call (proven with the reserve's view key, since the transaction key cannot
  prove it when the spend paid a single subaddress), or a payment of exactly a handover's amount to the reserve of the vault
  that accepted it. The fee must also be within `max_spend_fee`. Payments must be exact
  because otherwise an operator could overpay a tiny redemption it opened for
  itself and empty the reserve. A redemption that has already defaulted may still
  be claimed: that changes nothing for it, but it justifies the spend. Released
  outputs are no longer watched and are ignored as inputs. A redemption or a
  handover may also be paid from outside the reserve. A redemption may not be
  paid to a reserve address, where it would look like a deposit.
* **Handovers:** a request sets nothing aside, so redemptions go on until
  another vault accepts it. The acceptor must be operating, have no spend
  report open, and have room under the market's cap per operator and its collateral; the amount is then
  set aside on both sides. The old reserve pays within `handover_period`, and
  nobody may cancel until `payment_grace` after that, while the payment
  confirms. The old operator's bond is `handover_bond_bps` of the collateral
  backing the amount, so it needs no price. The old operator may cancel at once, keeping its bond, if the
  acceptor stops operating or is reported. If the acceptor is liquidated
  before the payment is justified, the payment still justifies: the
  obligations follow the XMR into the acceptor's liquidation, which counted
  them.
* **Theft window:** anyone may report a confirmed, unjustified spend of a
  vault's reserve outputs. A transaction that spends several reserves' outputs
  is reported once per vault. The operator then has `justification_period` to
  justify it. A justification still counts after the deadline, until someone
  calls `slash`, because evidence of a legitimate spend should not be overruled
  by a missed deadline.
* **Liquidation:** a slashed vault pays the reporter `reporter_reward_bps` of
  its collateral. A liquidated vault freezes a rate of collateral per unit of
  obligation (issued, paid deposits awaiting their key image, pending
  redemptions and accepted handovers; requests nobody paid do not count), plus a share of
  whatever the market's first-loss stake added if the collateral was worth
  less than the obligations. Every holder of zXMR, every pending redeemer and
  every depositor awaiting a key image is then paid at that rate. After an
  under-collateralised liquidation, the rate is capped at the price at
  liquidation plus `penalty_bps` (plus `removal_penalty_bps` for a vault past
  its exit deadline; just the price when a leaving or removed operator settles),
  and what holders do not need goes back to the operator. After a theft there
  is no cap, and what is left goes to the reporter. Stake not needed goes back
  to the market. Once swept, the vault is finished: its reserve's spend key is
  free, and its operator may open another vault in the market.
* **Defaults:** when the operator misses a deadline, the user is paid the XMR
  value plus `penalty_bps`, from collateral at its token's feed price, capped
  at the vault's collateral. If the feed has gone quiet, the last price it set
  is used: a dead feed must not let an operator ignore what it owes.
* **A testnet price feed (testnet only):** there is no XMR price feed on LEZ
  yet, so this repository has a small feed program (`feed.bin`) whose poster
  types the price in. Anyone creates a feed of XMR in LGO or in a token from
  the app's Relay → Oracle page, posts its price there, and may let the
  module post it again before it goes stale (at half of the smallest
  `max_price_age` of the markets naming it); a curator then names the feed
  for a collateral when opening a market. The price is whatever its poster
  typed, not a market's, so it suits a devnet or a testnet and nothing that
  holds value: a mainnet market needs a real oracle, which is an open
  question (below).
* **Surplus:** the operator may register reserve outputs that are not
  deposits (to cover fees), and release outputs while the rest still hold what
  the vault owes.
* **Parameters** are bounded so that no deadline or payout computation can
  overflow, and checked against each other and the attestation by floors
  (`validate_for`, below); beyond those the protocol sets no policy. Release
  builds keep overflow checks on. `MarketParams::with_defaults` takes the
  clock's units per second: LEZ's clock counts milliseconds. The defaults are
  derived in [docs/timing.md](docs/timing.md) from one principle: every window
  lets an honest party correct in time.

  | Parameter | Default (mainnet) | What it guards |
  |---|---|---|
  | `min_confirmations` | 60 (2 h) | reorgs: 3.3 times the deepest seen (18 blocks) |
  | `penalty_bps`, `removal_penalty_bps` | 10%, 5% | defaults, missed exit deadlines |
  | `reporter_reward_bps` | 5% | pays watchers |
  | `curator_fee_bps`, `max_bond_bps`, `handover_bond_bps` | 0, 10%, 1% | fees and griefing |
  | `min_stake_bps` | 10% | the first-loss stake per unit of supply |
  | `deposit_period`, `payment_grace` | 24 h, 120 h | time to pay, and to confirm, show and prove a payment made at the last moment |
  | `key_image_period`, `justification_period`, `handover_period` | 48 h each | the operator's own time |
  | `redemption_period` | 120 h | the operator's own time plus the evidence delay |
  | `redemptions_per_period` | 2,500 | redemption floods: more queue up |
  | `removal_notice` | 336 h | two redemptions and their justifications |
  | `max_price_age` | 1 h | stale prices |
  | `liquidation_delay` | 1 h | one price print liquidating a vault |
  | `max_chain_lag` | 52 h | an attestation's tip trails by its challenge window (48 h), a relay and the timestamps' median |
  | `timelock` (the form's "Market timelock") | 240 h (the program's default; the zxmr_module wizard starts from the network's own values, below; the field is editable and a market keeps what it was opened with) | curator changes; one that is due does not expire: it stays until executed or cancelled |
  | `max_spend_fee`, `min_amount` | 0.01 XMR, 0.001 XMR | reserve spends, dust |

  What the zxmr_module wizard starts each field with depends on the app's network: the columns of
  docs/timing.md's table. Testnet and stagenet are mainnet divided by 100 where a time scales
  (Monero's blocks stay 2 minutes, so confirmations are a small fixed count); regtest uses the same
  formulas with floors, for a devnet whose attestation has a 5-minute challenge window and a
  1-minute response window. These are only the form's starting values, so that a market can be
  tried in a sitting on a test network: every field stays editable, the mainnet column is exactly
  the program's defaults (`MarketParams::with_defaults`) and the regtest one is
  `MarketParams::with_regtest_defaults`. Each column passes `validate_for` against an attestation
  of that network and the challenge window it assumes (a fork bound of 120 blocks on mainnet and
  30 on a test network or regtest; 21,600 blocks of retention; 2-minute blocks). A time under an
  hour is typed in minutes, from an hour in hours (where the hours are exact to a tenth), and from
  a day in days where the field is in days; what is typed is read in the unit shown.

  | Field | mainnet | testnet, stagenet | regtest |
  |---|---|---|---|
  | `min_confirmations` | 60 | 3 | 3 |
  | `deposit_period` | 24 h | 14.4 min | 10 min |
  | `key_image_period`, `justification_period`, `handover_period` | 48 h | 28.8 min | 5 min |
  | `redemption_period` | 120 h | 100 min | 24 min |
  | `payment_grace` | 120 h | 90 min | 24 min |
  | `removal_notice` | 336 h | 258 min | 58 min |
  | `max_price_age`, `liquidation_delay` | 1 h | 5 min | 5 min |
  | `max_chain_lag` | 52 h | 50 min | 12 min |
  | `timelock` | 240 h | 3 h | 10 min |
  | `redemptions_per_period` | 2,500 | 30 | 15 |

  The wizard opens a market with no exposure cap: the cap is a property of the attestation's
  security, which other markets relying on it could use up, so it is left to the attestation.

  Parameters must also suit the market's source (`validate_for`, at
  `open_market` and on every change):
  * `min_confirmations` below its fork bound (`ConfirmationsPastForkDepth`);
  * if it checks proofs of work by fraud proofs, `max_chain_lag` at least its challenge window plus
    2 Monero blocks (`ChainLagUnderWindow`): its tip trails by the window even when relayed at
    once, and a lag under it would leave every deadline that waits for Monero refused for good;
  * `redemption_period` and `payment_grace` at least `min_confirmations + 1` blocks plus
    `max_chain_lag`, the confirmations, the lag allowed and a proof (`PeriodUnderEvidence`);
  * `timelock` and `removal_notice` at least `redemption_period + justification_period`
    (`TimelockUnderExit`, `RemovalNoticeUnderExit`): a holder can leave before a change applies.
    Regtest skips these two so demos stay short, and holders on regtest may not be able to exit before a change
    applies;
  * the longest period that needs Monero evidence (`deposit_period + payment_grace`,
    `redemption_period`, `justification_period`, `handover_period`, `removal_notice`) plus about two
    days (`EVIDENCE_MARGIN_BLOCKS`) within the source's header retention, about 30 days
    (`PeriodsOutlastEvidence`).
* **Price:** each collateral listing names a feed of XMR in that token, by
  account and owning program, which follows LEZ's oracle standard
  (lez-programs' `twap_oracle_core`: `OraclePrice`, `ReadPrice`, `PriceReply`);
  the bridge asks it with `ReadPrice` and takes the reply of that actor only,
  with its base, quote and age checked, at every use
  ([docs/oracle-feeds.md](docs/oracle-feeds.md)). A
  [`twap_oracle`](https://github.com/logos-blockchain/lez-programs) price
  account can be named, if it prices XMR itself; one over a pool of the
  market's zXMR would be circular and is refused. It is a candidate source for
  the collateral leg of tokens traded on LEZ.

### Tested against real wallets

On a regtest node, stock `monero-wallet-rpc` wallets run the whole bridge: the
operator proves it owns the reserve with `sign`, a deposit is paid and proven from `get_tx_key`, its key image is registered from
`export_key_images`, and a redemption is paid from the reserve wallet. A watcher
reports that spend, and the operator justifies it, change included. Payment
proofs are checked in each shape wallet2 builds: a standard address, a single
subaddress (main key `rD`), and several subaddresses (additional keys). Every
exported key image verifies. The light client follows the real blocks and
computes the same hashes as monerod. Regtest fixes the difficulty at 1, so
proof of work is checked only on the mainnet fixtures.

### The LEZ program (prototype)

[`program/`](program) wraps `zxmr_core::Program` as a LEZ v0.4.1 actor
program, deployed and driven on a local sequencer by its smoke test. Its
README gives the interface: the borsh messages (`Initialize`, `Execute` of a
borsh `Instruction`, `CreateToken` for a market's zXMR), the accounts (a small
root PDA, one PDA per record: market, vault, request; token
definitions and escrows), the token-program calls of the bridge's effects, the
claims a
message carries for the records it uses, signers, time and measured gas. A
client learns the claims by running the message first on records it fetches
as the run asks for them (`monero_lightclient::store`). The attestation
program a market names is logos-monero-attestation's guest, deployed beside
the bridge (`program/README.md`, "The attestation program"). It is a
prototype in three
ways:

* **A devnet attestation.** The Monero chain comes from a separate state
  attestation program that each market names, which verifies proofs of work
  by fraud proofs ([how Monero is verified](#how-monero-is-verified-optimistically-with-fraud-proofs)).
  Until its watcher is built, the prototype's markets use a devnet
  attestation (`PowMode::Unchecked`, published in its config), on which
  anyone could forge a heavier chain; the bridge accepts it only when built
  with the `devnet` feature, as the prototype's guest is. **A mainnet release must build the guest without `devnet`** (it
  also takes a `Mainnet` source with a challenge window under an hour for regtest, and skips the two exit floors for it:
  [timing](docs/timing.md#regtest-skips-the-exit-floors)). Fork blocks deeper than an attestation's `max_fork_depth` can be
  pruned by anyone (`Prune`), which bounds how long fake forks occupy
  storage, not how many can be submitted.
* **Trusted token programs.** zXMR and token collateral are tokens of LEZ's
  token program, held through its ATA program; the admin names both at
  `Initialize`, and the program trusts them. Native-token collateral goes
  through LEZ's native token program, which is part of the chain.
* **The sender supplies the time**, bounded by the transaction's validity
  window, instead of the program reading LEZ's clock.

Which messages are cheaper sent as LEZ privacy-preserving transactions,
with the proof checks made in the proof and only their results settled
publicly, is measured and recommended in [docs/gas.md](docs/gas.md): a
private one-step costs a half to a third of a public one, and a private
deposit proof or key image registration about a third (about half in the
two-phase form a live chain needs, as the single-phase prototype's
attestation read goes stale while it proves), at 15 to 26 minutes of
proving and about 10 GB of RAM per transaction.

### The Logos core module

`module/` is the client side, a Rust core module built with
logos-module-builder. It turns the wallet's keys and Monero's chain into the
program's evidence (payment and key image proofs, spend justifications that
prove change with the reserve's view key) and sends `Execute` messages
through `lez_core`. Monero's chain comes from `monero_attestation_module`
(logos-monero-attestation v0.3.12), which reads monerod through
`monero_node_module`: for each proof, `zxmr_module` calls its
`evidence(txid)` (the pruned transaction, its inclusion proof, height, block
hash and confirmations, as borsh) through the SDK's inter-module calls. The
wallet calls that upstream `monero_wallet_core_module` lacks
([logos-monero-wallet-core-module#25](https://github.com/logos-co/logos-monero-wallet-core-module/issues/25):
the transaction key, received outputs, signed key images, and a spend-key
signature for the reserve) come from
[marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-core-module),
checked against monero-wallet-rpc on regtest. It builds with `nix build` in
`module/`, and its regtest test runs a deposit and a redemption end to end
against monerod (standing in for `monero_attestation_module`) and
monero-wallet-rpc, with the programs in memory.

Its calls, besides the operations that build evidence and submit
(`register_vault`, `prove_deposit`, `register_deposit_key_image`,
`register_handover_key_image`, `justify_spend`, `report_spend`, and
`submit` for any other instruction):

* `list(kind)` and `records()`: every market, vault, deposit, redemption
  and handover, read record by record from LEZ (the bridge keeps no index);
* `token(market, holder)`: a market's zXMR token id, its token and ATA
  programs, its supply, and a holder's holding and balance;
* `state()`, `get(kind, id)`, `reserve_message(market)`,
  `attestation_choice(...)` and the config calls.

**It checks the programs it relies on, at startup.** Once the zXMR
program is known (startup, `configure`), `zxmr_module` reads its header
from LEZ's program loader and passes it only if its image id is the
reviewed build's it ships with (`verify::ZXMR_IMAGE_ID`, the reproducible
risc0 Docker build of `program/methods/guest` that CI's `guest-docker`
job checks: `13900c315cff1a633e700161c2e5f7260e90ce207308519b7deb97f6c195dc1a`
as of the liquidated handover fix (the guest compiles in the paths of its git dependencies, which hold their commit hashes); the manual feed's,
`verify::FEED_IMAGE_ID`, is
`c266769ad0467c0ef6adb5c69b004636dcbdb0b32fb65c60d4e8b7feeb0a0da4`) and it is immutable; until it passes, the module sends
nothing and says why. `monero_attestation_module` does the same for the
attestation (logos-monero-attestation's
[How to verify the attestation program on LEZ](https://github.com/marclawclaw/logos-monero-attestation#how-to-verify-the-attestation-program-on-lez)).
Each market is checked too: its `ChainSource` must name the attestation
`monero_attestation_module` verified, with that attestation's image id;
otherwise the market is flagged unverified. `verification()` gives all of
it (`{ program, attestation, markets }`), and the app shows it on the
Relay page and in each market's header. A devnet that deploys its own
builds says so in the configs, and the checks report it:

```json
{ "network": "regtest", "programId": "…", "stateAccount": "", "account": "…",
  "expectedImageId": "<the devnet build's image id, hex>", "allowMutable": false }
```

(`monero_attestation_module` takes the same two keys.) The e2e run and the
demo deploy both programs immutable and pass their local builds' image ids
this way; nothing skips a check.

Relaying, checkpoints, attestation reads and evidence are
`monero_attestation_module`'s calls (`relay`, `checkpoint`, `attestation`,
`place`, `evidence`), configured with its own attestation program and
relaying account.

Replies are JSON any client can read, JavaScript included: accounts, hashes
and keys in hex, Monero addresses as their strings, 128-bit amounts as
decimal strings. `submit` takes the same shapes back.

`module/e2e/logosctl.sh` runs the module in a Logos core (`logosctl`,
logoscore 0.4.0) with `monero_attestation_module`, the node module, the
wallet fork and `lez_core`, driving them only through `logosctl call`, with
the wallet fork and `lez_core` 0.8.1 installed from a module catalogue and
`monero_attestation_module` built from its flake. With `ZXMR_E2E_LEZ=1` it
continues on a local LEZ sequencer through a whole deposit to zXMR minted,
the attestation module relaying the headers: CI's `lez-e2e` workflow runs it
so, and `tools/demo-up.sh` leaves it running as a local demo
([docs/demo.md](docs/demo.md)). See [module/README.md](module/README.md).

### The Basecamp app

`ui/` is zXMR's app for Logos Basecamp, a QML module over `zxmr_module` and,
for Monero's chain, `monero_attestation_module`. A sidebar, as the design
canvas has it, holds the app's name and refresh, Overview (the whole bridge in
numbers and charts; the LEZ wallet unlocked, no account needed), four roles (Use, Operate,
Curate, Relay), the chosen role's pages, the LEZ account (chosen there, from the open wallet's
public accounts) and network the app acts as, and Settings; below 792 pixels wide it becomes a switcher over the
content. Use has Markets (with each market's operators and the mint form),
zXMR Balances, Mint and Redeem; Operate shows the operator's vaults, Curate
has a Dashboard, Operators, Parameters and Balances for its markets, and Relay the attestation `monero_attestation_module` is
configured with (tip, proof-of-work mode, config hash, catch-ups). Settings
holds what every role shares (network, bridge, attestation, image ids, the Monero
node) and configures both modules.

It reads with `get_config` and `state`, then the attestation module's
`get_config` and `attestation("")`, then `records`, `token` per market and
`collateral` per listed collateral (the account's balance of it and the
market's escrow), and writes through `submit` and `prove_deposit`. LEZ's
native token shows as LGO (9 decimals, as LEZ's wallet shows it), marked
native, wherever collateral is shown. Operators, curators and
relayers are meant to run nodes that do their duties; their pages show
status only.

To install the app in Basecamp without building anything, use the
[nightly](ui/README.md#install-the-nightly-without-building).

`nix run ./ui` starts Basecamp's dev build with the app, `zxmr_module` and
every module they need. CI builds the package, runs the QML tests and
renders a screenshot of every screen against a fixture. Without a sequencer
running the bridge, only Settings shows real data. What the app still needs
(token symbols, names, a price feed, relaying status, nodes, paying from the
app) is listed in [ui/README.md](ui/README.md#gaps).

### Not done

* **The release guest.** Today's guest is built with `devnet` (`program/zxmr_actors/Cargo.toml`). A mainnet release
  must build it without: it then refuses an attestation that does not check proofs of work, and takes no source for
  regtest. (With `devnet` on, a source with a real attestation, a 48-hour challenge window, still keeps every rule.)
* An on-chain check of the attestation's image id, as defence in depth:
  the modules check both programs at startup (see
  [the Logos core module](#the-logos-core-module)), and a user's client can
  repeat the check from the market's `ChainSource`, but the bridge itself
  records the image id as the curator declared it. LEZ v0.4.1's program
  loader has `AssertMutable` but no counterpart such as `AssertHeader {
  image_id, immutable: true }`, which the bridge would send in the
  (public) market-opening transaction: a one-message addition to LEZ's
  program loader, not a node API change.
* The app against a live bridge: Basecamp loads the app and the module
  together, but the screens are tested against a fixture. The curator's
  actions are offered (Curate: each a form, a confirmation of the exact
  message, then `submit`); an operator's or owner's are listed, not offered.
* The fraud-proof watcher against a live bridge: logos-monero-attestation
  v0.3.0's module relays on a stake, detects forged headers and plays the
  disputes a person starts, and the app's Relay page has a Disputes
  section for it, but the demo and the e2e run use an `Unchecked`
  attestation ([what the demo needs for a `FraudProof` one](docs/demo.md#for-logos-monero-attestation-v030)).
* Relayer links: which relayers serve a curator's or an operator's markets,
  a link both sides make. They belong in `monero_attestation_module`, which
  does not have them yet, and the app's Relay page would show them.
* The two-phase private messages, or the attestation's `ExpectAtLeast` (see
  [Costs](#costs)): the private paths built are single-phase, and the
  address checks (`RegisterVault`, `RequestRedemption`) and the reserve
  signature have no private form.
* Header batching and difficulty windows stored as deltas.
* Spend justifications measured on LEZ. On a local sequencer
  `RegisterVault` takes about 3.0M of gas, `ProveDeposit` (reading the
  market's attestation) 3.3M and `RegisterDepositKeyImage` (minting zXMR)
  3.4M. In the executor, `JustifySpend` with a redemption and change needs
  8.8M cycles, so it also runs as
  one message per claimed output (`OpenJustification`, `ClaimSpendOutput`,
  `RegisterChangeKeyImage`, `SettleJustification`), each at most 3.1M.
* A module catalogue for `zxmr_module` and `monero_attestation_module`: CI
  installs the wallet fork and `lez_core` from marclawclaw's catalogue and
  builds the two modules itself.

### Reshaping for LEZ (next step)

The library is written as one in-memory `Bridge` value. The LEZ program will
need:

* Finished requests pruned. (The state is split into one PDA per record,
  and old headers are pruned: see `program/README.md`.)
* A fixed mapping from `Effect` to token-program calls (done:
  `zxmr_program_types::tokens`). The instructions exist: `zxmr_core::Instruction`, one per operation,
  run by `Program::execute` over the bridge and the market's attestation, and encoded
  with borsh (or JSON through serde).
* Addresses decoded once, at vault registration and redemption request, and
  stored decoded, rather than on every payment proof.
* Host helpers for the module: parsing `get_tx_key` and `export_key_images`
  output and encoding addresses (done in the module). Building headers from
  block blobs is `monero_attestation_module`'s.
* A JSON shape for the UI (done in the module: hashes and accounts as hex,
  addresses as strings, 128-bit amounts as decimal strings).

### Build and test

```sh
cargo test --workspace                                # all tests
cargo build -p zxmr-core --no-default-features --target riscv32imac-unknown-none-elf
# Against a real monerod and monero-wallet-rpc on regtest (needs them on PATH;
# tools/install-monero.sh fetches a verified release):
cargo test -p zxmr-core --test regtest -- --ignored
```

The light client's own tests (RandomX on mainnet blocks, the fixtures, the
step machine) run in [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation#build-and-test).

The LEZ program is a separate workspace; see [program/README.md](program/README.md)
for running a local sequencer, the smoke test and its private runs. The
smoke test deploys logos-monero-attestation's attestation guest, built in a
clone of it at v0.1.0 beside this one:

```sh
cd program
make guest test                 # the bridge's guest (RISC Zero toolchain, no Docker) and its tests
(cd ../../logos-monero-attestation/program && make guest)   # the attestation's guest
make smoke PAYER=<funded account>
ZXMR_PRIVATE=<private account> make smoke PAYER=<funded account>  # deposit proofs sent privately
```

The core module and the app build with Nix; see
[module/README.md](module/README.md) and [ui/README.md](ui/README.md). A
local `nix build` needs a working host store (a Nix daemon that can write
to `/nix/store`); where there is none, CI builds them:

```sh
(cd module && nix build)        # zxmr_module
cargo test --manifest-path module/rust-lib/Cargo.toml --no-default-features  # its core, without the SDK
MODULES=... module/e2e/logosctl.sh   # in a Logos core; ZXMR_E2E_LEZ=1 adds a local sequencer
nix build ./ui#screenshots      # the app's QML tests and a PNG of every screen
nix run ./ui                    # Basecamp with the app and zxmr_module
```

CI runs formatting, clippy, the tests, the regtest wallets, the `no_std` and
MSRV builds, the module's tests (regtest included), the `logosctl` run (with
`monero_attestation_module` built from the revision `module/flake.lock` pins)
and the app's tests and screenshots.

## Why we use forks

zXMR needs Monero wallet calls that the official Logos modules do not have.
We asked for most of them upstream, and use our own forks until they arrive.
The official modules cannot replace the forks today: an operator could not
open a vault, register a deposit or prove a redemption.

Published Basecamp builds
[refuse a package that takes a name from Logos's catalogue](https://github.com/logos-co/logos-basecamp/pull/643)
unless Logos signed it. So each fork that Basecamp installs has its own
package ID (`phi_…`) and a φ in its display name, and sits beside the
official app.

[`ui/flake.nix`](ui/flake.nix) and [`module/flake.nix`](module/flake.nix) pin
the exact commits, except `logos-monero-nix`'s, which the wallet core pins. The links below go to the branches that hold them, because
most of the forks' default branches do not have all of these changes.

### Monero wallet core: `phi_monero_wallet_core_module`

[Our branch](https://github.com/marclawclaw/logos-monero-wallet-core-module/tree/automation)
of [logos-monero-wallet-core-module](https://github.com/logos-co/logos-monero-wallet-core-module).

* **What we added.** Calls for the transaction key, the received outputs, the
  signed key images and a signature by the reserve's spend key. The wallet
  backend can make them without the password, for automation. A regtest
  wallet can sync, which our tests and local demo need.
* **Without it.** Operators are blocked. Nothing signs the proof that the
  operator owns the reserve, so no vault opens. Nothing gives the signed key
  images that register a deposit or prove a redemption's change. An operator
  could pay a redemption and still lose collateral, because it could not
  prove the payment.
* **Upstream.** [#25](https://github.com/logos-co/logos-monero-wallet-core-module/issues/25)
  asks for the keys, outputs and key images. The signature is only described in
  a comment there, not requested. [#26](https://github.com/logos-co/logos-monero-wallet-core-module/issues/26)
  asks for regtest.
* **We can drop it when** upstream has all four calls, regtest sync, and a way
  for an operator's node to use the calls without the wallet password.

### Monero libraries: `logos-monero-nix`

[Our fork](https://github.com/marclawclaw/logos-monero-nix) of
[logos-monero-nix](https://github.com/logos-co/logos-monero-nix), the library
that our wallet core is built on. It is not a Basecamp package.

* **What we added.** Two functions: one exports signed key images
  unencrypted, the other lets a regtest wallet sync.
* **Without it.** The wallet core cannot give signed key images, so operators
  are blocked as above.
* **Upstream.** [#5](https://github.com/logos-co/logos-monero-nix/issues/5)
  (key images) and [#4](https://github.com/logos-co/logos-monero-nix/issues/4)
  (regtest).
* **We can drop it when** upstream has both functions.

### Monero wallet backend: `phi_monero_wallet_backend`

[Our branch](https://github.com/marclawclaw/logos-monero-wallet-backend/tree/automation)
of [logos-monero-wallet-backend](https://github.com/logos-co/logos-monero-wallet-backend).

* **What we added.** Automation: the owner of a wallet lets a named module
  make the calls above on that wallet, and read its secret view key, without
  the password. The grant lasts until it ends or is revoked, but a module can
  keep a view key it has read. Automation is for test networks only, because
  the wallet is hot meanwhile. A grant can also allow payouts, which zXMR does
  not ask for. The fork also has a call that gives the wallet app one
  transaction's key.
* **Without it.** The app cannot open a vault or do an operator's duties,
  because it never asks for the Monero wallet password. The wallet app cannot
  share a deposit's transaction key.
* **Upstream.** [Wallet app #26](https://github.com/logos-co/logos-monero-wallet-ui/issues/26)
  covers the transaction key. We have not opened an issue for automation.
* **We can drop it when** upstream has the transaction key call, and either
  automation or a way for the operator to approve each proof.

### Monero wallet app: `phi_monero_wallet_ui`

[Our branch](https://github.com/marclawclaw/logos-monero-wallet-ui/tree/zxmr-intents-automate)
of [logos-monero-wallet-ui](https://github.com/logos-co/logos-monero-wallet-ui).

* **What we added.** Requests that zXMR can make and the person approves in
  the wallet: share a transaction key, choose an address, and let a module
  use a wallet. A payment under review can also be required to be one
  transaction of an exact amount.
* **Without it.** Operators cannot grant automation. Users can still mint and
  redeem, with more manual steps. To mint, they pay from a wallet that shows
  the transaction key, such as Monero's own GUI, and paste the transaction ID
  and key. Nothing checks that the deposit goes out as one exact payment. To
  redeem, they paste their Monero address.
* **Upstream.** [#26](https://github.com/logos-co/logos-monero-wallet-ui/issues/26)
  asks for the address, the transaction key and the exact amount. We have not
  opened an issue for automation.
* **We can drop it when** upstream has those three, and the backend fork can
  go too.

### LEZ App: `phi_lez_wallet_ui`

[Our branch](https://github.com/marclawclaw/logos-execution-zone-wallet-ui/tree/zxmr-accounts-select)
of [logos-execution-zone-wallet-ui](https://github.com/logos-blockchain/logos-execution-zone-wallet-ui).

* **What we added.** `lez.accounts.select`, drafted in
  [LIP 601](https://github.com/logos-co/logos-lips/pull/601): the person
  chooses in the LEZ App which account zXMR acts as. `lez.tokens.watch`: zXMR
  asks the LEZ App to show a market's zXMR, and the person approves it there.
  The LEZ App then shows how much of it each account holds. The LEZ App's
  account lists can also be searched and sorted, with named accounts first.
* **Without it.** Very little changes. zXMR shows its own list of the
  wallet's accounts instead. The LEZ App does not show zXMR, so its balance is
  only on zXMR's own page. The button that opens the LEZ App looks for
  `phi_lez_wallet_ui`, so it would need the official name.
* **Upstream.** We have not opened an issue yet.
* **We can drop it when** the official LEZ App answers `lez.accounts.select`
  and `lez.tokens.watch`, or sooner if we accept zXMR's own list and balances.

### LEZ core: `lez_core` (our own build, not a fork)

[Logos's code](https://github.com/logos-blockchain/logos-execution-zone-module)
without changes, built from
[`5abb440`](https://github.com/logos-blockchain/logos-execution-zone-module/commit/5abb440364b73549b4c1787f6a3affd9f654f629),
a commit on its main branch. [Our catalogue](https://github.com/marclawclaw/logos-modules)
publishes it. It keeps the official name and version, 0.8.1.

* **What it adds.** The fix in
  [PR 90](https://github.com/logos-blockchain/logos-execution-zone-module/pull/90),
  "let every account mention authorize". Logos's catalogue also has a
  `lez_core` 0.8.1, but built from the
  [`release/0.8.1`](https://github.com/logos-blockchain/logos-execution-zone-module/tree/release/0.8.1)
  branch, which does not have the fix.
* **Without it.** zXMR cannot call its programs, so nobody can mint, redeem,
  open a vault or post a price. No account in the call counts as signing, so
  the wallet finds no signer to pay the fee and refuses with
  `wallet FFI error 99`. Plain LEZ transfers and program uploads do not use
  the broken code.
* **Where we use it.** In the local devnet, CI and the dev build
  (`nix run ./ui`). The nightly cannot include it, because Basecamp's installer
  accepts `lez_core` only from Logos. **A nightly install therefore gets
  Logos's 0.8.1 and has this problem.** Both builds say 0.8.1, so the version
  number does not show which one is installed.
  [Issue 46](https://github.com/marclawclaw/zxmr/issues/46) tracks this and
  describes replacing the module by hand until then.
* **Upstream.** The fix is on Logos's main branch, now at version 0.8.2. On
  1 January 2027, the newest `lez_core` in Logos's catalogue was still the
  0.8.1 without it.
* **We can drop it when** Logos releases 0.8.2 in its catalogue. We plan to
  move to it then. It is built on a later, untagged LEZ commit than the v0.4.1
  that zXMR targets, and we have not tested it yet.

Our build does not change how `lez_core` handles one call at a time: reads wait
while a send runs.
[Issue 96](https://github.com/logos-blockchain/logos-execution-zone-module/issues/96)
asks Logos to change that.

### What the forks cost

Logos's Monero node module accepts some calls only from the official wallet,
by name. With our forks, you cannot change **Use Tor for**, or whether
payments go out through your own node or a public one (**Sending payments**).
The node module is also not told when a wallet is open, so it does not lock
its settings then. Our backend still refuses changes made through it.
[Node module #20](https://github.com/logos-co/logos-monero-node-module/issues/20)
asks for a way to admit other wallets.

## Related repositories

* [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation):
  the Monero light client (`monero-evidence`, `monero-lightclient`), RandomX
  as a step machine (`monero-randomx`), the state attestation program and its
  types, and `monero_attestation_module`, which relays headers and gives
  evidence. zXMR depends on its v0.1.0 tag: the crates by git, the module by
  flake input, and its attestation guest for deployments. Its
  [Consumers](https://github.com/marclawclaw/logos-monero-attestation#consumers) table lists the programs that read Monero
  through it: zXMR and logos-xmr-fundraise.
* [logos-xmr-fundraise](https://github.com/marclawclaw/logos-xmr-fundraise):
  a LEZ token sale for XMR, on the attestation (the design is
  [docs/xmr-sale.md](docs/xmr-sale.md)). Its sale logic, program types and
  core module are built and tested, in memory and on regtest; its guest
  builds and is measured but has not run on a sequencer. It is on
  logos-monero-attestation v0.1.0's crates (zXMR on v0.3.0's).
* [marclawclaw/logos-monero-wallet-core-module](https://github.com/marclawclaw/logos-monero-wallet-core-module):
  the fork of the Monero wallet module with the calls the bridge needs
  (transaction keys, received outputs, signed key images, the reserve's
  signature). [Why we use forks](#why-we-use-forks) covers it and the others.
* [lez-xmr-swap-poc](https://github.com/marclawclaw/lez-xmr-swap-poc): an
  atomic swap demo between LEZ and XMR.
* marclawclaw's module catalogue,
  [`marclawclaw/logos-modules`](https://github.com/marclawclaw/logos-modules)
  (`marclawclaw-modules`), has the wallet fork and
  [our build of `lez_core` 0.8.1](#lez-core-lez_core-our-own-build-not-a-fork).

**Other uses of the attestation.** The light client is not tied to zXMR:
[docs/xmr-sale.md](docs/xmr-sale.md) sells a LEZ token for XMR directly
against it, and compares that with selling through zXMR.

## Acknowledgements

Thanks to [spirobel](https://github.com/spirobel) for the initial idea.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in this work,
as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
