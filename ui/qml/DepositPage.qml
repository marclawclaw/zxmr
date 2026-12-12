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
                           : qsTr("Once the payment is %1 blocks deep and the attestation has its headers, prove it below with the transaction id.").arg(confirmations) },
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
                subtitle: qsTr("Send exactly this amount, in one transaction, from any Monero wallet.")
                note: qsTr("This app does not pay from a wallet yet: pay from any wallet, then prove the payment below. From another wallet, paste its transaction key.")
                Field { label: qsTr("Amount"); value: page.deposit ? Z.xmrExact(page.deposit.requested) + " XMR" : ""; labelWidth: 120; copyable: true
                        copyValue: page.deposit ? Z.xmrExact(page.deposit.requested).replace(/,/g, "") : "" }
                Field { objectName: "reserveAddress"; label: qsTr("Reserve address"); value: page.reserve; mono: true; copyable: true; labelWidth: 120 }
            }

            Card {
                objectName: "proveCard"
                visible: page.state === "AwaitingPayment"
                title: qsTr("Prove your payment")
                subtitle: qsTr("zxmr_module builds the proof from the transaction and its key and sends it to LEZ. The wallet module's password unlocks the key; leave the key empty if this app's wallet paid.")
                LogosTextField { id: txid; Layout.fillWidth: true; placeholderText: qsTr("Transaction id (hex)") }
                LogosTextField { id: txKey; Layout.fillWidth: true; placeholderText: qsTr("Transaction key, if another wallet paid") }
                LogosTextField {
                    id: password
                    Layout.fillWidth: true
                    placeholderText: qsTr("Wallet password")
                    echoMode: TextInput.Password
                    Component.onCompleted: textInput.passwordMaskDelay = 0
                }
                LogosButton {
                    Layout.fillWidth: true
                    variant: LogosButton.Variant.Primary
                    text: page.busy ? qsTr("Proving…") : qsTr("Prove payment")
                    enabled: !page.busy && /^[0-9a-fA-F]{64}$/.test(txid.text.trim()) && page.reserve !== ""
                    onClicked: {
                        page.busy = true
                        page.actionError = ""
                        page.client.proveDeposit(Z.num(page.deposit.id), txid.text.trim(), page.reserve, txKey.text.trim(), password.text,
                                                 function (err) {
                            page.busy = false
                            password.text = ""
                            if (err) page.actionError = err
                        })
                    }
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
