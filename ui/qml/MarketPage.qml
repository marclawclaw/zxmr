import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · a market: choose an operator, then mint.
Page {
    id: page

    required property ZxmrClient client
    property int marketId: -1
    signal depositRequested(int id)

    readonly property var market: marketId >= 0 ? client.market(marketId) : null
    readonly property var vaults: market ? client.marketVaults(marketId).filter(v => Z.tag(v.status) === "Active") : []
    property int picked: -1
    readonly property var vault: {
        for (const v of vaults) if (Z.num(v.id) === picked) return v
        return null
    }
    readonly property string symbol: market ? client.symbolOf(market.id) : ""

    readonly property string amountPico: Z.parseXmr(amountField.text) || ""
    readonly property var quote: vault && market && amountPico !== "" ? Z.depositQuote(amountPico, vault, market) : null
    property string sendError: ""
    property bool sending: false

    // Whether LEZ would take the deposit typed (use_view, holder.rs). The bond comes out of the account's collateral
    // and, when that is LGO, out of the same balance as the fee.
    OperateQuery {
        id: check
        client: page.client
        followsClock: true
        request: page.visible && page.vault && page.amountPico !== "" && page.amountPico !== "0"
                 ? { method: "use_view", args: [{ mint: Object.assign({ vault: Z.num(page.vault.id), amount: page.amountPico }, page.funds) }] } : null
    }
    readonly property var holding: vault ? client.userCollaterals[Z.num(market.id) + "/" + Z.num(vault.collateral_index)] : undefined
    readonly property bool bondInLgo: vault !== null && Z.isNative(market.collaterals[vault.collateral_index].spec.token)
    readonly property var funds: Object.assign(holding ? { held: String(holding.balance) } : {}, bondInLgo && fee !== "" ? { fee: fee } : {})
    property string fee: ""
    onBondInLgoChanged: readFee()
    Connections { target: page.client; function onRefreshedAtChanged() { page.readFee() } }
    function readFee() { if (bondInLgo) client.call("spend_estimate", [JSON.stringify({ items: [{ spend: "request_deposit" }] })], function (err, r) {
        if (!err && r && r.fee) page.fee = String(r.fee)
    }) }

    onMarketIdChanged: { picked = -1; sendError = ""; pickFirst() }
    onVaultsChanged: if (picked < 0) pickFirst()
    function pickFirst() {
        for (const v of vaults) if (Z.vaultOpen(v)) { picked = Z.num(v.id); return }
    }

    canGoBack: true
    backText: qsTr("Markets")
    // A market is its zXMR's name everywhere (Markets, Balances, Burn & Redeem); its number is the small print.
    title: market ? symbol : qsTr("Market")
    // The Monero network is the sidebar's to show; here only a market on another one is said.
    subtitle: market ? qsTr("Market %1 · curated by %2").arg(market.id).arg(client.nameOf(market.curator, market.curatorAddress))
                       + (Z.networksDiffer(market.source.network, client.config.network)
                          ? qsTr(" · reads Monero's %1, not the network this app is set to").arg(String(market.source.network).toLowerCase()) : "") : ""

    // Why Reserve is greyed out; "" when it can be pressed.
    readonly property string reserveReason: {
        if (sending) return qsTr("Reserving your capacity on LEZ…")
        if (vault === null) return picked >= 0 ? qsTr("This operator can't take deposits now. Choose another.") : qsTr("Choose an operator first.")
        if (amountPico === "" || amountPico === "0") return qsTr("Enter an amount of XMR to mint.")
        if (!check.current) return qsTr("Checking this deposit…")
        return check.error !== "" ? qsTr("Whether it can be taken could not be checked (%1).").arg(check.error) : check.result.mint.reason
    }

    function priceLine(index) {
        const p = Z.priceOf(market, index)
        if (!p) return qsTr("no price yet")
        const age = client.now - Z.num(p.updated_at)
        const stale = age > Z.num(market.params.max_price_age)
        return qsTr("%1 per XMR, %2 old%3").arg(client.collateral(market, index, p.collateral_per_xmr))
                   .arg(Z.duration(age)).arg(stale ? qsTr(" (stale: deposits wait for a new price)") : "")
    }

    // The market's terms, as the mock's header row.
    Flow {
        Layout.fillWidth: true
        spacing: Theme.spacing.large
        visible: page.market !== null

        Repeater {
            model: page.market ? [
                [qsTr("Curator fee"), Z.bps(page.market.params.curator_fee_bps)],
                [qsTr("First-loss stake"), page.client.collateral(page.market, page.market.stake_index, page.market.stake)],
                [qsTr("Price"), page.priceLine(page.vault ? page.vault.collateral_index : 0)],
                [qsTr("Minimum"), Z.xmr(page.market.params.min_amount) + " XMR"],
                [qsTr("Confirmations"), String(page.market.params.min_confirmations)]
            ] : []
            delegate: ColumnLayout {
                required property var modelData
                spacing: 2
                LogosText { text: modelData[0]; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
                LogosText { text: modelData[1]; font.weight: Theme.typography.weightMedium }
            }
        }
    }

    // Whether the market reads the attestation monero_attestation_module
    // verified: the reviewed build, immutable.
    LogosText {
        objectName: "marketCheck"
        readonly property var line: Z.marketCheckLine(page.market ? page.client.marketCheck(page.market.id) : null, page.client.attestationCheck)
        visible: page.market !== null
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        text: line.text
        color: line.tone === "ok" ? Theme.palette.success : line.tone === "bad" ? Theme.palette.error : Theme.palette.warning
        font.pixelSize: Theme.typography.secondaryText
    }

    GridLayout {
        Layout.fillWidth: true
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            Layout.alignment: Qt.AlignTop
            title: qsTr("Choose an operator")
            note: qsTr("Every operator mints the same %1. The operator you pick only changes your fees, your bond, and whose collateral pays you if it fails to register your deposit.").arg(page.symbol)

            LogosText {
                visible: page.vaults.length === 0
                text: qsTr("No vault in this market yet.")
                color: Theme.palette.textSecondary
            }

            Repeater {
                model: page.vaults
                delegate: Rectangle {
                    id: op
                    required property var modelData
                    readonly property var v: modelData
                    readonly property bool open: Z.vaultOpen(v)
                    readonly property bool chosen: Z.num(v.id) === page.picked
                    readonly property real ratio: Z.vaultRatio(v, page.market) ?? NaN
                    objectName: "operator" + v.id
                    Layout.fillWidth: true
                    implicitHeight: opRow.implicitHeight + 2 * Theme.spacing.medium
                    radius: Theme.spacing.radiusMedium
                    color: Theme.palette.surfaceRaised
                    border.width: chosen ? 2 : Theme.size.borderWidth
                    border.color: chosen ? Theme.palette.primary : Theme.palette.borderHairline
                    opacity: open ? 1 : 0.55

                    MouseArea {
                        anchors.fill: parent
                        enabled: op.open
                        cursorShape: Qt.PointingHandCursor
                        onClicked: page.picked = Z.num(op.v.id)
                    }

                    GridLayout {
                        id: opRow
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.margins: Theme.spacing.medium
                        columns: page.width >= 700 ? 5 : 2
                        columnSpacing: Theme.spacing.large
                        rowSpacing: Theme.spacing.small

                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 3
                            spacing: 2
                            LogosText { text: page.client.nameOf(op.v.operator, op.v.operatorAddress); font.weight: Theme.typography.weightMedium }
                            LogosText {
                                text: qsTr("Vault %1 · %2").arg(op.v.id).arg(page.client.collateralName(page.market, op.v.collateral_index))
                                      + (op.v.exit ? qsTr(" · leaving") : !op.v.accepting_deposits ? qsTr(" · not taking deposits") : "")
                                color: Theme.palette.textTertiary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                        }
                        Repeater {
                            model: [
                                [qsTr("Operator fee"), Z.bps(op.v.terms.operator_fee_bps), Theme.palette.text],
                                [qsTr("Bond"), Z.bps(op.v.terms.bond_bps), Theme.palette.text],
                                [qsTr("Collateral ratio"), Z.ratioText(op.ratio),
                                 isNaN(op.ratio) ? Theme.palette.textSecondary
                                 : op.ratio * 10000 < Z.num(page.market.collaterals[op.v.collateral_index].spec.liquidation_ratio_bps) ? Theme.palette.error
                                 : op.ratio * 10000 < Z.num(page.market.collaterals[op.v.collateral_index].spec.secure_ratio_bps) ? Theme.palette.warning
                                 : Theme.palette.success],
                                [qsTr("Free capacity"), op.open ? Z.xmr(Z.vaultCapacity(op.v, page.market), 1) + " XMR" : qsTr("Closed"), Theme.palette.text]
                            ]
                            delegate: ColumnLayout {
                                required property var modelData
                                Layout.fillWidth: true
                                Layout.preferredWidth: 2
                                spacing: 2
                                LogosText { text: modelData[0]; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
                                LogosText { text: modelData[1]; color: modelData[2] }
                            }
                        }
                    }
                }
            }
        }

        Card {
            id: mint
            objectName: "mintCard"
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: page.width >= 1000 ? 400 : -1
            Layout.maximumWidth: page.width >= 1000 ? 400 : -1
            title: page.vault ? qsTr("Mint with %1").arg(page.client.nameOf(page.vault.operator, page.vault.operatorAddress)) : qsTr("Mint")
            note: qsTr("The bond comes back, less both fees, once your payment is proven. If you never pay, the operator keeps it. If you pay less than you asked for, the bond's share for the missing part goes to the operator too, and only what you paid is credited.")

            LogosText { text: qsTr("Amount of XMR"); color: Theme.palette.textSecondary }
            LogosTextField {
                id: amountField
                objectName: "amountField"
                Layout.fillWidth: true
                placeholderText: "2.5"
                text: page.client.fixtureMode && page.client.extras.mintAmount ? page.client.extras.mintAmount : ""
            }

            Repeater {
                model: page.quote ? [
                    [qsTr("Bond locked now"), page.client.collateral(page.market, page.vault.collateral_index, page.quote.bond)],
                    [qsTr("Your %1").arg(page.client.collateralName(page.market, page.vault.collateral_index)), !page.client.hasRole("user") ? qsTr("—, select an account")
                         : page.client.balanceOf(page.market, page.vault.collateral_index) || qsTr("not read")],
                    [qsTr("Operator fee (%1)").arg(Z.bps(page.vault.terms.operator_fee_bps)), page.client.collateral(page.market, page.vault.collateral_index, page.quote.fee)],
                    [qsTr("Curator fee (%1)").arg(Z.bps(page.market.params.curator_fee_bps)), page.client.collateral(page.market, page.vault.collateral_index, page.quote.curatorFee)],
                    [qsTr("Pay within"), Z.duration(page.market.params.deposit_period)],
                    [qsTr("You receive"), Z.xmr(page.amountPico, 12) + " " + page.symbol]
                ] : []
                delegate: Field {
                    required property var modelData
                    label: modelData[0]
                    value: modelData[1]
                    labelWidth: 160
                }
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.sendError !== ""
                text: page.sendError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }

            ConfirmButton {
                objectName: "reserveButton"
                primary: true
                client: page.client
                role: "user"
                text: qsTr("Reserve capacity and get address")
                confirmText: qsTr("Lock the bond and reserve")
                reason: page.reserveReason
                detail: page.quote ? qsTr("Your bond of %1 is locked now, out of %2, and your node sends the request to LEZ, signed by that account.")
                    .arg(page.client.collateral(page.market, page.vault.collateral_index, page.quote.bond)).arg(page.client.nameOf(page.client.userAccount)) : ""
                spend: [{ spend: "request_deposit" }]
                onConfirmed: {
                    page.sending = true
                    page.sendError = ""
                    page.client.submit("request_deposit", {
                        op: "request_deposit",
                        vault: Z.num(page.vault.id),
                        amount: page.amountPico,
                        terms: page.vault.terms,
                        curator_fee_bps: Z.num(page.market.params.curator_fee_bps)
                    }, ["amount"], function (err, result) {
                        page.sending = false
                        if (err) { page.sendError = err; return }
                        page.depositRequested(Z.num(result && result.id !== undefined ? result.id : -1))
                    })
                }
            }
        }
    }
}
