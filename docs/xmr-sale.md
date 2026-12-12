# Selling a LEZ token for XMR

A use of the Monero attestation outside zXMR: a token sale on LEZ that takes
XMR directly, the way Ethereum's 2014 sale took bitcoin. Buyers pay XMR to
the seller's Monero address from any wallet and later claim their share of a
LEZ token pool. The seller ends up with real XMR, with no bridge, no vault and
no bond involved.

Status: being built in
[logos-xmr-fundraise](https://github.com/marclawclaw/logos-xmr-fundraise),
whose sale logic and program types exist; its core module and program are
next. The attestation and the evidence it reads already exist.

## Terms

Everything is fixed when the sale program is deployed. The program has no
admin, and its terms can't change afterwards.

| Term | Meaning |
|---|---|
| Sale address | The seller's Monero address. Contributions are payments to it. |
| Window | Monero heights `A` to `B`, inclusive. Heights are used rather than timestamps, because miners can skew timestamps by about 2 hours. |
| Pool | The `P` tokens on sale, moved into the program before `A`. |
| Confirmations | How deep a payment's block must be before it can be registered. |
| Registration deadline | A LEZ time `R`, set long enough after `B` for its headers to become final. |
| Attestation | The attestation program the sale reads Monero from. |

There is no cap and no refund. Every piconero paid to the sale address in a
block within the window, and registered by `R`, counts. Everything else stays
with the seller and earns nothing: payments before `A` or after `B`, and
payments nobody registers. The terms say so.

## Flow

1. **Deploy.** The seller deploys the program with its terms and moves the
   pool into it. Anyone can read both.
2. **Contribute.** A buyer pays the sale address from any Monero wallet, in a
   block between heights `A` and `B`. Their wallet keeps the transaction key
   (`get_tx_key`).
3. **Register.** Once the payment's block is final on the attestation with
   enough confirmations above it, the buyer sends `Register` from any LEZ
   account. It carries the payment proof built with the transaction key, and
   the proof's message names the sale and that LEZ account. The program checks:
   * the transaction is in a final block between heights `A` and `B`, with the
     required confirmations;
   * the output pays the sale address the stated amount;
   * the output hasn't been registered before (the record is keyed by its
     one-time key).

   It then records the amount against the account. Only the payer can make
   this proof, and seeing someone else's proof doesn't let anyone register
   that payment for another account. This is the deposit proof zXMR already
   uses, minus the vault.
4. **Claim.** After `R` the total `T` is fixed. Each registered account claims
   `P × amount / T`. Any rounding remainder stays in the program.

## What is trusted

The seller doesn't have to be trusted to count contributions. It can't leave a
buyer out, and nobody can register a payment that wasn't made. What remains:

* **The seller can buy from itself for free.** A payment to the sale address
  returns to the seller, so the seller can register as many contributions as it
  likes at no cost and dilute everyone else's share. No sale whose proceeds go
  to the seller avoids this; an ICO on Ethereum has the same problem. Two
  partial answers: a proof-of-burn sale, paying an address nobody can spend
  from, which funds nothing; or a sale whose proceeds go to a vesting program
  instead of the seller. Buyers should take it into account either way.

  Without a further rule it needs almost no XMR. Monero lets an output be
  spent again 10 blocks after it's received, about 20 minutes. So the seller
  can pay itself, wait, and pay itself again: about 500 times in a 7-day
  window. 10 XMR could then register about 5,000 XMR of contributions for a
  few transaction fees. The fix is the vaults' own rule: **received outputs
  can't be spent until `R`**.
  * The seller registers each registered payment's key image. Only it can,
    because it holds the spend key.
  * Anyone who sees one of those key images used on Monero before `R` reports
    it with the attestation, as a vault's unjustified spend is reported.
  * A missing key image or a reported spend is punished, as below. Simply not
    counting the payment would let the seller drop buyers by refusing to
    register their key images.

  **The punishment.** Before `A`, the seller locks a bond in a stable LEZ
  asset and its own token allocation (team or treasury) in the program. If a
  key image misses its deadline, or a spend before `B` is proven, both are
  burned, apart from a reward to whoever reported it. The sale goes on, and
  buyers still claim. The penalty is burned rather than paid to buyers pro
  rata, because a pro-rata payout returns `X / (X + Y)` of it to a seller that
  faked `X` against `Y` of real contributions. Detection works backwards:
  once a key image is registered, a spend from any earlier block can be
  proven.

  **Burning doesn't deter.** What a token holder owns is a share of the
  supply. Take a common split: half the supply for sale, half to the
  treasury. An honest seller holds 50% of the supply. A seller that recycles
  its way to `X` far larger than `Y`, is caught, and has its treasury burned
  holds `X / (X + Y)` of what's left: close to 100%, plus every buyer's XMR.
  Fake contributions can't be told apart from real ones, so no rule can strip
  only the fakes. Halting the sale at the first proven spend limits the damage
  to the hours before detection (finality alone is about 7 h, about 20
  recycles), but doesn't rule it out.

  **What does deter is a bond in a stable LEZ asset worth at least the sale
  pool.** It's priced at the sale price, posted by the seller before `A`,
  returned after `B` if nothing was spent early, and burned otherwise. The
  most a cheat can gain is the pool's share of the token's value: half of it
  in a 50/50 split. So a bond worth at least the pool, for example USDL worth
  1,000 XMR for a 1,000 XMR raise, makes cheating a loss. That's the same
  capital a zXMR vault needs for the same raise, here posted by the seller.

