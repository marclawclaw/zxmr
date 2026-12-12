# zXMR: a bonded-vault Monero bridge for LEZ

**Status: a design, with a Rust library, a prototype LEZ program, a Logos
core module and a Basecamp app implementing it.** They are tested against
synthetic Monero transactions, real mainnet blocks and real Monero wallets,
and run end to end on a local LEZ sequencer, but nothing is audited, no
Monero proof of work is checked on LEZ yet, and none of it is safe for real
funds. See [Implementation](#implementation) and [Costs](#costs).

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
| **Curator** | The LEZ account that opened a market. It approves operators and their caps, sets the market's rules, stakes first-loss collateral, starts operator removals and charges the curator fee. It cannot touch any reserve's XMR or any vault's collateral. |
| **Curator fee** | The curator's reward: a share of each deposit's value that it sets, kept from the depositor's bond and paid when the zXMR is minted. |
| **First-loss stake** | Collateral the curator locks in its market. When a liquidation leaves holders short, the stake pays first. The curator sets its own minimum, and a market below it takes no deposits. |
| **Timelock** | The delay before a curator's change takes effect, so a holder can redeem, or an operator leave, first. Changes that only lower risk apply at once. |
| **Cap** | The most a vault may owe, set by the curator for each operator it approves. |
| **Vault** | One operator's position in one market, recorded on LEZ: its collateral, its reserve's address, and what it owes. It backs the zXMR minted against it. |
| **Reserve** | The Monero side of a vault: an ordinary Monero wallet, run by the operator, that holds the deposited XMR. Its address, outputs and spends are the **reserve address**, **reserve outputs** and **reserve spends**. |
| **Escrow** | The program-owned LEZ token accounts that hold vaults' collateral, curators' stakes and depositors' bonds until the program pays them out. |
| **Operator** | The LEZ account that opened a vault. It holds the reserve wallet's keys, registers key images, pays redemptions and justifies spends. |
| **Collateral** | The LEZ token an operator locks in escrow for its vault, worth more than the XMR the vault owes at the price from the feed the curator chose for it. Users are paid from it if the operator fails them. A market accepts several collateral tokens, to spread risk, and each vault posts one of them. |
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
  feed and ratios for each. Several tokens spread the operators' risk: a crash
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
* **Changes wait for the market's timelock:** approving an operator or raising
  its cap, changing the market's parameters (penalties, periods, fees),
  listing a collateral token, pointing one at a new price feed, withdrawing
  stake. Holders and operators have that long to leave. An operator that
  leaves freezes the market's rules for its vault as they are, so a change
  proposed before it left never reaches it, and it can settle what it owes at
  the price. A change not executed within a second timelock expires.
  Changes that only lower risk apply at once: lowering a cap, raising the
  stake minimum, retiring a collateral token, removing an operator.

The design, including how operators are added and removed, is in
[Curated markets](docs/curated-markets.md).

## Vaults and operators

A curator approves an operator, and the operator opens a vault in that market:

* **Approval.** The curator proposes the operator with a cap on what its vault
  may owe. After the timelock, anyone executes the approval. The curator may
  lower the cap at once, and raise it through the timelock.
* **Opening.** `register_vault` takes the market, one of the market's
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
  the bond back less both fees, and the operator and the curator receive theirs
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
  collateral back. It may instead settle at any time with `settle_exit`:
  holders are paid in collateral at the price, with no penalty, and it keeps
  its reserve's XMR. One that still owes zXMR at its deadline is liquidated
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
    SR["settle_exit:<br/>the leaving or removed operator settles"] --> LS["Settled<br/>rate capped at price"]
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

* **Monero verification on LEZ.** The whole supply depends on it. If a committee
  of sequencers merely signs that a deposit happened, 2/3 of them can mint
  unbacked zXMR. Running RandomX inside a program is far beyond LEZ's cycle
  cap, and LEZ sequencers will not verify Monero headers, so the proof of
  work has to be checked by a Monero header zone (trusting its sequencers)
  or through fraud proofs: see [the proof-of-work gap](#the-proof-of-work-gap). Header
  verification also does not check that transactions are valid, so it still
  assumes honest majority hash power.
* **Reorgs.** A reorg deeper than the confirmation wait leaves zXMR unbacked.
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

## The proof-of-work gap

Everything a market knows about Monero comes from its attestation program,
and that program checks everything about a header **except its proof of
work**:

* the links between blocks;
* median timestamps;
* the difficulty rule and cumulative work;
* transaction roots.

Without the proof of work a fake chain costs nothing to make, so the one
built here is devnet-only (`PowMode::Unchecked`).

The check exists: `zxmr-monero`'s `randomx` feature verifies RandomX with
the reference library, and it is tested on mainnet blocks. It cannot run
where it is needed:

* **Not in a LEZ program.** A light-mode RandomX check needs a 256 MiB
  cache built from a seed that changes every 2048 blocks. Then it runs
  about 16,000 cache-derived reads and about 4 million instructions of a
  random program, with floating point that the zkVM can only emulate.
  That comes to roughly a billion cycles or more per header (my
  estimate), 100 to 1,000 times the 10M cap. No program can hold the
  cache between messages.
* **Not in LEZ itself.** LEZ sequencers will not verify Monero headers.

That leaves two paths. Both fit the bridge as it is: each is a different
attestation program, which a curator names when opening a market, and
neither changes the bridge.

### Path 1: a Monero header zone

**Blocked** until cross-zone messaging is back in LEZ: it was removed in
[logos-execution-zone#1147](https://github.com/logos-blockchain/logos-execution-zone/pull/1147)
("needs further research while introduces security holes"), and is being
redesigned.

A custom zone on the Logos blockchain runs sequencers that verify Monero
headers natively, RandomX included, and sends the headers it accepts to
LEZ by cross-zone messaging.

**What a zone gives.** On the Logos blockchain a zone is a channel: anyone
can create one, and its sequencers' keys decide what is written to it.
The base layer orders and stores the zone's blocks. It does not interpret
them, and it requires no validity proof. So RandomX does not come back as
a proof problem: the zone's nodes check it on an ordinary CPU.

Sources: `logos-blockchain` (`core/src/mantle/ops/channel/`,
`core/src/mantle/channel.rs`) and `logos-docs`
(`docs/blockchain/concepts/about-zones.md`).

**Cross-zone messaging.** Zone A sends a message to zone B, and B's
sequencer applies it in B's VM, where a program receives it as coming
from A. Nothing is verified on the way: the receiving program trusts the
sequencers of both zones, as anything in a zone already trusts that
zone's sequencers.

Here, the Monero zone sends each accepted header to LEZ. An attestation
program on LEZ accepts headers only from messages that come from that
zone. It is named at its `Initialize` and covered by its config hash.
The program keeps checking links, difficulty and transaction roots, and
keeps the stall history.

LEZ shipped this messaging between LEZ zones in v0.3.2, then removed it
before v0.4.0 (`logos-execution-zone` 3266687be, 2026-11-24). It is being
redesigned, so the Monero zone has to wait for it.

```mermaid
flowchart LR
    M[Monero network] -->|blocks| Z
    subgraph Z [Monero header zone]
        V[Sequencers check RandomX,<br/>links and difficulty natively]
    end
    Z -->|zone blocks| LB[(Logos blockchain:<br/>orders, stores,<br/>does not interpret)]
    Z -->|cross-zone message:<br/>accepted header| S
    subgraph LEZ
        S[LEZ sequencer<br/>applies the message<br/>in LEZ's VM]
        A[Zone attestation program<br/>takes headers only from<br/>the Monero zone; checks links,<br/>difficulty, tx roots]
        B[zXMR bridge]
        S --> A
        A -->|Expect: chain state| B
    end
    W[Anyone with a Monero node] -.->|can recheck,<br/>cannot prove a lie on LEZ| A
```

**Trust.** Markets on this attestation trust the Monero zone's sequencers,
on top of LEZ's, which LEZ users trust already. If the zone's sequencers
send a fake header, every market on that attestation mints against it.
Anyone running a Monero node can see the lie, but nothing on LEZ can
prove it: that needs RandomX again, or a dispute as in path 2.

How much that trust is worth depends on how the zone is run. Several
operators, ideally independent of the curators, could share sequencing
through the blockchain's planned decentralized sequencing, or by having
each header signed by a threshold of them before the zone accepts it.
Until then a market's `exposure_cap` is its main defence, kept below what
it would take to corrupt the zone. A zone that stops sending only stalls
the attestation, and the stall history already pauses deadlines for that.

**What it needs.**
* Cross-zone messaging from any zone to LEZ, from Logos' redesign.
* The zone itself: a node that follows Monero, checks headers with the
  `randomx` feature, and sends them on.
* An attestation program on LEZ that takes headers from the zone's
  messages in place of checking proof of work. It reuses the light
  client.
* Saying plainly, in this README and `docs/curated-markets.md`, that a
  market on it trusts the zone's sequencers.

It is fast: a header is usable as soon as LEZ applies the zone's message.

### Path 2: optimistic headers with fraud proofs

This is the path being built. The design, its attacks and its stages are in
[docs/fraud-proofs.md](docs/fraud-proofs.md); which of its messages to send
privately, in [docs/gas.md](docs/gas.md).

The attestation program stays on LEZ and stays permissionless, but it
stops checking proof of work itself. It accepts a header on a bond and
treats it as **pending**. If nobody disputes the header within a challenge
window, it becomes **final**. A dispute narrows the header's RandomX
computation down to one step, and the program checks only that step.
Neither side has to run RandomX on LEZ: they run it off-chain, the way
any Monero node already does.

```mermaid
stateDiagram-v2
    [*] --> Pending: Submit (bond, all checks but PoW)
    Pending --> Final: challenge window passes undisputed
    Pending --> Disputed: Challenge (bond)
    Disputed --> Pending: submitter wins, takes the challenger's bond; window resumes
    Disputed --> Rejected: challenger wins, takes the submitter's bond
    Rejected --> [*]: header and its descendants dropped
    Final --> [*]: usable as evidence by markets
```

**What the step machine is.** RandomX in light mode is written as a
deterministic step machine with software floats, in two parts. The cache
part builds the 256 MiB cache from the seed. It runs once per seed epoch
and is claimed and disputed on its own. The hash part hashes the header
from that cache. One step is one bounded piece of work: an Argon2d block,
a program generation, or one VM instruction. A state is a root over the
small state (registers, counters, the current program) and Merkle trees of
the cache and the scratchpad. The attestation can compute the starting
state itself from the cache claim and the header. A submitter claims the
RandomX hash and the number of steps, and the attestation checks at
submission that the hash meets the header's difficulty. A dispute is over
whether running the machine from the start really ends there.

**The dispute.** A hash takes about 4.2 million steps and a cache about
790,000 (estimates), so bisection takes about 20 to 23 rounds. Each move
has a response deadline, and whoever misses one loses.

```mermaid
sequenceDiagram
    autonumber
    participant S as Relay (submitter)
    participant A as Attestation program (LEZ)
    participant C as Watcher (challenger)
    participant B as zXMR bridge
    S->>A: Submit(header, final state root, bond)
    Note over A: Checks links, difficulty, tx root and that<br/>the claimed hash meets the difficulty.<br/>Header pending.
    C->>C: Recompute RandomX off-chain: hash differs
    C->>A: Challenge(header, bond)
    Note over A: Header disputed. Agreed: start state (step 0).<br/>Disputed: claimed final state (step N).
    loop about 23 rounds, each with a deadline
        S->>A: State root at the midpoint step m
        C->>A: Agree or disagree with it
        Note over A: Keeps the half where they disagree
    end
    Note over A: Narrowed to step i: both agree on state i,<br/>disagree on state i+1
    S->>A: State i's touched registers and memory, with Merkle proofs
    Note over A: Runs one step from state i and<br/>compares with the submitter's state i+1
    alt submitter's state i+1 is wrong
        A->>C: Submitter's bond
        Note over A: Header and its descendants rejected
    else submitter's state i+1 is right
        A->>S: Challenger's bond
        Note over A: Header back to pending, its window resumed
    end
    B->>A: Expect: reads only final headers
```

**How the bridge sees it.** The bridge does not change. A market names
this attestation like any other, and the attestation shows markets only
final headers: its tip is the heaviest chain of final headers. A dispute
holds the tip back, and a tip that lags pauses the market's deadlines
like any other stall, through the stall history the attestation already
keeps. A fake branch falls with its first header: one successful
challenge rejects every header built on it.

**Trust.** At least one honest watcher must be online, able to recompute
RandomX (any Monero node can), funded for a challenger's bond, and able
to get its moves into LEZ before each deadline. So it also relies on LEZ
not censoring the watcher for a whole response window. Nobody else is
trusted, and anyone can submit or challenge.

**Costs and limits.**

* **Latency.** A deposit waits for its Monero confirmations and then for
  the challenge window of the last header it needs. A window of a few
  hours adds that much to each deposit.
* **Griefing.** Disputing an honest header costs the challenger its bond,
  but it holds that header back for the whole dispute: about 23 rounds
  times two response windows, or about two days with hour-long windows.
  Splitting each range into more than two parts per move cuts the rounds,
  at the cost of bigger messages. Shorter windows cut it further but give a
  censored watcher less time.
* **Spam.** Every fake header costs its submitter a bond, but a watcher
  must hold enough to challenge each fake at once. Bonds have to be sized
  against both.
* **Cache sharing.** The cache depends only on the seed, which changes
  every 2048 blocks. Its root is claimed once per seed and disputed
  separately, and each header's computation starts from it. A header
  becomes final only once its seed's cache claim is final.
* **Work to build it.** This path needs:
  * RandomX written as a step machine, with floating-point results
    identical to Monero's;
  * Merkle commitments over its state, and the one-step check in the
    attestation guest;
  * the dispute state machine;
  * a watcher that runs next to a Monero node.

  It is the same kind of machine as Optimism's and Arbitrum's fault
  proofs, applied to one function.

### Comparing the paths

| | Path 1: header zone | Path 2: fraud proofs |
|---|---|---|
| Who must be honest | The Monero zone's sequencers (and LEZ's, as always) | One online watcher with a bond (and LEZ's sequencers not censoring it) |
| A lie | Visible to anyone, punishable by nobody | Disproved on LEZ, liar loses its bond |
| Delay a header adds | Delivery from the zone | Its challenge window, longer if disputed |
| Who can relay | The zone's sequencers | Anyone, on a bond |
| Needs from Logos | Cross-zone messaging into LEZ (removed, being redesigned): **blocked** | Nothing |
| Size of the work | Zone node, zone attestation program | RandomX step machine, one-step check, disputes, watcher |
| Main defence of a market | `exposure_cap` below the cost of corrupting the zone | Watchers and LEZ's censorship resistance |

The two paths combine: the zone can be the submitter in path 2, so its
headers are fast in the usual case and still disputable.

## Costs

LEZ charges a transaction for its execution (RISC Zero cycles, "exec gas")
and its bytes, each times a base fee. Both base fees have a floor of 8 and
rise by up to an eighth per full block. The figures below are **fee units at
the floor**, `8 × (exec gas + bytes)`, measured on a local LEZ v0.4.1
sequencer unless marked "est."; at other fee levels multiply by base fee ÷ 8.
The details, and the measurements behind them, are in
[docs/gas.md](docs/gas.md), [docs/fraud-proofs.md](docs/fraud-proofs.md#economics)
and [program/README.md](program/README.md#measured-lez-v041-local-standalone-sequencer).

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
| `Propose`, `Execute`, `SetPrice` | curator, price feed | ~0.9M | not worth it |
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

Under fraud proofs a relayer claims each header and later finalizes it:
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
  a monotone attestation read (`ExpectAtLeast`).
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

Three crates. Built without default features, `zxmr-monero` and `zxmr-core`
are `no_std` (with `alloc`) and build for the RISC Zero guest target with
Rust 1.88; `zxmr-randomx` is `no_std` too:

* [`zxmr-monero`](crates/zxmr-monero) checks Monero evidence:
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
    trait. The `randomx` feature verifies with the reference C++ library on the
    host. It does not check transaction validity. Monero's future-timestamp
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
    LEZ program (`program/`), separate from the bridge.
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
  anyone opens a market with a first-loss stake; its curator approves and caps
  operators, lists collateral tokens with their own price feeds, and changes
  its rules through a timelock; operators leave, are removed, hand obligations
  over and close their vaults.
  Its `checked` module lets a proof check run elsewhere, in a private
  transaction's proof: a checked payment or key image result binds everything
  the check covered, and the bridge takes it in place of that check only
  (see [Costs](#costs)).
* [`zxmr-randomx`](crates/zxmr-randomx) is RandomX light mode as a step
  machine with software floats, bit-exact with the reference library, and the
  one-step check a fraud-proof dispute ends in
  ([docs/fraud-proofs.md](docs/fraud-proofs.md#stages), stages 1 and 2).

### Architecture

The crates exist in this repository, with a prototype of the programs that
wrap them (see [below](#the-lez-program-prototype)), the core module and the
Basecamp app. The dashed box is still missing.

```mermaid
flowchart LR
    subgraph Monero
        UW["User wallet<br/>monero-wallet-rpc"]
        VW["Reserve wallet<br/>monero-wallet-rpc, run by the operator"]
        MD["monerod"]
    end
    subgraph Host["Off-chain"]
        UI["UI"]
        CM["Logos core module<br/>builds proofs from wallet output"]
        RL["Header relay<br/>permissionless"]
    end
    subgraph LEZ
        subgraph PR["zXMR program"]
            CORE["zxmr-core<br/>Bridge state machine"]
            MON["zxmr-monero<br/>payment, key image and inclusion proofs"]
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
    MD -->|blocks| RL
    RL -->|Submit, Prune| AT
    CM -->|operations with proofs| CORE
    CORE -->|proof checks| MON
    CORE -->|Expect: the chain state it read| AT
    CORE -->|effects to mint, burn, lock, pay| TK
    OR -->|prices| CORE
    classDef planned stroke-dasharray: 5 5
    class OR planned
```

The program runs `zxmr-core`, which returns token effects for the program to
execute and checks Monero evidence through `zxmr-monero` against the chain
state of the market's attestation program, which it checks in the same
transaction. Checking the proof of work is left to the attestation program,
through a header zone or fraud proofs (see
[the proof-of-work gap](#the-proof-of-work-gap)); the light client is the
logic both run.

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
  report open, and have room under its cap and collateral; the amount is then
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
* **Surplus:** the operator may register reserve outputs that are not
  deposits (to cover fees), and release outputs while the rest still hold what
  the vault owes.
* **Parameters** are bounded only so that no deadline or payout computation
  can overflow; the protocol sets no policy floors. Release builds keep overflow
  checks on. `MarketParams::with_defaults` takes the clock's units per second:
  LEZ's clock counts milliseconds.

  | Parameter | Default | What it guards |
  |---|---|---|
  | `min_confirmations` | 30 | reorgs |
  | `penalty_bps`, `removal_penalty_bps` | 10%, 5% | defaults, missed exit deadlines |
  | `reporter_reward_bps` | 5% | pays watchers |
  | `curator_fee_bps`, `max_bond_bps`, `handover_bond_bps` | 0, 10%, 1% | fees and griefing |
  | `min_stake_bps` | 10% | the first-loss stake per unit of supply |
  | `deposit_period`, `payment_grace` | 24 h, 6 h | time to pay, and to confirm |
  | `key_image_period`, `redemption_period`, `justification_period`, `handover_period` | 24 h each | the operator's deadlines |
  | `redemptions_per_period` | 500 | redemption floods: more queue up |
  | `removal_notice` | 96 h | time to wind down after leaving or a removal |
  | `max_price_age` | 1 h | stale prices |
  | `liquidation_delay` | 1 h | one price print liquidating a vault |
  | `max_chain_lag` | 2 h | a stalled light client |
  | `timelock` | 72 h | curator changes |
  | `max_spend_fee`, `min_amount` | 0.01 XMR, 0.001 XMR | reserve spends, dust |

  Parameters must also suit the market's source (`validate_for`, at
  `open_market` and on every change): `min_confirmations` below its fork bound
  (`ConfirmationsPastForkDepth`), and the longest period that needs Monero
  evidence (`deposit_period + payment_grace`, `redemption_period`,
  `justification_period`, `handover_period`, `removal_notice`) plus about two
  days (`EVIDENCE_MARGIN_BLOCKS`) within the source's header retention, about
  30 days (`PeriodsOutlastEvidence`).
* **Price:** each collateral token's feed account sets its price in the
  library; the program would read an oracle's account instead. The
  [`twap_oracle`](https://github.com/logos-blockchain/lez-programs) program is
  a candidate source for tokens traded on LEZ.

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
root PDA, one PDA per record: market, vault, request, header; token
definitions and escrows), the token-program calls of the bridge's effects, the
claims a
message carries for the records it uses, signers, time and measured gas. A
client learns the claims by running the message first on records it fetches
as the run asks for them (`zxmr_monero::store`). It is a prototype in three
ways:

* **No proof of work.** The Monero chain comes from a separate state
  attestation program that each market names. Anyone may submit headers to
  it, and the heaviest chain wins, but the one built here does not check
  proofs of work (`PowMode::Unchecked`, published in its config), so anyone
  can forge a heavier chain and mint against payments that never happened.
  The bridge accepts it only when built with the `devnet` feature, as the
  prototype's guest is. The paths to a real check are in
  [the proof-of-work gap](#the-proof-of-work-gap). Fork blocks deeper than an attestation's `max_fork_depth` can be
  pruned by anyone (`Prune`), which bounds how long fake forks occupy
  storage, not how many can be submitted.
* **Trusted token programs.** zXMR and collateral are tokens of LEZ's token
  program, held through its ATA program; the admin names both at
  `Initialize`, and the program trusts them.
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
logos-module-builder. It reads transactions, blocks and headers from
`monero_node_module`, turns them and the wallet's keys into the program's
evidence (payment, inclusion and key image proofs, header submissions, spend
justifications that prove change with the reserve's view key) and sends
`Execute` messages through `lez_core`. The wallet calls that upstream
`monero_wallet_core_module` lacks
([logos-monero-wallet-core-module#25](https://github.com/logos-co/logos-monero-wallet-core-module/issues/25):
the transaction key, received outputs, signed key images, and a spend-key
signature for the reserve) come from
[marclawclaw's fork](https://github.com/marclawclaw/logos-monero-wallet-core-module),
checked against monero-wallet-rpc on regtest. It builds with
`nix build` in `module/`, and its regtest test runs a deposit and a
redemption end to end against monerod and monero-wallet-rpc with the program
in memory.

Its calls, besides the operations that build evidence and submit
(`register_vault`, `prove_deposit`, `register_deposit_key_image`,
`justify_spend`, `report_spend`, `relay` for headers, and `submit` for any
other instruction):

* `list(kind)` and `records()`: every market, vault, deposit, redemption
  and handover, read record by record from LEZ (the bridge keeps no index);
* `token(market, holder)`: a market's zXMR token id, its token and ATA
  programs, its supply, and a holder's holding and balance;
* `state()`, `get(kind, id)`, `attestation()`, `evidence(txid)`,
  `checkpoint(...)` and the config calls.

Replies are JSON any client can read, JavaScript included: accounts, hashes
and keys in hex, Monero addresses as their strings, 128-bit amounts as
decimal strings. `submit` takes the same shapes back.

`module/e2e/logosctl.sh` runs the module in a Logos core (`logosctl`,
logoscore 0.4.0) with the node module, the wallet fork and `lez_core`,
driving it only through `logosctl call`. CI runs its Monero part, with the
wallet fork and `lez_core` 0.8.1 installed from a module catalogue; locally,
with `ZXMR_E2E_LEZ=1`, it continues on a local LEZ sequencer through a
whole deposit to zXMR minted. The relaying and attestation code is moving to
[logos-monero-attestation](#related-repositories). See
[module/README.md](module/README.md).

### The Basecamp app

`ui/` is zXMR's app for Logos Basecamp, a QML module over `zxmr_module` with
a tab for each role: Use (markets, minting, deposits, redemptions, token
details), Operate, Curate and Relay (status from the program's state). It
reads everything with two module calls, `records` and then `token` per
market, and writes through `submit` and `prove_deposit`. Operators,
curators and relayers are meant to run nodes that do their duties; their
tabs show status only.

`nix run ./ui` starts Basecamp's dev build with the app, `zxmr_module` and
every module they need. CI builds the package, runs the QML tests and
renders a screenshot of every screen against a fixture. Without a sequencer
running the bridge, only Settings shows real data. What the app still needs
(token symbols, names, a price feed, relaying status, nodes, paying from the
app) is listed in [ui/README.md](ui/README.md#gaps).

### Not done

* The module on a sequencer in CI: `module/e2e/logosctl.sh` runs it on a
  local LEZ sequencer through a deposit to zXMR minted, but CI runs only its
  Monero part, as the LEZ part needs a sequencer and the guests built.
* A redemption through the token programs on a sequencer: the smoke run and
  the module's end-to-end run cover a full deposit (`ProveDeposit`,
  `RegisterDepositKeyImage`, zXMR minted) and stakes, collateral and bonds in
  and out, and the program tests cover burning on an emulated token program.
* A way for a program to check another program's image id and immutability
  on LEZ: the bridge records the attestation's image id as the curator
  declared it.
* The app against a live bridge: Basecamp loads the app and the module
  together, but the screens are tested against a fixture, and owner and
  curator actions are listed, not offered.
* A proof-of-work check: an attestation fed by a Monero header zone or a
  fraud-proof attestation (see [the proof-of-work gap](#the-proof-of-work-gap)).
  The fraud-proof attestation runs disputes on a sequencer; the watcher that
  follows Monero and challenges forged headers is not built.
* The two-phase private messages (see [Costs](#costs)): the private paths
  built are single-phase, and the address checks (`RegisterVault`,
  `RequestRedemption`) and the reserve signature have no private form.
* Header batching and difficulty windows stored as deltas.
* Spend justifications measured on LEZ. On a local sequencer
  `RegisterVault` takes about 3.0M of gas, `ProveDeposit` (reading the
  market's attestation) 3.3M and `RegisterDepositKeyImage` (minting zXMR)
  3.4M. In the executor, `JustifySpend` with a redemption and change needs
  8.8M cycles, so it also runs as
  one message per claimed output (`OpenJustification`, `ClaimSpendOutput`,
  `RegisterChangeKeyImage`, `SettleJustification`), each at most 3.1M.
* Moving the attestation program, the light client and the relaying code to
  [logos-monero-attestation](#related-repositories): under way.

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
  output, building headers from block blobs, and encoding addresses.
* A JSON shape for the UI (done in the module: hashes and accounts as hex,
  addresses as strings, 128-bit amounts as decimal strings).

### Build and test

```sh
cargo test --workspace                                # all tests
cargo test --workspace --features zxmr-monero/randomx # plus RandomX PoW on mainnet blocks
cargo build -p zxmr-core --no-default-features --target riscv32imac-unknown-none-elf
# Against a real monerod and monero-wallet-rpc on regtest (needs them on PATH;
# tools/install-monero.sh fetches a verified release):
cargo test -p zxmr-core --test regtest -- --ignored
tools/fetch_fixtures.py 3800000 > crates/zxmr-monero/tests/fixtures/mainnet-3800000.json
```

The LEZ program is a separate workspace; see [program/README.md](program/README.md)
for running a local sequencer, the smoke test and its private runs:

```sh
cd program
make guest test                 # the guest (RISC Zero toolchain, no Docker) and its tests
make smoke PAYER=<funded account>
ZXMR_PRIVATE=<private account> make smoke PAYER=<funded account>  # deposit proofs sent privately
```

The core module and the app build with Nix; see
[module/README.md](module/README.md) and [ui/README.md](ui/README.md):

```sh
(cd module && nix build)        # zxmr_module
cargo test --manifest-path module/rust-lib/Cargo.toml --no-default-features  # its core, without the SDK
MODULES=... module/e2e/logosctl.sh   # in a Logos core; ZXMR_E2E_LEZ=1 adds a local sequencer
nix build ./ui#screenshots      # the app's QML tests and a PNG of every screen
nix run ./ui                    # Basecamp with the app and zxmr_module
```

CI runs formatting, clippy, the tests with RandomX, the regtest wallets, the
`no_std` and MSRV builds, the module's tests, the `logosctl` run and the
app's tests and screenshots.

## Related repositories

* [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation):
  the state attestation program, the Monero light client and the core module
  that relays headers. The code is being moved there from this repository;
  until the move is finished, it lives here.
* [logos-xmr-fundraise](https://github.com/marclawclaw/logos-xmr-fundraise):
  a LEZ token sale for XMR, built on the attestation. Its sale logic and
  program types are built.
* [marclawclaw/logos-monero-wallet-core-module](https://github.com/marclawclaw/logos-monero-wallet-core-module):
  the fork of the Monero wallet module with the calls the bridge needs
  (transaction keys, received outputs, signed key images, the reserve's
  signature).
* [lez-xmr-swap-poc](https://github.com/marclawclaw/lez-xmr-swap-poc): an
  atomic swap demo between LEZ and XMR.

**Other uses of the attestation.** The light client is not tied to zXMR:
[docs/xmr-sale.md](docs/xmr-sale.md) sells a LEZ token for XMR directly
against it, and compares that with selling through zXMR.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in this work,
as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
