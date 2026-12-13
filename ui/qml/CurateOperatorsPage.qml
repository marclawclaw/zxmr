import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Curate.js" as C

// Curate · Operators: what is waiting for the curator first (approving an operator,
// approvals on the timelock), then one list of the operators with their vaults: what
// each owes against its cap, its ratio and what is due, with Flag or Liquidate in a
// row only when the rules allow it, and Change cap and Remove. Approving and raising
// a cap wait out the timelock; lowering a cap and removing apply at once, and each
// says so before it is sent.
CuratePage {
    id: page

    readonly property var operators: market ? C.operators(market, vaults) : []
    // One entry per active vault of each operator (the first carries the operator's
    // own actions), or one for an operator with none.
    readonly property var entries: {
        const out = []
        for (const op of operators) {
            const mine = vaults.filter(v => Z.hex(v.operator) === op.operator && Z.tag(v.status) === "Active")
            if (mine.length === 0) out.push({ op: op, vault: op.vault, first: true })
            else mine.forEach((v, i) => out.push({ op: op, vault: v, first: i === 0 }))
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
        const people = C.applicants(market, client.vaults, client.now)
        const options = [{ value: "", label: people.length > 0 ? qsTr("Choose an operator") : qsTr("No operator has opened a vault yet") }]
            .concat(people.map(a => ({ value: a.operator,
                label: client.nameOf(a.operator) + " · " + (a.vaults.length === 1 ? qsTr("runs a vault in market %1").arg(a.vaults[0])
                                                                                    : qsTr("runs vaults in markets %1").arg(a.vaults.join(", "))) })))
        ask({
            title: qsTr("Approve an operator"),
            intro: qsTr("The operator may then register a vault in the market, up to the cap, with its own reserve and collateral. Approval waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "operator", label: qsTr("Operator"), options: options, other: qsTr("Another operator (paste its account)"),
                  hint: qsTr("Operators that run a vault elsewhere on this bridge are listed. For one that is not, paste its account.") },
                { key: "cap", label: qsTr("Cap"), suffix: "XMR", hint: qsTr("The most its vault may owe, deposits in progress and handovers accepted included.") }
            ],
            plan: (v, env) => C.planApprove(page.market, v.operator, v.cap, env)
        })
    }

    function changeCap(row) {
        ask({
            title: qsTr("Change the cap of %1").arg(client.nameOf(row.operator)),
            intro: qsTr("Now %1 XMR. Lowering a cap applies at once (its vault keeps what it owes but takes no deposits beyond it); raising it waits out the timelock (%2).")
                       .arg(Z.xmr(row.approval.cap, 4)).arg(Z.duration(market.params.timelock)),
            fields: [{ key: "cap", label: qsTr("New cap"), suffix: "XMR", value: Z.xmr(row.approval.cap, 12) }],
            plan: (v, env) => C.planCap(page.market, row.operator, v.cap, env)
        })
    }

    // A vault's duty: flag it, liquidate it, liquidate it at its exit deadline.
    function duty(v, which) {
        const titles = { flag: qsTr("Flag %1"), liquidate: qsTr("Liquidate %1"), liquidateExited: qsTr("Liquidate %1 at its exit deadline") }
        const plans = { flag: C.planFlag, liquidate: C.planLiquidate, liquidateExited: C.planLiquidateExited }
        ask({
            title: titles[which].arg(C.vaultTitle(v, env)),
            fields: [],
            plan: (x, e) => plans[which](client.vault(v.id), page.market, e)
        })
    }

    function remove(row) {
        ask({
            title: qsTr("Remove %1").arg(client.nameOf(row.operator)),
            fields: [],
            plan: (v, env) => C.planRemove(page.market, row.operator, row.vault, env)
        })
    }

    // ── What the curator may do first ───────────────────────────────────
    Card {
        objectName: "approveCard"
        visible: page.market !== null
        title: qsTr("Approve an operator")
        subtitle: page.market ? qsTr("You propose an approval and a cap; it waits out the timelock (%1); then anyone, or your node, executes it. Only then may the operator register its vault, up to the cap: one that opens a vault before it is approved is refused.").arg(Z.duration(page.market.params.timelock)) : ""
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
        curatorReason: page.curatorReason
        kinds: ["ApproveOperator"]
        title: qsTr("Approvals waiting on the timelock")
        subtitle: qsTr("Proposed, not applied. Once an approval is executed the operator may register its vault, up to the cap.")
        onAct: spec => page.ask(spec)
    }

    // ── The operators and their vaults ──────────────────────────────────
    Card {
        objectName: "operatorsCard"
        visible: page.market !== null
        title: qsTr("Operators and their vaults")
        subtitle: qsTr("A cap is the most an operator's vault may owe. Flag and Liquidate appear when the rules allow them: anyone may do each, and your node does when it is due. Raising a cap waits out the timelock; lowering one, and removing an operator, apply at once.")

        LogosText {
            visible: page.entries.length === 0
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
                readonly property var acts: active ? C.vaultActions(v, page.market, page.client.now) : null
                readonly property var next: active ? C.nextAction(v, page.market, page.client.now) : null
                readonly property var ratio: active ? Z.vaultRatio(v, page.market) : null
                readonly property var spec: active ? page.market.collaterals[v.collateral_index].spec : null
                readonly property bool below: ratio !== null && spec !== null && ratio * 10000 < Z.num(spec.liquidation_ratio_bps)
                readonly property bool lowSecure: ratio !== null && spec !== null && ratio * 10000 < Z.num(spec.secure_ratio_bps)
                readonly property int pend: active ? page.client.redemptions.filter(r => Z.num(r.vault) === Z.num(v.id) && Z.tag(r.status) === "Pending").length : 0
                readonly property var change: {
                    const found = C.pending(page.market, page.client.now).filter(p => p.kind === "ApproveOperator" && Z.hex(Z.body(p.change).operator) === orow.op.operator && p.state !== "expired")
                    return found.length > 0 ? found[found.length - 1] : null
                }
                // What is going on with the vault, in a line.
                readonly property string duties: !active ? ""
                    : v.exit ? qsTr("Leaving, %1 of notice left").arg(Z.duration(Z.num(v.exit.deadline) - page.client.now))
                    : pend > 0 ? (pend === 1 ? qsTr("1 redemption pending") : qsTr("%1 redemptions pending").arg(pend))
                    : Z.num(v.open_challenges) > 0 ? qsTr("%1 spends challenged").arg(v.open_challenges) : qsTr("All on time")
                readonly property alias flagButton: flagBtn
                readonly property alias liquidateButton: liqBtn
                readonly property alias exitButton: exitBtn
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
                    visible: orow.active
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "operatorRatio"
                        text: qsTr("Ratio %1").arg(Z.ratioText(orow.ratio))
                        color: orow.below ? Theme.palette.error : orow.lowSecure ? Theme.palette.warning : Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    LogosText {
                        objectName: "operatorDuties"
                        Layout.fillWidth: true
                        text: "· " + orow.duties + (orow.next && orow.next.due !== null ? " · " + orow.next.text : "")
                        color: orow.next && orow.next.tone === "bad" ? Theme.palette.error : orow.next && orow.next.tone === "wait" ? Theme.palette.warning : Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
                LogosText {
                    objectName: "operatorWinding"
                    Layout.fillWidth: true
                    visible: !orow.active && orow.op.winding !== null
                    text: orow.op.winding ? (Z.tag(orow.op.winding.kind) === "Removed" ? qsTr("Removed, %1 of notice left") : qsTr("Leaving, %1 of notice left")).arg(Z.duration(Z.num(orow.op.winding.deadline) - page.client.now)) : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
                LogosText {
                    objectName: "rowPending"
                    Layout.fillWidth: true
                    visible: orow.change !== null
                    text: orow.change === null ? "" : qsTr("Pending: cap %1 XMR, %2.").arg(Z.xmr(Z.body(orow.change.change).cap, 4))
                              .arg(orow.change.state === "due" ? qsTr("due now") : qsTr("effective %1").arg(C.whenWithin(orow.change.executableAt, page.client.now)))
                    color: Theme.palette.warning
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                ActionRow {
                    // Said once, at the top of the page.
                    reason: page.curatorReason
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
