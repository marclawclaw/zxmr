import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// What a plan of zxmr_module's curate_plan will do, said before it is sent and after: its summary,
// when it takes effect, its notes in sections, and the exact instruction `zxmr_module.submit`
// is given. Shared by the curator's confirmation (CurateDialog) and the market wizard's
// review; the dialog holds the buttons.
ColumnLayout {
    id: root

    required property ZxmrClient client
    // The plan shown (`{ instruction, pretty, mode, title, summary, effect, caveats, sections, outcome, createToken }`, or `{ error }`).
    property var plan: null
    // Before Send (caveats, the instruction's note) or after it.
    property bool confirming: true
    property string sendError: ""
    property string sentNote: ""

    readonly property bool planOk: plan !== null && plan !== undefined && plan.error === undefined
    readonly property alias instructionItem: jsonText
    // The LEZ transactions it sends: a market's token is made first, in a transaction of its own (`createToken`).
    readonly property var spend: planOk ? (plan.createToken ? [{ spend: "create_token" }] : []).concat([{ spend: JSON.parse(plan.instruction).op }]) : []
    // What the module says against the plan now, when something changed since it was made.
    property string refusal: ""
    // Why it cannot be sent now, or "": Send is greyed out for it.
    readonly property string blocked: planOk && confirming ? client.roleReason("curator", spend.map(s => s.spend)) || refusal : ""

    // The plan's notes in sections: its own, or its caveats as one.
    function sectionsOf(p) {
        if (p.sections !== undefined) return p.sections
        return p.caveats && p.caveats.length > 0 ? [{ title: qsTr("Good to know"), items: p.caveats, numbered: false }] : []
    }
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
    // What to know, under short headings (the plan's `sections`: what happens, what is fixed,
    // what comes next, who signs; a plan from an older module has its caveats only).
    Repeater {
        objectName: "planSections"
        model: root.planOk && root.confirming ? root.sectionsOf(root.plan) : []
        delegate: ColumnLayout {
            id: section
            required property var modelData
            required property int index
            objectName: "planSection" + index
            Layout.fillWidth: true
            spacing: Theme.spacing.tiny
            LogosText {
                objectName: "planSectionTitle"
                Layout.fillWidth: true
                text: section.modelData.title
                font.weight: Theme.typography.weightBold
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "planSectionLead"
                Layout.fillWidth: true
                visible: !!section.modelData.lead
                text: section.modelData.lead || ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Repeater {
                model: section.modelData.items
                delegate: RowLayout {
                    id: item
                    required property string modelData
                    required property int index
                    objectName: "planItem"
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "planItemMark"
                        Layout.alignment: Qt.AlignTop
                        Layout.preferredWidth: Theme.spacing.large
                        text: section.modelData.numbered ? (item.index + 1) + "." : "\u2022"
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    LogosText {
                        objectName: "planItemText"
                        Layout.fillWidth: true
                        text: item.modelData
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
    }

    SpendLine {
        objectName: "planFee"
        Layout.fillWidth: true
        visible: root.planOk && root.confirming
        client: root.client
        spend: root.spend
        asked: visible
    }
    Reason {
        objectName: "planBlocked"
        Layout.fillWidth: true
        text: root.blocked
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
                text: root.planOk ? root.plan.pretty : ""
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
    // What the send came to: its transaction's state and what it did ("Included in LEZ block
    // 1234: market 1 is open."). The mark has a slot of its own beside the text, so nothing sits
    // over the words.
    RowLayout {
        objectName: "sentResult"
        Layout.fillWidth: true
        visible: root.sentNote !== ""
        spacing: Theme.spacing.small
        LogosText {
            objectName: "sentMark"
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: Theme.spacing.large
            text: "\u2713"
            color: Theme.palette.success
        }
        LogosText {
            objectName: "sentNote"
            Layout.fillWidth: true
            text: root.sentNote
            color: Theme.palette.success
            wrapMode: Text.Wrap
        }
    }
}
