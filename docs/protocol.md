# The protocol, in pictures

This is the overview of how zXMR works: who takes part, which programs run on
LEZ (the Logos Execution Zone), and where each flow and each parameter is
explained. It describes what the code does. [spec.md](spec.md) is the full
specification, with every check and error; these pages are the short version
with diagrams.

zXMR brings Monero (XMR) to LEZ. A **curator** opens a **market**. In it,
**operators** hold real XMR in ordinary Monero wallets and post collateral on
LEZ. A **user** sends XMR to an operator's wallet and receives that market's
zXMR token on LEZ. Burning zXMR gets the XMR back. LEZ cannot control the
Monero side, so it makes cheating **provable** (by proofs about Monero
transactions) and **costly** (the operator loses collateral).

## The pages

| Page | What it shows |
|---|---|
| This page | Actors, programs, how they relate, shared rules |
| [Markets and operators](flows/markets.md) | Opening a market, approving an operator, the timelock, vault states |
| [Deposit](flows/deposit.md) | XMR in, zXMR out |
| [Redemption](flows/redemption.md) | zXMR in, XMR out, and what happens when the operator does not pay |
| [Spends of reserve outputs](flows/spends.md) | Justifications, reports, theft and slashing |
| [Liquidation](flows/liquidation.md) | Under-collateralised vaults, the liquidation delay, settlement, how holders are paid |
| [Handover, leaving and removal](flows/handover-and-exit.md) | Moving obligations between vaults, winding a vault down |
| [Headers and disputes](flows/headers-and-disputes.md) | How LEZ learns what Monero's chain looks like, and how a false header is caught |
| [Price feeds](flows/price-feeds.md) | Creating, posting and aging of prices |
| [Funds](funds.md) | Where value sits and what moves it, with pie charts |
| [Market parameters](market-parameters.md) | The 22 numbers a curator sets when it opens a market, one section each |

## Words used on these pages

| Word | Meaning |
|---|---|
| **zXMR** | A market's token on LEZ. One zXMR is a claim on one XMR held by one of that market's vaults. Each market has its own. |
| **Vault** | One operator's position in one market, recorded on LEZ: its collateral, its reserve's address, and what it owes. |
| **Reserve** | The Monero side of a vault: an ordinary Monero wallet the operator controls, holding the deposited XMR. |
| **Collateral** | LEZ tokens the operator locks in the market's escrow (a program-held account). It pays users if the operator fails them. |
| **Obligations** | Everything a vault's collateral backs: zXMR issued, deposits in progress, redemptions not yet paid. |
| **Bond** | A small amount a depositor locks while a deposit request is open, so nobody can reserve capacity for free. |
| **First-loss stake** | Collateral the curator locks in the market. It pays holders when a liquidated vault's collateral falls short. |
| **Output** | A piece of XMR in a Monero transaction. The reserve holds a set of outputs. |
| **Key image** | A fingerprint Monero publishes when an output is spent. The operator registers the key image of every output in its reserve, so any spend of it can be seen and proven on LEZ. |
| **Payment proof** | A proof, made by whoever sent a Monero payment, that a given output pays a given address, and for which purpose. Each proof commits to a purpose (a deposit, a spend), so it cannot be reused for another. |
| **Inclusion proof** | A proof that a Monero transaction is in a block. The block must be in the main chain of the market's attestation, with enough confirmations. |
| **Attestation** | The LEZ program that tells the bridge what Monero's chain looks like (see below). |
| **Basis points (bps)** | Hundredths of a percent. 100 bps is 1%, 10,000 bps is 100%. |

## Who takes part

| Actor | What it does | What it puts at risk | Is it a fixed role? |
|---|---|---|---|
| **User** (depositor, redeemer, holder) | Sends XMR to a vault to mint zXMR. Burns zXMR to get XMR. Claims payouts when an operator fails. | A bond while a deposit is open. The backing of its zXMR. | Anyone. |
| **Operator** | Opens a vault. Locks collateral. Holds the reserve wallet. Registers key images, pays redemptions, justifies every spend. May hand obligations over, leave and close. | Its collateral. The XMR in the reserve is in its own custody. | Anyone may register a vault. It takes deposits once the curator approves it. |
| **Curator** | Opens a market. Approves operators and sets their caps. Chooses collateral tokens and price feeds. Sets the market's parameters and fee. Locks the first-loss stake. May remove an operator. | The first-loss stake. | Anyone may open a market. |
| **Relayer** | Copies Monero block headers to the attestation, as claims, on a stake. | Its stake, if it claims a false header. | Anyone who stakes. |
| **Oracle poster** | Writes the XMR price into a feed account. | Nothing in the bridge: the bridge pays it nothing and holds it to nothing. Holders trust the curator's choice of feed. | Whoever runs the feed the curator named. |
| **Watcher and challenger** | Checks each pending header against a real Monero node. A person then starts a dispute on a false one, with a bond. | The challenger's bond, if the header was in fact true. | Anyone. Detection is automatic, challenging is a person's decision. |
| **Reporter** | Reports a Monero spend of a registered output. After a missed deadline, calls the instruction that slashes or liquidates. Receives the reporter reward on a slash. | LEZ fees. | Anyone. |

