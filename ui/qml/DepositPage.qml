import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · My deposits: each deposit this account requested, and the one open
// as five steps, from capacity reserved to zXMR minted.
Page {
    id: page

    required property ZxmrClient client
    property int depositId: -1
    signal depositOpened(int id)
    signal marketsRequested()

    readonly property var mine: client.mine(client.deposits, "user").slice().reverse()
    readonly property var deposit: depositId >= 0 ? client.deposit(depositId) : null
    readonly property var vault: deposit ? client.vault(deposit.vault) : null
    readonly property var market: vault ? client.market(vault.market) : null
    readonly property string state: deposit ? Z.tag(deposit.status) : ""
    readonly property var info: deposit ? Z.body(deposit.status) : ({})
    readonly property bool overdue: state === "AwaitingKeyImage" && client.now > Z.num(info.deadline)
    readonly property string reserve: vault && market ? Z.addressString(vault.reserve_address, market.source.network) : ""
    readonly property string symbol: market ? client.symbolOf(market.id) : "zXMR"

    property string actionError: ""
    property bool busy: false

    // Paying from the Monero wallet app (zxmr_ui's backend): its flow, if
    // it is this deposit's.
    readonly property var flow: client.pay && deposit && Z.num(client.pay.deposit) === Z.num(deposit.id) ? client.pay : null
    readonly property bool flowBusy: client.pay !== null && (client.pay.state === "working" || client.pay.state === "waiting")
    readonly property bool otherFlowBusy: flowBusy && flow === null
    readonly property string payNext: Z.payNext(flow)
    readonly property bool txidValid: /^[0-9a-fA-F]{64}$/.test(txid.text.trim())
    readonly property string amountText: deposit ? Z.xmrExact(deposit.requested).replace(/,/g, "").replace(/\.?0+$/, "") + " XMR" : ""
    // A proof read again once it landed.
    onFlowChanged: if (flow && flow.state === "ok") client.refresh()

    function payStepText(row) {
        const f = page.flow
        const wallet = f && f.wallet ? f.wallet : qsTr("your wallet")
        switch (row.step) {
        case "unlock":
            return row.state === "wait" ? qsTr("Unlock %1 in the Monero wallet app.").arg(wallet)
                 : row.state === "done" ? qsTr("%1 is open.").arg(wallet) : qsTr("Open your Monero wallet.")
        case "prepare":
            return row.state === "now" ? qsTr("Preparing exactly %1 to the reserve…").arg(page.amountText)
                                       : qsTr("Prepare exactly %1 to the reserve.").arg(page.amountText)
        case "review":
            return row.state === "wait" ? qsTr("Review and send it in the Monero wallet app: one transaction for exactly %1, the fee on top.").arg(page.amountText)
                 : row.state === "done" && f.txid ? qsTr("Sent in %1.").arg(Z.short(f.txid, 8)) : qsTr("Review and send it in the Monero wallet app.")
        case "txkey":
            return row.state === "wait" ? qsTr("Share its transaction key in the Monero wallet app. It proves what this transaction paid, and spends nothing.")
                                        : qsTr("Share the transaction's key.")
        case "prove":
            return row.state === "now" ? qsTr("Proving the payment on LEZ…") : qsTr("Prove the payment on LEZ.")
        }
        return row.step
    }

    // What the flow's state means, said once.
    readonly property var payNotice: {
        const f = flow
        if (!f) return { text: "", title: "", severity: LogosNotice.Info }
        const err = f.error ? f.error : ""
        if (f.state === "ok")
            return { severity: LogosNotice.Success, title: qsTr("Proven"), text: qsTr("Your payment is proven. The operator registers the output next.") }
        if (f.state === "uncertain")
            return { severity: LogosNotice.Warning, title: qsTr("The payment may have gone out"),
                     text: qsTr("The wallet could not say whether it was sent (%1). Check its activity before paying again: paying twice pays twice.").arg(err) }
        if (f.state === "needs_wallet")
            return { severity: LogosNotice.Info, title: qsTr("Open a wallet to pay from"),
                     text: qsTr("The Monero wallet app is open: open the wallet to pay from there (%1), then pay again.").arg(err) }
        if (f.state === "working" || f.state === "waiting") return { text: "", title: "", severity: LogosNotice.Info }
        if (f.step === "unlock" || f.step === "prepare" || f.step === "review")
            return { severity: f.state === "cancelled" ? LogosNotice.Info : LogosNotice.Error,
                     title: f.state === "cancelled" ? qsTr("Cancelled: nothing was sent") : qsTr("Not paid: nothing was sent"),
                     text: f.state === "cancelled" ? qsTr("You can pay again.") : qsTr("%1. You can pay again.").arg(err) }
        if (f.step === "txkey")
            return { severity: LogosNotice.Warning, title: qsTr("Paid, not proven yet"),
                     text: qsTr("Sent in %1, but its key was not shared (%2). The key is what proves the payment; ask for it again.").arg(Z.short(f.txid, 8)).arg(f.state === "cancelled" ? qsTr("declined") : err) }
        return { severity: LogosNotice.Warning, title: qsTr("Paid, not proven yet"),
                 text: qsTr("Sent in %1. The proof was refused: %2. Once the payment is %3 blocks deep and the attestation has its headers, prove again.")
                       .arg(Z.short(f.txid, 8)).arg(err).arg(market ? Z.num(market.params.min_confirmations) : "") }
    }

    canGoBack: deposit !== null
    backText: qsTr("My deposits")
    onBackRequested: depositOpened(-1)
    title: deposit ? qsTr("Deposit #%1 · %2 XMR into market %3").arg(deposit.id).arg(Z.xmr(deposit.requested, 12)).arg(vault ? vault.market : "?")
                   : qsTr("My deposits")
    subtitle: !deposit ? qsTr("Deposits this account requested. Each holds an operator's capacity while you pay.")
            : vault ? qsTr("Vault %1, operated by %2.%3").arg(vault.id).arg(client.nameOf(vault.operator))
                      .arg(state === "AwaitingPayment" ? qsTr(" Capacity is held for you until %1.").arg(when(info.deadline)) : "")
            : ""

    function when(ms) {
        return Qt.formatDateTime(new Date(Z.num(ms)), "ddd d MMM hh:mm")
    }

    // ── The list ────────────────────────────────────────────────────────

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: !page.deposit && page.mine.length === 0
        title: qsTr("No deposits yet")
        message: qsTr("Pick a market and an operator to mint zXMR.")
        rightActions: [ LogosButton { text: qsTr("Markets"); onClicked: page.marketsRequested() } ]
    }

    Card {
        visible: !page.deposit && page.mine.length > 0
        Repeater {
            model: page.deposit ? [] : page.mine
            delegate: LogosListRow {
                required property var modelData
                Layout.fillWidth: true
                title: qsTr("#%1 · %2 XMR via vault %3").arg(modelData.id).arg(Z.xmr(modelData.requested, 12)).arg(modelData.vault)
                subtitle: page.stateText(modelData)
                showChevron: true
                onClicked: page.depositOpened(Z.num(modelData.id))
            }
        }
    }

    function stateText(d) {
        const b = Z.body(d.status)
        switch (Z.tag(d.status)) {
        case "AwaitingPayment": return qsTr("Waiting for your payment, %1 left").arg(Z.duration(Z.num(b.deadline) - client.now))
        case "AwaitingKeyImage": return qsTr("Paid and proven; the operator registers it by %1").arg(when(b.deadline))
        case "Minted": return qsTr("Minted %1 zXMR").arg(Z.xmr(b.credit, 12))
        case "Defaulted": return qsTr("The operator defaulted; you were paid from its collateral")
        case "Cancelled": return qsTr("Cancelled")
        }
        return Z.tag(d.status)
    }

    // ── One deposit ─────────────────────────────────────────────────────

    // The steps: done, now, todo or failed.
    readonly property var steps: {
        if (!deposit) return []
        const s = state
        const proven = s === "AwaitingKeyImage" || s === "Minted"
        const mark = (i, nowIdx) => i < nowIdx ? "done" : i === nowIdx ? "now" : "todo"
        const nowIdx = s === "AwaitingPayment" ? 1 : s === "AwaitingKeyImage" ? 3 : s === "Minted" ? 5 : 3
        const fees = market && vault ? client.collateral(market, vault.collateral_index, Z.num(deposit.fee) + Z.num(deposit.curator_fee)) : ""
        const bond = market && vault ? client.collateral(market, vault.collateral_index, deposit.bond) : ""
        const confirmations = market ? Z.num(market.params.min_confirmations) : 0
        const operator = vault ? client.nameOf(vault.operator) : qsTr("the operator")
        return [
            { state: "done", title: qsTr("Capacity reserved"),
              body: qsTr("Bond of %1 locked. It comes back, less %2 in fees, once your payment is proven.").arg(bond).arg(fees) },
            { state: mark(1, nowIdx), title: qsTr("Pay %1 XMR to the reserve").arg(Z.xmr(deposit.requested, 12)),
              body: s === "AwaitingPayment" ? qsTr("Waiting for your payment. %1 left.").arg(Z.duration(Z.num(info.deadline) - client.now))
                                            : s === "Cancelled" ? qsTr("Cancelled before a payment was proven.") : qsTr("Paid.") },
            { state: proven ? "done" : s === "Cancelled" ? "todo" : "todo", title: qsTr("Prove the payment on LEZ"),
              body: proven ? qsTr("Proven: %1 XMR credited.").arg(Z.xmr(info.credit, 12))
                           : qsTr("Once the payment is %1 blocks deep and the attestation has its headers: from your Monero wallet, with the key it shares; from another wallet, with the transaction id and key.").arg(confirmations) },
            { state: s === "Defaulted" ? "failed" : page.overdue ? "failed" : mark(3, nowIdx), title: qsTr("Operator registers the output"),
              body: s === "AwaitingKeyImage" ? (page.overdue ? qsTr("%1 missed its deadline (%2). You can claim its collateral instead.").arg(operator).arg(when(info.deadline))
                                                             : qsTr("%1 has until %2. If it misses the deadline, you can claim its collateral instead.").arg(operator).arg(when(info.deadline)))
                  : s === "Defaulted" ? qsTr("%1 missed the deadline: you were paid %2 of its collateral.").arg(operator).arg(market && vault ? client.collateral(market, vault.collateral_index, info.paid) : "")
                  : s === "Minted" ? qsTr("Registered.") : qsTr("%1 registers its key image within %2 of the proof.").arg(operator).arg(market ? Z.duration(market.params.key_image_period) : "") },
            { state: s === "Minted" ? "done" : "todo", title: qsTr("%1 %2 minted").arg(Z.xmr(s === "Minted" ? info.credit : deposit.requested, 12)).arg(symbol),
              body: qsTr("Sent to your LEZ account.") }
        ]
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.deposit !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            Layout.alignment: Qt.AlignTop
            Repeater {
                model: page.steps
                delegate: RowLayout {
                    required property var modelData
                    required property int index
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    Rectangle {
                        Layout.alignment: Qt.AlignTop
                        implicitWidth: 28
                        implicitHeight: 28
                        radius: 14
                        color: modelData.state === "done" ? Theme.palette.success
                             : modelData.state === "now" ? Theme.palette.primary
                             : modelData.state === "failed" ? Theme.palette.error
                             : Theme.palette.surfaceRecessed
                        LogosText {
                            anchors.centerIn: parent
                            text: modelData.state === "done" ? "✓" : modelData.state === "failed" ? "!" : String(index + 1)
                            color: modelData.state === "todo" ? Theme.palette.textSecondary : Theme.palette.primaryForeground
                            font.weight: Theme.typography.weightBold
                        }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.bottomMargin: Theme.spacing.small
                        spacing: 2
                        LogosText {
                            Layout.fillWidth: true
                            text: modelData.title
                            font.weight: Theme.typography.weightMedium
                            color: modelData.state === "todo" ? Theme.palette.textSecondary : Theme.palette.text
                            wrapMode: Text.Wrap
                        }
                        LogosText {
                            Layout.fillWidth: true
                            text: modelData.body
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: page.width >= 1000 ? 440 : -1
            Layout.maximumWidth: page.width >= 1000 ? 440 : -1
            Layout.fillWidth: page.width < 1000
            spacing: Theme.spacing.large

            Card {
                objectName: "payCard"
                visible: page.state === "AwaitingPayment"
                title: qsTr("Pay the reserve")
                subtitle: qsTr("Exactly this amount, in one transaction, the fee on top.")
                Field { label: qsTr("Amount"); value: page.deposit ? Z.xmrExact(page.deposit.requested) + " XMR" : ""; labelWidth: 120; copyable: true
                        copyValue: page.deposit ? Z.xmrExact(page.deposit.requested).replace(/,/g, "") : "" }
                Field { objectName: "reserveAddress"; label: qsTr("Reserve address"); value: page.reserve; mono: true; copyable: true; labelWidth: 120 }

                LogosButton {
                    objectName: "payWalletButton"
                    Layout.fillWidth: true
                    visible: page.payNext === "pay" || page.payNext === "manage"
                    variant: LogosButton.Variant.Primary
                    text: page.flow ? qsTr("Pay again from my Monero wallet") : qsTr("Pay from my Monero wallet")
                    enabled: page.reserve !== "" && page.client.backendReady && !page.otherFlowBusy
                    onClicked: page.client.payDeposit(page.deposit.id, page.reserve, page.deposit.requested)
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: !page.client.backendReady || page.otherFlowBusy
                    text: page.otherFlowBusy ? qsTr("Paying deposit #%1 from your wallet: one payment at a time.").arg(page.client.pay.deposit)
                                             : qsTr("zXMR's backend module is not running, so it cannot ask the Monero wallet app. Pay from any wallet, then prove it below.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }

                // The flow, a row per step, once it started for this deposit.
                ColumnLayout {
                    objectName: "paySteps"
                    Layout.fillWidth: true
                    visible: page.flow !== null
                    spacing: Theme.spacing.small
                    Repeater {
                        model: page.flow ? Z.payRows(page.flow) : []
                        delegate: RowLayout {
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: Theme.spacing.small
                            Tone {
                                Layout.alignment: Qt.AlignTop
                                text: modelData.state === "done" ? qsTr("Done") : modelData.state === "wait" ? qsTr("You")
                                    : modelData.state === "now" ? qsTr("Now") : modelData.state === "failed" ? qsTr("Stopped") : qsTr("Next")
                                tone: modelData.state === "done" ? "ok" : modelData.state === "wait" ? "wait"
                                    : modelData.state === "failed" ? "bad" : "info"
                            }
                            LogosText {
                                Layout.fillWidth: true
                                text: page.payStepText(modelData)
                                color: modelData.state === "todo" ? Theme.palette.textSecondary : Theme.palette.text
                                font.pixelSize: Theme.typography.secondaryText
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                LogosNotice {
                    objectName: "payNotice"
                    Layout.fillWidth: true
                    visible: page.flow !== null && page.payNotice.text !== ""
                    severity: page.payNotice.severity
                    title: page.payNotice.title
                    message: page.payNotice.text
                }

                RowLayout {
                    Layout.fillWidth: true
                    visible: page.payNext === "check" || page.payNext === "key" || page.payNext === "prove"
                    spacing: Theme.spacing.small
                    LogosButton {
                        objectName: "payNextButton"
                        Layout.fillWidth: true
                        variant: LogosButton.Variant.Primary
                        text: page.payNext === "check" ? qsTr("Check the payment again")
                            : page.payNext === "key" ? qsTr("Ask my wallet for the key again") : qsTr("Prove again")
                        onClicked: page.payNext === "check" ? page.client.checkSend()
                                 : page.payNext === "key" ? page.client.askTxKey() : page.client.proveAgain()
                    }
                }

                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("Or pay from any wallet: send exactly the amount above to the reserve address, then prove it below with the transaction id and key.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "proveCard"
                visible: page.state === "AwaitingPayment"
                title: qsTr("Paid from another wallet?")
                subtitle: qsTr("Give the transaction id and its transaction key (get_tx_key in monero-wallet-cli, or the wallet's \"transaction key\"). zxmr_module builds the proof and sends it to LEZ. Paid from your Monero wallet app, but the key was not shared? Ask it for the key instead.")
                LogosTextField { id: txid; objectName: "txidField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction id (hex)") }
                LogosTextField { id: txKey; objectName: "txKeyField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction key (hex)") }
                LogosButton {
                    objectName: "proveButton"
                    Layout.fillWidth: true
                    variant: LogosButton.Variant.Primary
                    text: page.busy ? qsTr("Proving…") : qsTr("Prove payment")
                    enabled: !page.busy && page.txidValid && /^([0-9a-fA-F]{64})+$/.test(txKey.text.trim()) && page.reserve !== ""
                    onClicked: {
                        page.busy = true
                        page.actionError = ""
                        page.client.proveDeposit(Z.num(page.deposit.id), txid.text.trim(), page.reserve, txKey.text.trim(),
                                                 function (err) {
                            page.busy = false
                            if (err) page.actionError = err
                            else txKey.text = ""
                        })
                    }
                }
                LogosButton {
                    objectName: "askKeyButton"
                    Layout.fillWidth: true
                    text: qsTr("Ask my Monero wallet for its key")
                    enabled: page.txidValid && page.reserve !== "" && page.client.backendReady && !page.flowBusy
                    onClicked: page.client.proveTxid(page.deposit.id, page.reserve, page.deposit.requested, txid.text.trim())
                }
            }

            Card {
                visible: page.overdue
                title: qsTr("Claim the operator's collateral")
                subtitle: qsTr("The operator missed its deadline to register your output. Claiming pays your bond back and your credit from its collateral, with the market's penalty.")
                LogosButton {
                    Layout.fillWidth: true
                    variant: LogosButton.Variant.Primary
                    text: qsTr("Claim default")
                    enabled: !page.busy
                    onClicked: {
                        page.busy = true
                        page.client.submit("claim_deposit_default", { op: "claim_deposit_default", deposit: Z.num(page.deposit.id) }, [],
                                           function (err) { page.busy = false; if (err) page.actionError = err })
                    }
                }
            }

            LogosText {
                Layout.fillWidth: true
                visible: page.actionError !== ""
                text: page.actionError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }
    }
}
