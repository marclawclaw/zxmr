# zxmr_ui

zXMR in Logos Basecamp: a `ui_qml` module, a QML view over
[`zxmr_module`](../module/README.md), styled with the
[Logos design system](https://github.com/logos-co/logos-design-system)
(`Logos.Theme`, `Logos.Controls`, `Logos.Layouts`).

One app, a tab for each role:

| Tab | For | Shows | Signs |
|---|---|---|---|
| **Use** | anyone holding or minting zXMR | Markets, a market's operators and the mint form, My deposits (each as five steps), Redeem, My zXMR (balances and each token's details) | deposit requests, payment proofs, redemptions, default claims |
| **Operate** | an operator | its vault as the program holds it: ratio, what it owes, collateral, cap, what is due on chain, its reserve | nothing yet |
| **Curate** | a curator | its market: supply, backing, stake, every vault, changes on the timelock, approved operators | nothing yet |
| **Relay** | a relayer | the configured attestation: tip, when it last advanced, proof-of-work mode, catch-ups | nothing yet |

Operators, curators and relayers run nodes on their own servers that do their
duties; the UI shows status and, later, only what the owner's key signs. Remote
control of a server's Logos core is planned by Logos and not built here.
**Settings** holds `zxmr_module`'s config (network, bridge program, your LEZ
account, attestation); with none stored the app opens there.

## How it calls zxmr_module

From QML, with Basecamp's `logos.callModuleAsync("zxmr_module", method, args,
callback)`: there is no C++ backend. `zxmr_module` already speaks JSON
(`{ ok, result | error }`), so a `.rep` backend would only pass strings
through, and a QML-only module needs no compilation. Every call goes through
one function, `ZxmrClient.call` (`qml/ZxmrClient.qml`), which also unwraps the
reply (`Zxmr.unwrap`: the module's JSON string arrives JSON-encoded once more,
and the bridge's own failures are `{ error, message }`).

Basecamp marks QML's core access deprecated ("QML will lose core access in
the next breaking release", logos-module-builder's `create-qml-module.md`).
When that lands, this module needs a backend (`"backend": "module"`, a `.rep`
with one slot that forwards a call); `ZxmrClient.call` is the only function
that changes.

Reads go to the module on start and on ⟳: `get_config`, `state`,
`attestation`, `records` (every market, vault, deposit, redemption and
handover, in one call), then `token(market, "")` for each market. Records
come with accounts and hashes in hex, Monero addresses as strings and u128
amounts as decimal strings; a redemption's address goes back as the string
typed (checked here first). Writes wait for their block, then the view reads
again.

## Screens, and what feeds them

| Screen | zxmr_module calls | From the fixture only (Gaps) |
|---|---|---|
| Markets | `state`, `attestation`, `records` (markets, vaults) | relaying column |
| Market: choose an operator, mint | `records`; `submit` `request_deposit` (vault's terms, market's curator fee, the amount to the piconero) | names, token symbols |
| My deposits, deposit tracker | `records` (deposits, vaults, markets); `prove_deposit` (txid, optional tx key, wallet password); `submit` `claim_deposit_default` once the operator is late | — |
| Redeem | `records`, `token` (your balance); `submit` `request_redemption` (the address as typed, checked here); `submit` `claim_redemption_default` | — |
| My zXMR | `records` (markets), `token` (token id, token program, supply, your holding and balance), `get_config` (bridge program); Copy all as JSON | token symbols |
| Operate | `records` (your vaults, their requests) | node log, gas, duty key |
| Curate | `records` (your markets, vaults, pending changes) | node status, relaying, fees earned |
| Relay | `attestation` | disputes, relayers, stakes |
| Settings | `get_config`, `configure` | — |

Deadlines and ages compare the program's clock (milliseconds) with this
device's.

## Gaps

What a screen needs that `zxmr_module` (or the chain) does not give yet. The
real build says "not available yet" where these would go; the fixture
(`tests/fixtures/demo.json`, `extras`) fills them in for screenshots only.

1. **Symbols and decimals.** `CollateralSpec` names a collateral token by id
   only, so amounts show as raw units. LEZ keeps no symbol for any token: it
   names a market's zXMR `zXMR market N`, and the view calls it `zXMR-N`.
2. **Names.** No registry names curators or operators: accounts show as hex.
3. **Price feed.** No oracle: a market's price is whatever its feed account
   last set (`SetPrice`). The view shows its age and says when it is too old
   for deposits.
4. **Relaying.** Who relays for a market, header shares, relayers' stakes and
   disputes are not on chain: the devnet attestation checks no proof of work,
   and no call reads a fraud-proof attestation's claims and disputes.
5. **Nodes.** No operator, curator or relayer node exists to report its
   duties, gas or health, and Basecamp cannot reach a server's Logos core yet.
6. **History.** Fees earned over time and past duties need events or an
   indexer.
7. **Paying from this app.** `zxmr_module` does not send XMR; paying the
   reserve from the Monero wallet module (or by an intent to the Monero
   wallet app) is not built. Pay from any wallet and prove it with the txid
   and, from another wallet, its transaction key.
8. **Adding the token to a LEZ wallet.** No intent for it: Copy all as JSON
   instead.
9. **Owner and curator actions** (deposit terms, collateral, closing,
   leaving; proposals, approvals, removals) exist as `submit` instructions
   but are listed, not offered, in this version.
10. **Free capacity** counts an operator's cap and collateral; the market's
    stake and exposure cap, which the program also checks, are not counted.

## Build, test, screenshots

```sh
nix build ./ui                  # the module (lib/qml + metadata), QML only
nix build ./ui#lgx              # the package Basecamp installs (with icons/zxmr.png)
nix run ./ui                    # Basecamp with zxmr_module and this view
nix build ./ui#screenshots      # the QML tests, then a PNG of every screen
nix flake check ./ui            # the same, as a check
```

`nix run ./ui` (Basecamp's `dev` build, with the QML inspector on port
3768) loads the view and `zxmr_module` from this tree, with every module it
needs, `tor_module` included (`module/flake.nix` names it for
`monero_node_module`, whose flake does not publish its dependencies).

With no config stored, the view opens on Settings, filled from the real
module's `get_config`; the other screens need a LEZ sequencer with the bridge
deployed.

`screenshots` runs `tests/tst_zxmr.qml` (qmltestrunner: the encodings and
arithmetic, the client against the fixture, the mint submitting the right
instruction, every screen loading without a QML warning) and
`tests/Shots.qml`, which renders each screen offscreen twice:
`<screen>.png` with the fixture's extras, `gaps/<screen>.png` without them,
as the real build shows it today. Without nix, with Qt 6 and the design
system checked out:

```sh
export QT_QPA_PLATFORM=offscreen QML_XHR_ALLOW_FILE_READ=1
qmltestrunner -import $DESIGN_SYSTEM/src/qml -input ui/tests/tst_zxmr.qml
qml -I $DESIGN_SYSTEM/src/qml ui/tests/Shots.qml -- $PWD/ui/tests/fixtures/demo.json shots/
```

Offscreen renders use Qt's software renderer, which has no `MultiEffect`: the
design system's icons (copy, refresh, the notices' glyphs) are blank in the
PNGs, Basecamp's own offscreen included, and drawn on a real display.

The fixture is a module's worth of replies in their real shapes (`calls`,
generated from `zxmr_core`'s types), the accounts the Operate and Curate
shots act as (`personas`), and `extras` for the gaps. It is loaded only by
the tests and the harness, which set `Main.fixture`; it is not in the
package (`lib/qml` holds only `qml/`).
