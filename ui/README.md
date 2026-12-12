# zxmr_ui

zXMR in Logos Basecamp: a `ui_qml` module, a QML view over
[`zxmr_module`](../module/README.md) and, for Monero's chain,
`monero_attestation_module`
([logos-monero-attestation](https://github.com/marclawclaw/logos-monero-attestation)),
styled with the
[Logos design system](https://github.com/logos-co/logos-design-system)
(`Logos.Theme`, `Logos.Controls`, `Logos.Layouts`).

One app, a role for each kind of user, chosen in a sidebar:

| Role | Pages | For | Shows | Signs |
|---|---|---|---|---|
| **Use** | Markets, My zXMR, My deposits, Redeem | anyone holding or minting zXMR | Markets, a market's operators and the mint form, My deposits (each as five steps), Redeem, My zXMR (balances and each token's details) | deposit requests, payment proofs, redemptions, default claims |
| **Operate** | My vault (Vault N each, with several) | an operator | its vault as the program holds it: ratio, what it owes, collateral, cap, what is due on chain, its reserve | nothing yet |
| **Curate** | My market (Market N each, with several) | a curator | its market: supply, backing, stake, every vault, changes on the timelock, approved operators | nothing yet |
| **Relay** | Headers and disputes | a relayer | the attestation `monero_attestation_module` is configured with: tip, when it last advanced, proof-of-work mode, config hash, catch-ups | nothing yet |

Operators, curators and relayers run nodes on their own servers that do their
duties; the UI shows status and, later, only what the owner's key signs. Remote
control of a server's Logos core is planned by Logos and not built here.
**Settings** holds `zxmr_module`'s config (network, bridge program, your LEZ
account) and the attestation program `monero_attestation_module` relays to and
reads (its config, shared with other apps that read Monero through it; its
relaying account is kept, or set to yours if it has none); with no
`zxmr_module` config stored the app opens there.

## Layout

As the design canvas has it (the zXMR app design, one board per screen):
a sidebar (`qml/Sidebar.qml`), in a `LogosSidebarLayout`, with

1. the app's name and ⟳ (refresh);
2. the four roles as a 2×2 grid: Use, Operate, Curate, Relay;
3. the role's pages, as above;
4. the LEZ account and network the app acts as, and **Settings**.

Where the content would get narrower than the layout's minimum (560) beside
it, that is under 792 wide (a phone, a tablet, a narrow pane), the same
choices are a switcher over the content (`qml/Switcher.qml`): name, account,
⟳ and Settings; the roles in a row; the role's pages in a row when it has more
than one (short labels: Deposits, Headers). There is no ☰ drawer: the design
system keeps navigation out of drawers on a phone (its `mobile-ready-ui`
skill also asks hosted apps not to draw a sidebar; the design chose one, so
it is the layout component's, and goes at narrow widths). Each page's own
header puts what it holds beside the title (the chain's status, a vault's
state) under it below desktop width.

Until `zxmr_module` has a config, the roles and pages are disabled, with a
line under them, "Set up the bridge first", and Settings is the page: a click
on a role then changes nothing, visibly. Colours are the design system's
(`Theme.palette`), not the canvas's.

## How it calls zxmr_module

From QML, with Basecamp's `logos.callModuleAsync("zxmr_module", method, args,
callback)`: there is no C++ backend. `zxmr_module` already speaks JSON
(`{ ok, result | error }`), so a `.rep` backend would only pass strings
through, and a QML-only module needs no compilation. Every call goes through
one function, `ZxmrClient.callModule` (`qml/ZxmrClient.qml`; `call` is
zxmr_module's), which also unwraps the reply (`Zxmr.unwrap`: the module's JSON
string arrives JSON-encoded once more, and the bridge's own failures are
`{ error, message }`). `monero_attestation_module` answers the same way; it is
loaded as `zxmr_module`'s dependency.

Basecamp marks QML's core access deprecated ("QML will lose core access in
the next breaking release", logos-module-builder's `create-qml-module.md`).
When that lands, this module needs a backend (`"backend": "module"`, a `.rep`
with one slot that forwards a call); `ZxmrClient.callModule` is the only
function that changes.

Reads go to the modules on start and on ⟳: `get_config`, `state`, then
`monero_attestation_module`'s `get_config` and, with an attestation
configured there, `attestation("")` (its root, `program` and `configHash`),
then `records` (every market, vault, deposit, redemption and handover, in one
call), then `token(market, "")` for each market. Records
come with accounts and hashes in hex, Monero addresses as strings and u128
amounts as decimal strings; a redemption's address goes back as the string
typed (checked here first). Writes wait for their block, then the view reads
again.

## Screens, and what feeds them

| Role · page | Screen | zxmr_module calls | From the fixture only (Gaps) |
|---|---|---|---|
| Use · Markets | every market | `state`, `records` (markets, vaults); `monero_attestation_module.attestation("")` for the header status | relaying column |
| Use · Markets | a market: choose an operator, mint | `records`; `submit` `request_deposit` (vault's terms, market's curator fee, the amount to the piconero) | names, token symbols |
| Use · My zXMR | balances, each token's details | `records` (markets), `token` (token id, token program, supply, your holding and balance), `get_config` (bridge program); Copy all as JSON | token symbols |
| Use · My deposits | the list, and a deposit's tracker | `records` (deposits, vaults, markets); `prove_deposit` (txid, optional tx key, wallet password); `submit` `claim_deposit_default` once the operator is late | — |
| Use · Redeem | burn for XMR | `records`, `token` (your balance); `submit` `request_redemption` (the address as typed, checked here); `submit` `claim_redemption_default` | — |
| Operate · My vault | your vault | `records` (your vaults, their requests) | node log, gas, duty key |
| Curate · My market | your market | `records` (your markets, vaults, pending changes) | node status, relaying, fees earned |
| Relay · Headers and disputes | the attestation; with none configured, an empty state and Open Settings | `monero_attestation_module`: `get_config`, `attestation("")` | disputes, relayers, stakes |
| Settings | the config | `get_config`, `configure`; `monero_attestation_module`'s `get_config`, `configure` | — |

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
needs: `monero_attestation_module` (logos-monero-attestation v0.1.0, a
`module/flake.nix` input) and `tor_module` included (the flakes name it for
`monero_node_module`, whose flake does not publish its dependencies). A local
nix build needs a working host store.

With no config stored, the view opens on Settings, filled from the real
module's `get_config`; the other screens need a LEZ sequencer with the bridge
deployed.

`screenshots` runs `tests/tst_zxmr.qml` (qmltestrunner: the encodings and
arithmetic, the client against the fixture, the mint submitting the right
instruction, the sidebar and the switcher opening what they name, navigation
disabled before setup, Relay's empty state, fields taking focus and keys,
every screen loading without a QML warning at 1280, 700 and 390 wide) and
`tests/Shots.qml`, which renders each screen offscreen twice:
`<screen>.png` with the fixture's extras, `gaps/<screen>.png` without them,
as the real build shows it today. Every screen has a phone render
(`<screen>-phone.png`, 390 wide, the switcher over the content) besides the
desktop one (1280, with the sidebar); `use-markets-tablet.png` and
`operate-tablet.png` are 700 wide. `setup.png` is the app with no config
stored, `relay-unset.png` Relay with no attestation configured. The harness
sets `Theme.viewWidth` to each render's width, as Basecamp does, so type and
touch sizes follow the width class. Without nix, with Qt 6 and the design
system checked out:

```sh
export QT_QPA_PLATFORM=offscreen QML_XHR_ALLOW_FILE_READ=1
qmltestrunner -import $DESIGN_SYSTEM/src/qml -input ui/tests/tst_zxmr.qml
qml -I $DESIGN_SYSTEM/src/qml ui/tests/Shots.qml -- $PWD/ui/tests/fixtures/demo.json shots/ [pattern]
```

(`pattern`, a regular expression, renders only the screens it matches, e.g.
`phone`.)

Offscreen renders use Qt's software renderer, which has no `MultiEffect`: the
design system's icons (copy, refresh, the notices' glyphs) are blank in the
PNGs, Basecamp's own offscreen included, and drawn on a real display.

The fixture is a module's worth of replies in their real shapes (`calls`,
generated from `zxmr_core`'s types; `modules.monero_attestation_module`, that
module's `get_config` and `attestation("")`, whose `configHash` the markets'
`source.config` names), the accounts the Operate and Curate
shots act as (`personas`), and `extras` for the gaps. It is loaded only by
the tests and the harness, which set `Main.fixture`; it is not in the
package (`lib/qml` holds only `qml/`).

## Driving it with the QML inspector

`nix run ./ui` starts Basecamp with the QML inspector (logos-qt-mcp) on port
3768. Find items by `objectName`: `sideRole0`–`sideRole3` and `sidePage0`… in
the sidebar, `topRole…`, `topPage…` and `topSettings` in the switcher,
`sideSettings`, `refreshButton`, `screens` (the page shown: 0–3 the roles, 4
Settings), `relayState`, `programIdField`.

`qml_send_keys` types into the application's focus widget
(`QApplication::focusWidget()`), falling back to the main window when there
is none, which is the case while Basecamp's window is not the active one (a
headless compositor, a VNC session with focus elsewhere): the keys then miss
the field even after a click on it. The view's fields do take focus on a
click and take keys after it (`test_fields_take_focus_and_keys`), so this is
the inspector's limit, not the app's. Set the field's `text` with
`qml_set_property` instead, or activate the window first.
