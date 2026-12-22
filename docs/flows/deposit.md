# Deposit: XMR in, zXMR out

Back to the [overview](../protocol.md).

A deposit turns XMR into a market's zXMR. The user sends real XMR to an
operator's reserve, proves it to LEZ, and the program mints zXMR. The
program, not the operator, mints.

## Why it takes four steps

* The user must know the vault can back the XMR **before** sending it. So the
  first step holds capacity on the vault. Otherwise the XMR could land in a
  vault whose collateral is used up, and nothing could be minted for it.
* Holding capacity must cost something, or anyone could hold a vault's whole
  capacity and never pay. The user therefore locks a **bond**.
* The XMR is in the reserve as soon as it confirms, but the bridge cannot yet
  see it being spent. Only the operator can produce the key image of the
  output. So minting waits for the operator to register it. If the operator
  stays silent, the user is paid from the operator's collateral.

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant B as Bridge
    participant X as Monero chain
    participant R as Relayer
    participant A as Attestation
    actor O as Operator
    actor C as Curator
    U->>B: RequestDeposit with vault, amount, the terms and curator fee it saw
    Note over B: Checks cap, secure ratio at a fresh price,<br/>the market stake, the exposure cap.<br/>Locks the bond. Capacity is held.
    U->>X: Pay the reserve address, keep the transaction key
    X-->>R: The block with the payment, and later blocks
    R->>A: Claim the headers
    Note over A: Pending through the challenge window,<br/>then final. Confirmations count from final headers.
    U->>B: ProveDeposit with the transaction, inclusion proof, payment proof
    B->>A: Reads the block and its confirmations
    Note over B: The output pays the reserve, opens its commitment,<br/>was never counted, and the proof is for this deposit
    B-->>U: Bond back, less the operator fee and the curator fee
    O->>B: RegisterDepositKeyImage with the key image and its proof
    B-->>U: zXMR minted
    B-->>O: Operator fee
    B-->>C: Curator fee
```

## The steps

### 1. `RequestDeposit`

The user names a vault, an amount and, as it saw them, the vault's **terms**
(bond and operator fee) and the market's curator fee. If either changed since,
the request is refused. So a change at the last moment cannot raise a fee.

The program checks that:

* the vault is active, open to deposits, and not winding down;
* the operator is approved, and the vault's total (owed plus requested) stays
  within the market's cap per operator,
  [`max_per_operator`](../market-parameters.md#max_per_operator);
* the amount is at least [`min_amount`](../market-parameters.md#min_amount);
* at a fresh price (no older than
  [`max_price_age`](../market-parameters.md#max_price_age)), the vault's
  collateral covers everything it owes plus this amount at the collateral's
  secure ratio;
* the market's first-loss stake covers its supply plus this amount at
  [`min_stake_bps`](../market-parameters.md#min_stake_bps);
* the zXMR backed by this attestation, over all markets, stays under the
  market's exposure cap, if one was set when it opened. The program still has
  this optional cap, but the market wizard no longer sets it, so it is unused.
  A limit at the attestation level, tied to its security, is planned.

Then it locks the **bond**: the vault's bond share of the deposit's value, in
the vault's collateral token. It also records the deadline: the user has
[`deposit_period`](../market-parameters.md#deposit_period) to pay.

### 2. The Monero payment

The user pays XMR to the vault's reserve address, from any Monero wallet, and
keeps the **transaction key** (the wallet's `get_tx_key`). The key lets the
user prove the payment later.

### 3. Headers, the challenge window and confirmations

LEZ learns about the payment only through the market's attestation
([headers and disputes](headers-and-disputes.md)):

1. A relayer pushes the header of the block that holds the payment, and the
   headers after it.
2. In the fraud-proof mode each header is a **claim**. It is pending for a
   challenge window, and final if nobody shows it false. Only final headers
   count. (In a devnet's unchecked mode, a header counts at once.)
3. The block needs at least
   [`min_confirmations`](../market-parameters.md#min_confirmations) blocks on
   top of it. Each block takes about two minutes.

So a deposit waits for its confirmations and for the challenge window of the
last header it needs.

### 4. `ProveDeposit`

Anyone may send it, until the request is cancelled (even after its deadline).
The proof is bound to this deposit, not to the sender. The program checks that:

* the transaction is in a main-chain block with enough confirmations, has no
  `unlock_time`, and spends no registered output (so a reserve's own change is
  never a deposit);
* the output pays the vault's reserve address and its amount opens its
  commitment;
* the proof was made **by the payer** for this deposit (a proof made by the
  receiver is refused: the operator holds the reserve's view key and could
  otherwise claim anyone's payment);
* the output was never counted before.

The credit is the amount paid, capped at the request. An overpayment is not
minted. An underpayment releases the unused request, and only the depositor
may prove it, so a stranger's dust cannot use up the request. The bond comes
back, less three things:

* the part of the bond for XMR requested and not paid, which goes to the
  operator for the capacity it held;
* the **operator fee** and the **curator fee**, held until the zXMR is minted.

The deposit now waits for the key image, which is due within
[`key_image_period`](../market-parameters.md#key_image_period).

### 5. `RegisterDepositKeyImage`

Anyone may send it, but only the operator can make the proof. The program
registers the output as **live** in the vault (from now on a spend of it is
visible), counts the whole output as held, mints the credit as zXMR to the
depositor, and pays the two fees from the held bond: the operator's to the
operator, the curator's to the curator. There is no deadline check on this
step: a late registration is accepted until someone claims the default.

## When someone does not act

```mermaid
stateDiagram-v2
    [*] --> AwaitingPayment: RequestDeposit, bond locked
    AwaitingPayment --> AwaitingKeyImage: ProveDeposit
    AwaitingPayment --> Cancelled: CancelDeposit after deposit_period plus payment_grace
    AwaitingPayment --> Defaulted: ProveDeposit into a vault liquidated meanwhile
    AwaitingKeyImage --> Minted: RegisterDepositKeyImage
    AwaitingKeyImage --> Defaulted: ClaimDepositDefault after key_image_period
    Minted --> [*]
    Cancelled --> [*]
    Defaulted --> [*]
