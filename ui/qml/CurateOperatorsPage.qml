import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Curate.js" as C

// Curate · Operators: the market's vaults and what the rules give the curator
// to do for each, then its approved operators: approve one, change a cap,
// start a removal. Approving and raising a cap wait out the timelock; lowering
// a cap and removing apply at once, and each says so before it is sent.
CuratePage {
    id: page

    readonly property var operators: market ? C.operators(market, vaults) : []

    title: market ? qsTr("Operators · market %1").arg(market.id) : qsTr("Operators")
    subtitle: market ? (canAct ? qsTr("Your node watches every vault, executes due changes and liquidates when a ratio breaks. Approvals and caps are yours: raising risk waits out the %1 timelock.")
                                   .arg(Z.duration(market.params.timelock))
                             : qsTr("The market's vaults, approved operators and what is due, as the program holds them."))
                     : qsTr("The operators of the markets on this bridge.")

    function nameLine(op) { return client.nameOf(op) }

    function approve() {
        ask({
            title: qsTr("Approve an operator"),
            intro: qsTr("The operator may then register a vault in the market, up to the cap, with its own reserve and collateral. Approval waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "operator", label: qsTr("Operator's LEZ account (64 hex digits)") },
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

    // The vaults, with what is due.
    ListModel { id: rows }
    function rebuild() {
        rows.clear()
        if (!market) return
        for (const v of client.marketVaults(market.id)) {
            const spec = market.collaterals[v.collateral_index].spec
            const ratio = Z.vaultRatio(v, market)
            const approval = market.approvals[Z.hex(v.operator)]
            const pend = client.redemptions.filter(r => Z.num(r.vault) === Z.num(v.id) && Z.tag(r.status) === "Pending").length
            const st = Z.tag(v.status)
            const below = ratio !== null && ratio * 10000 < Z.num(spec.liquidation_ratio_bps)
            const next = C.nextAction(v, market, client.now)
            rows.append({
                name: client.nameOf(v.operator) + qsTr(" · vault %1").arg(v.id),
                owes: Z.xmr(Z.vaultOwed(v), 1) + " / " + (approval ? Z.xmr(approval.cap, 0) : "—"),
                ratio: Z.ratioText(ratio),
                ratioTone: ratio === null ? "info" : below ? "bad" : ratio * 10000 < Z.num(spec.secure_ratio_bps) ? "wait" : "ok",
                duties: st !== "Active" ? st
                      : v.exit ? qsTr("Leaving, %1 of notice left").arg(Z.duration(Z.num(v.exit.deadline) - client.now))
                      : pend > 0 ? (pend === 1 ? qsTr("1 redemption pending") : qsTr("%1 redemptions pending").arg(pend))
                      : Z.num(v.open_challenges) > 0 ? qsTr("%1 spends challenged").arg(v.open_challenges) : qsTr("All on time"),
                plan: next.text,
                planTone: next.tone
            })
        }
    }
    onMarketChanged: rebuild()
    Connections {
        target: page.client
        function onVaultsChanged() { page.rebuild() }
        function onRedemptionsChanged() { page.rebuild() }
        function onNowChanged() { page.rebuild() }
    }

    Card {
        objectName: "vaultsCard"
        visible: page.market !== null
        title: qsTr("Vaults")
        LogosTable {
            objectName: "vaultsTable"
            Layout.fillWidth: true
            Layout.preferredHeight: headerHeight + Math.max(1, rows.count) * rowHeight + 2
            model: rows
            emptyText: qsTr("No vault yet")
            columns: [
                LogosTableColumn { title: qsTr("Operator"); role: "name"; minWidth: 160; preferredWidth: 220; fillWidth: true },
                LogosTableColumn { title: qsTr("Owes / cap (XMR)"); role: "owes"; minWidth: 130 },
                LogosTableColumn {
                    title: qsTr("Ratio"); role: "ratio"; minWidth: 70
                    cellDelegate: LogosText {
                        text: rowItem ? rowItem.ratio : ""
                        verticalAlignment: Text.AlignVCenter
                        color: !rowItem ? Theme.palette.text : rowItem.ratioTone === "bad" ? Theme.palette.error
                             : rowItem.ratioTone === "wait" ? Theme.palette.warning : Theme.palette.success
                    }
                },
                LogosTableColumn { title: qsTr("Duties"); role: "duties"; minWidth: 150; preferredWidth: 220; priority: 1 },
                LogosTableColumn {
                    title: qsTr("Next action"); role: "plan"; minWidth: 200; preferredWidth: 300; priority: 2
                    cellDelegate: LogosText {
                        text: rowItem ? rowItem.plan : ""
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        color: !rowItem ? Theme.palette.text : rowItem.planTone === "bad" ? Theme.palette.error
                             : rowItem.planTone === "wait" ? Theme.palette.warning : Theme.palette.text
                    }
                }
            ]
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Next action is the next duty the rules give the curator for that vault, and when it is due: flag a vault under its liquidation ratio, liquidate it once its flag has aged the liquidation delay, liquidate a leaving vault that still owes at its deadline. Anyone may do each; your node does when it is due.")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Whether each operator's node is online is not known to the program: it needs the node daemons.")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    Card {
        objectName: "dutiesCard"
        visible: page.market !== null
        title: qsTr("Vault duties")
        subtitle: qsTr("Each duty the rules give the curator, for each vault. One that cannot be done yet is greyed out; hover it for why and when it opens.")

        Repeater {
            model: page.market ? page.vaults.filter(v => Z.tag(v.status) === "Active" && Z.num(v.market) === Z.num(page.market.id)) : []
            delegate: EditRow {
                id: drow
                required property var modelData
                readonly property var acts: C.vaultActions(modelData, page.market, page.client.now)
                readonly property var next: C.nextAction(modelData, page.market, page.client.now)
                objectName: "duty" + modelData.id
                label: page.client.nameOf(modelData.operator) + qsTr(" · vault %1").arg(modelData.id)
                value: next.text
                tone: next.tone === "bad" ? "bad" : next.tone === "wait" ? "wait" : ""
                showEdit: true
                actionText: qsTr("Flag")
                editReason: page.curatorReason !== "" ? page.curatorReason : acts.flag
                showAlso: true
                alsoText: qsTr("Liquidate")
                alsoReason: page.curatorReason !== "" ? page.curatorReason : acts.liquidate
                showThird: true
                thirdText: qsTr("Liquidate at exit")
                thirdReason: page.curatorReason !== "" ? page.curatorReason : acts.liquidateExited
                onEdit: page.duty(modelData, "flag")
                onAlso: page.duty(modelData, "liquidate")
                onThird: page.duty(modelData, "liquidateExited")
            }
        }
    }

    Card {
        objectName: "operatorsCard"
        visible: page.market !== null
        title: qsTr("Approved operators")
        subtitle: qsTr("A cap is the most an operator's vault may owe. Raising a cap or approving an operator waits out the timelock; lowering a cap and removing an operator apply at once.")
        trailing: ActionButton {
            objectName: "approveOperator"
            text: qsTr("Approve an operator")
            reason: page.curatorReason
            onClicked: page.approve()
        }

        LogosText {
            objectName: "joinFlow"
            Layout.fillWidth: true
            text: qsTr("How an operator joins: you propose its approval and a cap; it waits out the timelock (%1); then anyone, or your node, executes it; only then may the operator register its vault, up to the cap. An operator that applies by opening a vault before it is approved is refused, so approve first.").arg(page.market ? Z.duration(page.market.params.timelock) : "")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText {
            visible: page.operators.length === 0
            text: qsTr("No operator is approved yet.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.operators
            delegate: EditRow {
                id: orow
                required property var modelData
                readonly property var v: modelData.vault
                readonly property var change: {
                    const found = C.pending(page.market, page.client.now).filter(p => p.kind === "ApproveOperator" && Z.hex(Z.body(p.change).operator) === orow.modelData.operator && p.state !== "expired")
                    return found.length > 0 ? found[found.length - 1] : null
                }
                objectName: "operator_" + modelData.operator
                label: page.client.nameOf(modelData.operator)
                value: modelData.approval ? qsTr("Cap %1 XMR").arg(Z.xmr(modelData.approval.cap, 4))
                       : qsTr("No longer approved: it winds down and takes no deposits")
                tone: modelData.approval ? "" : "wait"
                help: !v ? qsTr("No vault yet: it registers one itself.")
                      : qsTr("Vault %1 · owes %2 XMR%3").arg(v.id).arg(Z.xmr(Z.vaultOwed(v), 2))
                            .arg(modelData.winding ? (Z.tag(modelData.winding.kind) === "Removed" ? qsTr(" · removed, %1 of notice left") : qsTr(" · leaving, %1 of notice left"))
                                                       .arg(Z.duration(Z.num(modelData.winding.deadline) - page.client.now)) : "")
                pendingText: change === null ? "" : qsTr("Pending: cap %1 XMR (change #%2), %3.").arg(Z.xmr(Z.body(change.change).cap, 4)).arg(change.id)
                                 .arg(change.state === "due" ? qsTr("due now") : qsTr("effective %1").arg(C.whenWithin(change.executableAt, page.client.now)))
                showEdit: true
                actionText: qsTr("Change cap")
                editReason: page.curatorReason !== "" ? page.curatorReason
                          : modelData.approval === null ? qsTr("It is no longer approved, so it has no cap to change. Approving it again waits out the timelock.") : ""
                showAlso: true
                alsoText: qsTr("Remove")
                alsoReason: page.curatorReason !== "" ? page.curatorReason
                          : modelData.approval === null && modelData.winding && Z.tag(modelData.winding.kind) === "Removed" ? qsTr("Already removed: its vault is winding down.") : ""
                onEdit: page.changeCap(modelData)
                onAlso: page.remove(modelData)
            }
        }
    }

    CuratePendingCard {
        objectName: "approvalChanges"
        visible: page.market !== null
        client: page.client
        market: page.market
        curatorReason: page.curatorReason
        kinds: ["ApproveOperator"]
        title: qsTr("Approvals on the timelock")
        subtitle: qsTr("Proposed, not applied. Once an approval is executed the operator may register its vault, up to the cap.")
        onAct: spec => page.ask(spec)
    }
}
