import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Curate · Operators: what is waiting for the curator first (the vaults operators registered
// and wait for approval on, approving an operator, approvals on the timelock), then one list
// of the operators with their vaults: what
// each owes against its cap, its ratio and what is due, with Flag or Liquidate in a
// row only when the rules allow it, and Change cap and Remove. Approving and raising
// a cap wait out the timelock; lowering a cap and removing apply at once, and each
// says so before it is sent.
CuratePage {
    id: page

    readonly property var operators: view ? view.operators : []
    // One entry per active vault of each operator (the first carries the operator's
    // own actions), or one for an operator with none.
    readonly property var entries: {
        const out = []
        for (const op of operators) {
            const mine = vaults.filter(v => Z.hex(v.operator) === op.operator && Z.tag(v.status) === "Active")
            if (mine.length === 0) out.push({ op: op, vault: op.vault === null ? null : client.vault(op.vault), first: true, curatorReason: curatorReason })
            else mine.forEach((v, i) => out.push({ op: op, vault: v, first: i === 0, curatorReason: curatorReason }))
        }
        return out
    }

    title: qsTr("Operators")
    subtitle: market ? (canAct ? qsTr("%1: your node watches every vault, executes due changes and liquidates when a ratio breaks. Approvals and caps are yours: raising risk waits out the %2 timelock.")
                                   .arg(marketName).arg(Z.duration(market.params.timelock))
                             : qsTr("%1: its operators, their vaults and what is due, as the market holds them.").arg(marketName))
                     : qsTr("The operators of the markets on this bridge.")

    function nameLine(op) { return client.nameOf(op) }

    function approve() {
        const people = view ? view.applicants : []
        const options = [{ value: "", label: people.length > 0 ? qsTr("Choose an operator") : qsTr("No operator has opened a vault yet") }]
            .concat(people.map(a => ({ value: a.operator,
                label: client.nameOf(a.operator) + " · " + (a.vaults.length === 1 ? qsTr("runs a vault in market %1").arg(a.vaults[0])
                                                                                    : qsTr("runs vaults in markets %1").arg(a.vaults.join(", "))) })))
        ask({
            title: qsTr("Approve an operator"),
            intro: qsTr("The operator's vault takes deposits, up to the cap, once the approval is in force: the operator registers it itself, before or after, with its own reserve and collateral. Approval waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "operator", label: qsTr("Operator"), options: options, other: qsTr("Another operator (paste its account)"),
                  hint: qsTr("Operators that run a vault elsewhere on this bridge are listed. For one that is not, paste its account.") },
                { key: "cap", label: qsTr("Cap"), suffix: "XMR", hint: qsTr("The most its vault may owe, deposits in progress and handovers accepted included.") }
            ],
            request: v => page.planRequest("approve", { operator: v.operator, cap: v.cap })
        })
    }

    function changeCap(row) {
        ask({
            title: qsTr("Change the cap of %1").arg(client.nameOf(row.operator)),
            intro: qsTr("Now %1 XMR. Lowering a cap applies at once (its vault keeps what it owes but takes no deposits beyond it); raising it waits out the timelock (%2).")
                       .arg(Z.xmr(row.approval.cap, 4)).arg(Z.duration(market.params.timelock)),
            fields: [{ key: "cap", label: qsTr("New cap"), suffix: "XMR", value: Z.xmr(row.approval.cap, 12) }],
            request: v => page.planRequest("cap", { operator: row.operator, cap: v.cap })
        })
    }

    // A vault's duty: flag it, liquidate it, liquidate it at its exit deadline.
    function duty(v, which) {
        const titles = { flag: qsTr("Flag %1"), liquidate: qsTr("Liquidate %1"), liquidateExited: qsTr("Liquidate %1 at its exit deadline"), settleExit: qsTr("Settle %1") }
        const actions = { flag: "flag", liquidate: "liquidate", liquidateExited: "liquidate_exited", settleExit: "settle_exit" }
        ask({
            title: titles[which].arg(client.nameOf(v.operator) + ", vault " + v.id),
            fields: [],
            request: x => page.planRequest(actions[which], { vault: v.id })
        })
    }

    function remove(row) {
        ask({
            title: qsTr("Remove %1").arg(client.nameOf(row.operator)),
            fields: [],
            request: v => page.planRequest("remove", { operator: row.operator })
        })
    }

    // ── What the curator may do first ───────────────────────────────────
    CurateWaitingCard {
        objectName: "waitingVaultsCard"
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        onAct: spec => page.ask(spec)
    }

    Card {
        objectName: "approveCard"
        visible: page.market !== null
        title: qsTr("Approve an operator")
        subtitle: page.market ? qsTr("You propose an approval and a cap; it waits out the timelock (%1); then anyone, or your node, executes it. An operator that registered a vault is on the list above; to approve one that has not, choose or paste its account here. Its vault takes deposits, up to the cap, once the approval is in force.").arg(Z.duration(page.market.params.timelock)) : ""
        ActionRow {
            reason: page.curatorReason
            showReason: false
            ActionButton {
                objectName: "approveOperator"
                text: qsTr("Approve an operator")
                primary: true
                onClicked: page.approve()
            }
        }
    }

    CuratePendingCard {
        objectName: "approvalChanges"
        hideWhenEmpty: true
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        kinds: ["ApproveOperator"]
        title: qsTr("Approvals waiting on the timelock")
        subtitle: qsTr("Proposed, not applied. Once an approval is executed the operator's vault takes deposits, up to the cap.")
        onAct: spec => page.ask(spec)
    }

    // ── The operators and their vaults ──────────────────────────────────
    Card {
        objectName: "operatorsCard"
        visible: page.market !== null
        title: qsTr("Operators and their vaults")
        subtitle: qsTr("A cap is the most an operator's vault may owe. Flag and Liquidate appear when the rules allow them: anyone may do each, and your node does when it is due. Raising a cap waits out the timelock; lowering one, and removing an operator, apply at once.")

        LogosText {
            visible: page.view !== null && page.entries.length === 0
            text: qsTr("No operator is approved yet.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.entries
            delegate: ColumnLayout {
                id: orow
                required property var modelData
                readonly property var op: modelData.op
                readonly property var v: modelData.vault
                // (a vault of the market shown: while the market changes, the list is the last one's for a moment)
                readonly property bool active: v !== null && v !== undefined && page.market !== null && Z.num(v.market) === Z.num(page.market.id) && Z.tag(v.status) === "Active"
                // What the module says of the vault (curate_view), for an active one.
                readonly property var info: active && page.view && page.view.vaults[v.id] ? page.view.vaults[v.id] : null
                readonly property var acts: info !== null ? info.actions : null
                readonly property var next: info !== null ? info.next : null
                readonly property alias flagButton: flagBtn
                readonly property alias liquidateButton: liqBtn
                readonly property alias exitButton: exitBtn
                readonly property alias settleButton: settleBtn
                readonly property alias editButton: capBtn
                readonly property alias alsoButton: removeBtn
                objectName: modelData.first ? "operator_" + op.operator : "operator_" + op.operator + "_vault" + (v ? v.id : "")
                Layout.fillWidth: true
                spacing: Theme.spacing.tiny

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    LogosText {
                        Layout.fillWidth: true
                        text: page.client.nameOf(orow.op.operator) + (orow.v ? qsTr(" · vault %1").arg(orow.v.id) : "")
                        font.weight: Theme.typography.weightBold
                        wrapMode: Text.Wrap
                    }
                }
                LogosText {
                    objectName: "operatorLine"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: {
                        const cap = orow.op.approval ? qsTr("Cap %1 XMR").arg(Z.xmr(orow.op.approval.cap, 4)) : qsTr("No longer approved: it winds down and takes no deposits")
                        if (!orow.v) return cap + " · " + qsTr("no vault yet: it registers one itself")
                        return cap + " · " + qsTr("owes %1 XMR").arg(Z.xmr(Z.vaultOwed(orow.v), 2))
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    visible: orow.info !== null
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "operatorRatio"
                        text: orow.info ? qsTr("Ratio %1").arg(orow.info.ratio) : ""
                        color: orow.info && orow.info.ratioTone === "bad" ? Theme.palette.error : orow.info && orow.info.ratioTone === "wait" ? Theme.palette.warning : Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    LogosText {
                        objectName: "operatorDuties"
                        Layout.fillWidth: true
                        text: orow.info ? "· " + orow.info.duties + (orow.next && orow.next.due !== null ? " · " + orow.next.text : "") : ""
                        color: orow.next && orow.next.tone === "bad" ? Theme.palette.error : orow.next && orow.next.tone === "wait" ? Theme.palette.warning : Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
                LogosText {
                    objectName: "operatorWinding"
                    Layout.fillWidth: true
                    visible: !orow.active && orow.op.winding !== null
                    text: orow.op.windingText
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
                LogosText {
                    objectName: "rowPending"
                    Layout.fillWidth: true
                    visible: orow.op.pending !== ""
                    text: orow.op.pending
                    color: Theme.palette.warning
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                ActionRow {
                    // Said once, at the top of the page.
                    reason: orow.modelData.curatorReason
                    showReason: false
                    ActionButton {
                        id: flagBtn
                        objectName: "dutyFlag"
                        text: qsTr("Flag")
                        primary: visible
                        visible: orow.acts !== null && orow.acts.flag === ""
                        onClicked: page.duty(orow.v, "flag")
                    }
                    ActionButton {
                        id: liqBtn
                        objectName: "dutyLiquidate"
                        text: qsTr("Liquidate")
                        primary: visible && !flagBtn.visible
                        visible: orow.acts !== null && orow.acts.liquidate === ""
                        onClicked: page.duty(orow.v, "liquidate")
                    }
                    ActionButton {
                        id: exitBtn
                        objectName: "dutyExit"
                        text: qsTr("Liquidate at exit")
                        primary: visible && !flagBtn.visible && !liqBtn.visible
                        visible: orow.acts !== null && orow.acts.liquidateExited === ""
                        onClicked: page.duty(orow.v, "liquidateExited")
                    }
                    ActionButton {
                        id: settleBtn
                        objectName: "dutySettle"
                        text: qsTr("Settle")
                        primary: visible && enabled && !flagBtn.visible && !liqBtn.visible && !exitBtn.visible
                        visible: orow.info !== null && orow.info.settlement
                        reason: orow.acts !== null ? orow.acts.settleExit : ""
                        onClicked: page.duty(orow.v, "settleExit")
                    }
                    ActionButton {
                        id: capBtn
                        objectName: "changeCap"
                        text: qsTr("Change cap")
                        visible: modelData.first
                        reason: orow.op.approval === null ? qsTr("It is no longer approved, so it has no cap to change. Approving it again waits out the timelock.") : ""
                        onClicked: page.changeCap(orow.op)
                    }
                    ActionButton {
                        id: removeBtn
                        objectName: "removeOperator"
                        text: qsTr("Remove")
                        visible: modelData.first
                        reason: orow.op.approval === null && orow.op.winding && Z.tag(orow.op.winding.kind) === "Removed" ? qsTr("Already removed: its vault is winding down.") : ""
                        onClicked: page.remove(orow.op)
                    }
                }
                Rectangle { Layout.fillWidth: true; Layout.topMargin: Theme.spacing.small; height: 1; color: Theme.palette.borderHairline }
            }
        }
    }
}
