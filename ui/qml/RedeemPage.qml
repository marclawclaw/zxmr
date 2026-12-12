import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · Redeem: burn zXMR, and an operator pays the XMR.
Page {
    id: page

    required property ZxmrClient client

    title: qsTr("Redeem")
    subtitle: qsTr("Burn zXMR and an operator pays the XMR to your address. If it doesn't pay in time, you are paid from its collateral, plus a penalty.")

    readonly property var markets: client.markets.filter(m => Z.num(m.supply) > 0)
    readonly property var market: markets.length > 0 ? markets[Math.max(0, Math.min(tokenBox.currentIndex, markets.length - 1))] : null
    readonly property var vaults: market ? client.marketVaults(market.id).filter(v => Z.tag(v.status) === "Active" && Z.num(v.issued) - Z.num(v.handing_over) > 0) : []
    property int picked: -1
    readonly property var vault: {
        for (const v of vaults) if (Z.num(v.id) === picked) return v
        return vaults.length > 0 ? vaults[0] : null
    }
    readonly property string amountPico: Z.parseXmr(amountField.text) || ""
    readonly property var address: addressField.text.trim() === "" ? null : Z.parseAddress(addressField.text, market ? market.source.network : client.config.network)
    readonly property var balances: Object.keys(client.tokens).length > 0 ? client.tokens : null
    property string sendError: ""
    property bool busy: false

    // Choosing the address in the Monero wallet app (monero.wallet.receive_address,
    // through zxmr_ui's backend): its answer is used once, if it was asked here.
    property bool askedWallet: false
    property string walletNote: ""
    property bool walletNoteIsError: false
    readonly property var chosen: client.chosenAddress
    onChosenChanged: {
        if (!askedWallet || !chosen || chosen.state === "asking") return
        askedWallet = false
        const r = Z.walletAddress(chosen, client.config.network || "", market ? market.source.network : client.config.network)
        walletNote = r.note
        walletNoteIsError = r.error
        if (r.address !== "") addressField.text = r.address
    }

    function balanceOf(m) {
        const t = balances ? balances[String(m.id)] : null
        return t && t.balance !== undefined ? Z.xmr(t.balance, 6) : ""
    }

    function pending(v) {
        return client.redemptions.filter(r => Z.num(r.vault) === Z.num(v.id) && Z.tag(r.status) === "Pending").length
    }

    GridLayout {
        Layout.fillWidth: true
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            objectName: "newRedemption"
            Layout.alignment: Qt.AlignTop
            title: qsTr("New redemption")

            LogosText { text: qsTr("Token"); color: Theme.palette.textSecondary }
            LogosComboBox {
                id: tokenBox
                Layout.fillWidth: true
                model: page.markets.map(m => {
                    const b = page.balanceOf(m)
                    return qsTr("%1 · market %2").arg(page.client.symbolOf(m.id)).arg(m.id) + (b !== "" ? qsTr(" · balance %1").arg(b) : "")
                })
                onCurrentIndexChanged: page.picked = -1
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.balances === null
                text: qsTr("Your zXMR balance could not be read. The burn fails if you hold less.")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }

            LogosText { text: qsTr("Amount"); color: Theme.palette.textSecondary }
            LogosTextField {
                id: amountField
                Layout.fillWidth: true
                placeholderText: "1.2"
                text: page.client.fixtureMode && page.client.extras.redeemAmount ? page.client.extras.redeemAmount : ""
            }

            LogosText { text: qsTr("Pay to Monero address"); color: Theme.palette.textSecondary }
            LogosTextField {
                id: addressField
                objectName: "addressField"
                Layout.fillWidth: true
                placeholderText: qsTr("A %1 address or subaddress").arg(page.market ? page.market.source.network : "")
                text: page.client.fixtureMode && page.client.extras.redeemAddress ? page.client.extras.redeemAddress : ""
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.address !== null && page.address.error !== undefined
                text: page.address && page.address.error ? page.address.error : ""
                color: Theme.palette.error
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosButton {
                objectName: "chooseAddressButton"
                Layout.fillWidth: true
                text: page.chosen && page.chosen.state === "asking" && page.askedWallet ? qsTr("Choose in the Monero wallet app…")
                                                                                       : qsTr("Choose in my Monero wallet")
                enabled: page.client.backendReady && !(page.askedWallet && page.chosen && page.chosen.state === "asking")
                onClicked: {
                    page.walletNote = ""
                    page.askedWallet = page.client.chooseAddress("zXMR redemption")
                }
            }
            LogosText {
                objectName: "walletAddressNote"
                Layout.fillWidth: true
                visible: page.walletNote !== ""
                text: page.walletNote
                color: page.walletNoteIsError ? Theme.palette.error : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }

            LogosText { text: qsTr("Redeem against"); color: Theme.palette.textSecondary }
            LogosText {
                visible: page.vaults.length === 0
                text: qsTr("No vault in this market has zXMR to redeem.")
                color: Theme.palette.textTertiary
            }
            Repeater {
                model: page.vaults
                delegate: LogosRadioButton {
                    required property var modelData
                    Layout.fillWidth: true
                    checked: page.vault !== null && Z.num(page.vault.id) === Z.num(modelData.id)
                    onClicked: page.picked = Z.num(modelData.id)
                    text: qsTr("Vault %1 · %2 — issued %3 · queue %4 · pays within %5")
                          .arg(modelData.id).arg(page.client.nameOf(modelData.operator))
                          .arg(Z.xmr(modelData.issued, 2)).arg(page.pending(modelData))
                          .arg(Z.duration(page.market.params.redemption_period))
                }
            }

            LogosText {
                Layout.fillWidth: true
                visible: page.sendError !== ""
                text: page.sendError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }

            LogosButton {
                objectName: "burnButton"
                Layout.fillWidth: true
                variant: LogosButton.Variant.Primary
                text: page.busy ? qsTr("Burning…")
                      : qsTr("Burn %1 %2").arg(page.amountPico !== "" ? Z.xmr(page.amountPico, 12) : "").arg(page.market ? page.client.symbolOf(page.market.id) : "zXMR")
                enabled: !page.busy && page.vault !== null && page.amountPico !== "" && page.amountPico !== "0"
                         && page.address !== null && page.address.error === undefined
                onClicked: {
                    page.busy = true
                    page.sendError = ""
                    page.client.submit("request_redemption", {
                        op: "request_redemption",
                        vault: Z.num(page.vault.id),
                        amount: page.amountPico,
                        // zxmr_module takes the address as its string; checked above.
                        address: addressField.text.trim()
                    }, ["amount"], function (err) {
                        page.busy = false
                        if (err) page.sendError = err
                        else amountField.text = ""
                    })
                }
            }
        }

        Card {
            id: reds
            objectName: "myRedemptions"
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: page.width >= 1000 ? 460 : -1
            Layout.maximumWidth: page.width >= 1000 ? 460 : -1
            title: qsTr("Your redemptions")

            readonly property var mine: page.client.mine(page.client.redemptions, "user").slice().reverse()

            LogosText {
                visible: reds.mine.length === 0
                text: qsTr("None yet.")
                color: Theme.palette.textTertiary
            }

            Repeater {
                model: reds.mine
                delegate: ColumnLayout {
                    id: red
                    required property var modelData
                    readonly property string st: Z.tag(modelData.status)
                    readonly property var b: Z.body(modelData.status)
                    readonly property bool overdue: st === "Pending" && page.client.now > Z.num(b.deadline)
                    readonly property var v: page.client.vault(modelData.vault)
                    readonly property var m: v ? page.client.market(v.market) : null
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small

                    RowLayout {
                        Layout.fillWidth: true
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            LogosText {
                                Layout.fillWidth: true
                                text: qsTr("#%1 · %2 %3 via vault %4").arg(red.modelData.id).arg(Z.xmr(red.modelData.amount, 12))
                                      .arg(red.m ? page.client.symbolOf(red.m.id) : "zXMR").arg(red.modelData.vault)
                                font.weight: Theme.typography.weightMedium
                                wrapMode: Text.Wrap
                            }
                            LogosText {
                                Layout.fillWidth: true
                                text: red.st === "Paid" ? qsTr("Paid in tx %1, proven on LEZ").arg(Z.short(red.b.tx_hash))
                                    : red.st === "Defaulted" ? qsTr("Not paid in time: you were paid %1 of collateral").arg(red.m && red.v ? page.client.collateral(red.m, red.v.collateral_index, red.b.paid) : "")
                                    : red.overdue ? qsTr("Deadline passed %1 ago without payment").arg(Z.duration(page.client.now - Z.num(red.b.deadline)))
                                    : qsTr("Operator has %1 left to pay").arg(Z.duration(Z.num(red.b.deadline) - page.client.now))
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                                wrapMode: Text.Wrap
                            }
                        }
                        Tone {
                            text: red.st === "Paid" ? qsTr("Paid") : red.st === "Defaulted" ? qsTr("Paid from collateral")
                                : red.overdue ? qsTr("Overdue") : qsTr("Waiting")
                            tone: red.st === "Paid" || red.st === "Defaulted" ? "ok" : red.overdue ? "bad" : "wait"
                        }
                    }
                    LogosButton {
                        visible: red.overdue
                        Layout.fillWidth: true
                        text: qsTr("Claim from the operator's collateral (with the %1 penalty)").arg(red.m ? Z.bps(red.m.params.penalty_bps) : "")
                        enabled: !page.busy
                        onClicked: {
                            page.busy = true
                            page.client.submit("claim_redemption_default", { op: "claim_redemption_default", redemption: Z.num(red.modelData.id) }, [],
                                               function (err) { page.busy = false; if (err) page.sendError = err })
                        }
                    }
                    Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.palette.borderHairline }
                }
            }
        }
    }
}