One account can play several roles. The permissionless steps (cancelling,
claiming a default, liquidating, executing a timelocked change, sweeping) can
be done by anyone, so nobody has to trust one party to do them. There is no
protocol administrator and no protocol treasury. The account that
initialises the bridge names the token programs once and has no other power
([spec.md, Appendix A](spec.md#appendix-a-divergences-from-the-design-documents)).

## The programs

| Program | What it holds | Written in |
|---|---|---|
| **Bridge** (`zxmr`) | Markets, vaults, deposits, redemptions, handovers, reports. It decides every payout. | [`crates/zxmr-core`](../crates/zxmr-core/src) runs inside the LEZ program in [`program/`](../program/README.md). |
| **Attestation** | A light client of Monero's chain: the tip, headers, and for the fraud-proof mode, relayer stakes, claims and disputes. A market names one attestation when it opens, for good. | [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation), deployed by zXMR. |
| **Feed** | Price accounts: the price of XMR in one collateral token. A market names a feed (an account and the program that owns it) for each collateral token. | The manual testnet feed is in [`program/`](../program/README.md). Other oracle programs write the same account format. |
| **Token programs** | zXMR tokens, collateral tokens, users' holdings, and LEZ's native token. | LEZ's token program and ATA (associated token account) program, and the native token program. The bridge only asks them to move tokens. |

```mermaid
flowchart LR
    subgraph people["People"]
        U["User<br/>deposits, redeems, holds zXMR"]
        O["Operator<br/>vault, collateral, reserve wallet"]
        C["Curator<br/>opens and runs a market"]
        RP["Reporter<br/>reports spends, slashes, liquidates"]
        R["Relayer<br/>copies Monero headers"]
        W["Watcher and challenger<br/>checks headers, disputes false ones"]
        P["Oracle poster<br/>posts XMR prices"]
    end
    subgraph lez["LEZ"]
        B["Bridge program<br/>markets, vaults, deposits, redemptions"]
        A["Attestation program<br/>Monero headers, stakes, disputes"]
        F["Feed program<br/>price accounts"]
        T["Token programs<br/>zXMR, collateral, native LEZ"]
    end
    X["Monero chain<br/>and the operators' reserve wallets"]

    U -->|"requests, proofs, claims"| B
    O -->|"registers vaults, key images, justifications"| B
    C -->|"opens market, proposes changes"| B
    RP -->|"reports, slash, liquidate, sweep"| B
    B -->|"mint, burn, lock, pay"| T
    B -->|"reads final headers"| A
    B -->|"reads prices"| F
    R -->|"claims and finalizes headers"| A
    W -->|"challenges false claims"| A
    P -->|"posts prices"| F
    U -->|"pays XMR to a reserve"| X
    O -->|"pays XMR to redeemers"| X
    X -->|"block headers, seen by relayers and watchers"| R
    X -->|"block headers, seen by relayers and watchers"| W
```

## One transaction, in detail

LEZ programs read only their own state. So a bridge transaction carries the
records it uses, and the programs check them against each other in the same
transaction. This is why the bridge can rely on two other programs it cannot
read directly:

```mermaid
sequenceDiagram
    autonumber
    actor S as Sender
    participant B as Bridge
    participant Rec as Bridge records
    participant A as Attestation
    participant F as Feed
    participant T as Token programs
    S->>B: Execute with the instruction, the records it uses, the attestation records, the feed copy
    Note over B: Runs the instruction on a copy of the records
    B->>A: Expect the attestation records it read
    A-->>B: Fails the whole transaction if any record differs
    B->>F: Expect the feed bytes it read
    F-->>B: Fails the whole transaction if they differ
    B->>Rec: Apply each changed record
    B->>T: Effects, in order (mint, burn, lock, pay)
```

The attestation and the feed that count are the ones **named in the stored
market**, never ones named by the message. Details:
[program/README.md](../program/README.md#how-the-bridge-reads-an-attestation).

## What makes the protocol secure, in one place

Each page lists the conditions for its component under "What makes it secure".
In short, zXMR does not ask anyone to be honest. It asks that, for each thing
that can go wrong, **at least one** honest party notices and acts in time:

* a false Monero header is corrected by an honest watcher or relayer within the
  challenge window ([headers and disputes](flows/headers-and-disputes.md#what-makes-it-secure));
* a theft is reported by anyone ([spends](flows/spends.md#what-makes-it-secure));
* an under-collateralised vault is flagged and liquidated by anyone
  ([liquidation](flows/liquidation.md#what-makes-it-secure));
* a feed that has stopped is replaced by the curator
  ([price feeds](flows/price-feeds.md#what-makes-it-secure)).

Bonds, stakes and rewards make failing costly and pay whoever corrects, but the
security comes from the correction being open to anyone.

## Rules shared by every flow

### Deadlines run on LEZ time, and some wait for Monero

Time on LEZ is the sender's stated time, which the network accepts only within
two minutes of its own. Deadlines are measured in this time.

Some deadlines depend on proof about Monero. If relayers fall behind, a user
could miss a deadline with its payment already on Monero. The **chain-lag
rule** prevents that. These deadlines apply only if the market's
attestation is up to date:

* cancelling an unpaid deposit (deadline plus `payment_grace`);
* claiming a deposit default or a redemption default on an active vault;
* slashing for an unjustified spend or for an unregistered handover;
* cancelling an accepted handover (deadline plus `payment_grace`);
* liquidating a vault whose exit deadline passed.

"Up to date" means the attestation's tip is not more than `max_chain_lag`
behind LEZ time. After a stall, each such deadline is pushed back to
`payment_grace` after the attestation caught up.
See [`max_chain_lag`](market-parameters.md#max_chain_lag) and
[`payment_grace`](market-parameters.md#payment_grace).

### A market's rules, and a vault's frozen copy

A market's parameters change only through a curator's change that waits for
the market timelock ([markets](flows/markets.md#changes-and-the-market-timelock)).
A vault that has started to wind down (the operator left, or the curator
removed it) keeps a **copy** of the rules from that moment. Later changes do
not reach it.

### What reads Monero, and how deep

Every proof about a Monero transaction (a deposit, a spend, a report) needs
the transaction's block to be in the main chain of the market's attestation
and buried under at least `min_confirmations` blocks.
See [`min_confirmations`](market-parameters.md#min_confirmations).
The attestation shows only **final** headers
([headers](flows/headers-and-disputes.md)). A deposit therefore waits for
the confirmations and for the header's challenge window.

### Rounding

Bonds and collateral requirements round up. Payouts and fees round down, so
the program never pays out more than it holds. [spec.md](spec.md#value-flows)
lists each.

## Automation and hot wallets

An operator's node has duties that need its Monero wallet: registering key
images (needs the spend key, but spends nothing), and paying redemptions and
handovers (which spends). The app can let the node do them without a person
confirming each one. The wallet's owner grants the module **automation** on
that one wallet, in the Monero wallet app. The grant lasts 90 days by default
(or has no end date, if the person chooses), and the owner can revoke it. This
is the testnet design today.

While a wallet is open for automation it is a **hot wallet**: its keys are
loaded and usable without a person. The app marks it as hot and at risk. Only
the operator's reserve wallet needs this. Curators, relayers and depositors do
not need an automated Monero wallet, and a user's own wallet actions go through
a person's confirmation. The details are in
[the module's README](../module/README.md#automation-the-duties-without-the-password-testnet).

### What makes it secure

* **Automation is granted, scoped and temporary.** The owner grants it to a
  named module on one wallet, with an expiry, and can revoke it. This needs the
  owner to keep the grant narrow and to renew it deliberately.
* **The node is trusted with what it holds.** Whoever compromises the node while
  the wallet is open can spend the reserve. The operator's collateral does not
  protect the operator from that, and a theft is punished only on the operator's
  side. So an operator should keep only the reserve in a hot wallet, on a node
  it controls.

## Where to go next

* To follow money: [Funds](funds.md).
* To understand a number on the "Open a market" page:
  [Market parameters](market-parameters.md).
* For every message and its checks: [spec.md](spec.md).
