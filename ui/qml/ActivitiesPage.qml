import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Activities: what the program waits for from the vault, each with
// its deadline and what can be done about it from here; then what happened to
// it. The operator's node does each duty on its server; where it does not
// exist yet the action is greyed out and says why.
Page {
    id: page

    required property ZxmrClient client
    property var vaults: []
    property var vault: null
    property var market: null
    signal vaultPicked(int id)

    title: vault ? qsTr("Activities · vault %1").arg(vault.id) : qsTr("Activities")
    subtitle: qsTr("What the vault owes the program, by when, and what it has done.")

    // The grant that lets zxmr_module sign for the reserve, in force.
    readonly property var automation: client.automation
    readonly property bool signs: automation !== null && automation.grants !== undefined && automation.grants.some(g => g.open)
    property string actionError: ""
    property string busyDeposit: ""

    onVisibleChanged: if (visible) client.readAutomation()

    VaultPicker { objectName: "activitiesPicker"; vaults: page.vaults; current: page.vault; onPicked: id => page.vaultPicked(id) }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 220
        visible: page.vault === null
        title: qsTr("This account operates no vault")
        message: qsTr("Its duties and history show here once it opens one.")
    }

    // What is due: a row each, `act` the action it allows.
    readonly property var items: {
        if (!vault || !market) return []
        const out = []
        const id = Z.num(vault.id)
        for (const r of client.redemptions) {
            if (Z.num(r.vault) !== id || Z.tag(r.status) !== "Pending") continue
            const b = Z.body(r.status)
            out.push({ tag: client.now > Z.num(b.deadline) ? qsTr("Overdue") : qsTr("Pay"), tone: client.now > Z.num(b.deadline) ? "bad" : "wait",
                       title: qsTr("Redemption #%1 · %2 XMR to %3").arg(r.id).arg(Z.xmr(r.amount, 4)).arg(Z.short(Z.addressString(r.address, market.source.network), 4)),
                       detail: qsTr("Pay it, then justify the spend."), deadline: b.deadline, act: "pay", id: r.id })
        }
        for (const d of client.deposits) {
            if (Z.num(d.vault) !== id) continue
            const b = Z.body(d.status), s = Z.tag(d.status)
            if (s === "AwaitingKeyImage")
                out.push({ tag: qsTr("Register"), tone: client.now > Z.num(b.deadline) ? "bad" : "wait",
                           title: qsTr("Key image for deposit #%1 · %2 XMR").arg(d.id).arg(Z.xmr(b.credit, 4)),
                           detail: qsTr("Proven by the depositor; minting waits for the key image."), deadline: b.deadline, act: "keyimage", id: d.id })
            else if (s === "AwaitingPayment")
                out.push({ tag: qsTr("Waiting"), tone: "info", title: qsTr("Deposit #%1 · %2 XMR requested").arg(d.id).arg(Z.xmr(d.requested, 4)),
                           detail: qsTr("The depositor pays the reserve; nothing to do until it is proven."), deadline: b.deadline, act: "none", id: d.id })
        }
        for (const h of client.handovers) {
            if (Z.num(h.from) !== id || ["Requested", "Accepted", "Paid"].indexOf(Z.tag(h.status)) < 0) continue
            out.push({ tag: qsTr("Handover"), tone: "wait", title: qsTr("Handover #%1 · %2 XMR").arg(h.id).arg(Z.xmr(h.amount, 4)),
                       detail: Z.tag(h.status), deadline: null, act: "none", id: h.id })
        }
        if (Z.num(vault.open_challenges) > 0)
            out.push({ tag: qsTr("Challenged"), tone: "bad", title: qsTr("%1 reported spends to justify").arg(vault.open_challenges),
                       detail: qsTr("Justify each spend before its deadline or the vault is slashed."), deadline: null, act: "justify", id: 0 })
        return out
    }

    // Why an action cannot be taken from here; "" when it can.
    function reasonFor(it) {
        if (it.act === "none") return qsTr("Nothing to do yet: it waits on someone else.")
        if (it.act === "keyimage") {
            if (!client.backendReady) return qsTr("zXMR's backend module is not running.")
            if (busyDeposit !== "") return qsTr("A key image is being registered.")
            if (client.automation === null) return qsTr("Reading zxmr_module's automation grant…")
            if (!signs) return qsTr("The reserve wallet signs it: grant zxmr_module on it in the Monero wallet app and open the wallet (Dashboard). zXMR never asks for the password.")
            return ""
        }
        if (it.act === "pay") return qsTr("The operator node builds, sends and justifies the payment (prepare_payout, justify_spend); that node does not exist yet, and this view has no call for it.")
        return qsTr("Justifying a spend needs the spend's transaction and its proofs, built by the operator node, which does not exist yet.")
    }

    Card {
        objectName: "dueCard"
        visible: page.vault !== null
        title: qsTr("Due now")
        subtitle: qsTr("What the program waits for from this vault. The deadline is the program's: missing it costs the vault collateral.")
        LogosText {
            objectName: "nothingDue"
            visible: page.items.length === 0
            text: qsTr("Nothing due.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.items
            delegate: ColumnLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: Theme.spacing.small
                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    Tone { Layout.alignment: Qt.AlignTop; text: modelData.tag; tone: modelData.tone }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        LogosText { Layout.fillWidth: true; text: modelData.title; wrapMode: Text.Wrap }
                        LogosText { Layout.fillWidth: true; text: modelData.detail; wrapMode: Text.Wrap; color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
                    }
                    LogosText {
                        Layout.alignment: Qt.AlignTop
                        visible: modelData.deadline !== null
                        text: modelData.deadline !== null ? Z.relative(modelData.deadline, page.client.now) : ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                }
                ConfirmButton {
                    objectName: "act_" + modelData.act + "_" + modelData.id
                    visible: modelData.act !== "none"
                    text: modelData.act === "keyimage" ? qsTr("Register the key image") : modelData.act === "pay" ? qsTr("Pay it") : qsTr("Justify the spends")
                    confirmText: qsTr("Sign and register")
                    detail: qsTr("The reserve wallet signs the key image of deposit #%1 with its spend key, through zxmr_module's grant, and it is sent to LEZ.").arg(modelData.id)
                    reason: page.reasonFor(modelData)
                    busy: page.busyDeposit !== ""
                    primary: true
                    onConfirmed: {
                        page.actionError = ""
                        page.busyDeposit = String(modelData.id)
                        page.client.call("register_deposit_key_image", [Z.num(modelData.id), ""], function (err) {
                            page.busyDeposit = ""
                            if (err) page.actionError = err
                            else page.client.refresh()
                        }, 0)
                    }
                }
            }
        }
        LogosText {
            objectName: "actionError"
            Layout.fillWidth: true
            visible: page.actionError !== ""
            text: page.actionError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        Gap {
            message: qsTr("Your node's own log (what it sent, its fees, when it was last seen) needs the operator node, which does not exist yet; Basecamp cannot reach a server's Logos core either.")
        }
    }

    readonly property var history: vault ? Z.vaultHistory(vault, client.deposits, client.redemptions, client.handovers) : []

    Card {
        objectName: "historyCard"
        visible: page.vault !== null
        title: qsTr("History")
        subtitle: qsTr("Deposits minted, redemptions paid, handovers and liquidations, newest first within each kind. The program keeps no time for them.")
        LogosText {
            visible: page.history.length === 0
            text: qsTr("Nothing has happened yet.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.history
            delegate: RowLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: Theme.spacing.medium
                Tone { Layout.alignment: Qt.AlignTop; text: modelData.kind; tone: modelData.tone }
                LogosText { Layout.fillWidth: true; wrapMode: Text.Wrap; text: qsTr("#%1 · %2").arg(modelData.id).arg(modelData.text) }
            }
        }
    }
}
