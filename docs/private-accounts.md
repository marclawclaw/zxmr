# Private accounts

A LEZ account is public or private. A public account signs transactions that
the network runs again. A private account's own state is hidden, and what it
does is proven on its owner's computer. This note says what zXMR does for a
private account, what stays hidden, what it costs, and what does not work yet.

## What a private account can do

| Action | From a private account | Why |
| --- | --- | --- |
| Hold zXMR | yes | Its associated holding takes zXMR like anyone's. |
| Redeem zXMR for XMR | yes | One transaction, which reads nothing that each Monero block changes. |
| Redeem zXMR of a liquidated vault | from a public account | It may read the market's attestation, and it burns the sender's zXMR. Send the zXMR to a public account first. |
| Take the collateral of an unpaid redemption | from a public account | It reads the market's attestation. Anyone may send it, and it pays the redeemer. |
| Settle an announced exit | from a public account | The same, and it pays the same whoever sends it. |
| Deposit XMR | no | See [Deposits](#deposits). Deposit from a public account, then send the zXMR to the private one. |
| Curate, operate, relay, post prices | no | See [Roles](#roles). |

The choice is made in `roles::not_privately` (`module/rust-lib/src/roles.rs`).
In the app, each account choice lists public and private accounts, and greys
out those that can't be used, with the reason.

## What others see

A redemption from a private account is pseudonymous. It is not anonymous.

| | Seen by everyone | Hidden |
| --- | --- | --- |
| Holding zXMR | the holding's address and balance | who owns it, until its owner redeems |
| Redeeming | the account's id, the amount, the vault, the Monero address paid, the time | which key signed, the account's LGO balance, its other tokens, where its LGO came from |
| Taking collateral | the public account that asked, next to the private one that is paid | |

Three things follow.

* **The id is a name.** The bridge records who redeems, so two redemptions by
  one private account are seen to be by the same one. Use a new private
  account to keep them apart.
* **How it was filled counts.** zXMR sent from a public account to a private
  one's holding shows both addresses. The link is as public as a transfer
  between two public accounts.
* **The Monero side is Monero's.** The address paid is on LEZ for everyone to
  read. Use a fresh subaddress.

Each confirmation in the app says what will be public before anything is sent.

## How it runs

The person's private account `P` has a private actor under the bridge. The
module sends the instruction to that actor as `ProveChecks` with no checks.
The actor runs in the proof. It passes the instruction to the bridge's public
root as `ExecuteChecked`, with the grants the message came with. The network
then runs the root, which burns the zXMR through the token programs.

The bridge used to pass on only `P`'s grant for the bridge itself. `P`'s
associated holding needs its grant for the token program too, so a private
account could ask for a redemption but not burn for it. Forwarding every grant
fixes that. The root still lends the token programs only its caller's grants.
**A bridge deployed before this change refuses a private redemption**, in the
wallet's own check and before any proof is made.

`lez_core` proves and sends the transaction
(`send_generic_private_transaction_with_accounts`). It is given the program
binaries that run inside the proof, which the module reads back from the
chain and which the proof pins by their image ids.

## Time and cost

* **Time.** Minutes on a processor, and about 10 GB of memory. The smallest
  private transaction took about 5 minutes, and those with a bridge message
  15 to 26 minutes, on the machine of [gas.md](gas.md). The LEZ wallet answers
  nothing else meanwhile, and the app says so.
* **Window.** The bridge accepts the result for one hour from when it was
  built (`MAX_PROVING_SKEW`).
* **Fee.** The network charges at least 409,764 units of execution and about
  236,000 bytes for the proof, on top of the public part. The estimate in the
  app includes it.
* **A failure is charged.** The vault's record changes with each deposit or
  redemption on that vault. If that happens while the proof is being made, the
  transaction fails when it lands, and the fee is spent. Nothing is burned.

## Trust

* A private account trusts the same parties as a public one for the same
  amount: the operator and its collateral, the market's price, the
  attestation. Being private changes none of that.
* The proof is made on the person's computer. No server sees the account's
  keys or state.
* If the operator doesn't pay, the redeemer needs some public account to claim
  the collateral. Any will do, including one that belongs to somebody else. It
  can't redirect the payment. Collateral in LGO is credited to the private
  account. The account can take that credit because paying its own redemption
  fee registers it for refunds on chain.

## Deposits

A deposit takes two messages from the depositor, and neither fits a proof that
takes minutes.

* `ProveDeposit` must name the attestation's exact root. Each Monero block
  changes the root, about every two minutes, so the proof is out of date
  before it is finished.
* `RequestDeposit` starts a window to pay in, counted from before the proof.
  Testnet gives 14.4 minutes and regtest 10, so most of it would be gone
  before the person could pay.

Either of these would change the answer:

* the two-phase form in [gas.md](gas.md#pitfalls-and-what-the-public-side-must-still-check),
  where the private message only stores a checked fact and a cheap public
  message uses it;
* a proof that takes seconds, on a graphics card or a prover the person
  trusts.

Mainnet's window is 24 hours, so the first problem is the one to solve there.

## Roles

* **Operator.** It answers requests, registers outputs and defends its vault
  against deadlines. Nearly all of it reads the attestation. Its account and
  its reserve's Monero address are public by design, as people choose whom to
  trust. A private operator would gain little.
* **Curator.** Its changes wait in a public timelock, so proving time is no
  obstacle. Its stake is public too. This is the role to try first if someone
  needs it.
* **Price feeds.** A price is out of date in minutes. Not a fit.
* **Relayer.** It pushes a header about every two minutes. Not a fit.
