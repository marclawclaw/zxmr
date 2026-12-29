# ZXMR-BRIDGE

| Field | Value |
| --- | --- |
| Name | zXMR: a Bonded-Vault Monero Bridge on LEZ |
| Slug | TBD |
| Status | raw |
| Category | Standards Track |
| Editor | TBD |
| Contributors | TBD |

<!-- timeline:start -->

## Timeline

<!-- timeline:end -->

## Abstract

This document specifies zXMR, a bridge that brings XMR to the Logos Execution Zone (LEZ)
as fungible tokens, and lets it come back.
The design follows XCLAIM and interBTC: over-collateralised, permissionless vaults,
each run by one operator who holds the XMR in an ordinary Monero wallet (the vault's reserve)
and locks collateral on LEZ.

Monero has no script, so LEZ cannot stop an operator from moving the XMR in a reserve.
zXMR does not try. It makes every spend of a reserve provable on LEZ and makes theft cost more than it yields.
The operator registers the key image of every output in its reserve.
A Monero spend publishes the key image of each output it consumes,
so any spend of a registered output can be shown to LEZ with a Monero inclusion proof.
A spend that the operator cannot justify within a deadline
(it paid only redemptions or an accepted handover, returned all change to the reserve, and paid a bounded fee)
forfeits the vault's collateral.
Every deadline that waits for something to happen on Monero is judged against a Monero chain view
supplied by a separate program, the state attestation, specified in the companion document
`logos-monero-attestation/docs/spec.md` (the Attestation Specification).

Vaults are grouped into markets.
Anyone may open a market and becomes its curator.
Each market mints its own zXMR token, has its own rules (confirmations, penalties, periods, fees, collateral tokens with price feeds and ratios),
and has a first-loss stake posted by its curator that pays holders before they lose anything
when a liquidated vault's collateral falls short.
The protocol has no administrator, no treasury and no policy:
the curator's rules are bounded only so that the arithmetic stays in range, and holders judge each market by its rules.

This document specifies the roles, the state machines, every on-chain message, every value flow with its formula and rounding,
the invariants the protocol keeps, the economics and the parameters.
It is derived from the Rust reference implementation (`crates/zxmr-core`, `program/`) at the revision that carries this file,
and where the design documents disagree with the code it follows the code (Appendix A).

## Motivation

LEZ can verify that something happened on Monero, but its verdict cannot control the Monero side.
The standard answers do not fit Monero:

- A custodial or federated bridge makes the signers the trust root.
- An N-of-N multisig reserve keeps every signer's safety but one missing signer freezes the funds;
  Bitcoin-style pre-signed transaction graphs, which restore liveness, need script and relative timelocks that Monero does not have.
  A t-of-N reserve survives outages but any t colluders can take the XMR.
- An atomic swap exchanges XMR for an LEZ asset per trade. It does not bring XMR onto LEZ as a token that any LEZ program accepts.

zXMR instead keeps one key per reserve and makes theft **provable** and **costly**:
the operator can steal, and then loses collateral that is worth more than what it stole.
A holder who is hurt is paid in collateral, not in XMR.
What the holder relies on is stated in [Assumptions](#assumptions) and quantified in [Incentives and Economics](#incentives-and-economics).

The protocol splits risk in two ways so that no holder carries the risk of operators it did not choose.
Markets give every curator its own token, policy and stake.
Collateral per vault gives every operator its own capital at risk, in one token with one price feed.

## Format Specification

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT",
"SHOULD", "SHOULD NOT", "RECOMMENDED", "MAY", and "OPTIONAL"
in this document are to be interpreted as described in [RFC 2119](https://www.ietf.org/rfc/rfc2119.txt).

"The program" is the LEZ program that runs the bridge (`program/methods/guest/src/bin/zxmr.rs`, over `crates/zxmr-core`).
A message the program "refuses" changes nothing: every instruction checks everything before it changes anything,
and a refused LEZ transaction has no effect.
Error names in parentheses (for example `StalePrice`) are those of `crates/zxmr-core/src/error.rs`.

### Terminology

- **XMR, piconero:** Monero's coin and its smallest unit, 1 XMR = 10^12 piconero.
- **zXMR:** a market's token on LEZ. One base unit of a market's zXMR is a claim on one piconero held by one of the market's vaults.
  Each market has its own zXMR token, created by the program with no initial supply and minted and burned by the program alone.
- **LEZ:** the Logos Execution Zone. **LEZ time:** the clock the program works in; on LEZ, milliseconds.
- **Collateral token:** a token of LEZ's token program, or LEZ's native token (id `[0; 32]`, `NATIVE_TOKEN`), listed by a market.
  The bridge treats both alike; only the code that carries out token movements tells them apart.
- **Market:** a set of vaults that mint the same zXMR under one curator's rules.
- **Curator:** the LEZ account that opened a market.
- **Operator:** the LEZ account that runs a vault.
- **Vault:** one operator's position in one market: its collateral, its reserve's address and what it owes.
- **Reserve:** the Monero side of a vault: a standard (not sub-) address of an ordinary wallet that the operator controls.
  **Reserve output:** an output paying the reserve address that the vault has counted.
- **Key image:** the 32-byte tag a Monero spend publishes for each output it consumes; it identifies the output without revealing it.
  A **registered output** is a reserve output whose key image the vault has registered, so that its spend is visible to the bridge.
- **Obligations of a vault:** the quantities defined in [Vault accounting](#vault-accounting).
- **Secure ratio, liquidation ratio:** per collateral token, collateral value over obligations, in basis points (bps; 10,000 = 100%).
  A vault needs the secure ratio to take a deposit, accept a handover or withdraw collateral;
  below the liquidation ratio anyone may start its liquidation.
- **Bond:** collateral a depositor locks with a deposit request. **Handover bond:** collateral an operator locks when it asks to hand obligations over.
- **First-loss stake (stake):** collateral the curator (or anyone) locks in a market that pays holders before they lose, when a liquidation leaves them short.
- **Attestation:** the separate program a market names, for good, to learn Monero chain state (Attestation Specification).
- **Escrow:** the program-owned LEZ accounts that hold stakes, collateral and bonds.
- **Price feed:** an account of an oracle program, in the common price-account format, that gives the price of XMR in a collateral token.
- **Reporter:** whoever submits a report of a spend; it is paid if the vault is slashed for that spend.

### Conventions

**Encoding.** On-chain messages and records are borsh-encoded; the layouts are the Rust types
(`zxmr_core::Instruction`, `zxmr_program_types::Message`, and the records of `zxmr_core::types`) and are not repeated here.
Clients may also use a JSON mapping of the same types (serde); it is not normative.

**Units.**
XMR and zXMR amounts are `u64` piconero. Collateral amounts are `u128` in the token's smallest unit.
Ratios, fees and penalties are `u32` basis points (`bps`, 1 bps = 0.01%; 10,000 bps = 100%).
Times and periods are `u64` LEZ time units. The program works in LEZ's clock, which counts `second = 1000` units (milliseconds) per second,
and refuses an attestation whose config declares another unit (`WrongAttestation`).
Monero block timestamps (seconds) are multiplied by `second` before they are compared with LEZ time.
The defaults in this document are written in hours and apply with that scale.

**Prices.** The price of XMR in a collateral token, written `p` below, is in collateral units per XMR (not per piconero),
derived from the feed as specified in [Prices](#prices).

**Arithmetic.** Products are computed in at least 256 bits and divided once (`mul_div`);
a result that does not fit its type refuses the operation (`Overflow`).
The notation `⌈x⌉` and `⌊x⌋` is rounding up and down to an integer. Four helper functions are used throughout:

```text
value(a, p)        = a · p / 10^12                   collateral value of a piconero at price p
                                                     (rounded up where it is demanded of someone and down where it is paid; stated at each use)
required(O, r, p)  = ⌈ O · r · p / (10^12 · 10^4) ⌉  collateral needed to back O piconero at ratio r bps and price p
pen(p, b)          = ⌊ p · (10^4 + b) / 10^4 ⌋       price p raised by b bps
```

**Rounding.** A quantity the protocol demands of a participant (collateral requirement, bond, stake requirement, the value of obligations when a shortfall is computed)
is rounded up. A quantity it pays out (default payouts, fees, liquidation shares, reporter reward) is rounded down.
The one exception is the conversion of a feed's price to collateral units per XMR, which rounds down.

**Time.** The program does not read the LEZ clock. Each message carries `now`, and the message is valid only in a block stamped in `[now, now + 120 s)`
(`MAX_CLOCK_SKEW`); a message whose Monero proof checks are made in a private transaction is valid in `[now, now + 1 h)` (`MAX_PROVING_SKEW`).
So `now` is at most two minutes behind the block's time (one hour for the privately proven form).
A sender can therefore choose a `now` somewhat behind the true time; every period in this document is hours long, and the protocol relies on that.

**Atomicity.** An instruction either applies fully or not at all. Token movements it returns (effects) execute in the same LEZ transaction.

### Assumptions

The trust model is part of the design. The protocol is safe for a holder under the following conditions, and not otherwise.
[Incentives and Economics](#incentives-and-economics) says what each role loses when a condition fails.

1. **Attestation soundness (per market).**
   A market learns everything about Monero from the one attestation its curator named when it opened the market.
   The market is sound only if that attestation's chain view is the real Monero main chain:
   its proof-of-work mode is verified (under fraud proofs: at least one honest, funded watcher disputes a forged header within its window, and LEZ does not censor that watcher for a whole window),
   and a majority of Monero's hash power is honest.
   An attestation that lies, or that anyone can make lie, is a total loss for the market's holders **and** its operators:
   it can show payments that never happened (minting unbacked zXMR), show spends that never happened (slashing honest operators),
   orphan justified payments, and hold deadlines open or closed.
   Markets on different attestation programs are walled off from each other ([Exposure](#exposure)).
2. **No reorganisation deeper than `min_confirmations`.**
   A reorganisation deeper than the market's confirmation wait can leave zXMR unbacked or replace a justified payment.
   The attestation never follows a fork deeper than its fork bound, and `min_confirmations` is validated to be below that bound.
   The protocol does not enforce a minimum number of confirmations; a curator that waits less exposes its own holders.
3. **Price feeds.**
   Each collateral token's feed, chosen by the curator and replaceable only through the timelock,
   reports the price of XMR in that token within a tolerance the market's ratios cover, and is refreshed at least every `max_price_age`.
   The program checks the feed's identity (account, owning program, base and quote asset) and age; it does not check that the price is right.
4. **Collateral does not gap.**
   Between the last time a vault was healthy and its liquidation, the collateral token's price against XMR does not fall by more than the
   margin between the secure ratio and what holders are owed (plus the first-loss stake).
   That interval is bounded below by the feed's staleness (`max_price_age`) and the liquidation delay (`liquidation_delay`, up to twice that) and the time for someone to act.
5. **Someone enforces.**
   Every enforcement step is permissionless: reporting a spend, slashing, flagging and liquidating,
   cancelling an unpaid request, claiming a default, sweeping.
   The protocol pays an explicit reward only to the reporter of a theft.
   A liquidation is paid for by no one in particular; in practice the curator, whose stake is lost if a liquidation is late, and holders, who are paid if it is not, do it.
6. **LEZ includes transactions within the periods.** The stall rule (below) covers a lagging attestation only.
   A sequencer that censors an operator's justification, or a watcher's report, for a whole period, defeats the deadline.
7. **The token programs are correct.** zXMR and token collateral are tokens of LEZ's token program, held through its associated-holding (ATA) program;
   the account that initializes the bridge names both once, and the bridge trusts them. Native-token collateral goes through LEZ's native token program, which is part of the chain.
8. **Operators run online nodes.** An operator holds its reserve wallet, can produce the Monero proofs it must give (a spend-key message signature, key image proofs,
   payment proofs for outputs it sends), and meets every deadline in [Duties and deadlines](#duties-and-deadlines).
9. **Curators are judged, not trusted.** A curator that admits careless operators, names a bad feed, or sets bad parameters puts its market's holders at risk.
   The timelock, the stake and the immutability of an exiting vault's rules limit what it can do after the fact ([Curator powers](#curator-powers-and-their-limits)).
10. **The modules beside a Monero wallet are trusted with it.** A user's or operator's wallet is safe on a test network
    when its owner would trust every module installed beside it with that wallet. The bridge cannot check this.
    - Upstream `monero_wallet_backend` "answers reads, address minting and other requesters' send previews to any module without asking the person, and its role configuration is ungated"
      ([logos-lips#601, "What ships today"](https://github.com/logos-co/logos-lips/blob/2477e2bd1740974eb23ec151dad01bb2726ae636/docs/identity/raw/monero-wallet-intents.md#what-ships-today), against `monero_wallet_ui` 0.2.1). So any module can read the open wallet and mint addresses in it.
    - zXMR pins forks of the [engine](https://github.com/marclawclaw/logos-monero-wallet-core-module/blob/f40ff07cec415c668cd11f183dd12cc7c150d4e3/src/caller_gate.h) and [backend](https://github.com/marclawclaw/logos-monero-wallet-backend/blob/b67f2d8b282c131ebab21d1f1d829b8241ada17b/docs/automation.md).
      The engine builds, broadcasts and drops transactions, and deletes wallets, for the backend only; its password-free key and signing calls also answer only the backend,
      which serves them to a custodian or to a module granted automation on that one wallet. An engine without the fork's gate does not give this.
    - Reads, subaddress minting and send previews stay open to any module, in the backend and, for reads and minting, in the engine (every received output and its key image included).
      [`configure` stays ungated](https://github.com/marclawclaw/logos-monero-wallet-backend/blob/b67f2d8b282c131ebab21d1f1d829b8241ada17b/docs/automation.md#the-testnet-trust-model-plainly): a module can name itself approver and send from the open wallet through the backend,
      or custodian and use the password-free key and signing calls or grant itself automation. **The approval step and the per-wallet grants hold only while only the wallet app sets the roles.**
    - Host-enforced per-method grants close the engine's direct calls and the role setting
      ([the backend's mainnet section](https://github.com/marclawclaw/logos-monero-wallet-backend/blob/b67f2d8b282c131ebab21d1f1d829b8241ada17b/docs/automation.md#mainnet-per-method-capability-grants)); it does not cover the backend's own open reads, minting and previews.
      No mainnet funds before then.

### Prototype status

The reference implementation is a prototype and is not safe for funds. In particular:

- **The attestation deployed in the prototype does not check Monero's proof of work** (`PowMode::Unchecked`): anyone can forge a chain heavier than Monero's
  and mint zXMR against payments that never happened. The bridge accepts such an attestation only when built with its `devnet` feature
  (`OpenMarket` otherwise refuses it with `UncheckedPow`), and the prototype's guest is built that way. A deployment with real value MUST use an attestation whose proof-of-work mode is checked
  (`PowMode::FraudProof`); no such attestation is deployed yet and its off-chain watcher is not complete (see the Attestation Specification).
- **The manual price-feed program** (`program/methods/guest/src/bin/feed.rs`) holds a price one account types in. It is for testnets.
- The program's token programs are named by the initializing account, and the sender supplies the time within a validity window.
- Nothing is audited.

## Roles

| Role | Does | Puts at risk | Cannot |
| --- | --- | --- | --- |
| **Holder / user** (depositor, redeemer) | Deposits XMR to mint zXMR; burns zXMR to redeem; claims defaults and liquidation shares | Its bond while a deposit is open; its zXMR's backing | Redeem against another market's vaults |
| **Operator** | Runs one vault in one market: holds the reserve wallet; locks collateral; sets deposit terms; registers key images; pays redemptions; justifies every spend; may hand obligations over, leave and close | Collateral; the reserve's XMR is its own custody | Take deposits beyond the market's cap per operator or without approval; mint zXMR (the program does); spend reserve outputs without justification and keep its collateral |
| **Curator** | Opens a market; approves operators; lists and retires collateral tokens and names their feeds; sets parameters and fees; stakes first-loss collateral; removes operators | The first-loss stake | Touch any reserve's XMR or any vault's collateral; change a rule without the timelock unless the change only lowers risk |
| **Relayer / attestation** | Keeps the market's attestation current by submitting Monero headers; the attestation exposes the chain view the bridge reads | Its own stake in the attestation (Attestation Specification) | Nothing in the bridge: it has no bridge messages and the bridge pays it nothing |
| **Oracle feed poster** | Writes the price account a market's collateral names | Outside the bridge | Be selected except by a curator, through the timelock |
| **Reporter / liquidator / watcher** | Reports spends of registered outputs; slashes; flags and liquidates under-collateralised or expired vaults; cancels and claims defaults; sweeps | Its own LEZ fees | Receive anything but the reporter reward on a slash |
| **Anyone** | Executes a timelocked change once executable; adds to a stake; submits a deposit's payment proof or key image proof on behalf of its owner | | |

There is no protocol administrator. The account that initializes the program names the token programs once; it has no other power.

### Duties and deadlines

The protocol enforces duties by deadline, not by monitoring. A duty that is not performed by its deadline has the stated consequence.
Operators and curators are expected to run nodes that perform their duties automatically.
(The module that automates them is not part of this specification.)

| Party | Duty | Deadline | Consequence of missing it |
| --- | --- | --- | --- |
| Depositor | Pay the reserve and prove the payment | `deposit_period` from the request; anyone may cancel `payment_grace` later | Request cancelled; the bond goes to the operator. A payment made but not yet proven at cancellation cannot be proven afterwards |
| Operator | Register the key image of a proven deposit's output | `key_image_period` from the proof | The user is paid collateral worth the credit plus `penalty_bps`, plus the fees back |
| Operator | Pay each redemption exactly and justify the spend | `redemption_period` from the request (queued, see [Redemption](#redemption-burn)) | The user is paid collateral worth the amount plus `penalty_bps` |
| Operator | Justify a reported spend | `justification_period` from the report | The vault is slashed |
| Old operator | Pay an accepted handover | `handover_period` from acceptance, plus `payment_grace` for it to confirm | Anyone cancels; the handover bond goes to the accepting operator |
| Accepting operator | Register the key image of a paid handover | `key_image_period` from the justification of the payment | The vault is slashed |
| Leaving or removed operator | Owe nothing (or settle) | `removal_notice` from the start | Anyone liquidates the vault at a premium |
| Operator | Keep collateral above the liquidation ratio | At any time | Anyone flags it; liquidation from `liquidation_delay` after the flag |
| Curator | Keep the stake above `min_stake_bps` of the supply (or take no deposits) | At each deposit | The market takes no deposits |
| Oracle poster | Keep the feed younger than `max_price_age` | At each use | Deposits, withdrawals, liquidations wait; defaults use the last price |

## Flow

The numbered steps are the normal lifecycle. Each names the messages it uses (defined in the sections that follow).

1. **Market opening.** The curator sends `OpenMarket`: it names an attestation (by program, config hash, declared image id and optional exposure cap),
   gives the market's parameters, its collateral tokens with feeds and ratios, and locks the first-loss stake.
2. **Vault registration.** An operator sends `RegisterVault` without waiting for an approval: it names a collateral token, the reserve's Monero address with a spend-key signature of a message that names the market and the operator,
   locks collateral (at least the curator's minimum for that token) and sets its deposit terms (bond and fee). Until it is approved the vault waits: it takes no deposit, and the operator may close it and take all its collateral back at once.
3. **Operator approval.** The curator proposes `ApproveOperator { operator }` (yes or no: every approved operator is held to the market's `max_per_operator`); after the timelock anyone sends `Execute`. The approval may come before the registration or after it: once the operator is approved, its vault takes deposits.
4. **Deposit.** A user sends `RequestDeposit` (locking a bond); pays XMR to the reserve address on Monero; after `min_confirmations` sends `ProveDeposit`
   (a payment proof bound to this deposit); the operator sends `RegisterDepositKeyImage`; the program mints zXMR to the user and pays the fees from the bond.
5. **Redemption.** A holder sends `RequestRedemption` (burning zXMR and naming a Monero address); the operator pays that address exactly the amount from its reserve
   and sends `JustifySpend`, which marks the redemption paid, registers the change and closes any report of that spend.
6. **Theft.** Anyone who sees a registered output spent sends `ReportSpend`; the operator has `justification_period` to send `JustifySpend`; otherwise anyone sends `Slash`,
   which pays the reporter a share of the collateral and liquidates the vault.
7. **Liquidation and settlement.** After a slash, an under-collateralisation, a missed exit deadline or an operator's `SettleExit`, the vault's collateral
   (topped up by its share of the stake if short) pays every obligation at one fixed rate through `RedeemLiquidated` and the default claims; `SweepLiquidated` pays the rest out.
8. **Exit.** The operator (`Leave`) or the curator (`RemoveOperator`) starts the wind-down; the vault takes no deposits; it redeems, hands over (`RequestHandover`, `AcceptHandover`),
   settles (`AnnounceSettlement`, then `SettleExit`) or is liquidated (`LiquidateExited`); when it owes nothing the operator sends `CloseVault`.

```mermaid
sequenceDiagram
    autonumber
    actor C as Curator
    actor O as Operator
    actor U as User
    actor W as Watcher
    participant Z as zXMR program on LEZ
    participant A as Attestation program
    participant X as Monero chain

    C->>Z: OpenMarket (attestation, params, collaterals, stake)
    C->>Z: Propose ApproveOperator, later Execute
    O->>Z: RegisterVault (collateral, reserve address, ownership signature, terms)
    U->>Z: RequestDeposit (bond locked)
    U->>X: pay the reserve address
    Note over X,A: relayers keep the attestation current
    U->>Z: ProveDeposit (tx, inclusion, payment proof), reads A
    Z-->>U: bond less fees returned
    O->>Z: RegisterDepositKeyImage
    Z-->>U: zXMR minted
    Z-->>O: operator fee
    Z-->>C: curator fee
    U->>Z: RequestRedemption (zXMR burned)
    O->>X: pay the redeemer, change to the reserve
    O->>Z: JustifySpend (claims), reads A
    O->>X: unjustified spend of a registered output
    W->>Z: ReportSpend, reads A
    Note over Z: justification_period runs
    W->>Z: Slash, after the deadline
    Z-->>W: reporter reward
    Note over Z: vault liquidated, holders paid at one rate
```

## Objects and Accounting

### Records

The program stores the bridge as records, one LEZ account (a program-derived account) per record, plus a small root.
The records are the following. Field lists name the semantics; layouts are in `crates/zxmr-core/src/types.rs`.

| Record | Key | Holds |
| --- | --- | --- |
| Market | market id | `source` (the attestation it trusts and the Monero network, fixed), `domain`, `curator`, `params`, `params_version` (how many times the parameters changed), `collaterals[]` (token, feed, feed program, secure and liquidation ratio, retired flag), `stake_index`, `stake`, `approvals` (the set of approved operators), `pending` changes (each with the `params_version` it was proposed at), `supply`, `operating_liable` |
| Vault | vault id | `market`, `operator`, `collateral_index`, `reserve_address`, `collateral`, `issued`, `to_be_issued`, `unpaid`, `to_be_redeemed`, `to_be_received`, `handing_over`, `held`, `left_over`, `accepting_deposits`, `terms`, `exit`, `flagged_at`, `last_redemption_deadline`, `open_challenges`, `status` |
| Deposit | request id | `user`, `vault`, `requested`, `bond`, `fee`, `curator_fee`, `status` |
| Redemption | request id | `user`, `vault`, `amount`, `address`, `status` |
| Handover | handover id | `from`, `amount`, `bond`, `status` |
| Registered output | key image | `vault`, `one_time_key`, `amount`, `status` (Live, Spent, Released) |
| Challenge | (vault, tx hash) | `reporter`, `deadline`, `status` (Open, Justified, Slashed) |
| Justification | (vault, tx hash) | the outputs a justified spend consumed and the redemptions it paid |
| Justification in progress | (vault, tx hash) | the block, output count, fee, input key images and the outputs proven so far |
| Counted one-time key | (attestation program, one-time key) | marks an output as counted once |
| Spent key image | (attestation program, key image) | marks a key image as seen spent in evidence |
| Reserve spend key | spend public key | marks a reserve address as in use by a vault that is not finished |
| Operator's vault | (market, operator) | the operator's latest vault in the market |
| Bond total | collateral token | bonds held, by token (accounting only) |
| Exposure | attestation program | zXMR in circulation or in progress over all markets on it |

Market, vault, request, handover and change identifiers come from one counter shared by all of them. Identifier 0 is never used.
`Market.supply` and `Market.operating_liable` are kept equal to the sums defined below over the market's vaults after every instruction.

### Vault accounting

For a vault, with all quantities in piconero (zXMR and XMR are 1:1):

| Quantity | Meaning |
| --- | --- |
| `issued` | zXMR minted against the vault and not redeemed |
| `to_be_issued` | deposits in progress: requested capacity (not yet proven) and proven credit awaiting its key image |
| `unpaid` | the part of `to_be_issued` whose payment is not proven yet: capacity held, owed to nobody |
| `to_be_redeemed` | zXMR burned for redemptions not yet paid |
| `to_be_received` | handovers the vault accepted that are not paid yet: capacity held, not owed to anyone yet |
| `handing_over` | part of `issued` that the vault asked to hand over and a vault accepted; redemptions cannot take it |
| `held` | total of the vault's Live registered outputs |
| `left_over` | the XMR in the reserve that redemptions paid in collateral left over, not released nor paid late since: what late payments may take |

```text
obligations = issued + to_be_issued + to_be_redeemed       everything the vault may come to owe
owed        = obligations - unpaid                         what it owes users now
liable      = owed + to_be_received                        what a liquidation counts
committed   = obligations + to_be_received                 what `max_per_operator` and the secure ratio must cover
```

Capacity checks (`RequestDeposit`, `AcceptHandover`, `WithdrawCollateral`) use `committed`; liquidation triggers and settlement use `liable`,
so requests nobody has paid can neither cause a liquidation nor dilute one.

`Market.supply = Σ over its vaults of (issued + to_be_issued)`.
`Market.operating_liable = Σ over its Active vaults of liable`.
The exposure of an attestation program is `Σ supply` over all markets on it.

### Registered outputs and counting

A reserve output enters the bridge in one of four ways: a proven deposit whose key image the operator registers, a surplus output the operator registers,
change returned to the reserve by a justified spend, or an accepted handover paid into the reserve.
In each case:

- the output's one-time key is recorded as counted under the market's attestation program, so the same output (and the same transaction output index) is never counted twice;
- a key image is registered at most once, and a key image that evidence has shown spent (in a proven deposit's transaction, a justified spend, or a reported spend) can never be registered afterwards
  (otherwise an operator could spend an output before registering it and then register it as held);
- the operator proves with a one-member ring signature (the format of the signed key images a Monero wallet exports) that the key image belongs to the output's one-time key.

What the bridge records from Monero evidence (key images seen spent, outputs counted) is kept per attestation program,
so a market on a weaker attestation cannot mark another market's outputs spent or its payments counted.

## What the Bridge Reads from an Attestation

The attestation is specified in the Attestation Specification. This section lists only what the bridge reads from it and how it uses it.

| Read | Source | Used for |
| --- | --- | --- |
| Config hash | `ChainView::attestation()`, the hash of the attestation's fixed config (network, checkpoint, fork bound, retention, proof-of-work mode, clock units) | Pinned at `OpenMarket`; compared at every read |
| Network | config | Fixed in the market; compared at every read |
| Fork bound `max_fork_depth` | config | Validates `min_confirmations` |
| Retention | config (main-chain blocks below the tip whose transactions it can place) | Validates the evidence periods |
| Proof-of-work mode | config | Refuses an unchecked mode outside a devnet build |
| Clock units per second | config | Must equal the bridge's |
| Inclusion | `verify_inclusion(tx hash, inclusion proof)`: the block, and its confirmations (tip height - block height + 1) | Every payment, key image registration context, spend, report and justification |
| Block status | `block_status(hash)`: Main, Orphaned or Unknown | Undoing a justification whose block was orphaned; settling a multi-call justification |
| Tip timestamp | the chain's tip | The chain-lag rule |
| Stall history | `StallHistory`: when the tip last advanced, and the catch-ups after stalls | The chain-lag rule |

### Pinning the attestation

A market names its attestation in `OpenMarket` as an `AttestationChoice`:

- `program`: the attestation program's account; where its state is read, and the key under which the bridge records what its evidence shows;
- `config`: the hash of the config the curator checked. The market opens only if the attestation's live config has this hash (`WrongAttestation`) and the instruction's `network` is the config's (`WrongNetwork`);
- `image_id`: the image id of the attestation program's code as the curator checked it on the program's immutable deployment. **It is recorded for disclosure only**:
  a program cannot read another's image id, so the bridge cannot check it. A client MUST repeat the check against the loader (image id and immutability) before relying on a market, and SHOULD flag a mismatch;
- `exposure_cap`: optional, see [Exposure](#exposure).

The market's `ChainSource` also snapshots, at opening, the config's network, fork bound, retention and proof-of-work mode,
and the Monero block time (120 s) in LEZ time units. They are fixed for the market's life.
There is no operation that changes a market's attestation. A market moves by being replaced: the curator opens a new market on the new attestation and holders and operators migrate.
(Why a safe switch is not specified: [Future Work](#future-work).)

Every message that reads Monero state carries the attestation's root and the records the run used, as claims;
the program sends the attestation program **named in the stored market** (never one named by the message) an `Expect` that checks the claims in the same transaction.
A run consults one attestation program only (`MixedAttestations`).
Every message the signed or proven evidence depends on commits to the market's **domain**:

```text
domain = H("zXMR market v2", bridge_id ‖ network ‖ market_id (u64 LE) ‖ attestation program ‖ attestation config hash)
```

where `bridge_id` is the bridge program's id. The reserve ownership signature, deposit payment proofs, spend payment proofs and surplus payment proofs
all commit to `domain`, so one made for one market, deployment, network or attestation is good for no other.
The image id is not in the domain.

### Exposure

The program counts, for each attestation program, the zXMR in circulation or in progress over all markets that name it (`Σ (issued + to_be_issued)`).
A market whose `exposure_cap` is set takes no deposit that would push that count past the cap (`OverExposure`).
The cap is each market's own: a curator SHOULD set it below what an attack on the attestation would cost, so that a crowd of other markets on the same program cannot make it worth attacking.
`None` is no cap.

### The chain-lag rule

Deadlines run on LEZ time, but Monero evidence can only be shown after relayers submit the headers.
If relaying stalls, a party could miss a deadline with its payment already on Monero.
A deadline that **waits for Monero evidence** is therefore enforced only under the following rule.
These deadlines are: cancelling an unpaid deposit (deadline plus `payment_grace`), claiming a deposit default or a redemption default on an Active vault,
slashing for an unjustified spend, slashing for an unregistered handover, cancelling an accepted handover of an Active vault (deadline plus `payment_grace`), and liquidating an exited vault.

Let `tip` be the attestation's tip timestamp in LEZ time units and `resumed = caught_up_since(max_chain_lag)`:
the time the tip last caught up after it had fallen more than `max_chain_lag` behind (0 if never). A deadline `d` is enforced at `now` if and only if:

1. the market's attestation state is supplied (`AttestationMissing`), with the market's config (`WrongAttestation`);
2. `now - tip ≤ max_chain_lag` (else `ChainBehind`): the chain is not behind;
3. `now > max(d, resumed + payment_grace)` (else `DeadlineNotPassed`).

So while the attestation trails LEZ time by more than `max_chain_lag`, none of these deadlines is enforced, and once it catches up each is pushed back to `payment_grace` after that moment.
The rule uses the market's parameters, or those frozen in the vault's exit if it has one.
`max_chain_lag` MUST exceed how far Monero block timestamps normally trail the clock (the median of the last 60 block timestamps; about an hour).

The rule does not protect against LEZ censorship ([Assumptions](#assumptions) 6).

## Prices

A market lists each collateral token with a price feed: `feed` (an account), `feed_program` (the program that owns it), and the ratios.
A feed follows LEZ's oracle standard (lez-programs' `twap_oracle_core` at `90d121c`; [oracle-feeds.md](oracle-feeds.md)): the bridge sends the feed's actor `ReadPrice` and the actor replies with a `PriceReply` holding an `OraclePrice` (borsh). The feed's account holds it as `OracleState::Price(OraclePrice)`, a tag byte 2 and then the same bytes, which a client reads to dry-run:

| Field | Type | Profile for zXMR |
| --- | --- | --- |
| `base_asset` | 32 bytes | MUST equal `XMR_ASSET_ID`, the SHA-256 of the ASCII string `logos:asset:XMR`, `93ecf64345db74b8b6068badcf9e83a49665d4031c59bc8631d7e553b362ea99` |
| `quote_asset` | 32 bytes | MUST equal the listed collateral token's id: its definition account, or `[0; 32]` for the native token. Compared by id, never by symbol |
| `price` | `u128` | Q64.64: quote raw units per base raw unit, that is per **piconero**. Zero means no price |
| `timestamp` | `u64` | When the price was observed, in LEZ time units (milliseconds) |
| `source_id` | 32 bytes | Who produced it; not interpreted by the bridge |
| `confidence_interval` | `u128` | Half-width of the band, same unit as `price`; **not read by the bridge** |

A client's reader ignores bytes after these fields; the bridge's program decodes the reply strictly.

**Units.** `price / 2^64` is collateral raw units per piconero.
The bridge computes with collateral units per XMR:

```text
p = ⌊ price · 10^12 / 2^64 ⌋          (256-bit intermediate; p MUST be > 0, else NoPrice)
```

The inverse used by feed writers is `price_of(p) = ⌈ p · 2^64 / 10^12 ⌉`, which rounds up so that `⌊price_of(p) · 10^12 / 2^64⌋ = p`.
Test vector: 3 tokens of 8 decimals per XMR is `p = 300,000,000` and `price = 5,534,023,222,112,866`. One collateral unit per piconero is `p = 10^12` and `price = 2^64`.

**Pinning.** The bridge takes the price only from the reply of the actor the market pins. A message that uses a price names the feeds its run read (the client's dry run finds them);
the bridge's root keeps the message and who it asked, sends each such actor `ReadPrice`, and sends itself `Resume`. Each `PriceReply` is accepted only from the actor asked, once, and `Resume` runs the message on the replies and fails if a feed did not reply.
The run looks the price up by the market's `(feed_program, feed)` only, so a reply from any other actor prices nothing, and no copy of a feed that a client brings is read.
The curator's choice of feed (account and program) is the trust decision. A market may name any program's feed that answers `ReadPrice` in this shape, a `twap_oracle` price account for one, if it prices XMR (`XMR_ASSET_ID`) in the listed token per piconero; `SetFeed` only changes the account and the program.

**Checks at every read.** `base_asset` and `quote_asset` as above (`WrongFeed`); a price that is not zero (`NoPrice`);
and the observation's time: `now - timestamp > max_price_age` is `StalePrice`, and so is a timestamp after `now` by more than the message's skew: `PRICE_CLOCK_SKEW` (120 s, the program's `MAX_CLOCK_SKEW`) for `Execute`, and `PRICE_PROVING_SKEW` (1 hour, `MAX_PROVING_SKEW`) for `ExecuteChecked`, whose `now` is the proof's time. The sender's `now` may trail the block's by that much.

**Which operations need a fresh price, and which do not.**

| Needs a fresh price of the vault's collateral | Needs a fresh price of the stake token | Needs no price |
| --- | --- | --- |
| `RequestDeposit`, `AcceptHandover`, `WithdrawCollateral` (if the vault owes anything), `FlagUndercollateralized`, `LiquidateUndercollateralized`, `LiquidateExited`, `SettleExit`, `DrawStake`, clearing a flag in `AddCollateral` | `RequestDeposit` (if `min_stake_bps > 0` and the supply with the request is not zero), `Execute` of `Unstake` (same condition), and any liquidation that has a shortfall and a non-zero stake (`StalePrice`); a slash never waits for it | `RequestRedemption`, `RequestHandover`, `ProveDeposit`, `RegisterDepositKeyImage`, `JustifySpend`, `ReportSpend`, `Slash`, `CloseVault`, `RedeemLiquidated`, `SweepLiquidated`, cancellations |

**Dead feed.** A default claim against an Active vault (`ClaimDepositDefault`, `ClaimRedemptionDefault`) uses the feed's **last** price when the current one is stale,
so a dead feed cannot let an operator ignore what it owes. The payout is still capped at the vault's collateral.
Handover bonds need no price. A feed that has stopped can be replaced by the curator through the timelock (`SetFeed`); until then liquidations wait.

The reference feed program (`feed.bin`) is testnet-only: its creator is its only poster, and a price is posted with a timestamp not older than the last one.
It is specified at the end of [The LEZ binding](#the-lez-binding).

## Markets

### Opening

`OpenMarket` is open to anyone. The market's identifier names its zXMR token.
The curator locks the first-loss stake, of any size including zero, in the stake token (one of the market's listed tokens).
The market has no administrator, no protocol fee and no price oracle account of its own.

The parameters are the table in [Parameters](#parameters). The protocol imposes no policy on them, only consistency and bounded arithmetic:

- `MarketParams::validate`: `penalty_bps`, `removal_penalty_bps`, `min_stake_bps`, `max_bond_bps`, `handover_bond_bps` ≤ 1,000,000;
  `reporter_reward_bps` ≤ 10,000; `curator_fee_bps ≤ max_bond_bps`; `min_amount ≥ 1`; `redemptions_per_period ≥ 1`;
  every period (`deposit_period`, `payment_grace`, `key_image_period`, `redemption_period`, `justification_period`, `handover_period`, `removal_notice`, `max_price_age`, `timelock`, `max_chain_lag`, `liquidation_delay`) ≤ 2^48 (`InvalidParams`).
- Consistency with the attestation (`validate_for`, with [docs/timing.md](timing.md) for the reasons): `min_confirmations < max_fork_depth` (`ConfirmationsPastForkDepth`);
  if the attestation's `pow` is `FraudProof`, `max_chain_lag ≥ challenge_window + 2 · block_time` (`ChainLagUnderWindow`);
  with `evidence = (min_confirmations + 1) · block_time + max_chain_lag`, `redemption_period ≥ evidence` and `payment_grace ≥ evidence` (`PeriodUnderEvidence`);
  `timelock ≥ redemption_period + justification_period` (`TimelockUnderExit`) and `removal_notice ≥ redemption_period + justification_period` (`RemovalNoticeUnderExit`);
  and with `longest = max(deposit_period + payment_grace, redemption_period, justification_period, handover_period, removal_notice)`,
  `longest + 1440 · block_time ≤ retention · block_time` (`PeriodsOutlastEvidence`):
  evidence older than the attestation's retention can no longer be proven, and 1440 blocks (about two days) are kept for confirmations, a stalled attestation and a late report.
  This is checked at `OpenMarket`, at `Propose` and again at `Execute`.

A market that waits one confirmation is therefore allowed; holders and operators see it and stay away. One whose timelock is shorter than a redemption and its justification is not.

### Collateral tokens

A market lists 1 to 16 collateral tokens (`InvalidParams`), each a `CollateralSpec`:

```text
token, feed, feed_program, secure_ratio_bps, liquidation_ratio_bps, min_collateral
require   liquidation_ratio_bps ≤ secure_ratio_bps ≤ 1,000,000        (InvalidParams)
```

Tokens in a market are distinct (`DuplicateCollateral`; a retired token may be listed again with new ratios).
Ratios cannot be changed after listing: the curator lists the token again with new ratios and retires the old entry; operators move their vaults by handing obligations over.
A feed can be replaced (`SetFeed`) through the timelock.
`min_collateral` is the least collateral, in the token's smallest unit, that a vault registers with (`BelowMinimumCollateral`); 0 asks for none. The curator sets it when listing the token and changes it through the timelock (`SetMinCollateral { index, amount }`). It is a floor for registrations: vaults registered already keep what they posted, and the one other place it applies is a vault waiting for approval, which may not withdraw below it except by closing.
Each vault posts one listed token, chosen at registration.
A crash of one token then liquidates only the vaults backed by it.
Holders still share the loss, because the market's zXMR is fungible ([Economics](#incentives-and-economics)).
No default ratios are set by the protocol. There is no lower bound on the liquidation ratio, including zero.

LEZ's native token is a collateral like any other: it is listed under `[0; 32]`, with its own feed and ratios.

### First-loss stake

The stake is `Market.stake`, in the stake token. Anyone may add to it (`AddStake`); only the curator withdraws it, through the timelock (`Unstake`).
The curator sets `min_stake_bps`: the stake it commits per unit of the market's supply, valued at the stake token's price.

```text
needed(extra) = value( ⌈ (supply + extra) · min_stake_bps / 10^4 ⌉, p_stake )      both rounded up
```

A deposit is taken, and an `Unstake` executes, only if `stake ≥ needed(·)`; a market with `supply + extra = 0` or `min_stake_bps = 0` needs no price.
A stake below the minimum stops new deposits; it does not stop redemptions, defaults or liquidations.
A liquidation draws the stake down ([Liquidation](#liquidation)): after a drawn liquidation the market is typically below its minimum until it is topped up, and liquidated vaults' zXMR remains in `supply` until redeemed.

The stake is in a single token, possibly not the collateral of the failing vault; conversion is at the two feeds' prices at the draw.

### Operators, the cap per operator and removal

The curator approves an operator with `ApproveOperator { operator }` through the timelock: yes or no, with no amount. Approving an operator already approved changes nothing.
The market declares one cap for all its operators, the parameter `max_per_operator` (required, `≥ min_amount`; labelled "Most one operator may back" in the forms, with XMR as its unit).
It bounds `committed` of every operator's vault: deposits in progress and accepted handovers included.
A vault's effective limit is the least of that cap and what its collateral covers at the secure ratio (the collateral check, kept as it was): collateral beyond the cap adds safety, not capacity.
Raising the cap, or changing it any other way, goes through `SetParams` with the timelock, like every parameter. Lowering it can also be done at once with `LowerMaxPerOperator { market, max_per_operator }` (curator only), since it only lowers risk: a vault that is over the lowered cap keeps what it owes but takes no deposits or handovers until it is under it again.
`LowerMaxPerOperator` also makes every pending `SetParams` stale (`StaleParams`), so a proposal made earlier cannot quietly undo it when executed.
It is refused (`InvalidParams`) unless the value is below the current one and at least `min_amount`.
A curator who distrusts one operator removes it (`RemoveOperator`, at once); it has no per-operator limit to lower.
An operator whose vault is liquidated **for theft** (`Slash`, `SlashHandover`, including a capped liquidation converted to a theft) loses its approval, and any approval of it waiting on the timelock is dropped: a thief cannot register a new vault and take deposits unless the curator approves it again, through the timelock. A vault that closes, leaves or is liquidated for another reason (undercollateralised, expired, settled) keeps the operator's approval.
`RemoveOperator` takes effect at once: the approval goes, and an Active vault stops taking deposits and winds down under [Exit](#exit-and-closing).
An operator needs no approval to register a vault, but a vault takes deposits and accepts handovers only while its operator is approved (`NotApproved`). A vault whose operator is not approved and that is not winding down **waits for approval** (`Bridge::waiting_for_approval`): it has issued nothing, and approving the operator, before or after it registered, ends the wait with no further step. A vault whose approval has been removed keeps its obligations but takes no new deposits and accepts no handovers.

### Changes and the timelock

A change is one of `ApproveOperator`, `SetParams` (replaces all parameters), `ListCollateral`, `SetFeed { index, feed, feed_program }`, `Unstake { amount }`, `SetMinCollateral { index, amount }`.

```mermaid
stateDiagram-v2
    [*] --> Pending: Propose (curator), executable_at = now + timelock
    Pending --> Cancelled: CancelChange (curator)
    Pending --> Executable: executable_at reached
    Executable --> Executed: Execute (anyone), checked again
    Executed --> [*]
    Cancelled --> [*]
```

A pending change does not expire: it stays until it is executed or cancelled.

- `Propose` (curator only) validates the change (`SetParams` against the source, `ListCollateral`'s ratios, `SetFeed`'s index) and stamps `executable_at = now + timelock` using the timelock in force.
  It is validated again when executed. `Execute` is open to anyone from `executable_at`, however long after (`TimelockNotPassed`). Nothing expires, so a change can wait for the moment it suits; what keeps an old proposal from undoing something newer is that every proposal is checked against the state when it is executed, and these rules:
  - **`StaleParams`.** The market has a counter, `params_version`, that every change of its parameters adds one to: an executed `SetParams`, `RaiseMinStake` and `LowerMaxPerOperator`. A `Propose` records the counter in the pending change, and a `SetParams` executes only while the market's counter is still that one. A `SetParams` is the whole parameters, so one proposed before they changed would put the old values back, including a stake minimum raised or a cap lowered at once to cut risk. The first of several to execute wins; the others are refused with `StaleParams`, and the curator cancels them and proposes again if they are still wanted.
  - A `SetFeed` or `SetMinCollateral` that executes drops the older pending change of the same kind for the same collateral (lower id), so an older value cannot come back over a newer one.
  - An `ApproveOperator` is dropped when the operator is removed or slashed for theft; `ListCollateral` and `Unstake` are validated again against the state at execution.
  - A change that can never execute holds one of the 16 places until the curator cancels it.
- Changes that only lower risk take effect at once and bypass the timelock: `RaiseMinStake` (every pending `SetParams` becomes stale, `StaleParams`, so one cannot quietly undo it),
  `LowerMaxPerOperator` (every pending `SetParams` becomes stale in the same way),
  `RetireCollateral` (the token's vaults take no more deposits and no new vault may post it; it sets no deadline; the stake's token cannot be retired, `StakeCollateral`),
  `RemoveOperator`, and `AddStake` (anyone).
- Every other change waits, including changes that lower holders' risk but cost operators (higher penalties, a higher curator fee), so an operator can leave before they apply.
- **Frozen rules for an exiting vault.** `Leave` and `RemoveOperator` copy the market's parameters into the vault's `Exit`.
  Every rule applied to that vault reads the copy, so a change executed afterwards, even one proposed earlier, does not reach it.
  The market's own parameters still govern new deposits and stake checks.
  Without this, a curator holding zXMR could raise the penalty and shorten the period, redeem a little and claim the vault.
  The timelock in force at `Execute` is the market's, not the vault's.

### Curator powers and their limits

| The curator can | Through | Limit |
| --- | --- | --- |
| Admit operators | `ApproveOperator`, timelock | Holders had the timelock to redeem; every operator is held to the market's `max_per_operator` |
| Change every parameter and fee | `SetParams`, timelock | Same; an exiting vault is unaffected; bounds in [Parameters](#parameters) |
| List a collateral token, replace a feed | `ListCollateral`, `SetFeed`, timelock | Same |
| Withdraw stake | `Unstake`, timelock | Not below `min_stake_bps` of the supply (at a fresh price) |
| Stop an operator | `RemoveOperator`, at once | The operator has `removal_notice` and can `SettleExit` at the price with no penalty |
| Cannot | | Touch any reserve's XMR; touch any vault's collateral; mint zXMR; pay itself a penalty (penalties go to holders through the liquidation rate; a curator that holds zXMR is a holder like any other) |

The curator's fee and its role in liquidation are in [Economics](#incentives-and-economics).

### Market messages

#### `OpenMarket`
- **Sender:** anyone; becomes the curator.
- **Fields:** the `AttestationChoice` (program, config hash, declared image id, optional exposure cap), the Monero `network`, `params`, the list of `CollateralSpec`s, `stake_index`, `stake` (collateral units).
- **Checks, in order:** the attestation's state is supplied (`AttestationMissing`); its clock unit equals the bridge's (`WrongAttestation`); its config hash equals the named one (`WrongAttestation`);
  `network` equals its network (`WrongNetwork`); one attestation per run (`MixedAttestations`); its proof-of-work mode is not unchecked unless this is a devnet build (`UncheckedPow`);
  `params.validate_for(source)`; 1 to 16 collaterals, each valid (`InvalidParams`), no duplicate token (`DuplicateCollateral`); `stake_index` in range (`UnknownCollateral`).
- **Effects:** allocates the market id; stores the market with `domain`; no operator is approved.
- **Value flows:** `stake` of the stake token from the curator into the market's escrow.
- **Not checked:** that the feeds exist or are well formed (they are checked at first use); any minimum for the stake or the ratios.

#### `Propose`, `CancelChange`, `Execute`
- **Sender:** `Propose` and `CancelChange`: the curator (`Unauthorized`). `Execute`: anyone.
- **Fields:** `market`, and the `Change` (`Propose`) or its id.
- **Checks:** as in [Changes and the timelock](#changes-and-the-timelock). `Propose`: fewer than `MAX_PENDING_CHANGES` (16) changes are pending (`TooManyChanges`; none expires, so only an execution or a cancellation makes room); `SetParams` valid for the source; `ListCollateral` valid; `SetFeed` and `SetMinCollateral` name an existing index (`UnknownCollateral`).
  `Execute` (`UnknownChange`, `TimelockNotPassed`, `StaleParams`) applies the change after re-validating it: `ListCollateral` is refused if the list is full or the token is already listed and not retired;
  `Unstake` is refused if `amount > stake` (`InsufficientStake`) or the stake after it is below `needed(0)` at a fresh price.
- **Effects:** `ApproveOperator` adds the operator to `approvals`; `SetParams` replaces the market's parameters; `ListCollateral` appends; `SetFeed` replaces `feed` and `feed_program` of one entry; `SetMinCollateral` sets `min_collateral` of one entry.
- **Value flows:** `Unstake`: `amount` of the stake token from escrow to the curator.

#### `RaiseMinStake`, `LowerMaxPerOperator`, `AddStake`, `RetireCollateral`, `RemoveOperator`
- `RaiseMinStake { market, min_stake_bps }`: curator; the new value is above the current one (`InvalidParams`) and the resulting parameters are valid; sets it and adds one to the market's `params_version`, so every pending `SetParams` is stale. No value flow.
- `LowerMaxPerOperator { market, max_per_operator }`: curator; the new value is below the current one and at least `min_amount` (`InvalidParams`); sets it and adds one to the market's `params_version`, so every pending `SetParams` is stale. No value flow. It is the last variant of `Instruction`. **Compatibility break:** the change that added it also removed `LowerCap` from the middle of the enum, so the Borsh tags of every variant after `Execute` moved down by one, and the state layout changed too (`approvals` is a set, `Market` and `PendingChange` carry `params_version`). Nothing signed or stored before it reads after it: a devnet is deployed afresh. `crates/zxmr-core/tests/instruction_tags.rs` pins every tag from here on, so a variant is only ever appended.
- `AddStake { market, amount }`: anyone; `stake += amount`. Value flow: `amount` from the caller into escrow.
- `RetireCollateral { market, index }`: curator; the entry exists and is not the stake's (`UnknownCollateral`, `StakeCollateral`); sets `retired`. No value flow.
- `RemoveOperator { market, operator }`: curator; the operator is approved or has a vault (`NotApproved`); removes the approval and any pending one; if the operator's vault is Active it stops accepting deposits and gets an `Exit` of kind `Removed`
  with deadline `now + removal_notice` and a copy of the market's parameters. A vault that is already winding down keeps its deadline and frozen parameters and is marked `Removed`. No value flow.

## Vaults

### Registration and terms

#### `RegisterVault`
- **Sender:** any operator, approved or not; becomes the vault's operator.
- **Fields:** `market`, `collateral_index`, `reserve_address` (Monero standard address: spend and view public keys), `ownership` (a Monero message signature), `collateral` (units), `terms` (`bond_bps`, `operator_fee_bps`).
- **Checks, in order:** the caller has no vault in the market that is not finished (`AlreadyHasVault`; a closed or swept vault is finished);
  the collateral entry exists and is not retired (`UnknownCollateral`, `CollateralRetired`); `collateral ≥ min_collateral` of that entry (`BelowMinimumCollateral`); `terms` are valid (below); the address is not a subaddress (`SubaddressReserve`);
  both keys are canonical, torsion-free and not the identity; the spend key is not that of another unfinished vault in any market (`DuplicateReserveKey`);
  `ownership` verifies under the reserve's spend key over the text

  ```text
  zXMR reserve of operator <operator account, 64 hex> in market <market domain, 64 hex>
  ```

  (the wallet RPC's `sign` with the spend key). The signature names the market (through its domain: bridge, network, attestation program and config, market id) and the operator,
  so nobody can claim an address it does not control, replay another operator's claim, or have its reserve judged by an attestation it did not choose.
- **Effects:** creates an Active vault, with nothing issued; records the spend key as in use. If the operator is not approved the vault waits for approval (see [Operators, the cap per operator and removal](#operators-the-cap-per-operator-and-removal)): it takes no deposit until the approval is in force.
- **Value flows:** `collateral` of the vault's token from the operator into escrow, at least the collateral's `min_collateral`.
- **Terms.** `terms` is valid iff `operator_fee_bps + curator_fee_bps ≤ bond_bps ≤ max_bond_bps` (`InvalidTerms`), where `curator_fee_bps` and `max_bond_bps` are the market's.

A reserve is a standard address. Its keys must be canonical so that a wallet can pay it.
One spend key belongs to at most one unfinished vault across all markets; the key is freed when the vault is closed or swept.

#### `SetDepositTerms { vault, terms }`
Operator of an Active vault. Replaces the vault's terms (validity as above, `InvalidTerms`). Deposits already requested keep the terms they were requested under. No value flow.

#### `AddCollateral { vault, amount }`
Operator of an Active vault (`Unauthorized`, `VaultNotActive`). `collateral += amount`. If the vault was flagged and, with the new collateral, is **not** below its liquidation ratio at a fresh price, the flag is cleared (a stale price leaves it).
Value flow: `amount` from the operator into escrow.

#### `WithdrawCollateral { vault, amount }`
Operator of an Active vault. Refused while a spend report is open on the vault (`OpenChallenge`) or `amount > collateral` (`InsufficientCollateral`).
If `committed > 0`, the price MUST be fresh and `collateral - amount ≥ required(committed, secure_ratio, p)` (`InsufficientCollateral`).
A vault that waits for approval may not go below the collateral's `min_collateral` by withdrawing (`BelowMinimumCollateral`): to take everything back, the operator closes it (`CloseVault`).
Value flow: `amount` from escrow to the operator.

#### `SetAcceptingDeposits { vault, accepting }`
Operator. Opens or closes the vault to new deposits. A vault that is winding down cannot reopen (`VaultExiting`). No value flow.

### Surplus outputs

#### `RegisterSurplusOutput`
- **Sender:** the operator of an Active vault.
- **Fields:** `vault`, the transaction's pruned evidence, an inclusion proof, an output proof (a payment proof), the output's `key_image` and its proof.
- **Checks:** the transaction is in a main-chain block of the market's attestation with at least `min_confirmations`; it has no `unlock_time` and spends no registered output (`SpendsRegisteredOutput`);
  the output pays the reserve address, proven by its sender, as for a deposit, for `surplus_message(domain, vault)` = `H("zXMR surplus", domain ‖ vault id)`; its amount is not zero; its one-time key is not counted (`OutputAlreadyCounted`);
  the key image is neither registered nor seen spent and its proof verifies (`KeyImageAlreadyRegistered`, `KeyImageSpent`).
- **Effects:** counts the output, registers it Live, `held += amount`. Nothing is minted.
- It is used to cover Monero fees and to add backing.

#### `ReleaseOutput { key_image }`
Operator of the output's vault (`UnknownOutput`, `WrongStatus` unless Live, `Unauthorized`). Refused while a report is open (`OpenChallenge`).
Allowed only if the vault's other Live outputs still hold at least `issued + to_be_redeemed` (`WouldUnderback`): `held - amount ≥ issued + to_be_redeemed`.
Marks the output Released, no longer watched, and lowers `left_over` to what the reserve still holds beyond `issued + to_be_redeemed`, if less. It is how the operator takes back XMR left behind by a redemption that was paid in collateral.

### Exit and closing

```mermaid
stateDiagram-v2
    [*] --> Active: RegisterVault
    Active --> Exiting: Leave or RemoveOperator
    Active --> Liquidated: Slash, SlashHandover, LiquidateUndercollateralized
    Exiting --> Liquidated: Slash, SlashHandover, LiquidateUndercollateralized, LiquidateExited, SettleExit
    Exiting --> Exiting: AnnounceSettlement
    Active --> Closed: CloseVault, owing nothing
    Exiting --> Closed: CloseVault, owing nothing
    Liquidated --> Finished: SweepLiquidated, all settled
    Closed --> [*]
    Finished --> [*]
```

`Active` has two orthogonal attributes: *flagged* (below the liquidation ratio, see [Liquidation](#liquidation)) and *exiting* (`exit` is set).
The leaving (`Leave`) and the removal (`RemoveOperator`) states differ only in who started them and in the `kind` recorded.

#### `Leave { vault }`
Operator of an Active vault that is not already exiting (`VaultExiting`). The vault stops taking deposits and accepting handovers; its `Exit` records kind `Leaving`,
deadline `now + removal_notice` and a copy of the market's parameters, which govern the vault from now on. The approval is not removed.
The vault then winds down: holders redeem against it (redemptions, spends, justifications and default claims work as before), the operator redeems zXMR it buys back to an address other than the reserve,
hands its obligations over, or settles; it must owe nothing by the deadline.

#### `CloseVault { vault }`
Operator of an Active vault. Requires `committed = 0` and `handing_over = 0` (`ObligationsOutstanding`) and no open report (`OpenChallenge`).
All collateral returns to the operator, the vault's Live outputs are released (no longer watched), the reserve's spend key is freed and the vault is Closed.
There is no delay: a vault that waits for approval has issued nothing, so its operator closes it in one transaction and takes all its collateral back, and may register again.
A handover that was requested but not accepted sets nothing aside and does not block closing; its bond is returned to the old operator when anyone cancels it.
Value flow: all collateral from escrow to the operator.

#### `AnnounceSettlement { vault }`
Operator of an Active exiting vault that owes something and has not announced it yet (`WrongStatus` otherwise). Records `settling = now` in the vault's `Exit`. No value flow.
It is the way out when holders keep their zXMR and no vault can accept a handover.
It cannot be taken back. Until it is settled the vault operates as any exiting vault, and it can no longer be liquidated for its exit deadline (`LiquidateExited`): anyone settles it instead.
It has no deadline in the implementation: it may be sent after the exit deadline until someone liquidates (see Appendix A).

#### `SettleExit { vault }`
Anyone, on an Active vault whose operator announced its settlement and that still owes something (`WrongStatus` otherwise); refused while a paid handover to it is past its key image deadline (`SlashPending`).
It requires a fresh price, observed more than `SETTLEMENT_DELAY_BLOCKS` (30) blocks' time, an hour, after `settling` (`StalePrice`).
The vault is liquidated with reason `Settled` and a rate capped at the price with **no penalty**: see [Liquidation](#liquidation).
The operator keeps the reserve's XMR and receives the rest of its collateral at the sweep.
Until [reports end](#reports-after-a-liquidation) it MUST NOT spend its registered outputs, except to pay what the vault owes: such a spend is reported and slashed like any other.

The two steps keep the operator from choosing its price: it commits before the price is known (a sender's `now` may trail by up to an hour, hence the delay),
and from the first price that counts on, any holder may settle if the operator waits for a better one. A holder that wants this protection, or a watcher for it, MUST act: if nobody does, the operator settles when it likes.

## Deposit (mint)

```mermaid
stateDiagram-v2
    [*] --> AwaitingPayment: RequestDeposit, bond locked
    AwaitingPayment --> AwaitingKeyImage: ProveDeposit, bond less fees returned
    AwaitingPayment --> Cancelled: CancelDeposit after deadline + grace, bond to operator
    AwaitingPayment --> Defaulted: ProveDeposit into a liquidated vault
    AwaitingKeyImage --> Minted: RegisterDepositKeyImage, zXMR minted, fees paid
    AwaitingKeyImage --> Defaulted: ClaimDepositDefault after key image deadline
    Minted --> [*]
    Cancelled --> [*]
    Defaulted --> [*]
```

A deposit reserves capacity first so that the user knows the vault can back the XMR before it sends it,
and carries a bond so that capacity cannot be held for nothing.
The `unpaid` part of a request counts against the market's cap per operator and the vault's secure ratio but is owed to nobody until the payment is proven.

#### `RequestDeposit`
- **Sender:** any account (the depositor, who receives the zXMR).
- **Fields:** `vault`, `amount` (piconero), `terms` and `curator_fee_bps` as the depositor saw them.
- **Checks, in order:** the vault is Active (`VaultNotActive`); it accepts deposits and is not exiting (`NotAcceptingDeposits`); `terms` equals the vault's and `curator_fee_bps` the market's (`TermsChanged`);
  the vault's terms are still valid under the market's current parameters (`InvalidTerms`); `amount ≥ min_amount` (`AmountTooSmall`); the operator is approved (`NotApproved`) and `committed + amount ≤ max_per_operator` (`OverCap`);
  the vault's collateral token is not retired (`CollateralRetired`); the collateral price is fresh and `collateral ≥ required(committed + amount, secure_ratio, p)` (`InsufficientCollateral`);
  the market's stake covers `supply + amount` at `min_stake_bps` ([First-loss stake](#first-loss-stake), `InsufficientStake`);
  the zXMR backed by the market's attestation program plus `amount` is within the market's `exposure_cap` (`OverExposure`).
- **Effects:** `to_be_issued += amount`, `unpaid += amount`; a deposit in `AwaitingPayment` with `deadline = now + deposit_period`; the bond is added to the bond total.

```text
worth       = value(amount, p)  = ⌈ amount · p / 10^12 ⌉
bond        = ⌈ worth · bond_bps / 10^4 ⌉
fee         = ⌊ worth · operator_fee_bps / 10^4 ⌋          fee + curator_fee ≤ bond by terms validity and rounding
curator_fee = ⌊ worth · curator_fee_bps  / 10^4 ⌋
```

- **Value flows:** `bond` of the vault's collateral token from the depositor into escrow.
  The depositor states the terms and the curator fee it accepts, so a change at the last moment gets a refusal, not a higher fee.
  If the curator raises its fee or lowers `max_bond_bps` so that a vault's bond no longer covers the fees, that vault takes no deposits until its operator changes its terms.

#### `CancelDeposit { deposit }`
- **Sender:** anyone.
- **Checks:** the deposit is `AwaitingPayment` (`WrongStatus`); the [chain-lag rule](#the-chain-lag-rule) holds for the deadline `deadline + payment_grace`;
  if the vault is liquidated, payouts have started and `payment_grace` has passed since [reports ended](#reports-after-a-liquidation) and the last one was settled.
- **Effects:** `to_be_issued -= requested`, `unpaid -= requested`; status Cancelled.
- **Value flows:** the full `bond` from escrow to the **operator**, for the capacity it held idle.
- A payment made but not yet proven when this is called can no longer be proven. `payment_grace` is meant to let a payment made in time gather its confirmations;
  it MUST be at least the evidence delay, `(min_confirmations + 1)` blocks plus `max_chain_lag` (`PeriodUnderEvidence`).

#### `ProveDeposit`
- **Sender:** anyone (the proof is bound to the deposit, not to the sender). It may be sent until the request is cancelled, including after its deadline.
- **Fields:** `deposit`, the transaction's pruned evidence, an inclusion proof, an output proof.
- **Checks, in order:** the deposit is `AwaitingPayment` (`UnknownRequest`, `WrongStatus`); the transaction is in a main-chain block of the market's attestation with at least `min_confirmations` (`NotEnoughConfirmations`);
  it has no `unlock_time` (`Timelocked`) and spends no registered output of any vault (`SpendsRegisteredOutput`), so a reserve's own change is not a deposit;
  the output pays the vault's reserve address and its amount opens its commitment, proven for `deposit_message(domain, id)` = `H("zXMR deposit", domain ‖ id)`
  by its **sender** (`BadPaymentProof`): the operator holds the reserve's view key and could make a receiver's proof of anyone's payment, for a deposit or a surplus of its own;
  the amount is not zero (`ZeroAmount`), and if it is less than `requested` the sender is the depositor (`Unauthorized`): a stranger's dust must not use up the request; the output's one-time key is not already counted (`OutputAlreadyCounted`);
  if the vault is liquidated, no report is open on it (`OpenChallenge`).
- **Effects, vault Active (or exiting):** `credit = min(paid, requested)`; `to_be_issued -= requested - credit`; `unpaid -= requested`;
  the output's one-time key is counted and every key image the transaction spends is recorded as seen spent; status `AwaitingKeyImage` with `deadline = now + key_image_period`.
  An overpayment is not minted and an underpayment releases the unused request. The fees are prorated: `fee_c = ⌊fee · credit / requested⌋`, likewise `curator_fee_c`.
- **Value flows:** the operator receives `kept = ⌊bond · (requested - credit) / requested⌋` for the capacity held and not used, and the depositor `bond - kept - fee_c - curator_fee_c`, immediately; the fees stay in escrow until the zXMR is minted.
- **Effects, vault liquidated since the request:** nothing is minted. The depositor receives the whole `bond` back and, for the credit, the liquidation's rate paid
  from what the operator would otherwise get back at the sweep, never from what the vault's holders are owed:
  `share = min(rate_share(credit), collateral - rate_share(liable))`. The deposit becomes `Defaulted`.

The XMR is now in the reserve but its key image is unregistered, so the bridge cannot see it spent. That is why minting waits for the operator.

#### `RegisterDepositKeyImage`
- **Sender:** anyone, but only the operator can produce the key image proof.
- **Fields:** `deposit`, `key_image`, `proof`.
- **Checks:** the deposit is `AwaitingKeyImage` (`WrongStatus`); the vault is Active (`VaultNotActive`); the key image is not registered and was not seen spent under the market's attestation, and the proof verifies for the output's one-time key.
  There is no deadline check: a registration after the deadline is accepted until someone claims the default.
- **Effects:** registers the output Live under the vault; `held += output amount` (the whole output, not the credit); `to_be_issued -= credit`, `issued += credit`; status `Minted`.
- **Value flows:** **mints `credit` zXMR to the depositor**; `fee_c` of collateral from escrow to the operator; `curator_fee_c` from escrow to the curator.

#### `ClaimDepositDefault { deposit }`
- **Sender:** anyone.
- **Checks:** the deposit is `AwaitingKeyImage`; if the vault is Active, the [chain-lag rule](#the-chain-lag-rule) holds for the key image deadline; the payout can be computed (the feed has a price, else `NoPrice`; a liquidated vault has no open report, `OpenChallenge`).
- **Effects:** `to_be_issued -= credit`; status `Defaulted`.
- **Value flows:** to the depositor, from the vault's collateral:
  Active vault: `min( ⌊credit · pen(p, penalty_bps) / 10^12⌋ , collateral )` at the fresh price, or at the last price if the feed is stale; **plus** `fee_c + curator_fee_c` back from escrow. The stake is not used.
  Liquidated vault: the liquidation's rate share (and stake share) of `credit`, plus the fees back.
- The XMR stays in the reserve, unregistered; the operator keeps it. A default is therefore a forced sale of that XMR to the vault's collateral at `penalty_bps` over the price.

## Redemption (burn)

```mermaid
stateDiagram-v2
    [*] --> Pending: RequestRedemption, zXMR burned
    Pending --> Paid: JustifySpend with a Redemption claim
    Pending --> Defaulted: ClaimRedemptionDefault after deadline
    Paid --> Pending: a reorganisation orphans the paying block and the spend is reported again
    Defaulted --> LateSettled: JustifySpend with a Redemption claim, a late payment
    LateSettled --> Defaulted: a reorganisation orphans the late payment's block
    LateSettled --> [*]
    Paid --> [*]
    Defaulted --> [*]
```

#### `RequestRedemption`
- **Sender:** any holder of the vault's market's zXMR.
- **Fields:** `vault`, `amount`, `address` (Monero address, standard or sub-).
- **Checks, in order:** the vault is Active; `amount ≤ issued - handing_over` (`ExceedsIssued`);
  `amount ≥ min_amount` unless `amount` is exactly all the vault has left to redeem (`issued - handing_over`), so that no dust keeps a vault from closing (`AmountTooSmall`; a zero amount is refused);
  the address's keys are canonical, torsion-free and not the identity (a wallet refuses to pay a torsioned address, and accepting one would let the user force a default);
  the address is not any unfinished vault's reserve address (`ReserveAddress`: a payment to a reserve would look like a deposit).
- **Effects:** `issued -= amount`, `to_be_redeemed += amount`;

  ```text
  spacing  = ⌊ redemption_period / redemptions_per_period ⌋
  deadline = max( now + redemption_period , last_redemption_deadline + spacing )
  ```

  and `last_redemption_deadline := deadline`. A flood of small redemptions therefore queues, each due `spacing` after the one before, rather than forcing defaults:
  one Monero transaction pays at most 15 outputs and its change is locked for 10 blocks, so a bounded number can be paid per period from a single output.
- **Value flows:** `amount` zXMR **burned** from the caller. The redeemer pays no fee to the operator or the curator.

A redemption may be requested against any vault of the market that has issued enough: zXMR is fungible within a market, so holders share the risk of all its operators.

#### `ClaimRedemptionDefault { redemption }`
- **Sender:** anyone.
- **Checks:** the redemption is `Pending`; if the vault is Active the chain-lag rule holds for its deadline; a liquidated vault has no open report.
- **Effects:** `to_be_redeemed -= amount`; `left_over += amount`; status `Defaulted`.
- **Value flows:** to the redeemer: Active vault: `min(⌊amount · pen(p, penalty_bps) / 10^12⌋, collateral)` (price as for a deposit default, last price if stale; no stake);
  liquidated vault: the liquidation's rate share and stake share of `amount`.
- A late payment, justified afterwards, does not undo the default: the redeemer keeps both. That is the operator's penalty for paying late.

A payment of `amount` to `address` is made by the operator from its reserve (or from outside it). To be marked paid it MUST be justified ([next section](#spends-justifications-and-theft)) before the deadline;
the Monero transaction needs `min_confirmations` first, so an operator must pay with that lead time.

## Spends, Justifications and Theft

### What a legitimate spend is

A Monero transaction that spends a Live registered output of a vault is **legitimate** only if the operator shows, for **every output** of the transaction, one of:

1. a payment to a redemption **of this vault**, of **exactly** the amount owed, to the address the redeemer named;
2. a payment of **exactly** an accepted handover's amount to the **accepting vault's reserve address**;
3. change returned to this vault's reserve address (its key image is registered in the same justification);

and the transaction's fee is at most `max_spend_fee`, it has no `unlock_time`, and it is confirmed with `min_confirmations`.
Payments must be exact: otherwise the operator could open a tiny redemption for itself and overpay it to empty the reserve.
A transaction that spends **no** live registered output of the vault (an operator paying a redemption or handover from elsewhere) needs only to claim its redemption and handover outputs, need not claim every output,
and cannot claim change. Released outputs count as unregistered.
A justification is made once per transaction and vault.

Each claim carries a payment proof bound to the justified spend:

```text
spend_message(domain, vault, tx hash) = H("zXMR spend", domain ‖ vault id ‖ tx hash)
```

A change output is proven with the reserve's view key (the recipient's proof), because when a wallet pays a single subaddress the transaction key cannot prove the change.

```mermaid
stateDiagram-v2
    [*] --> Open: ReportSpend, deadline is now plus justification_period
    Open --> Justified: JustifySpend or SettleJustification of that transaction
    Open --> Slashed: Slash after the deadline under the chain-lag rule
    Justified --> [*]
    Slashed --> [*]
```

```mermaid
stateDiagram-v2
    [*] --> Live: key image registered by a deposit, surplus, change or handover
    Live --> Spent: JustifySpend of a transaction that spends it
    Live --> Released: ReleaseOutput, CloseVault or SweepLiquidated
    Spent --> Live: ReportSpend shows the justifying block orphaned
    Released --> [*]
```

```mermaid
stateDiagram-v2
    [*] --> InProgress: OpenJustification
    InProgress --> InProgress: ClaimSpendOutput or RegisterChangeKeyImage
    InProgress --> Justified: SettleJustification, block still on the main chain
    InProgress --> Dropped: CancelJustification
```

### Messages

#### `JustifySpend`
- **Sender:** the vault's operator (`Unauthorized`); the vault need not be Active.
- **Fields:** `vault`, the transaction's evidence, an inclusion proof, `claims[]` each `(output proof, use)`, where `use` is `Redemption(id)`, `Handover(id)` or `Change { key_image, proof }`.
- **Checks, in order:**
  the transaction is in a main-chain block of the market's attestation with `min_confirmations` and has no `unlock_time`;
  it is not already justified (`AlreadyJustified`) and no justification of it is in progress (`JustificationOpen`);
  every input of the transaction that is a registered output belongs to this vault and is Live (`InputOfOtherVault`; a Spent one is `InputNotLive`);
  claims are not empty, and if the transaction spends Live registered outputs, every output is claimed (`OutputsNotCovered`);
  no output index and no redemption or handover id is claimed twice (`DuplicateClaim`);
  `Change` is only for a transaction that spends Live registered outputs (`NoRegisteredInputs`);
  for each claim, the payment proof verifies for the destination and `spend_message`, a redemption belongs to the vault (`WrongVault`, `UnknownRequest`) and the output pays exactly its amount (`WrongAmount`),
  a handover is from this vault and `Accepted` (`WrongStatus`) and pays exactly its amount to the accepting vault's reserve, a change key image is free and its proof verifies;
  when the transaction spends Live registered outputs, its fee is at most `max_spend_fee` (`FeeTooHigh`);
  a redemption is not already `Paid` or `LateSettled` (`WrongStatus`); a `Defaulted` one is allowed **once**, and if the transaction spends Live registered outputs, it takes no more than the vault's `left_over` (`WouldUnderback`): the XMR defaults left in the reserve and the operator has not released,
  so it is either released or paid late, not both;
  a handover is still accepted by the vault the proof paid;
  no output's one-time key was counted before (`OutputAlreadyCounted`).
- **Effects:**
  the spent outputs become `Spent` with the transaction and its block recorded; each paid redemption becomes `Paid` and `to_be_redeemed -= amount`;
  a `Defaulted` one becomes `LateSettled`; change outputs are registered Live; every output's one-time key is counted and every input is recorded as seen spent;
  `held := held - spent + change`;
  for each handover: the accepting vault's `to_be_received -= amount` and `issued += amount`, this vault's `issued -= amount` and `handing_over -= amount`, and the handover becomes `Paid` with
  `deadline = now + key_image_period` of the accepting vault's rules, or `Stranded` if the accepting vault is no longer Active (its liquidation already counted the obligation; its operator keeps the XMR);
  if this vault is liquidated, its liquidation's obligations fall by the handed amount;
  an Open challenge on this transaction becomes `Justified` and `open_challenges -= 1`.
- **Value flows:** for each paid handover, the handover bond returns from escrow to this vault's operator.
- A justification still counts after a report's deadline, until `Slash` is called: evidence of a legitimate spend is not overruled by a missed deadline.

Where the program's call budget does not fit a spend with several outputs in one message, the justification may be made over several messages,
with the same checks against the state at settlement:

- `OpenJustification { vault, tx, inclusion }` (operator): runs the transaction and inclusion checks, stores the block, output count, fee and inputs.
- `ClaimSpendOutput { vault, tx, output, used_for }` (operator): proves one output's use; `used_for` is `Redemption(id)`, `Handover(id)` or `Change`.
- `RegisterChangeKeyImage { vault, tx_hash, index, key_image, proof }` (anyone, but only the operator can make the proof): registers the key image of a proven change output.
- `SettleJustification { vault, tx_hash }` (operator): re-checks everything against the current state, requires the block to be on the main chain, applies the effects of `JustifySpend`.
- `CancelJustification { vault, tx_hash }` (operator): drops it.

A justification in progress answers no report: a report is closed only when the justification is settled, within the report's `justification_period`.

#### `ReportSpend`
- **Sender:** anyone; recorded as the reporter.
- **Fields:** `vault`, the transaction's evidence and inclusion proof.
- **Checks, in order:** the vault is Active, or liquidated at a capped rate while [reports are open](#reports-after-a-liquidation) with nothing paid out yet (`VaultNotActive`); the transaction is in a main-chain block with `min_confirmations` (no `unlock_time` condition: a spend with an `unlock_time` is still a spend);
  not already justified (`AlreadyJustified`) and not already reported (`AlreadyReported`); and one of: it spends a Live registered output of this vault, or it spends an output of this vault that a **different** justified transaction spent
  whose recorded block the attestation reports `Orphaned` (a block it has `Unknown` is `BlockUnknown`: a forgotten block proves nothing), else `NoRegisteredInputs`.
  On a liquidated vault only the first counts: what it owes is frozen, so no justification is undone.
- **Effects:** for each orphaned justification, undo it: its spent outputs are Live again, `held` grows back, and its redemptions are `Pending` again with deadline `now + redemption_period` (no queueing);
  handovers it paid stay paid, and the accepting vault answers for XMR it never received, up to its collateral.
  Its change outputs stay registered and counted in `held`, though they no longer exist: after a reorganisation deeper than `min_confirmations`, `held` may overstate the reserve by that much, and `ReleaseOutput` with it.
  Every key image the transaction spends is recorded as seen spent. A challenge is opened with `deadline = now + justification_period` and `open_challenges += 1`.
- **Value flows:** none.
- A transaction that spends several vaults' reserve outputs is reported once per vault.

#### `Slash { vault, tx_hash }`
- **Sender:** anyone. The **recorded reporter**, not the caller, is paid.
- **Checks:** the challenge exists (`UnknownChallenge`) and is Open (`WrongStatus`); the vault is Active, or liquidated with a capped rate and not swept (`VaultNotActive`);
  the [chain-lag rule](#the-chain-lag-rule) holds for the challenge's deadline.
- **Effects:** the challenge becomes `Slashed`, `open_challenges -= 1`. The vault is forfeited as a theft ([Liquidation](#liquidation)):
  an Active vault is liquidated with reason `Theft` and no cap; a vault that was already liquidated under a cap is **converted** to a theft liquidation, as if slashed first
  (the stake it drew is returned and drawn again for the larger shortfall).
- **Value flows:** `reward = ⌊collateral · reporter_reward_bps / 10^4⌋` from escrow to the reporter; the rest of the collateral is the pool that settles obligations.

Theft is detected by the key images: the operator cannot spend a registered output without publishing its key image,
and the bridge acts on a transaction **included in the Monero chain**, so no vote is needed.
Where the protocol needs to act on something **not** happening (a missed deadline), the party that should have acted has to show it did before the deadline.

## Handover

A handover moves a vault's obligations, and the XMR behind them, to another vault of the same market: the old reserve pays the new one and the new operator registers the key image.
It follows interBTC's replace protocol.

```mermaid
stateDiagram-v2
    [*] --> Requested: RequestHandover, bond locked
    Requested --> Accepted: AcceptHandover by another vault, amount set aside on both
    Requested --> Cancelled: CancelHandover, bond back to the old operator
    Accepted --> Paid: JustifySpend with a Handover claim, bond back to the old operator
    Accepted --> Stranded: JustifySpend, accepting vault no longer Active
    Accepted --> Cancelled: CancelHandover
    Paid --> Done: RegisterHandoverKeyImage
    Paid --> Paid: SlashHandover liquidates the accepting vault after the deadline
    Done --> [*]
    Cancelled --> [*]
    Stranded --> [*]
```

#### `RequestHandover { vault, amount }`
Operator of an Active vault (an exiting vault may). `amount ≤ issued - handing_over` (`ExceedsIssued`); `amount ≥ min_amount` unless it is everything left to hand over (`AmountTooSmall`).
Nothing is set aside until a vault accepts: redemptions go on.

```text
backing = ⌈ collateral · amount / liable ⌉          the collateral backing the amount (liable > 0 because amount is part of issued)
bond    = ⌈ backing · handover_bond_bps / 10^4 ⌉     in the vault's collateral token; needs no price
```
Value flow: `bond` from the operator into escrow.

#### `AcceptHandover { handover, vault }`
Operator of the accepting vault. The handover is `Requested` (`WrongStatus`) and its vault Active; the accepting vault is another vault of the same market (`WrongVault`),
Active and not exiting (`VaultExiting`), with no open report (`OpenChallenge`); the old vault still has the amount to hand over (`ExceedsIssued`); the accepting vault's token is not retired;
its operator is approved (`NotApproved`) with `committed + amount ≤ max_per_operator` (`OverCap`) and its collateral covers `committed + amount` at the secure ratio at a fresh price (`InsufficientCollateral`).
Effects: the accepting vault's `to_be_received += amount`; the old vault's `handing_over += amount`; status `Accepted` with `deadline = now + handover_period` of the old vault's rules.
No value flow.

#### `CancelHandover { handover }`
Returns the bond. Who may cancel, and who is paid:

| Status | Caller | Condition | Bond goes to |
| --- | --- | --- | --- |
| `Requested` | the old operator | any time | the old operator |
| `Requested` | anyone | the old vault stopped being Active | the old operator |
| `Accepted` | the old operator | the accepting vault stopped being Active or has a report open | the old operator |
| `Accepted` | anyone | `deadline + payment_grace` passed (chain-lag rule), or at once if the old vault stopped being Active | the accepting operator, or the old operator if the accepting vault is no longer Active |

An accepted handover that is cancelled releases the capacity: `to_be_received` and `handing_over` fall back; a liquidated accepting vault's obligations fall by the amount.
The old operator may cancel at once in the second case because it should not pay a vault that may be slashed.
The bond compensates the accepting operator for the capacity it held idle.

#### `RegisterHandoverKeyImage { handover, key_image, proof }`
Anyone, but only the accepting operator can make the proof. The handover is `Paid` (`WrongStatus`) and the accepting vault Active; the key image is free and its proof verifies.
Effects: registers the output Live under the accepting vault, `held += amount`; status `Done`.

#### `SlashHandover { handover }`
Anyone; the **caller** gets the reporter's reward (there is no report). The handover is `Paid`, the accepting vault Active, and the chain-lag rule holds for the key-image deadline.
The accepting vault holds XMR that backs zXMR without letting anyone watch it, so it is forfeited as for a theft with reason `UnregisteredHandover`, the caller as reporter.
Value flow: `⌊collateral · reporter_reward_bps / 10^4⌋` to the caller.

## Liquidation

A vault is liquidated in five ways. In each, its collateral, topped up from its share of the market's first-loss stake if it falls short,
is frozen and settles everything it owes at **one rate**, and the vault stops operating (no deposits; new reports only [for a while](#reports-after-a-liquidation), and none after a theft).
There is no auction. The collateral is seized and paid to claimants pro rata at the frozen rate; nobody buys it.

| Trigger | Message | Reason | Rate cap per XMR | Rest of the collateral goes to |
| --- | --- | --- | --- | --- |
| Unjustified spend | `Slash` | `Theft` | none | the reporter, after all claims (rounding dust) |
| Unregistered handover | `SlashHandover` | `UnregisteredHandover` | none | the caller of `SlashHandover`, after all claims |
| Below the liquidation ratio | `LiquidateUndercollateralized` | `Undercollateralized` | `pen(p, penalty_bps)` | the operator, at the sweep |
| Exit deadline passed | `LiquidateExited` | `Expired` | `pen(p, penalty_bps + removal_penalty_bps)` | the operator |
| Announced by the operator, settled by anyone | `SettleExit` | `Settled` | `p` | the operator |

The liquidation record freezes `collateral` (`L_C`), `obligations` (`L_O` = `liable` at that moment), the cap, and `stake_drawn` (`L_S`).
In a theft the reporter's reward is paid first and `L_C` is the collateral after it.

```mermaid
stateDiagram-v2
    [*] --> NotFlagged
    NotFlagged --> Flagged: Flag, below the ratio at a fresh price
    Flagged --> NotFlagged: Flag finds it healthy, or AddCollateral makes it healthy
    Flagged --> Flagged: Flag after the window lapsed sets it again
    Flagged --> Liquidated: Liquidate from flag plus delay to flag plus twice the delay, if a later price shows the breach
    Liquidated --> [*]
```

```mermaid
stateDiagram-v2
    [*] --> Capped: LiquidateUndercollateralized, LiquidateExited or SettleExit
    [*] --> Theft: Slash or SlashHandover
    Capped --> Theft: Slash of a report opened before, or while reports are open
    Theft --> StakeToDraw: stake price stale at the slash
    StakeToDraw --> Theft: DrawStake
    Capped --> Swept: SweepLiquidated, all settled
    Theft --> Swept: SweepLiquidated, all settled
    Swept --> [*]
```

### Settlement rate

A claim of `a` piconero against a liquidated vault (a holder's `RedeemLiquidated`, a pending redeemer, or a depositor with a proven payment awaiting its key image) pays

```text
coll(a)  = min( ⌊ a · L_C / L_O ⌋ ,  ⌊ a · cap / 10^12 ⌋ [if capped] ,  collateral left )
stake(a) = min( ⌊ a · L_S / L_O ⌋ ,  stake left )
```

Shares are rounded down, so the sum of payouts never exceeds the pool. Every holder of the market's zXMR, every pending redeemer and every depositor awaiting a key image is paid at the same rate.
Requests nobody paid do not count in `L_O`. Handovers the vault accepted do count: an accepted handover may still be paid into the reserve, and then it becomes obligations the liquidation already counted.
Payouts of a capped liquidation wait while a report is open on the vault (`OpenChallenge`), or may still be opened (`DeadlineNotPassed`): if it ends in a slash the liquidation becomes a theft liquidation and its rate changes.
A theft liquidation is final: other reports still open on the vault can no longer be slashed and hold nothing up.

### Reports after a liquidation

A spend can be reported only once its block is attested with `min_confirmations`, about an hour after it was made.
Without more time, an operator could spend its reserve and have its vault liquidated at a capped rate before anyone could report it, and get the rest of its collateral back at the sweep.
So after a capped liquidation at time `at`, spends of the vault's Live outputs may still be reported until

```text
end = at + max_chain_lag + payment_grace
```

(`max_chain_lag` to attest the blocks up to the liquidation, `payment_grace` to confirm and prove the spend; both, and `removal_notice` below, as they were at the liquidation, recorded in it), and nothing is paid out of the vault until then: no `RedeemLiquidated`, default claim, late `ProveDeposit` or sweep.

- If the attestation was more than `max_chain_lag` behind at `end`, reports stay open until `payment_grace` after it catches up. A stall that starts later does not open them again.
  This extension is best effort: the attestation remembers a stall only until a longer one, so a second, longer stall within that `payment_grace` ends it when it catches up.
- If it never catches up, they end at `end + removal_notice`, so a dead attestation does not lock the collateral for good.
- Once anything has been paid out, no report is accepted, whatever the sender's `now`.
- A report opened in that time is settled as usual: the operator has `justification_period` to justify the spend, payouts wait for it, and a slash converts the liquidation.
- Which spends count is decided by when they are **reported**, not when they were made: until reports end the reserve still stands behind the vault. After that it is the operator's, and spending it is no theft.
- A theft liquidation has no such wait: it pays at once.

A depositor that paid before the liquidation proves its payment once payouts start, and its request cannot be cancelled until `payment_grace` after reports ended, or after the last report was settled (`quiet_since`) if later (nor while payouts wait).

### Drawing the stake

```text
O      = liable                                    the vault's obligations
owed   = value(O, p) = ⌈ O · p / 10^12 ⌉           at the vault's collateral feed price (fresh)
short  = ⌈ (owed - C) · p_s / p ⌉                  in the stake token, if C < owed, else 0
share  = ⌊ S · O / (O_others + O) ⌋                the vault's share of the stake S
draw   = min( short , share )                      0 if S = 0
```

where `C` is the collateral (after the reward in a slash), `p_s` the stake token's price of XMR, and `O_others = operating_liable(market) - O` is what the market's other Active vaults owe.
`draw` leaves `Market.stake` and is held in the liquidation. One vault's failure therefore cannot drain the stake the other vaults' holders count on,
and the stake is shared only among that vault's claimants.
A liquidation with a shortfall needs a fresh `p_s` (`StalePrice`), so whoever liquidates cannot skip the stake by picking a moment when that price is stale.
**A slash never waits on a price**: if a price is stale, no stake is drawn at the slash and the liquidation is marked `stake_pending`; anyone then calls `DrawStake`, which computes the same formula against `L_C` and `L_O` at the current prices.
Claims settled before the draw get no share of the stake; what they leave goes back to the market at the sweep.

### Messages

#### `FlagUndercollateralized { vault }` and `LiquidateUndercollateralized { vault }`
Anyone. A vault is **below its liquidation ratio** iff `liable > 0` and `collateral < required(liable, liquidation_ratio, p)` at a fresh price.
One price print cannot liquidate a vault:

- `Flag` (Active vault; fresh price): if the vault is below the ratio it records `flagged_at = max(now, the feed's timestamp)` (so the print that flags is never "a price set since the flag"), unless it is already flagged and `now ≤ flagged_at + 2 · liquidation_delay`, in which case the flag is kept;
  if it is not below the ratio the flag is cleared. A lapsed flag is set again. Returns whether it is flagged.
- `Liquidate` checks: no paid handover to the vault is past its key image deadline (`SlashPending`: a thief must be slashed, not bought out); the vault is Active;
  if `liquidation_delay > 0`: the vault is flagged (`NotFlagged`), `now ≥ flagged_at + liquidation_delay` (`DeadlineNotPassed`), `now ≤ flagged_at + 2 · liquidation_delay` (`NotFlagged`),
  and the feed's timestamp is later than `flagged_at` (`BreachNotConfirmed`: a price set since the flag still shows the breach);
  the vault is still below the ratio at the fresh price (`NotUndercollateralized`). With `liquidation_delay = 0` no flag is needed.
  Effects: `Undercollateralized`, cap `pen(p, penalty_bps)`, stake drawn as above. The operator, meanwhile, may add collateral, which clears the flag once the vault is no longer below the ratio.
- An open spend report does **not** block a liquidation: otherwise an operator could keep a self-spend reported and stay unliquidated while the price runs away.
  Its payouts wait for the report, and a slash converts it.

#### `LiquidateExited { vault }`
Anyone. No paid handover to the vault is past its key image deadline (`SlashPending`); the vault is Active and exiting (`WrongStatus`); the chain-lag rule holds for the exit deadline; it owes something (`liable > 0`, `WrongStatus`).
Cap `pen(p, penalty_bps + removal_penalty_bps)` under the rules frozen at the start of the exit. The removal penalty, like the default penalty, reaches holders through the rate; it never reaches the curator.
The operator keeps the reserve's XMR: in effect it is bought out at a premium.

#### `DrawStake { vault }`
Anyone. The vault is liquidated with `stake_pending` and not swept (`WrongStatus`, `VaultNotLiquidated`); no report is open; draws as above at current prices.

#### `RedeemLiquidated { vault, amount }`
Any holder of the vault's **market's** zXMR. `amount > 0` (`AmountTooSmall`), `amount ≤ vault.issued` (`ExceedsIssued`), no open report. The market's zXMR is fungible, so any holder may burn it against any liquidated vault with issued left.
Value flows: `amount` zXMR burned from the caller; `coll(amount)` of collateral and `stake(amount)` of the stake token from escrow to the caller; `issued -= amount`.

#### `SweepLiquidated { vault }`
Anyone. Requires `obligations = 0` and `to_be_received = 0` (`ObligationsOutstanding`): every holder redeemed, every pending redeemer and depositor claimed, unpaid requests cancelled or proven, accepted handovers cancelled or paid; and no open report.
Effects: the vault's outputs are released, its spend key freed, the vault is `Finished`; the operator may open a new vault in the market.
Value flows: the collateral left goes to the **operator** after an undercollateralised, expired or settled liquidation, and to the **reporter** after a theft or an unregistered handover (to the operator if no reporter is recorded);
`stake left` returns to `Market.stake`.

### Fungibility and who bears the loss

A market's zXMR is fungible. A holder of a failed vault's zXMR may redeem at par from a healthy vault first; whoever redeems last is left with the failed vault's rate.
A vault's draw on the stake is capped at its share so that this cannot drain the stake for the others.
A failed vault's holders are therefore the holders of the whole market, in proportion to what they have not yet redeemed.

## State Machines

One table for every transition of every state machine, with who triggers it and under what condition.
"Anyone" is any LEZ account. The conditions are those of the messages' checks; deadlines wait on the [chain-lag rule](#the-chain-lag-rule) where marked (L).

| Machine | From → To | Message | Sender | Condition |
| --- | --- | --- | --- | --- |
| Change | (none) → Pending | `Propose` | curator | valid; executable at `now + timelock` |
| Change | Pending → Cancelled | `CancelChange` | curator | any time before execution |
| Change | Pending → Executed | `Execute` | anyone | `executable_at ≤ now`, however late; valid again; a `SetParams` only at the `params_version` it was proposed at (`StaleParams`) |
| Vault | (none) → Active | `RegisterVault` | any operator | no unfinished vault of the operator in the market; collateral at least the minimum |
| Vault | Active → exiting | `Leave` | operator | not already exiting |
| Vault | Active → exiting (Removed) | `RemoveOperator` | curator | at once; a leaving vault keeps its deadline |
| Vault | Active → Closed | `CloseVault` | operator | `committed = 0`, `handing_over = 0`, no open report |
| Vault | Active → Liquidated (Theft) | `Slash` | anyone | open report past its deadline (L) |
| Vault | Active → Liquidated (UnregisteredHandover) | `SlashHandover` | anyone | paid handover past its key image deadline (L) |
| Vault | Active → Liquidated (Undercollateralized) | `LiquidateUndercollateralized` | anyone | flagged, in the window, breach confirmed by a later price; no paid handover overdue |
| Vault | exiting → Liquidated (Expired) | `LiquidateExited` | anyone | exit deadline passed (L); owes something; no paid handover overdue |
| Vault | exiting → settling | `AnnounceSettlement` | operator | owes something; not announced yet |
| Vault | settling → Liquidated (Settled) | `SettleExit` | anyone | owes something; fresh price observed over an hour after the announcement; no paid handover overdue |
| Vault | Liquidated → Liquidated (Theft) | `Slash` | anyone | a report open on a capped liquidation, past its deadline (L) |
| Vault | Liquidated → Finished | `SweepLiquidated` | anyone | `obligations = 0`, `to_be_received = 0`, no open report |
| Flag | not flagged → flagged | `FlagUndercollateralized` | anyone | below the liquidation ratio at a fresh price |
| Flag | flagged → not flagged | `FlagUndercollateralized`, `AddCollateral` | anyone, operator | healthy again |
| Deposit | (none) → AwaitingPayment | `RequestDeposit` | depositor | capacity, stake, exposure, terms (see the message) |
| Deposit | AwaitingPayment → AwaitingKeyImage | `ProveDeposit` | anyone | payment proven with `min_confirmations`, until cancelled |
| Deposit | AwaitingPayment → Cancelled | `CancelDeposit` | anyone | `deadline + payment_grace` passed (L) |
| Deposit | AwaitingPayment → Defaulted | `ProveDeposit` | anyone | the vault was liquidated meanwhile |
| Deposit | AwaitingKeyImage → Minted | `RegisterDepositKeyImage` | anyone (operator's proof) | vault Active; key image free; no deadline |
| Deposit | AwaitingKeyImage → Defaulted | `ClaimDepositDefault` | anyone | key image deadline passed (L) if the vault is Active; any time if liquidated |
| Redemption | (none) → Pending | `RequestRedemption` | holder | `amount ≤ issued - handing_over`, `min_amount`, address valid |
| Redemption | Pending → Paid | `JustifySpend` or `SettleJustification` | operator | exact payment proven |
| Redemption | Pending → Defaulted | `ClaimRedemptionDefault` | anyone | deadline passed (L) if the vault is Active; any time if liquidated |
| Redemption | Paid → Pending | `ReportSpend` | anyone | the justifying block is shown orphaned; due `now + redemption_period` |
| Handover | (none) → Requested | `RequestHandover` | operator | `amount` available |
| Handover | Requested → Accepted | `AcceptHandover` | accepting operator | capacity, `max_per_operator`, Active, not exiting, no open report |
| Handover | Requested → Cancelled | `CancelHandover` | old operator; anyone if the old vault is not Active | |
| Handover | Accepted → Paid | `JustifySpend` or `SettleJustification` | old operator | exact payment to the accepting reserve; accepting vault Active |
| Handover | Accepted → Stranded | `JustifySpend` or `SettleJustification` | old operator | the accepting vault is no longer Active |
| Handover | Accepted → Cancelled | `CancelHandover` | see the table of `CancelHandover` | deadline plus grace (L), or the vault stopped, or the old operator when it is unsafe to pay |
| Handover | Paid → Done | `RegisterHandoverKeyImage` | anyone (accepting operator's proof) | accepting vault Active |
| Challenge | (none) → Open | `ReportSpend` | anyone | spend of a Live registered output (or orphaned justification) |
| Challenge | Open → Justified | `JustifySpend` or `SettleJustification` | operator | justified at any time before `Slash` |
| Challenge | Open → Slashed | `Slash` | anyone | deadline passed (L) |
| Output | (none) → Live | `RegisterDepositKeyImage`, `RegisterSurplusOutput`, `JustifySpend` (change), `RegisterHandoverKeyImage` | see each | key image free |
| Output | Live → Spent | `JustifySpend` or `SettleJustification` | operator | the transaction spends it |
| Output | Live → Released | `ReleaseOutput`, `CloseVault`, `SweepLiquidated` | operator, operator, anyone | `held - amount ≥ issued + to_be_redeemed` for `ReleaseOutput` |
| Output | Spent → Live | `ReportSpend` | anyone | the justifying block is orphaned |
| Justification in progress | (none) → InProgress | `OpenJustification` | operator | as `JustifySpend`'s evidence checks |
| Justification in progress | InProgress → settled | `SettleJustification` | operator | as `JustifySpend`'s other checks; block on the main chain |
| Justification in progress | InProgress → dropped | `CancelJustification` | operator | |
| Liquidation | stake pending → drawn | `DrawStake` | anyone | no open report; fresh prices |

## The LEZ Binding

The core (`zxmr-core`) is a deterministic state machine: each operation takes the caller and the time, checks everything before changing anything, and returns token **effects**.
The program (`program/methods/guest/src/bin/zxmr.rs`) wraps it as a LEZ program and carries the effects out in the same transaction.
This section is the part of the program a participant observes; the account layout is in `program/README.md` and is not normative here.

### Program messages

| Message | Sender | Purpose |
| --- | --- | --- |
| `Initialize { admin, tokens }` | the admin account, once; it signs | Starts the program: records the token program and the ATA program the effects call, and sets the bridge's identity (the program id, `bridge_id`) which every market's domain commits to. The admin has no other power: there is no administrator operation. |
| `Execute { caller, now, ix, claims, attestation }` | `caller`, who signs and declares its actor under this program | Runs one `Instruction` (borsh) as `caller` at time `now` on the records claimed, and the attestation state it reads. |
| `ProveChecks { checks, caller, now, ix, claims, attestation }` | `caller`, to its own **private** actor under this program | Makes the Monero proof checks (payment proofs, key image proofs) in a privacy-preserving transaction's proof instead of metering them, and sends the root `ExecuteChecked`. |
| `ExecuteChecked { caller, now, ix, claims, attestation, checked }` | another actor of this program, never the transaction's author | As `Execute`, taking `checked` results in place of the checks they name, valid in `[now, now + 1 h)`. |
| `CreateToken { market, holding }` | anyone; once per market; `holding`, an empty account, signs | Creates the market's zXMR token (name `zXMR market <id>`, no supply, the program's own definition as mint authority), before the market's first deposit is minted. |
| `Apply { key, expect, write }` | the root only | Writes one record after checking it holds what the root claimed. |

`Execute` and `ExecuteChecked` are the carriers of the 46 instructions of this specification.
A checked result binds everything it covers (a payment proof: transaction, output, address, message, amount; a key image proof: one-time key and key image) and replaces only that check;
the bridge still checks inclusion, that the address is the vault's, that the message is this deposit's, and that the key image is free. Results are made only by this program's own code.

### Claims, signers and time

- **Claims.** An actor reads only its own state, so a message carries, for each record it uses, its stored key and value. The root runs the instruction on those records, refuses if the run used a record not claimed
  or changed one not claimed, and sends each claimed record an `Apply` that checks the claim and stores the new value. A false claim fails the transaction.
  The same holds for the attestation's state (an `Expect` message): a forged copy, or a copy of another program's account, fails. A price is not a claim: it is the reply of the market's feed to `ReadPrice` (see [Prices](#prices)).
- **Signers.** `caller` MUST sign, and its actor under this program MUST be declared as a signer. The effects of an instruction take tokens **only** from `caller`; the program refuses otherwise.
- **Time.** The sender puts `now` in the message; the transaction is valid only in blocks stamped in `[now, now + 120 s)`.

### Effects as token movements

| Effect | Token movement |
| --- | --- |
| `MintZxmr { market, to, amount }` | the market's zXMR definition mints `amount` to `to`'s holding (created if missing) |
| `BurnZxmr { market, from, amount }` | burns `amount` from `from`'s holding; `from` is the caller |
| `LockCollateral { market, token, from, amount }` | `amount` of `token` from `from` (the caller) into the market's escrow of that token; for the native token, a native transfer to the escrow account |
| `PayCollateral { market, token, to, amount }` | `amount` from the market's escrow of `token` to `to`'s holding (created if missing) or native balance |

Each market keeps stakes, vault collateral and bonds in escrows of its own, one per token. A market pays only from its own escrows.
At every moment, for each token, the program's holding MUST be at least `Σ vault collateral + Σ stakes + Σ stake drawn and left in liquidations + bonds held` (`Bridge::total_collateral`).
A zero amount produces no effect.

### The price-feed program (reference, testnet only)

The manual feed program holds price accounts whose prices their poster types in. It exists to exercise the bridge on a testnet. Its messages:

| Message | Sender | Effect |
| --- | --- | --- |
| `Create { creator, base, quote }` | `creator`, who signs | Registers a feed of `base` in `quote` for `creator` (one per creator, base and quote), at the account derived from `SHA-256("zxmr/feed/v1" ‖ creator ‖ base ‖ quote)` |
| `Init { creator, base, quote }` | the feed program's root only | Starts the feed's account with price zero and `source_id = creator` |
| `Post { poster, now, price, confidence }` | `poster`, who is the feed's `source_id` and signs | Sets `price` (Q64.64, MUST be above zero), `timestamp = now` (MUST NOT be older than the one held), `confidence_interval`; valid in `[now, now + 120 s)` |
| `ReadPrice` (the standard's 8 bytes) | any program, in the same transaction | Replies with `PriceReply { price }` to the sender, as `twap_oracle` does. Changes nothing. This is how the bridge reads it |

The price is one person's word. A market that holds anything of value MUST name a real feed (a TWAP, a signed-package adaptor, or a composition of them) that answers `ReadPrice` with the same price.

## Value Flows

Every transfer of a token the protocol makes, with its amount, rounding and trigger. `p` is the price in collateral units per XMR. "Escrow" is the market's escrow of the token named.

| # | Flow | From → To | Amount | Rounding | Message |
| --- | --- | --- | --- | --- | --- |
| 1 | Stake in | curator → escrow | `stake` (any, zero allowed) | | `OpenMarket` |
| 2 | Stake added | anyone → escrow | `amount` | | `AddStake` |
| 3 | Stake out | escrow → curator | `amount`, if the stake stays ≥ `needed(0)` | requirement ↑ | `Execute` of `Unstake` |
| 4 | Collateral in | operator → escrow | `collateral` / `amount` | | `RegisterVault`, `AddCollateral` |
| 5 | Collateral out | escrow → operator | `amount`, if `collateral - amount ≥ required(committed, secure, p)`; all of it at close | requirement ↑ | `WithdrawCollateral`, `CloseVault` |
| 6 | Bond in | depositor → escrow | `⌈ ⌈amount·p/10^12⌉ · bond_bps / 10^4 ⌉` | ↑ | `RequestDeposit` |
| 7 | Bond back, less fees | escrow → depositor | `bond - fee_c - curator_fee_c`, with `fee_c = ⌊fee·credit/requested⌋` | fees ↓ | `ProveDeposit` |
| 8 | Operator fee | escrow → operator | `fee_c`, with `fee = ⌊worth · operator_fee_bps / 10^4⌋` | ↓ | `RegisterDepositKeyImage` |
| 9 | Curator fee | escrow → curator | `curator_fee_c`, with `curator_fee = ⌊worth · curator_fee_bps / 10^4⌋` | ↓ | `RegisterDepositKeyImage` |
| 10 | Unpaid deposit | escrow → operator | the whole `bond` | | `CancelDeposit` |
| 11 | zXMR minted | → depositor | `credit = min(paid, requested)` zXMR | | `RegisterDepositKeyImage` |
| 12 | Deposit default, Active vault | vault collateral → depositor | `min(⌊credit · pen(p, penalty_bps) / 10^12⌋, collateral)`, plus `fee_c + curator_fee_c` from escrow | ↓ | `ClaimDepositDefault` |
| 13 | Late deposit proof, liquidated vault | escrow → depositor | the whole `bond` plus `min(rate share of credit, collateral - rate share of liable)` | ↓ | `ProveDeposit` |
| 14 | zXMR burned | redeemer → burn | `amount` zXMR | | `RequestRedemption`, `RedeemLiquidated` |
| 15 | Redemption default, Active vault | vault collateral → redeemer | `min(⌊amount · pen(p, penalty_bps) / 10^12⌋, collateral)` | ↓ | `ClaimRedemptionDefault` |
| 16 | Handover bond in | old operator → escrow | `⌈ ⌈collateral·amount/liable⌉ · handover_bond_bps / 10^4 ⌉` | ↑ | `RequestHandover` |
| 17 | Handover bond out | escrow → old operator (paid, withdrawn, or accepting vault gone) / accepting operator (unpaid) | the bond | | `JustifySpend`, `CancelHandover` |
| 18 | Reporter reward | vault collateral → reporter (or `SlashHandover`'s caller) | `⌊collateral · reporter_reward_bps / 10^4⌋` | ↓ | `Slash`, `SlashHandover` |
| 19 | Liquidation payout | vault collateral and drawn stake → claimant | `coll(a)`, `stake(a)` as [Settlement rate](#settlement-rate) | ↓ | `RedeemLiquidated`, `ClaimRedemptionDefault`, `ClaimDepositDefault` |
| 20 | Stake drawn | market stake → liquidation | `min(⌈(owed - C)·p_s/p⌉, ⌊S·O/(O_others+O)⌋)` | short ↑, share ↓ | any liquidation, `DrawStake` |
| 21 | Sweep: collateral | vault → operator (after undercollateralised, expired or settled liquidation) or reporter (after theft) | what is left | | `SweepLiquidated` |
| 22 | Sweep: stake | liquidation → market stake | stake drawn and not paid out | | `SweepLiquidated` |

Nothing goes to a protocol treasury: after a theft, what is left of a slashed vault once every obligation is settled goes to whoever proved it.
Redemption payments in XMR are made on Monero by the operator and are not LEZ token flows; the protocol checks them by proof.

## Invariants

| # | Invariant | Enforced by |
| --- | --- | --- |
| I1 | **Supply.** A market's zXMR supply equals `Σ issued` over its vaults. zXMR is minted only in `RegisterDepositKeyImage`, by `credit`; it is burned only in `RequestRedemption` and `RedeemLiquidated`; handovers move `issued` between vaults of one market without minting. | The instructions; the ledger tests |
| I2 | **No unbacked mint.** `credit ≤ paid ≤ the output's amount`; each output (one-time key) is counted at most once per attestation; a key image is registered at most once; a key image seen spent cannot be registered. A mint therefore needs a distinct Monero output paying the reserve, shown by a payment proof bound to this deposit and market. | `check_incoming`, `key_image_free`, counted and spent tables |
| I3 | **Escrow solvency.** For each token the program's holding ≥ `Σ vault collateral + Σ stakes + Σ drawn stake left + bonds`. Every payout is a decrease of exactly that record; no flow moves collateral between markets. | Records and effects change together; the ledger |
| I4 | **Collateralisation at entry.** At `RequestDeposit` and `AcceptHandover`: `collateral ≥ required(committed + amount, secure_ratio, p)` at a fresh price and `committed + amount ≤ max_per_operator`. At `WithdrawCollateral`: `collateral - amount ≥ required(committed, secure_ratio, p)` if `committed > 0`. The invariant is **not** maintained afterwards: the price moves, and the liquidation procedure (not an invariant) restores it. | Instructions |
| I5 | **Stake at entry.** At `RequestDeposit`: `stake ≥ needed(amount)` at a fresh price (when `min_stake_bps > 0`). | `check_stake` |
| I6 | **Exposure.** At `RequestDeposit`: `exposure(attestation program) + amount ≤ exposure_cap` when set. | `check_exposure` |
| I7 | **Watched reserve.** Every output the vault counts as held is a registered key image; a Live registered output is spent on Monero only by a transaction the operator justifies (every output claimed, exact payments, change to the reserve with its key image registered, fee ≤ `max_spend_fee`, no `unlock_time`), or the vault is slashed after `justification_period`. | `justify_spend`, `report_spend`, `slash` |
| I8 | **Backing is observed, not enforced.** `held` is the sum of Live registered outputs. The program never requires `held ≥ issued + to_be_redeemed` after a spend: a justified spend's Monero fee (≤ `max_spend_fee` each), and a redemption that defaulted (the XMR stays in the reserve while the zXMR is burned), change `held` against `issued`. `ReleaseOutput` enforces `held - amount ≥ issued + to_be_redeemed`. What backs a holder is the collateral, not the XMR. | `release_output` only |
| I9 | **Exact payments.** A redemption's justified payment equals its amount; a handover's equals its amount. | `prove_spend_output` |
| I10 | **Reserve uniqueness.** A reserve address's spend key is in use by at most one unfinished vault across all markets; a redemption cannot be paid to a reserve address. | `reserve_spend_keys` |
| I11 | **Bounded payouts.** The sum of payouts from a liquidation never exceeds `L_C` and `L_S` (shares round down and are capped by what is left); a default payout never exceeds the vault's collateral. | `liquidation_share`, `default_payout` |
| I12 | **Stake share.** A vault's draw on the stake never exceeds `⌊S·O/(O_others+O)⌋`. | `shortfall_stake` |
| I13 | **One attestation per market, per run.** A market's evidence comes only from the attestation it named, with its config and network; a run reads one attestation program. | `check_source`, `consult` |
| I14 | **Frozen rules for exits.** After `Leave` or `RemoveOperator`, every rule applied to the vault reads the parameters copied at that moment. | `params_of` |
| I15 | **Atomicity.** A refused instruction leaves the state unchanged. | `Program::execute` |

## Incentives and Economics

This section is written for a reviewer of the token economics. All figures are in the units above; defaults are those of [Parameters](#parameters);
percentages assume the defaults unless said otherwise. Worked numbers are illustrative arithmetic, not recommendations.

### What each role puts at risk, earns and pays

| Role | Puts at risk | Earns | Pays |
| --- | --- | --- | --- |
| **Depositor** | A bond of `bond_bps` of the deposit's value (default cap 10%) for as long as the request is open (up to `deposit_period + payment_grace`, 30 h by default); lost entirely if it never pays. XMR sent too late to be proven | zXMR | Operator fee and curator fee, once, out of the bond; LEZ fees; the Monero fee of its own payment |
| **Redeemer** | Nothing beyond the delay | The XMR, exactly; or on default the XMR's value plus `penalty_bps` in collateral | LEZ fees |
| **Operator** | Its collateral: `≥ secure_ratio` times what it owes at entry. Forfeited in full on theft; paid to holders at a premium on default; custody of the XMR (its own risk) | The operator fee on each deposit (once, no recurring fee, none on redemption); the XMR left in its reserve after a default or a liquidation | The opportunity cost of the collateral; the Monero fee of each spend (≤ `max_spend_fee`); penalties on default |
| **Curator** | The first-loss stake: drawn first after a vault's collateral, up to the failing vault's share | The curator fee on each deposit (`curator_fee_bps`, default 0) | The stake's opportunity cost; LEZ fees |
| **Reporter / liquidator** | LEZ fees | `reporter_reward_bps` (5%) of a slashed vault's collateral, and the rounding dust after a theft. **Nothing for liquidating**, flagging, cancelling or sweeping | LEZ fees |
| **Relayer / attestation** | Its stake in the attestation | Nothing from the bridge | |
| **Oracle poster** | | Nothing from the bridge | |
| **Holder** | Its zXMR's backing, in the order of the waterfall below | Exposure to XMR on LEZ | |

Three consequences for a reviewer:

- **The operator's only revenue is a one-off fee on deposit.** There is no fee on redemption and no ongoing fee on the XMR held.
  An operator whose deposits are redeemed earns no more. Whether the deposit fee pays for the collateral's cost is an open question ([Future Work](#future-work)); the protocol does not set it.
- **No one is paid to liquidate.** The protocol does not reward `FlagUndercollateralized`, `LiquidateUndercollateralized`, `LiquidateExited`, `DrawStake`, `SweepLiquidated`, a claim of default or `CancelDeposit`.
  Each is in some party's interest (the curator's stake pays for a late liquidation; holders and redeemers are paid by the claims), which is why the curator is the party with most reason to do them. It is a condition, not a guarantee.
- **The penalty goes to holders, not to a treasury.** The default premium, the removal penalty and the liquidation premium all reach holders through payouts and rates; the curator and the protocol receive nothing.

### Penalties and premiums

| Event | Who pays | Who receives | Amount |
| --- | --- | --- | --- |
| Operator misses a redemption or a key image deadline | the vault's collateral | the redeemer / depositor | value of the amount at `pen(p, penalty_bps)` (default +10%), capped at the vault's collateral. The operator keeps the XMR |
| Theft (unjustified spend) | the vault's whole collateral | the reporter: 5%; the market's holders: 95%, pro rata; the reporter again: rounding dust | no cap |
| Unregistered handover | the accepting vault's whole collateral | as theft, with the caller of `SlashHandover` as reporter | no cap |
| Undercollateralised | the vault's collateral | claimants, up to `pen(p, penalty_bps)` (+10%) per XMR | the operator keeps the excess and the XMR |
| Exit deadline missed | the vault's collateral | claimants, up to `pen(p, penalty_bps + removal_penalty_bps)` (+15%) per XMR | the operator keeps the excess and the XMR |
| Exit settled | the vault's collateral | claimants, up to `p` per XMR | no penalty |
| Handover unpaid | the old operator's handover bond | the accepting operator | `handover_bond_bps` (1%) of the collateral backing the amount |
| Deposit unpaid | the depositor's bond | the operator | `bond_bps` of the value |

A default or a liquidation is a **cash settlement**: the burned or owed zXMR is paid in collateral at a price, and the operator keeps the XMR in its reserve, which now exceeds what it owes.
The operator may release those outputs (`ReleaseOutput`). The premium is the cost of the operator's failure.

### Cost of theft to the operator

An operator that spends registered outputs without a justification forfeits all its collateral `C`.
With `X` the value of the XMR it takes (at most the vault's `held`) and a reporter that the operator does not control, its net is `X - C`:
theft is unprofitable while the collateral's value exceeds the XMR's. Collateral is held at least at the secure ratio on entry, so the margin on entry is `secure_ratio - 100%`.

If the operator **also is the reporter** (it reports its own theft from another account, or an accomplice does), it recovers `r·C` (`r = reporter_reward_bps / 10^4`) and the rounding dust, so its net is `X - (1 - r)·C`.
Theft is then unprofitable iff `C / X > 1 / (1 - r)`: at the default `r = 5%`, `C > 1.0526 · X`.
Hence **a market's liquidation ratio SHOULD stay above `1 / (1 - r)` with a margin for the delay between a breach and its liquidation**, and `reporter_reward_bps` MUST be treated as a security parameter, not a cosmetic one.
The protocol allows `reporter_reward_bps` up to 100%: at 100% an operator steals and reports itself and loses nothing, and holders get nothing from the collateral.
A curator can set this through the timelock for a market, so holders judge it ([Security Considerations](#security-considerations)).
The justification window also favours the operator: nobody can slash before `justification_period` after the report; the operator has the XMR from the moment the spend confirms.

### The loss waterfall: when a holder of zXMR is made whole

zXMR is a claim on one piconero of the market's vaults. While every operator meets its deadlines, a holder who redeems receives exactly the XMR.
When a vault fails, the loss is absorbed in this order:

1. **The failing vault's collateral** `C`, after the reporter's reward in a theft.
   The rate is `L_C / L_O` collateral units per piconero of obligation, capped for non-theft liquidations at `cap`.
2. **The failing vault's share of the first-loss stake**: `draw = min(short, ⌊S·O/(O_others+O)⌋)`, in the stake token, valued at the feeds' prices at the liquidation.
   Only a shortfall of collateral value against the value of the obligations draws; the draw is exactly the shortfall, up to the share.
3. **The holders of the market's zXMR**, pro rata with what they have not redeemed.
   Because the market's zXMR is fungible and every vault is redeemable against, a holder who redeems from a healthy vault first is paid at par in XMR; whoever is left holding zXMR when only the failed vault's reserve remains receives its rate.
   The stake's share of one vault cannot be drawn by the claims of another.

Nothing else absorbs a loss. In particular nothing pays for: another vault's collateral, the curator's personal assets, a protocol fund.

**A holder is made whole** (paid, at the prices at liquidation, the XMR value of its zXMR) if and only if, for the failing vault:

```text
(C - reward) · (1/p) + stake_drawn · (1/p_s) ≥ O / 10^12 XMR-equivalent
i.e.   C' + ⌊S·O/(O_others + O)⌋ · p / p_s  ≥  value(O, p)     (all in collateral units; C' = C - reward)
```

(and for a capped liquidation, up to the cap). Written in words: the vault's collateral after the reward, plus its share of the stake converted at the two feeds, covers the value of everything the vault owes at the liquidation price.
That is the holder's claim **in value**, paid **in collateral and stake tokens, not in XMR**, at the price at liquidation. Price movement of those tokens afterwards is the holder's.

The conditions under which this holds are the [Assumptions](#assumptions): the attestation is sound and no reorganisation exceeds `min_confirmations`; the feed is right and fresh;
the collateral did not gap by more than the margin between the secure ratio and the value of the obligations (plus the stake's share) during the interval before the vault was liquidated;
someone enforced in time; the claims were made at the frozen rate (claims paid before a deferred stake draw get none of it); and the curator's stake was set at a level the market's largest vault does not exceed.
It does **not** hold for: a failed attestation, a reorganisation deeper than the wait, a corrupt or dead feed (no draw is made on a stale price and a dead feed blocks liquidations until the curator replaces it),
a collapse of a collateral token faster than liquidation, or the correlated failure of several vaults, which draw one after another on a single pool: each draws up to its share of what is left, so the later ones find less.

### Worked example (illustrative)

Take a collateral token priced at `p = 100` units per XMR (the unit is arbitrary), a secure ratio of 150%, a liquidation ratio of 120%, `penalty_bps = 1,000`, `reporter_reward_bps = 500`, `min_stake_bps = 1,000`,
a vault with terms `bond_bps = 1,000`, `operator_fee_bps = 50`, and a market with `curator_fee_bps = 20`. The curator's stake is in the same token at the same price.

- **Deposit of 10 XMR.** `worth = 1,000`; `bond = 100`; `fee = ⌊1,000·50/10^4⌋ = 5`; `curator_fee = ⌊1,000·20/10^4⌋ = 2`.
  The vault needs `required = ⌈10^13·15,000·100/(10^12·10^4)⌉ = 1,500` collateral. The market needs a stake of `value(⌈10·10^12·1,000/10^4⌉, 100) = 100`.
  After the proof the depositor receives `100 - 5 - 2 = 93`; at the mint the operator receives 5 and the curator 2. The depositor's net cost of the deposit is 7 units, or 0.7% of its value.
- **Theft of the 10 XMR.** The operator forfeits 1,500. The reporter receives `⌊1,500·500/10^4⌋ = 75`; the pool is 1,425, or 142.5 per XMR against a value of 100: holders are made whole with a margin of 42.5%.
  The operator's net, with an independent reporter, is `1,000 - 1,500 = -500`; with a colluding reporter it is `1,000 - 1,425 = -425`.
- **Collateral weakens.** XMR rises to 140 units. The vault needs `1.2 · 10 · 140 = 1,680 > 1,500`, so it is below its liquidation ratio: it is flagged, and an hour later liquidated if a price set since still shows the breach.
  `owed = 1,400 ≤ C = 1,500`: no stake is drawn. The rate is `min(1,500/10 = 150, cap = pen(140, 1,000) = 154) = 150` units per XMR: holders receive 1,500, 107% of the value; the operator receives nothing and keeps the XMR.
- **The price runs away before the liquidation.** XMR is 170 at the liquidation: `owed = 1,700`, `short = 200`, and the vault's share of a stake of 100 held against this vault alone is 100: `draw = 100`.
  Holders receive `1,500 + 100 = 1,600` for obligations worth 1,700: 94.1%. The loss of 100 is borne by holders in proportion to their unredeemed zXMR.

### Costs, in orders of magnitude

LEZ charges execution (RISC Zero cycles) and bytes. A Monero payment proof costs about 2.7M cycles and a key image proof about 3.1M against a per-transaction cap of 10M, so a justification with several outputs does not fit one transaction (hence the multi-message form),
and the proof checks can be made in a privacy-preserving transaction's proof for about a third of the public cost. At the fee floor, a public `RequestDeposit` is of the order of 4M fee units, a `ProveDeposit` 27M and a `RegisterDepositKeyImage` 27M; relaying a header costs 18M fee units.
These are measurements from the prototype on a local sequencer (`docs/gas.md`, `program/README.md`) and are not part of the protocol.

## Parameters

Each market's rules are one `MarketParams` value. They are set by the curator at `OpenMarket` and replaced as a whole by `SetParams` through the timelock
(a change must be executed within one more timelock, and is validated again at execution), except that `min_stake_bps` may also be raised at once with `RaiseMinStake` and `max_per_operator` lowered at once with `LowerMaxPerOperator`.
A vault that is winding down is governed by the copy taken when it started.
The defaults are `MarketParams::with_defaults(1000)` of the reference implementation, the mainnet column of [docs/timing.md](timing.md): a starting point, not enforced. Times are given in hours (multiply by 3,600,000 for LEZ milliseconds). Test networks use that page's other columns (README).
"Range" is what `validate` and `validate_for` accept; no other bound is imposed.

| Parameter | Meaning | Unit | Default | Allowed range | Set by | Changed by |
| --- | --- | --- | --- | --- | --- | --- |
| `min_confirmations` | Monero confirmations a transaction needs before it is accepted as evidence | blocks | 60 | `< max_fork_depth` of the attestation | curator at open | `SetParams` (timelock) |
| `penalty_bps` | premium over the XMR value paid to a user when an operator defaults | bps | 1,000 (10%) | 0 to 1,000,000 | curator | `SetParams` |
| `removal_penalty_bps` | extra premium on top of `penalty_bps` in a capped liquidation of a vault past its exit deadline | bps | 500 (5%) | 0 to 1,000,000 | curator | `SetParams` |
| `reporter_reward_bps` | share of a slashed vault's collateral paid to the reporter | bps | 500 (5%) | 0 to 10,000 | curator | `SetParams` |
| `curator_fee_bps` | the curator's fee on each deposit, a share of its value, kept from the depositor's bond | bps | 0 | `≤ max_bond_bps` | curator | `SetParams` |
| `min_stake_bps` | first-loss stake required per unit of supply, at the stake token's price; below it no deposits | bps | 1,000 (10%) | 0 to 1,000,000 | curator | raise: `RaiseMinStake` (at once); lower: `SetParams` |
| `max_bond_bps` | the highest bond an operator may ask of depositors | bps | 1,000 (10%) | 0 to 1,000,000; `≥ curator_fee_bps` | curator | `SetParams` |
| `handover_bond_bps` | handover bond as a share of the collateral backing the amount | bps | 100 (1%) | 0 to 1,000,000 | curator | `SetParams` |
| `deposit_period` | time a user has to pay a deposit | time | 24 h | `≤ 2^48`; see evidence bound | curator | `SetParams` |
| `payment_grace` | extra time after a deposit's or handover's payment deadline before anyone may cancel, for the payment to confirm. MUST be at least the evidence delay | time | 120 h | `≤ 2^48`; evidence bound; `≥ (min_confirmations + 1)·block_time + max_chain_lag` | curator | `SetParams` |
| `key_image_period` | time an operator has to register a deposit's or handover's key image | time | 48 h | `≤ 2^48` | curator | `SetParams` |
| `redemption_period` | time an operator has to pay a redemption | time | 120 h | `≤ 2^48`; evidence bound; `≥ (min_confirmations + 1)·block_time + max_chain_lag` | curator | `SetParams` |
| `justification_period` | time an operator has to justify a reported spend | time | 48 h | `≤ 2^48`; evidence bound | curator | `SetParams` |
| `handover_period` | time an old vault has to pay an accepted handover | time | 48 h | `≤ 2^48`; evidence bound | curator | `SetParams` |
| `removal_notice` | time a leaving or removed operator has to wind down before anyone may liquidate | time | 336 h | `≤ 2^48`; evidence bound; `≥ redemption_period + justification_period` | curator | `SetParams` |
| `max_price_age` | the oldest (and furthest-ahead) price accepted | time | 1 h | `≤ 2^48` | curator | `SetParams` |
| `max_chain_lag` | how far the attestation's tip may trail LEZ time before the chain counts as behind (see the [chain-lag rule](#the-chain-lag-rule)). MUST exceed normal timestamp lag, and on a fraud-proof attestation its challenge window plus 2 blocks | time | 52 h | `≤ 2^48`; `≥ challenge_window + 2·block_time` on `FraudProof` | curator | `SetParams` |
| `liquidation_delay` | time between flagging an under-collateralised vault and liquidating it (the window is this to twice this); zero liquidates at once without a flag | time | 1 h | `≤ 2^48` | curator | `SetParams` |
| `redemptions_per_period` | redemptions a vault must pay per `redemption_period`; beyond that they queue, each due `⌊redemption_period / redemptions_per_period⌋` after the previous | count | 2,500 | `≥ 1` | curator | `SetParams` |
| `timelock` ("Market timelock" in the form) | delay before a curator's change takes effect; a due change does not expire. MUST be at least a redemption and its justification | time | 240 h (the program's default; zxmr_module's market wizard starts from the network's own values for it and other fields: see the README's table) | `≤ 2^48`; `≥ redemption_period + justification_period` | curator | `SetParams` |
| `max_spend_fee` | the highest Monero fee a justified spend of reserve outputs may pay | piconero | 10^10 (0.01 XMR) | any `u64` | curator | `SetParams` |
| `min_amount` | the smallest deposit, redemption or handover (a redemption or handover of everything that is left is exempt) | piconero | 10^9 (0.001 XMR) | `≥ 1` | curator | `SetParams` |
| `max_per_operator` ("Most one operator may back") | the most any one operator's vault may owe in the market, handovers it accepted included. Required: the market declares a cap per operator | piconero | 10^15 (1,000 XMR) | `≥ min_amount` | curator | `SetParams` (timelock); lower: `LowerMaxPerOperator` (at once) |

**Evidence bound.** With `longest = max(deposit_period + payment_grace, redemption_period, justification_period, handover_period, removal_notice)`
and the attestation's `retention` and the Monero block time `T` (120 s): `longest + 1440·T ≤ retention·T`. With the attestation's default retention (21,600 blocks, about 30 days) `longest` MUST be at most 20,160 blocks (28 days).
`key_image_period` is not part of the bound.

**Per collateral token** (`CollateralSpec`, set at listing, never changed; relist and retire instead):

| Parameter | Meaning | Unit | Default | Allowed range | Set by | Changed by |
| --- | --- | --- | --- | --- | --- | --- |
| `secure_ratio_bps` | collateral value over obligations a vault needs to take a deposit, accept a handover or withdraw | bps | none | `liquidation_ratio_bps` to 1,000,000 | curator | relist (`ListCollateral`) |
| `liquidation_ratio_bps` | below this anyone may liquidate | bps | none | 0 to `secure_ratio_bps` | curator | relist |
| `token`, `feed`, `feed_program` | the collateral and where its price is read from | | none | `token` distinct in the market | curator | `SetFeed` changes `feed`, `feed_program` (timelock) |
| `min_collateral` | the least collateral a vault registers with (and a waiting vault may withdraw down to) | token units | none | 0 to the token's supply | curator, at listing | `SetMinCollateral` (timelock) |

**Per market, vault or attestation choice:**

| Parameter | Meaning | Unit | Default | Allowed range | Set by | Changed by |
| --- | --- | --- | --- | --- | --- | --- |
| `stake` | first-loss stake | stake token units | none | any, including zero | curator at open; anyone adds | `AddStake`; `Unstake` (timelock); drawn by liquidations |
| `exposure_cap` | the most zXMR all markets on the attestation may have in circulation or in progress for this market to take a deposit | piconero | none (no cap) | any | curator at open | not changeable |
| `terms.bond_bps` | the bond depositors lock | bps | none | `≤ max_bond_bps` and `≥ operator_fee_bps + curator_fee_bps` | operator | `SetDepositTerms`; revalidated at each deposit |
| `terms.operator_fee_bps` | operator's fee | bps | none | `operator_fee_bps + curator_fee_bps ≤ bond_bps` | operator | `SetDepositTerms` |

**Protocol constants** (not changeable): `10^12` piconero per XMR; 10,000 bps per unit; `MAX_RATIO_BPS = 1,000,000`; `MAX_PERIOD = 2^48` time units; `MAX_COLLATERALS = 16`; `MAX_PENDING_CHANGES = 16`; `SETTLEMENT_DELAY_BLOCKS = 30`;
`EVIDENCE_MARGIN_BLOCKS = 1,440` (about two days); Monero block time 120 s; `MAX_CLOCK_SKEW = 120 s` and `MAX_PROVING_SKEW = 1 h` (defined by `monero-attestation-types`, which the program reuses); Q64.64 price (64 fractional bits); `XMR_ASSET_ID` as above.

## Security Considerations

For each attack: what it costs the attacker, and what bounds the loss.

1. **A lying attestation (forged chain, forged inclusion, forged stall).**
   *Cost:* under fraud proofs, the attacker's relayer stake and a window in which no honest watcher disputes; with an unchecked attestation, nothing.
   *Loss:* total for the market's holders and operators: unbacked zXMR, slashed honest operators, orphaned payments, deadlines held open or closed.
   *Bound:* a market is walled off from others (per-attestation records); `exposure_cap` limits the zXMR a failing attestation can put at risk to the cap; an operator's reserve signature names the attestation so it knows what judges it.
   The bridge cannot check the attestation's code (the image id is declared); clients MUST.
2. **A reorganisation deeper than `min_confirmations`.** *Cost:* a large share of Monero's hash power. *Loss:* a deposit's payment can be replaced by another spend of the same output, leaving zXMR unbacked.
   *Bound:* the attestation never follows a fork deeper than its fork bound and `min_confirmations` is below it; a curator that waits less exposes its own holders.
   A reorg that replaces a justified redemption payment is handled: the justification is undone (the paying block must be shown `Orphaned`), the redemption is owed again with a fresh `redemption_period`, and the new spend must be justified.
   Monero reorganised 18 blocks in September 2025; the default of 60 confirmations is 3.3 times that, and needs an attestation whose fork bound is above it (120 on mainnet, per [docs/timing.md](timing.md)).
3. **Operator theft.** *Cost:* all collateral (or `(1 - r)` of it with a colluding reporter), against the XMR taken. *Bound:* [Cost of theft](#cost-of-theft-to-the-operator): holders are made whole while `(1 - r)·C + stake share ≥ value of obligations`.
   Slashing needs a report, a justification window and an attestation that is not behind; the operator holds the XMR throughout.
4. **An operator that receives a deposit and stays silent, or does not pay a redemption.** *Cost:* the user is paid `1 + penalty_bps` of the value from collateral. *Bound:* the operator keeps the XMR, so a default is a premium sale; the cost is `penalty_bps` plus any price move.
   With a dead feed the last price is used, capped at the vault's collateral; if collateral is exhausted the vault is liquidated and holders share its rate.
5. **A user spends a deposit's XMR on Monero but the proof is cancelled before it is made.** The depositor MUST pay early enough that its payment is confirmed and proven before `deposit_period + payment_grace`; a payment made but unproven at cancellation is lost to the user (the bond goes to the operator and the XMR stays in the reserve).
   The chain-lag rule covers a stalled attestation, not a user's lateness.
6. **Capacity griefing.** A user who requests deposits and never pays holds vault capacity for up to 30 h per request. *Cost:* the bond (`bond_bps`, up to `max_bond_bps`) of the held value, paid to the operator, in proportion if part of it is paid in. *Bound:* `min_amount`, the bond; a zero bond (`bond_bps = 0`) makes it free and is the operator's choice.
   **An exposure cap can be used up by others.** Exposure counts every market on an attestation, and anyone may open one, with no collateral, bond or stake: its requests, or the same XMR paid into its own reserve again and again, count towards every other market's `exposure_cap`,
   which then take no deposits (`OverExposure`). Nothing already deposited is affected. *Cost:* LEZ and Monero fees. *Bound:* none; a market that must not be stopped this way sets no cap, or uses an attestation deployed for it.
7. **Redemption flooding.** Many small redemptions force defaults unless queued. *Bound:* `redemptions_per_period` and `min_amount`; redemptions beyond the rate queue, each due `redemption_period / redemptions_per_period` after the one before. The operator must pay at the configured rate.
8. **Price manipulation or a corrupt feed.** The program trusts the feed account the curator named (account and program). A feed that reports too low a price for collateral allows liquidation of healthy vaults (after a flag and a delay and a later price);
   too high a price blocks liquidation and permits deposits against collateral that is worth less. *Cost:* control of the feed. *Bound:* the staleness check, the `liquidation_delay` and the requirement of a price set after the flag, and the curator's `SetFeed` (timelocked).
   There is no sanity bound on a price change and `confidence_interval` is not read. A feed is not a protocol-level guarantee: holders trust the curator's choice of it.
9. **A curator.** A curator controls admissions, parameters and feeds and so can harm its holders, but only after the timelock, and not an exiting vault's rules. It cannot touch reserves or collateral.
   A curator that is also an operator and a large holder could raise `penalty_bps`, shorten periods and redeem to claim a vault: `Leave` freezes the rules for that vault and `SettleExit` pays holders at the price with no penalty, so an operator can always leave first;
   the curator cannot use the removal path to extract penalties, because `SettleExit` is available to the operator. `reporter_reward_bps = 10,000`, `penalty_bps` very large, or a feed under its control are all allowed by `validate`: a holder MUST read a market's rules.
10. **Front-running a liquidation or a settlement.** The operator may announce its settlement after its exit deadline until someone liquidates; the first caller wins. It does not know the price it will settle at, and anyone may settle at the first one that counts, but nothing pays them to: if holders and watchers are idle, the operator picks among later prices.
    The removal penalty is therefore paid only if a liquidator acts before the operator settles (Appendix A).
11. **Deposits into a failing market.** After a draw on the stake the market is typically below `min_stake_bps` and takes no deposits; liquidated vaults' zXMR remains in `supply` until redeemed, which delays the market's recovery. A new depositor into a market whose operators are failing is exposed to those operators only through the shared fungible token.
12. **Time.** `now` is supplied by the sender within a two-minute validity window. Every period in this document is hours or more; a sender can pick a slightly stale `now` (up to two minutes, or an hour for privately proven messages) and so enforces or defends a deadline that much early or late.
13. **State growth.** The state has a record for every request, challenge, output, counted key, spent key image and pending change, and no bound on their number: a depositor pays only a bond, a curator may propose unboundedly many changes (each expires, but is not pruned), and finished records are not removed.
    LEZ accounts are the storage; the bound is the LEZ fee. Pruning of finished requests is future work.
14. **LEZ censorship or downtime.** The stall guard covers a lagging attestation only. A sequencer that excludes an operator's justification or a watcher's report for a whole period defeats the corresponding deadline.
15. **Privacy.** A reserve's outputs, amounts and spends become public; deposit amounts are public.

## Future Work

Behaviour that is undecided or not implemented; none of it is specified here.

- **A real XMR price feed.** There is no XMR feed on LEZ. Needed: a composer that chains an XMR/USD feed with a token's USD feed into the XMR/token account zXMR reads; the `twap_oracle` as the collateral leg; a RedStone adaptor (RFP-020); a decision on a selector with a fallback;
  and agreement with the RFP-019/020 owners on the XMR asset id.
- **Use of `confidence_interval`.** The design note proposed refusing to liquidate when a non-zero band exceeds a market parameter; the bridge does not read the field.
- **A price sanity bound** and a bound on one feed update's change.
- **Operator revenue.** The operator earns only a fee on deposit and none on redemption or on holding. Whether that pays for collateral is an open question; the design asks whether redemptions need a fee, as in interBTC.
- **A liquidator incentive.** Nothing pays `FlagUndercollateralized`, `LiquidateUndercollateralized` or `LiquidateExited`; in practice the curator does them.
- **A deadline on `AnnounceSettlement`** (or a penalty that survives an operator settling after its deadline): see Appendix A.
- **Changing a market's attestation.** There is no `SetAttestation`. A safe switch would need: the timelock; every deposit, output, justification and report keeping the attestation it started under;
  the new attestation's checkpoint proven to sit on the old one's main chain; and a way to rescue items whose evidence the new attestation cannot place. Items do not record their attestation today. Markets move by being replaced.
- **On-chain check of the attestation's image id.** The bridge records the declared image id; LEZ v0.4.1's program loader has no assertion the bridge could send to check `image_id` and immutability.
- **Shared vaults.** A vault run by several operators behind a t-of-N Monero multisig reserve, with pooled collateral and shares (design note `docs/shared-vaults.md`). Theft would take t colluders. Waits for Monero's FCMP++ multisig; the program would record members, shares and a threshold,
  and membership changes would be handovers.
- **FCMP++.** The key image proof and the spend visibility rest on today's ring signatures and key images and will need rechecking against Monero's coming proof system.
- **Private two-phase messages.** A message that reads the attestation carries its root, which changes every header, so a privately proven single-phase message goes stale before it settles. The two-phase form (prove privately into a fact record, consume publicly) or a monotone attestation read is not built.
- **Collateral baskets** per vault, a combined valuation and a liquidation order; one token per vault today.
- **A wrapper token** that merges several markets' zXMR for exchanges, at the cost of sharing risk again.
- **Recording each item's attestation**, so that a deposit or justification carries the attestation it started under (a prerequisite of switching attestations).
- **Pruning of finished records** (requests, challenges, counted keys); and bounding the number of pending changes.
- **Relayer links:** which relayers serve a curator's or an operator's markets, a link both sides make. Belongs to the attestation module, not to the bridge.
- **Cross-zone verification** of Monero headers (a header zone or validity proofs): would be another attestation program a curator names, and would not change the bridge.

## Appendix A: Divergences from the Design Documents

Where the design documents and the code disagree, this specification follows the code. File and line are of the revision that carries this file.

| # | Design document | Code | Effect |
| --- | --- | --- | --- |
| A1 | `docs/curated-markets.md` (When the deadline passes): a removal penalty is for operators that let their deadline pass | `crates/zxmr-core/src/liquidation.rs` (`announce_settlement`): no deadline check. It requires an exiting vault that owes something, and its operator | An operator may announce its settlement, and so avoid the removal penalty, after its deadline, until someone calls `liquidate_exited`. The removal penalty is paid only if a liquidator is first |
| A2 | `crates/zxmr-core/src/params.rs:28`: the comment on `removal_penalty_bps` says "paid by a removed vault liquidated at its removal deadline" | `crates/zxmr-core/src/liquidation.rs:247` (`liquidate_exited`) applies `penalty_bps + removal_penalty_bps` to **any** exiting vault, leaving or removed | A leaving operator that misses its deadline pays the removal penalty too (this specification, as `README.md` and `docs/curated-markets.md`, say so) |
| A3 | `docs/oracle-feeds.md:168`: "zXMR may refuse to liquidate when a non-zero [confidence interval] exceeds a market parameter" | `crates/zxmr-core/src/state.rs:713-720` (`feed_price`) reads `price` and `timestamp` only; no market parameter bounds the band | `confidence_interval` is ignored |
| A4 | `README.md:23` and `docs/curated-markets.md:16`: "The protocol has no admin" | `program/methods/guest/src/bin/zxmr.rs:60` (`Initialize`) records an `admin` in the root and requires its signature once | The admin only names the token programs at start; no operation checks it afterwards |
| A5 | `docs/curated-markets.md:490` (Closing): "no zXMR issued, no deposits, redemptions or handovers in progress" | `crates/zxmr-core/src/vault.rs:231-233` (`close_vault`): checks `committed() == 0 && handing_over == 0`. A handover **requested** but not yet accepted sets nothing aside and does not block closing | A vault can close with a requested handover open; the bond is returned to the old operator when anyone cancels it |
| A6 | `docs/oracle-feeds.md` (The checks at every read): "no older than the market's `max_price_age`" | `crates/zxmr-core/src/state.rs` (`price_within`) compares the timestamp with the sender's `now`, not the block's | A price can be as stale as `max_price_age` plus the distance the sender's `now` trails the block: the clock skew (120 s) for `Execute`, up to the proving skew (1 hour) for `ExecuteChecked` |

## Appendix B: Message Index

The 46 instructions of `zxmr_core::Instruction`, with their sender and where they are specified. "Operator" means the operator of the vault named; "anyone" includes the party that benefits.

| Message | Sender | Section |
| --- | --- | --- |
| `OpenMarket` | anyone (becomes the curator) | Market messages |
| `Propose` | curator | Market messages |
| `CancelChange` | curator | Market messages |
| `Execute` | anyone | Market messages |
| `RaiseMinStake` | curator | Market messages |
| `LowerMaxPerOperator` | curator | Market messages |
| `AddStake` | anyone | Market messages |
| `RetireCollateral` | curator | Market messages |
| `RemoveOperator` | curator | Market messages |
| `RegisterVault` | operator (approved or not) | Registration and terms |
| `SetDepositTerms` | operator | Registration and terms |
| `AddCollateral` | operator | Registration and terms |
| `WithdrawCollateral` | operator | Registration and terms |
| `SetAcceptingDeposits` | operator | Registration and terms |
| `Leave` | operator | Exit and closing |
| `CloseVault` | operator | Exit and closing |
| `ReleaseOutput` | operator | Surplus outputs |
| `RegisterSurplusOutput` | operator | Surplus outputs |
| `RequestDeposit` | depositor | Deposit |
| `ProveDeposit` | anyone | Deposit |
| `RegisterDepositKeyImage` | anyone (the operator makes the proof) | Deposit |
| `ClaimDepositDefault` | anyone | Deposit |
| `CancelDeposit` | anyone | Deposit |
| `RequestRedemption` | holder | Redemption |
| `ClaimRedemptionDefault` | anyone | Redemption |
| `JustifySpend` | operator | Spends, Justifications and Theft |
| `OpenJustification` | operator | Spends, Justifications and Theft |
| `ClaimSpendOutput` | operator | Spends, Justifications and Theft |
| `RegisterChangeKeyImage` | anyone (the operator makes the proof) | Spends, Justifications and Theft |
| `SettleJustification` | operator | Spends, Justifications and Theft |
| `CancelJustification` | operator | Spends, Justifications and Theft |
| `ReportSpend` | anyone (the reporter) | Spends, Justifications and Theft |
| `Slash` | anyone | Spends, Justifications and Theft |
| `RequestHandover` | operator | Handover |
| `AcceptHandover` | operator of the accepting vault | Handover |
| `CancelHandover` | see the table | Handover |
| `RegisterHandoverKeyImage` | anyone (the accepting operator makes the proof) | Handover |
| `SlashHandover` | anyone | Handover |
| `DrawStake` | anyone | Liquidation |
| `FlagUndercollateralized` | anyone | Liquidation |
| `LiquidateUndercollateralized` | anyone | Liquidation |
| `LiquidateExited` | anyone | Liquidation |
| `AnnounceSettlement` | operator | Exit and closing |
| `SettleExit` | anyone, once announced | Exit and closing |
| `RedeemLiquidated` | any holder | Liquidation |
| `SweepLiquidated` | anyone | Liquidation |

Program messages (7): `Initialize`, `Execute`, `CreateToken`, `Apply`, `ProveChecks`, `ExecuteChecked`, `Resume` ([The LEZ binding](#the-lez-binding)), and the replies of price feeds.
Price-feed program messages (3, testnet only): `Create`, `Init`, `Post`; it answers the standard `ReadPrice`.

State machines specified (10, each in a diagram and in [State Machines](#state-machines)): the change, the vault, the flag, the liquidation, the deposit, the redemption, the handover, the challenge, the registered output and the justification in progress.

## Copyright

Copyright and related rights waived via [CC0](https://creativecommons.org/publicdomain/zero/1.0/)

### References

- Logos Improvement Proposals (LIPs) index: [https://lip.logos.co/](https://lip.logos.co/)
- [RFC 2119: Key words for use in RFCs](https://www.ietf.org/rfc/rfc2119.txt)
- Attestation Specification: `logos-monero-attestation/docs/spec.md` (the state attestation program, its config, stall history, fraud proofs and relaying) and its `docs/fraud-proofs.md`
- zXMR design documents: `README.md`, `docs/curated-markets.md`, `docs/oracle-feeds.md`, `docs/shared-vaults.md`, `docs/gas.md`, `program/README.md`
- `docs/xmr-sale.md`: a separate product (a token sale for XMR on the same attestation, `logos-xmr-fundraise`); not part of this protocol
- XCLAIM: Trustless, Interoperable, Cryptocurrency-Backed Assets; interBTC replace protocol: [https://spec.interlay.io/spec/replace.html](https://spec.interlay.io/spec/replace.html)
- Morpho Vaults V2 roles (the curator's timelock): [https://docs.morpho.org/curate/concepts/roles/](https://docs.morpho.org/curate/concepts/roles/)
- RFP-019 (On-Chain TWAP Oracle and the price account standard) and RFP-020 (RedStone adaptor): [https://github.com/logos-co/rfp](https://github.com/logos-co/rfp)
- Monero reorganisation of 18 blocks, September 2025: [https://github.com/monero-project/monero/issues/10064](https://github.com/monero-project/monero/issues/10064)
- Monero payment proofs (`OutProofV2`, `InProofV2`), message signatures (`sign_message` version 2) and signed key images (`export_key_images`): the formats of `monero-evidence`, in `logos-monero-attestation/crates/monero-evidence`
