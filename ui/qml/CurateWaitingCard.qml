import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Curate · Operators: the vaults waiting for the curator's approval. An operator
// registers first, with its collateral locked, its reserve and its deposit terms
// set; the curator approves after. Its vault takes no deposit until then. The
// module lists them (curate_view's `waiting`), the largest collateral first; each
// shows the operator, the collateral, the reserve and the terms, a cap to type and
// "Propose approval" (the approval waits out the timelock), and, once proposed,
// where it stands and "Execute" when it is due. `act(spec)` asks the page's dialog
// to confirm.
Card {
    id: card

    required property ZxmrClient client
    property var market: null
    // The page's curate_view of the market.
    property var view: null
    // Why the account may not act here ("" if it may): the buttons are greyed out with it.
    property string curatorReason: ""

    signal act(var spec)

    function planRequest(action, args) { return { method: "curate_plan", args: [action, market.id, args] } }

    readonly property var items: view && view.waiting ? view.waiting.map(w => Object.assign({ curatorReason: curatorReason }, w)) : []

    visible: market !== null
    title: qsTr("Vaults waiting for approval")
    subtitle: qsTr("An operator registers its vault first, with its collateral locked. It takes no deposit until you approve its operator: propose the approval with a cap, it waits out the timelock, then it is executed. The operator may close its vault and take its collateral back until then. Largest collateral first.")

    LogosText {
        objectName: "noWaiting"
        visible: card.items.length === 0
        text: qsTr("No vault is waiting for approval.")
        color: Theme.palette.textTertiary
    }
    Repeater {
        model: card.items
        delegate: ColumnLayout {
            id: row
            required property var modelData
            objectName: "waiting" + modelData.vault
            Layout.fillWidth: true
            spacing: Theme.spacing.small

            LogosText {
                objectName: "waitingName"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.weight: Theme.typography.weightBold
                text: qsTr("%1 · vault %2").arg(row.modelData.name).arg(row.modelData.vault)
            }
            Field { objectName: "waitingCollateral"; label: qsTr("Collateral"); labelWidth: 120
                    value: row.modelData.collateralText + " · " + row.modelData.worthText }
            Field { objectName: "waitingReserve"; label: qsTr("Reserve"); labelWidth: 120; mono: true; copyable: true
                    value: Z.short(row.modelData.reserve, 8); copyValue: row.modelData.reserve }
            Field { objectName: "waitingTerms"; label: qsTr("Deposit terms"); labelWidth: 120; value: row.modelData.termsText }
            LogosText {
                objectName: "waitingApproval"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: row.modelData.approvalText
                color: row.modelData.approval === "none" ? Theme.palette.textSecondary : Theme.palette.warning
                font.pixelSize: Theme.typography.secondaryText
            }

            LogosText { text: qsTr("Cap (XMR)"); color: Theme.palette.textSecondary }
            LogosTextField {
                id: capField
                objectName: "waitingCap" + row.modelData.vault
                Layout.fillWidth: true
                Layout.maximumWidth: 320
                text: row.modelData.suggestedCap
                placeholderText: "100"
            }
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: row.modelData.capHint
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
            ActionRow {
                // Said once, at the top of the page.
                reason: row.modelData.curatorReason
                showReason: false
                ActionButton {
                    objectName: "proposeApproval" + row.modelData.vault
                    text: qsTr("Propose approval")
                    primary: row.modelData.approval === "none"
                    reason: row.modelData.proposeReason
                    onClicked: card.act({
                        title: qsTr("Propose to approve %1").arg(row.modelData.name),
                        intro: qsTr("The cap is the most its vault may owe, deposits in progress and handovers accepted included. The approval waits out the market's timelock (%1); then anyone, or your node, executes it, and the vault takes deposits.").arg(Z.duration(card.market.params.timelock)),
                        fields: [],
                        request: v => card.planRequest("approve", { operator: row.modelData.operator, cap: capField.text })
                    })
                }
                ActionButton {
                    objectName: "executeApproval" + row.modelData.vault
                    text: qsTr("Execute")
                    primary: row.modelData.approval === "due"
                    reason: row.modelData.executeReason
                    onClicked: card.act({ title: qsTr("Execute the approval"), fields: [], request: v => card.planRequest("execute", { id: row.modelData.change }) })
                }
            }
            Rectangle { Layout.fillWidth: true; Layout.topMargin: Theme.spacing.small; height: 1; color: Theme.palette.borderHairline }
        }
    }
}
