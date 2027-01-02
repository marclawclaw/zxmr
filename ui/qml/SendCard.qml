import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Sends one market's zXMR to another LEZ account. What may be sent, why not, and the words the person confirms are
// zxmr_module's (send_plan, sends.rs); this card holds what is typed or picked and shows the answer. The recipient
// is picked in the LEZ wallet (the backend raises `lez.accounts.select`) or pasted, and none is preselected.
Card {
    id: card

    required property ZxmrClient client
    property var market: null
    // Unlike `visible`, still true while another page shows: a pick can come back then.
    property bool open: false
    visible: open
    // The records are read again all the time, each time as new objects.
    readonly property string marketId: market ? String(market.id) : ""

    // `{ to, label }` picked in the wallet, null while the field's text is the recipient.
    property var picked: null
    property bool busy: false
    property string progress: ""
    property string sendError: ""
    property string done: ""
    readonly property string symbol: market ? client.symbolOf(market.id) : "zXMR"
    readonly property var pick: client.recipientPick
    readonly property bool choosing: pick !== null && (pick.state === "asking" || pick.state === "choosing")

    signal closed()

    title: qsTr("Send %1").arg(symbol)
    subtitle: market ? qsTr("The zXMR of market %1. Only that market redeems it.").arg(market.id) : ""

    readonly property var wanted: market === null ? null : {
        market: Number(market.id),
        from: client.userAccount,
        fromLabel: client.accountName(client.userAccount),
        to: picked ? picked.to : toField.text.trim(),
        toLabel: picked ? picked.label : "",
        toVia: picked ? "wallet" : "typed",
        amount: amountField.text.trim()
    }
    // Each question reads LEZ: one is asked when the typing stops.
    property var asked: null
    readonly property bool settled: JSON.stringify(asked) === JSON.stringify(wanted) && !query.pending
    readonly property var plan: query.result
    onWantedChanged: {
        // "Sent." is of the last send, not of one being filled in.
        if (wanted && (wanted.to || wanted.amount)) done = ""
        if (JSON.stringify(asked) !== JSON.stringify(wanted)) pause.restart()
    }
    Timer { id: pause; interval: 250; onTriggered: card.asked = card.wanted }
    OperateQuery {
        id: query
        client: card.client
        quietly: true
        request: card.visible && card.asked && card.client.configured ? { method: "send_plan", args: [card.asked] } : null
    }

    onPickChanged: {
        if (!open || !pick || pick.state !== "ok") return
        picked = { to: pick.account, label: pick.label || "" }
        toField.text = ""
        // Not within the change that brought the pick.
        Qt.callLater(client.endRecipient)
    }
    onMarketIdChanged: reset()
    function reset() {
        picked = null
        toField.text = ""
        amountField.text = ""
        sendError = ""
        done = ""
    }

    function send() {
        busy = true
        sendError = ""
        done = ""
        client.sendZxmr(asked, function (err, job) {
            busy = false
            progress = ""
            // Kept for another try only when LEZ certainly has nothing: a second send would pay twice.
            const kept = err && job && !job.unsure
            if (!kept) reset()
            if (err) sendError = err
            else done = job && job.sent ? qsTr("Sent. %1.").arg(job.sent) : qsTr("Sent.")
        }, function (text) { progress = text })
    }

    LogosText { text: qsTr("To"); color: Theme.palette.textSecondary }
    LogosText {
        objectName: "sendRecipient"
        Layout.fillWidth: true
        visible: card.picked !== null
        text: card.picked ? (card.settled && card.plan && card.plan.toText ? card.plan.toText : card.picked.label) : ""
        font.weight: Theme.typography.weightMedium
        wrapMode: Text.Wrap
    }
    ActionRow {
        ActionButton {
            objectName: "chooseRecipient"
            text: card.picked ? qsTr("Choose another") : qsTr("Choose recipient")
            reason: !card.client.backendReady ? qsTr("The LEZ wallet can't be reached from here: paste an address instead.")
                  : card.busy ? qsTr("Waiting for LEZ…")
                  : card.pick && card.pick.state === "asking" ? (card.pick.via === "zxmr" ? qsTr("Reading your LEZ wallet's accounts…") : qsTr("Choose the recipient in your LEZ wallet."))
                  : ""
            onClicked: card.client.chooseRecipient()
        }
        ActionButton {
            objectName: "cancelRecipient"
            visible: card.choosing
            text: qsTr("Cancel")
            onClicked: card.client.endRecipient()
        }
    }
    // The wallet's accounts, while no wallet app answers the intent.
    Repeater {
        model: card.pick && card.pick.state === "choosing" ? card.pick.accounts : []
        delegate: LogosListRow {
            required property var modelData
            required property int index
            objectName: "recipient_" + index
            Layout.fillWidth: true
            title: modelData.label
            subtitle: modelData.unusable ? modelData.unusable : modelData.short || ""
            enabled: !modelData.unusable
            onClicked: card.client.pickAccount(modelData.ref)
        }
    }
    LogosText {
        objectName: "recipientFailed"
        Layout.fillWidth: true
        visible: card.pick !== null && card.pick.state === "failed"
        text: card.pick && card.pick.state === "failed" ? (card.pick.title ? card.pick.title + ". " : "") + (card.pick.error || "") : ""
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    LogosTextField {
        id: toField
        objectName: "sendTo"
        Layout.fillWidth: true
        enabled: !card.busy
        placeholderText: card.picked ? qsTr("Or paste another address") : qsTr("Or paste a LEZ address")
        onTextChanged: if (text.trim() !== "") card.picked = null
    }
    LogosText {
        objectName: "sendToError"
        Layout.fillWidth: true
        visible: text !== ""
        text: card.settled && card.plan ? card.plan.toError : ""
        color: Theme.palette.error
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    LogosText { text: qsTr("Amount"); color: Theme.palette.textSecondary }
    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small
        LogosTextField {
            id: amountField
            objectName: "sendAmount"
            Layout.fillWidth: true
            enabled: !card.busy
            placeholderText: "0.05"
        }
        LogosButton {
            objectName: "sendMax"
            compact: true
            text: qsTr("Max")
            enabled: !card.busy && card.settled && !!card.plan && !!card.plan.max
            onClicked: amountField.text = card.plan.max
        }
    }

    LogosText {
        objectName: "sendError"
        Layout.fillWidth: true
        visible: text !== ""
        text: card.sendError !== "" ? card.sendError : query.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "sendDone"
        Layout.fillWidth: true
        visible: text !== ""
        text: card.busy ? card.progress : card.done
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }

    ActionRow {
        ConfirmButton {
            objectName: "sendZxmr"
            primary: true
            text: qsTr("Review")
            confirmText: qsTr("Send")
            busy: card.busy
            detail: card.plan ? [card.plan.review, card.plan.creates, card.plan.source, card.plan.warning, card.plan.privacy].filter(s => s).join("\n\n") : ""
            reason: card.busy ? qsTr("Waiting for LEZ…")
                  : !card.settled ? qsTr("Checking…")
                  : query.error !== "" ? qsTr("This could not be checked: see above.")
                  : card.plan ? card.plan.reason : qsTr("Enter a recipient and an amount.")
            onConfirmed: card.send()
        }
        ActionButton {
            objectName: "sendClose"
            text: qsTr("Close")
            reason: card.busy ? qsTr("Waiting for LEZ…") : ""
            onClicked: { card.client.endRecipient(); card.reset(); card.closed() }
        }
    }
}
