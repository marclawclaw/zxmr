import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · Burn & Redeem: burn zXMR, and an operator pays the XMR.
Page {
    id: page

    required property ZxmrClient client

    title: qsTr("Burn & Redeem")
    subtitle: qsTr("Burn zXMR and an operator pays the XMR to your address. If it doesn't pay in time, you are paid from its collateral, plus a penalty.")

    readonly property var markets: client.markets.filter(m => Z.mintedSupply(client.marketVaults(m.id)) > 0)
    // The token picked, by its market: kept as balances are read again. Until one is picked or an amount of it is
    // typed, the first held.
    property int pickedMarket: -1
    function keepMarket() { if (pickedMarket < 0 && market !== null && amountField.text !== "") pickedMarket = Z.num(market.id) }
    readonly property int marketIndex: {
        const at = markets.findIndex(m => Z.num(m.id) === pickedMarket)
        return at >= 0 ? at : Math.max(0, markets.findIndex(m => balanceOf(m) !== "" && balanceOf(m) !== "0"))
    }
    readonly property var market: markets.length > 0 ? markets[marketIndex] : null
    readonly property var vaults: market ? client.marketVaults(market.id).filter(v => Z.tag(v.status) === "Active" && Z.num(v.issued) - Z.num(v.handing_over) > 0) : []
    property int picked: -1
    // The vault chosen for you: one that can pay the whole amount, then the
    // shortest queue, then the best-backed collateral. Another is one click away.
    readonly property var best: {
        const amount = Z.num(amountPico)
        const key = v => [Z.num(v.issued) - Z.num(v.handing_over) >= amount ? 0 : 1, pending(v),
                          -(market ? (Z.vaultRatio(v, market) ?? -1) : -1), -Z.num(v.issued)]
        const order = (a, b) => {
            const x = key(a), y = key(b)
            for (let i = 0; i < x.length; ++i) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1
            return Z.num(a.id) - Z.num(b.id)
        }
        return vaults.length > 0 ? vaults.slice().sort(order)[0] : null
    }
    readonly property var vault: {
        for (const v of vaults) if (Z.num(v.id) === picked) return v
        return best
    }
    readonly property string symbol: market ? client.symbolOf(market.id) : "zXMR"
    readonly property string amountPico: Z.parseXmr(amountField.text) || ""
    readonly property var address: addressField.text.trim() === "" ? null : Z.parseAddress(addressField.text, market ? market.source.network : client.config.network)
    // The vault whose reserve this is, as the address last copied to pay a deposit may be. LEZ refuses it while the
    // reserve is in use (redeem.rs: the same spend key).
    readonly property var reserveOf: {
        if (address === null || address.error !== undefined) return null
        const spend = Z.hex(address.spend)
        return client.vaults.find(v => Z.tag(v.status) !== "Closed" && !Z.body(v.status).swept
                                       && v.reserve_address && spendOf(v.reserve_address) === spend) || null
    }
    // The spend key of a vault's reserve, which the records give as an address.
    function spendOf(reserve) {
        const r = typeof reserve === "string" ? Z.parseAddress(reserve, market ? market.source.network : client.config.network) : reserve
        return Z.hex(r.spend)
    }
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

    // The liquidated vaults a holder may redeem from, with when payouts start (use_view, exits.rs): the
    // module's words. null until read. Not asked before setup: without a program there is nothing to read.
    OperateQuery {
        id: use
        client: page.client
        followsClock: true
        request: page.client.configured ? { method: "use_view", args: [{}] } : null
    }
    readonly property var liquidations: use.result && use.result.liquidations
        ? Object.keys(use.result.liquidations).map(k => use.result.liquidations[k]).filter(l => !page.market || Z.num(l.market) === Z.num(page.market.id)) : []
    // The vaults by id, a value that changes only when a vault comes or goes: new words for one (the time
    // left) then leave its row, and what is typed in it, as they are.
    readonly property string liquidationIds: liquidations.map(l => l.vault).join(",")
    readonly property string settlementIds: settlements.map(l => l.vault).join(",")
    // What a row that is on its way out reads.
    readonly property var noLiquidation: ({ vault: "", line: "", payouts: { text: "" }, redeem: { text: "", reason: "" } })
    readonly property var noSettlement: ({ vault: "", line: "", price: "", settle: { text: "", detail: "", reason: "" } })
    function rowIds(ids) { return ids === "" ? [] : ids.split(",") }

    // The vaults whose operator announced a settlement that nobody has settled (use_view, exits.rs): a
    // holder may settle one itself, so that the operator cannot wait for a price it likes.
    readonly property var settlements: use.result && use.result.settlements
        ? Object.keys(use.result.settlements).map(k => use.result.settlements[k]).filter(l => !page.market || Z.num(l.market) === Z.num(page.market.id)) : []

    function balanceOf(m) {
        const t = balances ? balances[String(m.id)] : null
        return t && typeof t.balance === "string" ? Z.xmr(t.balance, 6) : ""
    }

    // What the person holds of this market's zXMR, in piconero; null if unread.
    readonly property var held: {
        const t = market && balances ? balances[String(market.id)] : null
        return t && typeof t.balance === "string" ? Z.num(t.balance) : null
    }

    // Why Burn is greyed out; "" when it can be pressed.
    readonly property string burnReason: {
        if (busy) return qsTr("Waiting for LEZ…")
        if (client.unread && market === null) return client.emptyTitle("")
        if (market === null) return qsTr("You hold no zXMR to burn yet.")
        if (amountPico === "" || amountPico === "0") return Z.decimalComma(amountField.text) || qsTr("Enter an amount of %1 to burn.").arg(symbol)
        if (held !== null && Z.num(amountPico) > held) return qsTr("You hold %1, less than that.").arg(Z.xmr(held, 6) + " " + symbol)
        if (addressField.text.trim() === "") return qsTr("Enter the Monero address to be paid at.")
        if (address === null || address.error !== undefined) return qsTr("That Monero address can't be used: see above.")
        if (reserveOf !== null) return qsTr("That is the reserve of vault %1, which its operator holds: LEZ refuses it. Enter your own address.").arg(reserveOf.id)
        if (vault === null) return qsTr("No operator has zXMR to redeem here.")
        return ""
    }

    // A Monero address keeps its case (Z.short lowercases ids).
    function shortAddress(a) {
        return a.length <= 20 ? a : a.slice(0, 8) + "…" + a.slice(-8)
    }

    function vaultLine(v) {
        return qsTr("Vault %1 · %2 %3 issued · %4 waiting · pays within %5")
            .arg(v.id).arg(Z.xmr(v.issued, 2)).arg(symbol).arg(pending(v)).arg(Z.duration(market ? market.params.redemption_period : 0))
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
                objectName: "tokenBox"
                Layout.fillWidth: true
                model: page.markets.map(m => {
                    const b = page.balanceOf(m)
                    return page.client.symbolOf(m.id) + (b !== "" ? qsTr(" · you hold %1").arg(b) : "")
                })
                // A combo box goes back to its first entry when its entries change.
                function show() { currentIndex = page.markets.length > 0 ? page.marketIndex : -1 }
                onModelChanged: Qt.callLater(show)
                Component.onCompleted: show()
                onActivated: index => {
                    page.pickedMarket = Z.num(page.markets[index].id)
                    page.picked = -1
                }
                Connections {
                    target: page
                    function onMarketIndexChanged() { tokenBox.show() }
                }
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.balances === null && page.client.hasRole("user") && !page.client.unread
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
                onTextChanged: page.keepMarket()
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
            ActionRow {
                ActionButton {
                    objectName: "chooseAddressButton"
                    reasonWidth: 400
                    text: page.chosen && page.chosen.state === "asking" && page.askedWallet ? qsTr("Choose in the Monero wallet app…")
                                                                                           : qsTr("Choose in my Monero wallet")
                    reason: !page.client.backendReady ? qsTr("The Monero wallet app can't be reached from here: paste an address instead.")
                          : page.askedWallet && page.chosen && page.chosen.state === "asking" ? qsTr("Waiting for you in the Monero wallet app.") : ""
                    onClicked: {
                        page.walletNote = ""
                        page.askedWallet = page.client.chooseAddress("zXMR redemption")
                    }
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
                visible: page.market !== null && page.vaults.length === 0
                text: qsTr("No operator in this market has zXMR to redeem.")
                color: Theme.palette.textTertiary
            }
            // The operator chosen for you, in a line; the others behind a click.
            ColumnLayout {
                objectName: "chosenVault"
                Layout.fillWidth: true
                visible: page.vault !== null
                spacing: 2
                LogosText {
                    Layout.fillWidth: true
                    text: page.vault ? page.client.nameOf(page.vault.operator, page.vault.operatorAddress) : ""
                    font.weight: Theme.typography.weightMedium
                    wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    text: page.vault ? page.vaultLine(page.vault) : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: page.vaults.length > 1 && page.vault !== null && page.picked < 0
                    text: qsTr("Chosen for you: it can pay the whole amount, with the shortest wait and the best-backed collateral.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
            Details {
                objectName: "otherVaults"
                visible: page.vaults.length > 1
                title: qsTr("Choose another operator")
                Repeater {
                    model: page.vaults
                    delegate: ColumnLayout {
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 0
                        LogosRadioButton {
                            Layout.fillWidth: true
                            checked: page.vault !== null && Z.num(page.vault.id) === Z.num(modelData.id)
                            onClicked: page.picked = Z.num(modelData.id)
                            text: page.client.nameOf(modelData.operator, modelData.operatorAddress)
                        }
                        LogosText {
                            Layout.fillWidth: true
                            Layout.leftMargin: 32
                            text: page.vaultLine(modelData)
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }

            LogosText {
                Layout.fillWidth: true
                visible: page.sendError !== ""
                text: page.sendError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }

            ActionRow {
                ConfirmButton {
                    objectName: "burnButton"
                    primary: true
                    client: page.client
                    spend: [{ spend: "request_redemption" }]
                    text: page.amountPico !== "" ? qsTr("Burn %1 %2").arg(Z.xmr(page.amountPico, 12)).arg(page.symbol) : qsTr("Burn %1").arg(page.symbol)
                    confirmText: qsTr("Burn and redeem")
                    detail: page.vault ? qsTr("This burns %1 %2 for good. %3 is then asked to pay %1 XMR to %4 within %5; if it doesn't, you can take its collateral instead.")
                                         .arg(Z.xmr(page.amountPico, 12)).arg(page.symbol).arg(page.client.nameOf(page.vault.operator, page.vault.operatorAddress))
                                         .arg(shortAddress(addressField.text.trim())).arg(Z.duration(page.market ? page.market.params.redemption_period : 0)) : ""
                    reason: page.burnReason
                    onConfirmed: {
                        page.busy = true
                        page.sendError = ""
                        page.client.submit("request_redemption", {
                            op: "request_redemption",
                            vault: Z.num(page.vault.id),
                            amount: page.amountPico,
                            // The address goes as the string typed; checked above.
                            address: addressField.text.trim()
                        }, ["amount"], function (err) {
                            page.busy = false
                            if (err) page.sendError = err
                            else amountField.text = ""
                        })
                    }
                }
            }
        }

        Card {
            objectName: "liquidatedRedemptions"
            Layout.alignment: Qt.AlignTop
            visible: page.liquidations.length > 0
            title: qsTr("Redeem from a liquidated vault")
            subtitle: qsTr("A liquidated vault pays its holders in collateral, at its own rate, once the time shown has come. Burning %1 here is for good.").arg(page.symbol)
            Repeater {
                model: page.rowIds(page.liquidationIds)
                delegate: ColumnLayout {
                    id: liq
                    required property string modelData
                    readonly property var item: page.liquidations.find(l => String(l.vault) === modelData) || page.noLiquidation
                    readonly property string amountPico: Z.parseXmr(liqAmount.text) || ""
                    property bool sending: false
                    property string sendError: ""
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "liquidatedLine" + liq.item.vault
                        Layout.fillWidth: true
                        text: liq.item.line
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "liquidatedPayouts" + liq.item.vault
                        Layout.fillWidth: true
                        text: liq.item.payouts.text
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosTextField {
                        id: liqAmount
                        objectName: "liquidatedAmount" + liq.item.vault
                        Layout.fillWidth: true
                        placeholderText: qsTr("Amount of %1 to burn").arg(page.symbol)
                    }
                    LogosText {
                        objectName: "liquidatedError" + liq.item.vault
                        Layout.fillWidth: true
                        visible: liq.sendError !== ""
                        text: liq.sendError
                        color: Theme.palette.error
                        wrapMode: Text.Wrap
                    }
                    ConfirmButton {
                        objectName: "redeemLiquidated" + liq.item.vault
                        client: page.client
                        spend: [{ spend: "redeem_liquidated" }]
                        text: liq.item.redeem.text
                        confirmText: qsTr("Burn and redeem")
                        busy: liq.sending
                        detail: qsTr("This burns %1 %2 for good and pays you its share of vault %3's collateral, at the vault's rate.")
                                    .arg(Z.xmr(liq.amountPico, 12)).arg(page.symbol).arg(liq.item.vault)
                        reason: liq.item.redeem.reason !== "" ? liq.item.redeem.reason
                              : liq.amountPico === "" || liq.amountPico === "0" ? Z.decimalComma(liqAmount.text) || qsTr("Enter an amount of %1 to burn.").arg(page.symbol)
                              : liq.item.redeemable !== undefined && Z.num(liq.amountPico) > Z.num(liq.item.redeemable)
                                ? qsTr("Only %1 can be redeemed from this vault now.").arg(Z.xmr(liq.item.redeemable, 6) + " " + page.symbol)
                              : page.held !== null && Z.num(liq.amountPico) > page.held ? qsTr("You hold %1, less than that.").arg(Z.xmr(page.held, 6) + " " + page.symbol)
                              : ""
                        onConfirmed: {
                            liq.sending = true
                            liq.sendError = ""
                            page.client.submit("redeem_liquidated", { op: "redeem_liquidated", vault: Z.num(liq.item.vault), amount: liq.amountPico },
                                               ["amount"], function (err) {
                                liq.sending = false
                                if (err) liq.sendError = err
                                else liqAmount.text = ""
                            })
                        }
                    }
                }
            }
        }

        Card {
            objectName: "settlements"
            Layout.alignment: Qt.AlignTop
            visible: page.settlements.length > 0
            title: qsTr("Settle a vault that is winding down")
            subtitle: qsTr("The operator of these vaults announced that it settles what it owes. Anyone may settle one once a price posted after the announcement exists, so waiting only lets the operator choose the price.")
            Repeater {
                model: page.rowIds(page.settlementIds)
                delegate: ColumnLayout {
                    id: stl
                    required property string modelData
                    readonly property var item: page.settlements.find(l => String(l.vault) === modelData) || page.noSettlement
                    property bool sending: false
                    property string sendError: ""
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "settlementLine" + stl.item.vault
                        Layout.fillWidth: true
                        text: stl.item.line
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "settlementPrice" + stl.item.vault
                        Layout.fillWidth: true
                        text: stl.item.price
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "settlementError" + stl.item.vault
                        Layout.fillWidth: true
                        visible: stl.sendError !== ""
                        text: stl.sendError
                        color: Theme.palette.error
                        wrapMode: Text.Wrap
                    }
                    ConfirmButton {
                        objectName: "settleVault" + stl.item.vault
                        client: page.client
                        spend: [{ spend: "settle_exit" }]
                        text: stl.item.settle.text
                        confirmText: qsTr("Settle the vault")
                        busy: stl.sending
                        detail: stl.item.settle.detail
                        reason: stl.item.settle.reason
                        onConfirmed: {
                            stl.sending = true
                            stl.sendError = ""
                            page.client.submit("settle_exit", { op: "settle_exit", vault: Z.num(stl.item.vault), as: "user" }, [], function (err) {
                                stl.sending = false
                                if (err) stl.sendError = err
                            })
                        }
                    }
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
                text: page.client.emptyTitle(qsTr("None yet."))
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
                                    : (red.st === "Defaulted" || red.st === "LateSettled") ? qsTr("Not paid in time: you were paid %1 of collateral").arg(red.m && red.v ? page.client.collateral(red.m, red.v.collateral_index, red.b.paid) : "")
                                    : red.overdue ? qsTr("Deadline passed %1 ago without payment").arg(Z.duration(page.client.now - Z.num(red.b.deadline)))
                                    : qsTr("Operator has %1 left to pay").arg(Z.duration(Z.num(red.b.deadline) - page.client.now))
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                                wrapMode: Text.Wrap
                            }
                        }
                        Tone {
                            visible: red.overdue && red.st !== "Paid" && red.st !== "Defaulted" && red.st !== "LateSettled"
                            text: qsTr("Overdue")
                            tone: "bad"
                        }
                    }
                    ConfirmButton {
                        objectName: "takeCollateral" + red.modelData.id
                        visible: red.overdue
                        text: qsTr("Take the collateral instead (plus a %1 penalty)").arg(red.m ? Z.bps(red.m.params.penalty_bps) : "")
                        client: page.client
                        confirmText: qsTr("Take the collateral")
                        detail: qsTr("You are paid from the operator's collateral instead of in XMR, and the redemption ends there. Your node asks LEZ for it, signed by %1.").arg(page.client.nameOf(page.client.userAccount))
                        spend: [{ spend: "claim_redemption_default" }]
                        reason: page.busy ? qsTr("Waiting for LEZ…") : ""
                        onConfirmed: {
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
