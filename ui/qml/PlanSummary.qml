import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Curate.js" as C

// What a plan of Curate.js will do, said before it is sent and after: its summary,
// when it takes effect, the caveats, and the exact instruction `zxmr_module.submit`
// is given. Shared by the curator's confirmation (CurateDialog) and the market wizard's
// review; the dialog holds the buttons.
ColumnLayout {
    id: root

    required property ZxmrClient client
    // The plan shown (`{ ix, raw, mode, title, summary, effect, caveats, createToken }`, or `{ error }`).
    property var plan: null
    // Before Send (caveats, the instruction's note) or after it.
    property bool confirming: true
    property string instruction: ""
    property string sendError: ""
    property string sentNote: ""

    readonly property bool planOk: plan !== null && plan !== undefined && plan.error === undefined
    readonly property alias instructionItem: jsonText
    readonly property alias effectItem: effectText

    spacing: Theme.spacing.medium

    LogosText {
        objectName: "summary"
        Layout.fillWidth: true
        visible: root.planOk
        text: root.planOk ? root.plan.summary : ""
        font.weight: Theme.typography.weightBold
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "planError"
        Layout.fillWidth: true
        visible: root.confirming && root.plan !== null && root.plan !== undefined && root.plan.error !== undefined
        text: root.plan && root.plan.error !== undefined ? root.plan.error : ""
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    LogosText {
        id: effectText
        objectName: "effect"
        Layout.fillWidth: true
        visible: root.planOk
        text: root.planOk ? root.plan.effect : ""
        color: root.planOk && root.plan.mode === "timelock" ? Theme.palette.warning : Theme.palette.text
        wrapMode: Text.Wrap
    }
    Repeater {
        model: root.planOk && root.confirming ? root.plan.caveats : []
        delegate: LogosText {
            required property string modelData
            Layout.fillWidth: true
            text: modelData
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    LogosText {
        objectName: "tokenFirst"
        Layout.fillWidth: true
        visible: root.confirming && root.planOk && !!root.plan.createToken
        text: qsTr("First your node makes the zXMR token of the market that opens next.")
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    LogosText {
        Layout.fillWidth: true
        visible: root.confirming && root.planOk
        text: qsTr("Your node sends it, signed by your account (%1).").arg(Z.short(root.client.account, 6))
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    Details {
        objectName: "instructionDetails"
        visible: root.planOk
        title: qsTr("Technical details: the exact instruction")
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: jsonText.implicitHeight + 2 * Theme.spacing.medium
            radius: Theme.spacing.radiusMedium
            color: Theme.palette.surfaceRaised
            border.width: Theme.size.borderWidth
            border.color: Theme.palette.borderHairline
            LogosText {
                id: jsonText
                objectName: "instruction"
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: Theme.spacing.medium
                text: root.planOk ? C.pretty(root.instruction) : ""
                font.family: Theme.typography.mono
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.WrapAtWordBoundaryOrAnywhere
            }
        }
    }

    LogosText {
        objectName: "sendError"
        Layout.fillWidth: true
        visible: root.sendError !== ""
        text: root.sendError
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "sentNote"
        Layout.fillWidth: true
        visible: root.sentNote !== ""
        text: root.sentNote
        color: Theme.palette.success
        wrapMode: Text.Wrap
    }
}
