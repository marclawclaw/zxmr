# Shared vaults: several operators, one Monero multisig reserve

A design note, for later. Today each vault has one operator and its reserve is
an ordinary Monero wallet. This note records how a vault could be run by
several operators together, behind a t-of-N Monero multisig reserve, and what
that would change. Nothing here is built.

## Monero multisig, in short

Monero has had M-of-N multisig since 2018 (`wallet2`, and over
`monero-wallet-rpc`):

- **Setup is dealerless.** Each member runs `prepare_multisig`, `make_multisig`
  with the threshold, then `exchange_multisig_keys` until `is_multisig` reads
  ready. No member ever holds the whole spend key. A 2-of-3 is ready after
  `prepare`, `make` and two `exchange` rounds.
- **Every member's wallet reports the same address.** Funds sent to it are
  spendable only by t members signing together.
- **A spend:**
  1. the members sync (`export_multisig_info`, and each imports the others');
  2. one member builds the transfer, which returns a `multisig_txset`;
  3. the others check it (`describe_transfer`), sign it (`sign_multisig`), and
     the last one submits it (`submit_multisig`).
  
  A co-signer's wallet rebuilds the transaction from the same construction
  data `describe_transfer` reports, so what it checks is what it signs.
- **Upstream calls it experimental.** `prepare_multisig` is refused over RPC
  unless called with `enable_multisig_experimental: true` (still the case in
  v0.18.5.1).
- **FCMP++ will replace it.** The scheme is built on the ring signatures
  FCMP++ replaces, and FCMP++ brings its own multisig. Building on today's
  scheme means building on one with an end date.

## Prior work: Muster

[Muster](https://github.com/Corpetty/muster) coordinates multi-party
transactions in private conversations ("rooms") on the Logos stack, Monero
multisig included. It runs inside Basecamp.

- **Its `xmr_msig` driver** (`module/src/drivers/xmr_msig.nim`) handles the
  agreement half of a spend. Each member's own `monero-wallet-rpc` holds that
  member's key share and multisig state; Muster holds neither.
- **It runs on stagenet,** labelled pre-FCMP++. Regtest is allowed only in
  tests.
- **Traps it found,** recorded in its `docs/labbook/monero-multisig-in-the-room.md`
  and `monero-multisig-describe-transfer.md`:
  - **No resuming a lost round:** a wallet that ran a setup round its peers
    never saw cannot be resumed, since wallet-rpc can't re-export a past
    round. The member starts again with a fresh wallet.
  - **One spend per wallet at a time:** a second agreed spend waits. Which goes
    first must be decided the same way by every member, not by arrival order.
  - **Addresses are case-sensitive:** Monero's base58 must never be
    lowercased.
  - **The time a spend takes:** a regtest spend took four to five coordination
    steps among the members, then 10 blocks to final.

For zXMR, Muster's rooms are the natural coordination layer: we would
integrate with them rather than build our own.

## How it fits zXMR

**Proving theft is unchanged.** The members' synced multisig info carries
partial key images, which combine into each reserve output's key image. The
vault registers them as today, so any spend the program didn't authorise is
still provable on LEZ.

**Theft takes t colluding operators,** not one. That is the main gain.

**Liability is shared.** A theft doesn't reveal which t members signed, so the
vault's pooled collateral pays, and the members bear it in proportion to the
collateral each put in. A missed redemption deadline is the same: the vault as
a whole is penalised.

**Liveness depends on t:**

| | Members who can be offline | Members who can steal together |
|---|---|---|
| N of N | none: one missing member freezes the reserve | all N |
| t of N | N − t | any t |

With N-of-N, collateral punishes a member who withholds its share, but cannot
unfreeze the XMR (README, "The constraint"). A t-of-N reserve keeps paying
through outages.

**Approving a redemption needs no judgement.** The program already decides
which payments are owed. Each member's node:
- reads the redemption on LEZ;
- checks the proposed `multisig_txset` with `describe_transfer` against it
  (recipient, amount, and fee within bounds);
- signs its share automatically, before the deadline.

**Smaller operators can pool.** Several operators with modest collateral can
back one vault together.

## What would change

- **The program:**
  - the vault records its members, each member's collateral share, and the
    threshold;
  - collateral is added and withdrawn per member;
  - penalties and fees are split by share;
  - joining and leaving a vault means a handover to a new multisig reserve,
    since Monero multisig membership cannot change.
- **The operator node:**
  - the duties (registering key images, paying redemptions, justifying
    spends) become rounds among the members;
  - syncing multisig info happens before each spend and after each deposit;
  - margin is added to deadlines for the coordination rounds.
- **The wallet:** the wallet backend has no multisig support today. Either go
  through `monero-wallet-rpc`, as Muster does, or add multisig calls to
  `phi_monero_wallet_backend`. Each member's reserve share is a hot wallet, as
  every reserve is (see the hot-wallet rule for node automation).
- **The app:** Operate shows the vault's members, their shares and the
  threshold, and every member's view of a pending spend.

## Open questions

- **The threshold:** should the curator set it per market (a minimum t and N),
  or should operators choose it per vault?
- **The collateral ratio:** can a t-of-N vault run at a lower ratio than a
  single-operator one, since theft needs collusion? Or does the market price
  that risk the same way?
- **Which members failed:** how is a member who withholds its signature from a
  redemption identified, so that it alone is penalised and not the vault?
  Within the coordination log, Muster's rooms record who approved.
- **When to build:** on today's scheme, or wait for FCMP++'s multisig?

## Recommendation

Keep one operator per vault for the testnet. Revisit shared vaults once the
FCMP++ multisig is settled, with Muster as the coordination layer.