```

| What went wrong | What happens | Instruction |
|---|---|---|
| The user never pays | Anyone cancels once `deposit_period` plus `payment_grace` have passed, and the chain-lag rule allows it. The **whole bond goes to the operator**, for the capacity held idle. A payment made but not yet proven when this runs can no longer be proven. | `CancelDeposit` |
| The operator never registers the key image | After `key_image_period`, anyone claims the default. The depositor is paid from the operator's collateral: the credit valued at the price plus [`penalty_bps`](../market-parameters.md#penalty_bps), at most the vault's collateral (the market's stake is not used), and the **fees held from the bond come back**. The operator keeps the XMR, which stays in the reserve unregistered. | `ClaimDepositDefault` |
| The vault was liquidated before the payment was proven | Nothing is minted. The depositor gets the whole bond back, and for the credit the liquidation's rate, paid from what the operator would otherwise get back at the sweep, never from what holders are owed. | `ProveDeposit` |

[`payment_grace`](../market-parameters.md#payment_grace) exists so a payment
made just before the deadline can gather its confirmations. It should be
longer than the confirmations take. The program does not check that.

## What makes it secure

* **The payment is proven, not trusted.** The program checks the Monero
  transaction against the attestation's final headers, the output against the
  reserve address and the amount against its commitment. The proof is made by
  the payer for this one deposit, so nobody can claim another's payment or reuse
  one. This rests on the attestation
  ([headers and disputes](headers-and-disputes.md#what-makes-it-secure)) and on
  `min_confirmations`: a deep confirmation depth means undoing a payment takes
  majority hashrate for that many blocks.
* **The operator cannot keep the XMR for free.** Once the payment is proven, an
  operator that does not register the key image pays the depositor from its
  collateral at a premium. This needs someone to call `ClaimDepositDefault` (the
  depositor has every reason to).
* **The vault can back what it takes.** Capacity is held at the secure ratio,
  at a fresh price, before the user pays. This needs a live, honest price feed
  ([price feeds](price-feeds.md#what-makes-it-secure)).
* **Time pressure does not decide the outcome.** Deadlines that wait for Monero
  evidence pause while the attestation is behind (the chain-lag rule). They
  assume the attestation catches up.

## Instructions

`RequestDeposit`, `ProveDeposit`, `RegisterDepositKeyImage`,
`ClaimDepositDefault`, `CancelDeposit`. Related: `SetDepositTerms` (the
operator changes the terms of new deposits only).

Code: [`deposit.rs`](../../crates/zxmr-core/src/deposit.rs). Specification:
[spec.md, Deposit](../spec.md#deposit-mint). Where the bond goes:
[funds](../funds.md#a-deposits-bond).
