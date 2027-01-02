import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// What an operator does about one pending redemption: pay it from the reserve wallet (the Monero
// wallet app shows the payment, the person confirms it there), then prove the payment on LEZ once
// the attestation has it deep enough. Until it is proven the program counts it unpaid, and after
// the deadline pays the redeemer from the vault's collateral.
//
// Paying twice pays twice, so the backend keeps a record of each payment (`client.payouts`): a
// payment asked for and never answered is not offered again until the person says what became of it.
ColumnLayout {
    id: due

    required property ZxmrClient client
    required property var redemption
    required property var vault
    required property var market
    // The reserve wallet is open and zxmr_module may sign with it; else why not, and how to.
    property string signReason: ""
    property bool primary: false

    readonly property int id: Z.num(redemption.id)
    readonly property string network: market ? market.source.network : ""
    readonly property string address: Z.addressString(redemption.address, network)
    readonly property string reserve: Z.addressString(vault.reserve_address, network)
    readonly property string amountText: Z.xmr(redemption.amount, 12).replace(/,/g, "") + " XMR"
    readonly property real now: client.now
    readonly property bool late: Z.tag(redemption.status) !== "Pending"
    readonly property bool overdue: !late && now > Z.num(Z.body(redemption.status).deadline)
    readonly property int needed: market ? Z.num(market.params.min_confirmations) : 0

    readonly property var records: client.payouts && client.payouts.program === (client.config.programId || "") ? client.payouts : null
    readonly property var record: records && records.payouts ? records.payouts[String(id)] || null : null
    readonly property var flow: client.payout && Z.num(client.payout.redemption) === id ? client.payout : null
    readonly property bool working: flow !== null && (flow.state === "working" || flow.state === "waiting")
    readonly property bool paid: record !== null && record.state === "paid"
    readonly property bool unsure: !working && record !== null && record.state === "asked"
    readonly property bool payable: !working && !late && record === null

    // How deep the attestation has the payment: -1 until read.
    property int placed: -1
    property string placedError: ""
    readonly property var proof: paid ? client.proofs[record.txid] || null : null
    readonly property bool proving: proof !== null && proof.working
    readonly property string error: proof !== null ? proof.error : ""
    property bool byHand: false

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    function order() {
        return { redemption: id, reserve: reserve, address: address, amount: String(redemption.amount) }
    }

    function readPlaced() {
        if (!paid) return
        const txid = record.txid
        client.evidence(txid, function (err, e) {
            if (!due.paid || due.record.txid !== txid) return
            due.placedError = err || ""
            due.placed = !err && e && e.attested ? Z.num(e.attested.confirmations) : 0
        })
    }
    readonly property bool fresh: client.fixtureMode || now - client.recordsAt < 60000
    onPaidChanged: { placed = -1; placedError = ""; readPlaced() }
    onVisibleChanged: if (visible) readPlaced()
    Component.onCompleted: readPlaced()
    Timer {
        interval: 15000
        repeat: true
        running: due.visible && due.paid && !due.proving && due.placed < due.needed
        onTriggered: due.readPlaced()
    }

    // The person's own entry may be mistaken; what the wallet sent takes a while to be in a block, and only
    // after long is it worth asking whether it went lost.
    readonly property bool replaceable: paid && !proving
        && (Z.num(record.at) === 0 ? error !== "" || placedError !== "" : placedError !== "" && now - Z.num(record.at) > 1800000)

    // The wallet that pays: the one that holds the reserve, and what it can spend now (piconero; -1 when not known).
    readonly property var wallet: client.walletOfReserve(reserve)
    readonly property var balance: wallet !== null && client.reserveBalance && client.reserveBalance.state === "ok"
                                   && client.reserveBalance.wallet === wallet.name ? client.reserveBalance : null
    readonly property real spendable: balance !== null ? Z.num(Z.parseXmr(balance.unlockedXmr) || -1) : -1
    readonly property bool lacking: spendable >= 0 && spendable <= Z.num(redemption.amount)

    readonly property string unprovable: client.roleReason("operator", ["justify_spend"])
    // Also what would stop the proof: XMR paid and not proven is lost to the vault.
    readonly property string payReason:
        !client.backendReady ? qsTr("The app cannot reach the Monero wallet app right now.")
      : unprovable !== "" ? unprovable
      : records === null ? qsTr("Reading the payments already made…")
      : records.state !== "ok" ? qsTr("%1, so it cannot tell whether this one was made.").arg(records.error)
      : !fresh ? qsTr("Reading again whether it is still due…")
      : reserve === "" || address === "" ? qsTr("The addresses could not be read yet.")
      : client.payoutBusy ? qsTr("Another redemption is being paid: one payment at a time.")
      : client.payBusy ? qsTr("A deposit is being paid from your wallet: one payment at a time.")
      : client.reserves !== null && client.reserves.state === "ok" && wallet === null
            ? qsTr("No open wallet holds this vault's reserve. Restore or open it in the Monero wallet app first.")
      : !lacking ? ""
      : Z.num(Z.parseXmr(balance.balanceXmr)) > Z.num(redemption.amount)
            ? qsTr("The reserve can spend %1 XMR now; this needs %2 plus the fee. What it has just received unlocks after 10 Monero blocks (about 20 min).").arg(balance.unlockedXmr).arg(amountText)
            : qsTr("The reserve has %1 XMR; this needs %2 plus the fee.").arg(balance.balanceXmr).arg(amountText)

    readonly property string proveReason:
        proving ? ""
      : signReason !== "" ? signReason
      : placedError !== "" ? qsTr("Your node does not find the payment in a Monero block yet.")
      : placed < 0 ? qsTr("Checking how deep LEZ has the payment…")
      : placed < needed ? qsTr("LEZ has %1 of the %2 confirmations it needs. New Monero blocks count once their challenge window has passed.").arg(placed).arg(needed) : ""

    // What became of the last try to pay.
    readonly property string flowText: {
        const f = flow
        if (!f) return ""
        const wallet = f.wallet || qsTr("the reserve wallet")
        if (f.state === "waiting") return f.step === "unlock" ? qsTr("Unlock %1 in the Monero wallet app.").arg(wallet)
                                                              : qsTr("Review and send it in the Monero wallet app: exactly %1, the fee on top.").arg(amountText)
        if (f.state === "working") return qsTr("Preparing exactly %1 from %2…").arg(amountText).arg(wallet)
        if (f.state === "needs_wallet") return qsTr("%1. Open the reserve wallet in the Monero wallet app, then pay again.").arg(f.error)
        if (f.state === "cancelled") return qsTr("Cancelled: nothing was sent.")
        if (f.state === "failed") return f.step === "done" ? f.error
            // The app's bare refusal: it shows one payment at a time.
            : f.step === "review" && f.error === "failed" ? qsTr("Not paid, nothing was sent: the Monero wallet app did not show the payment. If it still shows an earlier one, close that there, then pay again.")
            : qsTr("Not paid, nothing was sent: %1.").arg(f.error)
        return ""
    }
    readonly property bool flowFailed: flow !== null && flow.state === "failed"

    LogosText {
        objectName: "payoutFlow_" + due.id
        Layout.fillWidth: true
        visible: due.flowText !== ""
        text: due.flowText
        wrapMode: Text.Wrap
        color: due.flowFailed ? Theme.palette.error : Theme.palette.textSecondary
    }

    ConfirmButton {
        objectName: "act_pay_" + due.id
        visible: due.payable
        text: qsTr("Pay it")
        confirmText: qsTr("Open the Monero wallet")
        detail: due.overdue ? qsTr("Its deadline has passed: anyone may have the redeemer paid from the vault's collateral at any moment, and this payment would then be lost to you. To pay it all the same, the Monero wallet app shows a payment of exactly %1 from the reserve wallet, to send there.").arg(due.amountText)
                            : qsTr("The Monero wallet app shows a payment of exactly %1 from the reserve wallet to %2. Nothing is sent until you confirm it there.").arg(due.amountText).arg(Z.short(due.address, 6))
        reason: due.payReason
        primary: due.primary
        onConfirmed: due.client.payRedemption(due.order())
    }

    LogosText {
        objectName: "payoutUnsure_" + due.id
        Layout.fillWidth: true
        visible: due.unsure
        text: qsTr("The Monero wallet was asked to pay this and did not say how it ended, so it may have gone out. Look for a payment of %1 in the wallet's activity before paying again: paying twice pays twice.").arg(due.amountText)
        wrapMode: Text.Wrap
        color: Theme.palette.warning
    }
    ActionButton {
        objectName: "act_check_" + due.id
        visible: due.unsure && due.flow !== null && due.flow.state === "uncertain"
        text: qsTr("Check the payment again")
        onClicked: due.client.checkPayout()
    }
    ConfirmButton {
        objectName: "act_unsent_" + due.id
        visible: due.unsure
        text: qsTr("It was not sent")
        confirmText: qsTr("It is not in the wallet's activity")
        detail: qsTr("zXMR forgets this payment and lets you pay again. If it did go out, you would pay twice.")
        onConfirmed: due.client.forgetPayout(due.order())
    }

    // Paid outside zXMR, or found in the wallet's activity.
    ActionButton {
        objectName: "act_byhand_" + due.id
        visible: due.payable && !due.byHand
        text: qsTr("I already paid it")
        onClicked: due.byHand = true
    }
    LogosText {
        Layout.fillWidth: true
        visible: due.unsure || (due.payable && due.byHand)
        text: qsTr("If one transaction paid several redemptions, enter it on each of them before you prove it: a transaction can be proven only once.")
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }
    RowLayout {
        Layout.fillWidth: true
        visible: due.unsure || (due.payable && due.byHand)
        spacing: Theme.spacing.small
        LogosTextField {
            id: txid
            objectName: "payoutTxid_" + due.id
            Layout.fillWidth: true
            placeholderText: qsTr("The payment's transaction id, from the Monero wallet's activity")
        }
    }
    ActionButton {
        objectName: "act_note_" + due.id
        visible: due.unsure || (due.payable && due.byHand)
        text: qsTr("Use this payment")
        reason: !/^[0-9a-fA-F]{64}$/.test(txid.text.trim()) ? qsTr("Enter the transaction id: 64 hexadecimal digits.")
              : !due.client.backendReady ? qsTr("The app cannot reach your node right now.") : ""
        onClicked: due.client.notePayout(due.order(), txid.text.trim())
    }

    Field {
        objectName: "payoutPaid_" + due.id
        visible: due.paid
        label: qsTr("Paid in")
        value: due.paid ? Z.short(due.record.txid, 8) : ""
        copyValue: due.paid ? due.record.txid : ""
        copyable: true
    }
    ConfirmButton {
        objectName: "act_prove_" + due.id
        client: due.client
        role: "operator"
        spend: [{ spend: "justify_spend" }]
        visible: due.paid
        text: qsTr("Prove the payment")
        confirmText: qsTr("Prove it on LEZ")
        detail: qsTr("Your node proves the payment and its change with the reserve wallet, in several LEZ transactions. The redemption is settled once the last one is in.")
        reason: due.proveReason
        busy: due.proving
        busyText: ""
        primary: due.primary
        onConfirmed: due.client.proveRedemption(Z.num(due.vault.id), due.record.txid)
    }
    ConfirmButton {
        objectName: "act_wrong_" + due.id
        visible: due.replaceable
        text: qsTr("Use another transaction")
        confirmText: qsTr("Forget this one")
        detail: qsTr("zXMR forgets that this redemption was paid in %1. Do this only if that transaction did not pay it: zXMR then offers to pay it, and paying twice pays twice.").arg(due.paid ? Z.short(due.record.txid, 8) : "")
        onConfirmed: due.client.forgetPayout(due.order())
    }
    LogosText {
        objectName: "proveNote_" + due.id
        Layout.fillWidth: true
        visible: due.proving
        text: due.proof !== null && due.proof.note !== "" ? due.proof.note : qsTr("Proving the payment on LEZ…")
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
    }
    LogosText {
        objectName: "proveError_" + due.id
        Layout.fillWidth: true
        visible: due.error !== ""
        text: due.error
        wrapMode: Text.Wrap
        color: Theme.palette.error
    }
}