## Selling through zXMR instead

Recycling is ruled out, rather than punished, when the proceeds go through
zXMR:

1. Buyers send XMR to a mint-to address of a zXMR vault. That's a standing
   deposit address, so buyers never touch LEZ.
2. Their payment mints zXMR straight into the sale program, which holds it
   until the window ends. Registration and claims work as above, with the
   deposit standing in for the payment proof.
3. The XMR sits in a bonded vault. Spending it other than for a redemption is
   an unjustified spend: anyone reports it, and the operator is slashed. The
   seller's payments to itself can't come back to be reused, so faking `X`
   XMR takes `X` XMR held until the end. Teams on Ethereum can buy into their
   own sales the same way.
4. After the sale, the seller receives zXMR on LEZ. It can redeem it for XMR,
   or keep it as LEZ liquidity.

The seller needs no bond, key images or punishment. The limit is capacity: a
sale can raise only as much XMR as its market's vaults have bonded capacity
for, with collateral at 150% or more of the XMR. A small or medium raise fits
an existing market, and the operators earn the minting fees. A large raise
needs a large market, or one opened for the sale.

| | Direct, with a seller bond | Through zXMR |
|---|---|---|
| Seller receives | XMR | zXMR on LEZ, redeemable |
| Seller's capital | A stable bond worth the raise, for the window | None |
| Limit | The bond the seller can post | The market's bonded capacity |
| Seller's duties | Register key images, spend nothing before `B` | None |

  With the rule, faking `X` XMR of contributions takes `X` XMR held for the
  whole window. The seller gets it back afterwards, so this raises the cost
  from nothing to the capital it locks up.

  **A simpler rule while Monero still has `unlock_time`:** a payment counts
  only if the buyer locked it until height `B` or later (`unlock_time >= B`,
  as a height). The seller's payments to itself must be locked to count, so
  they can't come back inside the window, and the seller has nothing to
  register and no bond to post. The catches:
  * the lock covers the whole transaction, including the buyer's change,
    unless the buyer pays from an output of exactly the amount;
  * few wallets let users set `unlock_time`;
  * a non-zero `unlock_time` is rare, so contributions stand out on Monero;
  * the FCMP++ upgrade is set to remove `unlock_time`. After it, only the key
    image rule works, so the sale design uses the key image rule.

  The parser reads `unlock_time` only as locked or not (`timelocked` in
  `monero_evidence::tx` in [logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation)); the sale
  needs its height.
* **The attestation is honest and live.** As for zXMR: one honest watcher per
  challenge window, and relayers pushing the window's headers
  ([fraud proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.1.0/docs/fraud-proofs.md)). If headers stall past `R`, payments made
  in time can't be registered, so `R` should be pushed back while the
  attestation lags, as zXMR's deadlines are.
* **The program is what it claims to be.** LEZ v0.4.1 can't check another
  program's image id or that it can't be changed. Buyers check the deployment
  off-chain, as zXMR's users do (see the README, "Not done").

## Cheaper, trusted variant

When buyers are willing to trust the seller, skip the attestation:

1. The seller publishes the sale wallet's view key, so anyone can see what it
   received.
2. Buyers send the seller their payment proofs off-chain, each naming a LEZ
   account.
3. After the window, the seller posts one commitment to the list of
   (account, amount) pairs.
4. Buyers claim against that list.

This costs no relaying and has no 7-hour wait. But the seller can leave buyers
out or add fake entries, and the public view key only lets people see that it
did, not undo it. A hybrid adds a challenge period, during which a buyer who
was left out registers their payment through the attestation. Headers are then
relayed only if someone challenges.

## Costs

Rough figures at the floor fee, from [gas](gas.md) and [fraud
proofs](https://github.com/marclawclaw/logos-monero-attestation/blob/v0.1.0/docs/fraud-proofs.md):

| What | Cost |
|---|---|
| Relaying the window (a 7-day window is about 5,040 headers, at about 18.2M each) | about 92G, once. Nothing extra if a zXMR market's attestation already relays those blocks. |
| `Register`, one per payment | 9–26M |
| `Claim` | small: a token transfer |

## Privacy

`Register` makes public the transaction, the sale address, the amount and the
LEZ account it's credited to. It doesn't reveal the transaction key or
anything else about the buyer's wallet. A buyer who wants to keep the LEZ side
apart can register from a fresh account.

## What it would take

* A sale program: the terms, `Register` and `Claim`, and a deadline that
  stall history can push back. Also the seller's bond, key image
  registration and spend reports, which the vaults already have.
* A reusable Monero attestation module and library, outside zXMR, offering:
  * relaying;
  * checking inclusion and confirmations;
  * building payment proofs.

  That separation is planned: the relayer and evidence code are to move into
  their own Logos core module.
* A wallet flow for buyers: pay, keep the transaction key, then register.
