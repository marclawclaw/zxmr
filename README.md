# zXMR: a bonded-vault Monero bridge for LEZ

**Status: a design sketch.** Nothing here is built, measured or reviewed.

zXMR is a token on LEZ (Logos Execution Zone) backed by XMR. Each vault is run by
one operator who posts collateral on LEZ and holds the XMR in an ordinary Monero
wallet. LEZ verifies what happens on Monero and punishes an operator by rule.
The shape follows XCLAIM / interBTC.

## The constraint

LEZ can verify that something happened on Monero, but its verdict cannot control
the Monero side. Monero has no script, so whoever holds the spend key can move
the XMR.

This rules out a design like the
[Strata bridge](https://docs.alpen.org/how-alpen-works/bitcoin-bridge), where
Bitcoin itself enforces a pre-signed transaction graph. On Monero a shared key
can only be:

* **N of N:** one honest signer blocks theft, but one missing signer freezes the
  funds;
* **t of N:** it survives outages, but any t colluders can take the XMR.

What LEZ can do is make theft **provable** and **costly**. Every Monero spend
publishes a key image. If the operator has registered the key image of each
output the vault holds, any unauthorised spend can be proven on LEZ.

## Flows

### Deposit (mint)

1. The user picks a vault and reserves capacity against its free collateral.
2. The user sends XMR to the vault address and proves the payment to LEZ.
3. The operator registers the output's key image, with a proof that it is
   correct.
4. zXMR is minted to the user.

Step 3 needs the operator's spend key, so an operator could receive XMR and stay
silent. If the key image is not registered by a deadline, the user is paid from
the operator's collateral.

The program must check that the output pays the vault, that the amount matches
its commitment, that `unlock_time` is zero, and that neither the transaction
output nor the one-time output key has been counted before. Change outputs from
the vault's own withdrawals must not be claimable as deposits.

### Redemption (burn)

1. The user burns zXMR and gives a Monero address.
2. The operator pays that address and proves it by a deadline.
3. If the operator does not, the user takes collateral instead.

A payment proof can satisfy only one redemption. Change must return to the vault,
and its key image must be registered.

### Theft

A spend of a registered key image is legitimate only if the same transaction is
shown, within a set window, to pay queued redemptions (or only the vault itself),
with a bounded fee and all change returned to the vault. Otherwise the collateral
is forfeited. This needs no vote: the evidence is a transaction included in the
Monero chain.

Every step rests on a proof that something **was** included in the Monero chain.
Where the protocol needs to act on something not happening, the party that should
have acted has to show it did before a deadline.

## What the user trusts

| | THORChain | zXMR |
|---|---|---|
| Who confirms a deposit | The nodes that also hold the keys | LEZ, checking Monero |
| Signing | Threshold signatures ([exploited in May 2026](https://www.cryptotimes.io/2026/05/17/10-8-million-drained-inside-the-thorchain-exploit-that-froze-cross-chain-defi-for-13-hours/)) | One ordinary wallet per vault |
| Theft | Needs a threshold of a vault's signers | The operator alone can, and loses collateral |
| What the user relies on | Honest supermajority and bonds | Collateral worth more than the XMR |

zXMR is better on **who judges**, not on whether the XMR can be stolen. A user
protected against theft gets collateral, not XMR.

Nothing is pooled: each operator risks its own capital, and no network-wide key
holds XMR.

## What could sink it

* **Monero verification on LEZ.** The whole supply depends on it. If a committee
  of sequencers merely signs that a deposit happened, 2/3 of them can mint
  unbacked zXMR. The sound route is Monero header (RandomX) verification natively
  in the LEZ node with a permissionless relay, which is a protocol change that
  nobody has prototyped. Running RandomX inside a program is far beyond LEZ's
  cycle cap. Header verification also does not check that transactions are valid,
  so it still assumes honest majority hash power.
* **Reorgs.** A reorg deeper than the confirmation wait leaves zXMR unbacked.
  Monero reorganised
  [18 blocks in September 2025](https://github.com/monero-project/monero/issues/10064),
  so the wait should be at least 20 to 30 blocks.
* **Collateral and price feed.** Both are needed on LEZ. If the collateral is the
  native token, its market value caps the bridge, and a price crash leaves it
  under-backed. This is probably the biggest obstacle.
* **Cost.** One Ed25519 scalar multiplication measured about 0.93M cycles in the
  RISC Zero executor, against a cap of 10M per block. A deposit or key image
  proof needs several, so an estimate is only a few mints per block.
* **Privacy.** Vault amounts and spends become public.
* **FCMP++.** The key image proof will need rechecking against Monero's coming
  proof system.

## Open questions

* What collateral asset and price feed would be available on LEZ?
* How large must the collateral ratio and liquidation margin be for XMR
  volatility?
* What does a key image correctness proof and a payment proof cost in cycles?
* Can private execution hide deposit amounts while the vault's accounting stays
  checkable?

Related: [lez-xmr-swap-poc](https://github.com/marclawclaw/lez-xmr-swap-poc), an
atomic swap demo between LEZ and XMR.
