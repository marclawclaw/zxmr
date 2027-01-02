import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Activities: what the program waits for from the vault, each with
// its deadline and what can be done about it from here; then what happened to
// it. The node registers key images by itself while it may use the reserve
// wallet; the person starts the other duties, and the node signs them; an action this app does not make itself is greyed out and says why.
Page {
    id: page

    required property ZxmrClient client
    property var vaults: []
    property var vault: null
    property var market: null
    signal vaultPicked(int id)

    title: vault ? qsTr("Activities · vault %1").arg(vault.id) : qsTr("Activities")
    subtitle: qsTr("What the vault owes the program, by when, and what it has done.")

    // The permission that lets your node sign for the reserve, in force.
    readonly property var automation: client.automation
    readonly property bool signs: automation !== null && automation.grants !== undefined && automation.grants.some(g => g.open)
    property string actionError: ""
    property string busyDeposit: ""

    onVisibleChanged: if (visible) { client.readAutomation(); client.readPayouts() }
    readonly property bool payoutsReadable: visible && client.backendReady && (client.config.programId || "") !== ""
    onPayoutsReadableChanged: if (payoutsReadable) client.readPayouts()

    // Why your node cannot sign with the reserve wallet; "" when it can.
    readonly property string signReason: {
        if (client.automation === null) return qsTr("Checking whether your node may sign for the reserve wallet…")
        if (signs) return ""
        // Access that has ended says so (zxmr_module's words), and where to renew it.
        const e = client.expiry
        if (e && e.state === "expired")
            return qsTr("%1: renew it with the button at the top of this page, then open the wallet.").arg(e.title)
        return qsTr("Your node signs it with the reserve wallet: allow that in the Monero wallet app and open the wallet (see the Dashboard).")
    }

    VaultPicker { objectName: "activitiesPicker"; vaults: page.vaults; current: page.vault; onPicked: id => page.vaultPicked(id) }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 220
        visible: page.vault === null
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.emptyTitle(qsTr("This account operates no vault"))
        message: page.client.unread ? "" : qsTr("Its duties and history show here once it opens one.")
    }

    // What is due: a row each, `act` the action it allows.
    readonly property var items: {
        if (!vault || !market) return []
        const out = []
        const id = Z.num(vault.id)
        for (const r of client.redemptions) {
            if (Z.num(r.vault) !== id) continue
            // Paid too late to count, the payment still has to account for the vault's XMR it spent.
            if (Z.tag(r.status) === "Defaulted" && paidRecord(r.id))
                out.push({ tag: qsTr("Late"), tone: "bad", title: qsTr("Redemption #%1 · %2 XMR, paid late").arg(r.id).arg(Z.xmr(r.amount, 4)),
                           detail: qsTr("The redeemer was paid from your collateral. Prove your payment all the same: a spend of the reserve that is not accounted for can be reported, and the vault slashed."),
                           deadline: null, act: "pay", id: r.id, redemption: r })
            if (Z.tag(r.status) !== "Pending") continue
            const b = Z.body(r.status)
            out.push({ tag: client.now > Z.num(b.deadline) ? qsTr("Overdue") : qsTr("Pay"), tone: client.now > Z.num(b.deadline) ? "bad" : "wait",
                       title: qsTr("Redemption #%1 · %2 XMR to %3").arg(r.id).arg(Z.xmr(r.amount, 4)).arg(Z.short(Z.addressString(r.address, market.source.network), 4)),
                       detail: qsTr("Pay it from the reserve wallet, then prove the payment on LEZ, both before the deadline."), deadline: b.deadline, act: "pay", id: r.id, redemption: r })
        }
        for (const d of client.deposits) {
            if (Z.num(d.vault) !== id) continue
            const b = Z.body(d.status), s = Z.tag(d.status)
            if (s === "AwaitingKeyImage" && Z.tag(vault.status) !== "Active")
                out.push({ tag: qsTr("Closed"), tone: "info", title: qsTr("Deposit #%1 · %2 XMR, not minted").arg(d.id).arg(Z.xmr(b.credit, 4)),
                           detail: qsTr("This vault is no longer active, so nothing can be registered: the depositor takes its collateral instead."), deadline: null, act: "none", id: d.id })
            else if (s === "AwaitingKeyImage")
                out.push({ tag: qsTr("Register"), tone: client.now > Z.num(b.deadline) ? "bad" : "wait",
                           title: qsTr("Key image for deposit #%1 · %2 XMR").arg(d.id).arg(Z.xmr(b.credit, 4)),
                           detail: keyImageDetail(d.id), deadline: b.deadline, act: "keyimage", id: d.id })
            else if (s === "AwaitingPayment" && client.now > Z.num(b.deadline)) {
                // Past its grace, releasing it frees the capacity it holds; until then a payment may still be proven.
                // A liquidated vault's collateral cannot be swept while it waits either; LEZ then takes the release
                // later still, once the vault's payouts have started and payments to it can no longer be proven.
                const from = Z.releasableAt(b.deadline, market), due = client.now > from, active = Z.tag(vault.status) === "Active"
                const bond = client.collateral(market, vault.collateral_index, d.bond)
                out.push({ tag: qsTr("Unpaid"), tone: "info", title: qsTr("Deposit #%1 · %2 XMR, not paid in time").arg(d.id).arg(Z.xmr(d.requested, 4)),
                           detail: due && !active ? qsTr("No payment was proven. Release it so that the vault can be finished: its bond of %1 comes to you. LEZ refuses it until the vault's payouts have started and the time to prove payments after that has passed.").arg(bond)
                                 : due ? qsTr("No payment was proven. Release it to take new deposits with the capacity it holds: its bond of %1 comes to you.").arg(bond)
                                 : !active ? qsTr("No payment was proven. LEZ releases it once the vault's payouts have started and the time to prove payments after that has passed: its bond of %1 then comes to you.").arg(bond)
                                       : qsTr("A payment already made can still be proven. After that you can release the capacity it holds, and its bond of %1 comes to you.").arg(bond),
                           deadline: due || !active ? null : from, act: due ? "release" : "none", active: active, id: d.id })
            }
            else if (s === "AwaitingPayment")
                out.push({ tag: qsTr("Waiting"), tone: "info", title: qsTr("Deposit #%1 · %2 XMR requested").arg(d.id).arg(Z.xmr(d.requested, 4)),
                           detail: qsTr("The depositor pays the reserve; nothing to do until it is proven."), deadline: b.deadline, act: "none", id: d.id })
        }
        for (const h of client.handovers) {
            if (Z.num(h.from) !== id || ["Requested", "Accepted", "Paid"].indexOf(Z.tag(h.status)) < 0) continue
            out.push({ tag: qsTr("Handover"), tone: "wait", title: qsTr("Handover #%1 · %2 XMR").arg(h.id).arg(Z.xmr(h.amount, 4)),
                       detail: Z.tag(h.status), deadline: null, act: "none", id: h.id })
        }
        // While the vault can still be slashed for it: active, or liquidated at a capped rate with collateral left.
        // A theft liquidation is final, whatever report is still open.
        const gone = vault.status ? vault.status.Liquidated : undefined
        const slashable = Z.tag(vault.status) === "Active" || (gone && gone.cap_per_xmr != null && !gone.swept)
        if (slashable && Z.num(vault.open_challenges) > 0)
            out.push({ tag: qsTr("Challenged"), tone: "bad", title: qsTr("%1 reported spends to justify").arg(vault.open_challenges),
                       detail: qsTr("Justify each spend before its deadline or the vault is slashed."), deadline: null, act: "justify", id: 0 })
        return out
    }

    // What the node said when it could not register `deposit`'s key image by itself, or could not look for
    // what is due; "" when nothing failed.
    function keyImageError(deposit) {
        const failed = automation && automation.keyImageErrors ? automation.keyImageErrors : []
        const f = failed.find(x => Z.num(x.deposit) === Z.num(deposit))
        return f ? f.error : automation && automation.keyImagesError ? automation.keyImagesError : ""
    }
    function keyImageDetail(deposit) {
        if (!signs) return qsTr("Proven by the depositor; minting waits for the key image.")
        const error = keyImageError(deposit)
        return error === "" ? qsTr("Your node registers it by itself, usually within a minute. The operator account pays the LEZ fee.")
                            : qsTr("Your node could not register it yet and keeps trying: %1").arg(error)
    }

    function paidRecord(id) {
        const p = client.payouts
        return p !== null && p.program === (client.config.programId || "") && p.payouts !== undefined && p.payouts[String(id)] !== undefined
    }

    // The rows by name, a value that changes only when a row comes or goes: a refresh then updates the rows
    // in place, and does not close what the person has open in one.
    readonly property string rowNames: items.map(it => it.act + "_" + it.id).join(",")
    readonly property var rows: rowNames === "" ? [] : rowNames.split(",")
    readonly property var noItem: ({ tag: "", tone: "", title: "", detail: "", deadline: null, act: "none", id: 0 })
    function itemOf(name) { return items.find(it => it.act + "_" + it.id === name) || noItem }

    // A redemption is paid only on what the bridge holds now: another may have settled it meanwhile. And the
    // node registers key images by itself.
    Timer {
        interval: 20000
        repeat: true
        running: page.visible && !page.client.fixtureMode && page.items.some(it => it.act === "pay" || it.act === "keyimage")
        onTriggered: { page.client.refresh(); page.client.readAutomation() }
    }

    readonly property string firstAction: {
        for (const it of items) if (it.act !== "none" && !nodeDoes(it) && reasonFor(it) === "") return it.act + "_" + it.id
        for (const it of items) if (it.act !== "none" && !nodeDoes(it)) return it.act + "_" + it.id
        return ""
    }

    // The node is on it: there is nothing for the person to press.
    function nodeDoes(it) { return it.act === "keyimage" && signs && keyImageError(it.id) === "" && busyDeposit !== String(it.id) }

    // Why an action cannot be taken from here; "" when it can.
    function reasonFor(it) {
        if (it.act === "none") return qsTr("Nothing to do yet: it waits on someone else.")
        if (it.act === "keyimage") {
            if (!client.backendReady) return qsTr("The app cannot reach the Monero wallet app right now.")
            if (busyDeposit !== "") return qsTr("A key image is being registered.")
            return signReason
        }
        // A redemption says it itself (RedemptionDue).
        if (it.act === "pay" || it.act === "release") return ""
        return qsTr("Your node builds the proofs for a reported spend and justifies it; this page shows when one is due.")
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
            model: page.rows
            delegate: ColumnLayout {
                id: row
                required property string modelData
                readonly property var item: page.itemOf(modelData)
                Layout.fillWidth: true
                spacing: Theme.spacing.small
                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    Tone { Layout.alignment: Qt.AlignTop; visible: row.item.tone === "bad"; text: row.item.tag; tone: row.item.tone }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        LogosText { Layout.fillWidth: true; text: row.item.title; wrapMode: Text.Wrap }
                        LogosText { Layout.fillWidth: true; text: row.item.detail; wrapMode: Text.Wrap; color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
                    }
                    LogosText {
                        Layout.alignment: Qt.AlignTop
                        visible: row.item.deadline !== null
                        text: row.item.deadline !== null ? Z.relative(row.item.deadline, page.client.now) : ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                }
                Loader {
                    Layout.fillWidth: true
                    active: row.item.act === "pay" && row.item.redemption !== undefined
                    visible: active
                    sourceComponent: RedemptionDue {
                        client: page.client
                        redemption: row.item.redemption
                        vault: page.vault
                        market: page.market
                        signReason: page.signReason
                        primary: page.firstAction === "pay_" + row.item.id
                    }
                }
                ConfirmButton {
                    objectName: "releaseDeposit_" + row.item.id
                    visible: row.item.act === "release"
                    client: page.client
                    spend: [{ spend: "cancel_deposit" }]
                    text: qsTr("Release the deposit")
                    detail: qsTr("Deposit #%1 is cancelled for good: a payment for it can no longer be proven. %2 bond comes to your account.").arg(row.item.id).arg(row.item.active === false ? qsTr("Its") : qsTr("Its capacity is free again and its"))
                    busy: page.busyDeposit !== ""
                    primary: page.firstAction === "release_" + row.item.id
                    onConfirmed: {
                        page.actionError = ""
                        page.busyDeposit = String(row.item.id)
                        page.client.submit("cancel_deposit", { op: "cancel_deposit", deposit: Z.num(row.item.id) }, [], function (err) {
                            page.busyDeposit = ""
                            if (err) page.actionError = err
                        })
                    }
                }
                ConfirmButton {
                    objectName: "act_" + row.item.act + "_" + row.item.id
                    client: page.client
                    spend: [{ spend: "register_deposit_key_image" }]
                    visible: row.item.act !== "none" && row.item.act !== "pay" && row.item.act !== "release" && !page.nodeDoes(row.item)
                    text: row.item.act === "keyimage" ? qsTr("Register the key image") : qsTr("Justify the spends")
                    confirmText: qsTr("Sign and register")
                    detail: qsTr("Your node signs the key image of deposit #%1 with the reserve wallet's spend key and sends it to LEZ.").arg(row.item.id)
                    reason: page.reasonFor(row.item)
                    busy: page.busyDeposit !== ""
                    // One primary: the first thing that can be done.
                    primary: page.firstAction === row.item.act + "_" + row.item.id
                    onConfirmed: {
                        page.actionError = ""
                        page.busyDeposit = String(row.item.id)
                        page.client.callJob("register_deposit_key_image", [Z.num(row.item.id), ""], function (err) {
                            page.busyDeposit = ""
                            if (err) page.actionError = err
                            else page.client.refresh()
                        })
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
    }

    readonly property var history: vault ? Z.vaultHistory(vault, client.deposits, client.redemptions, client.handovers, a => client.collateral(market, vault.collateral_index, a)) : []

    Card {
        objectName: "historyCard"
        visible: page.vault !== null
        title: qsTr("History")
        subtitle: qsTr("Deposits minted, redemptions paid, handovers and liquidations.")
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
                LogosText {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: qsTr("%1 #%2 · %3").arg(modelData.kind).arg(modelData.id).arg(modelData.text)
                    color: modelData.tone === "bad" ? Theme.palette.error : Theme.palette.text
                }
            }
        }
    }
}
