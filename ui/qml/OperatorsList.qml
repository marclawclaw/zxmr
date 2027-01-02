import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Curate · Operators: the market's operators in one list, grouped by where each stands (waiting for
// the curator's approval, approval proposed, ready to execute, approved, and the rest kept short).
// What each group holds, each row's words and times, its facts and the actions it can take NOW are
// the module's (curate_view's `operatorList`, operators.rs): this draws them. A row lists only the
// actions that are possible; what is not yet (an approval on the timelock) is said in its status,
// with its time, and has no button. One action is primary, the same one everywhere. A click on a
// row opens its panel (its facts and its buttons); the row stays open across the page's refreshes.
// `act(spec)` asks the page's dialog to confirm an action; nothing is sent from here.
ColumnLayout {
    id: list

    required property ZxmrClient client
    property var market: null
    // The page's curate_view of the market.
    property var view: null
    // Why the account may not act here ("" if it may): the buttons are greyed out with it.
    property string curatorReason: ""

    // The operator whose panel is open.
    property string openKey: ""
    readonly property var answer: view && view.operatorList ? view.operatorList : null
    readonly property alias emptyItem: empty

    signal act(var spec)

    function groupOf(key) { return answer ? answer.groups.find(g => g.key === key) || null : null }

    function planRequest(action, args) { return { method: "curate_plan", args: [action, market.id, args] } }

    function toneColor(tone) {
        return tone === "bad" ? Theme.palette.error : tone === "wait" ? Theme.palette.warning
             : tone === "ok" ? Theme.palette.success : Theme.palette.textSecondary
    }

    Layout.fillWidth: true
    spacing: Theme.spacing.large

    LogosText {
        id: empty
        objectName: "noOperators"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        visible: list.answer !== null && list.answer.count === 0
        color: Theme.palette.textTertiary
        text: list.answer ? list.answer.empty + " " + list.answer.emptyHelp : ""
    }

    Repeater {
        model: ["waiting", "proposed", "ready", "approved", "ended"]
        delegate: Card {
            id: card
            required property string modelData
            readonly property var group: list.groupOf(modelData)
            // The rows' keys, changed only when the rows are (a refresh that changes a time keeps each row, its panel and its place).
            readonly property string keysSignature: group ? group.rows.map(r => r.key).join(",") : ""
            property var rowKeys: []
            onKeysSignatureChanged: rowKeys = keysSignature === "" ? [] : keysSignature.split(",")
            Component.onCompleted: rowKeys = keysSignature === "" ? [] : keysSignature.split(",")
            property bool showAll: false
            readonly property var shownKeys: group && group.shown !== null && !showAll ? rowKeys.slice(0, group.shown) : rowKeys
            readonly property bool compact: group !== null && group.compact

            objectName: "group_" + modelData
            visible: group !== null && group.count > 0
            title: group ? group.title : ""
            subtitle: group ? group.help : ""

            Repeater {
                model: card.shownKeys
                delegate: Rectangle {
                    id: item
                    required property string modelData
                    readonly property var row: card.group ? card.group.rows.find(r => r.key === modelData) || null : null
                    readonly property bool open: list.openKey === modelData
                    readonly property var actionKeys: row ? row.actions.map(a => a.key) : []
                    readonly property alias panel: panel
                    objectName: "operator_" + modelData
                    visible: row !== null
                    Layout.fillWidth: true
                    implicitHeight: body.implicitHeight + 2 * Theme.spacing.medium
                    radius: Theme.spacing.radiusMedium
                    color: open ? Theme.colors.getColor(Theme.palette.primary, 0.06) : head.containsMouse ? Theme.palette.hover : "transparent"
                    border.width: open ? 2 : Theme.size.borderWidth
                    border.color: open ? Theme.palette.primary : head.containsMouse ? Theme.palette.borderTertiary : Theme.palette.borderHairline

                    Accessible.role: Accessible.Button
                    Accessible.name: row ? row.name + ", " + row.statusText : ""
                    Accessible.onPressAction: list.openKey = open ? "" : modelData

                    ColumnLayout {
                        id: body
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: Theme.spacing.medium
                        spacing: Theme.spacing.small

                        // The row: who, then where it stands and when (one line, in the tone of the status).
                        ColumnLayout {
                            id: header
                            Layout.fillWidth: true
                            spacing: Theme.spacing.tiny / 2
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spacing.small
                                LogosText {
                                    objectName: "operatorName"
                                    text: item.row ? item.row.name : ""
                                    font.weight: Theme.typography.weightBold
                                    wrapMode: Text.Wrap
                                }
                                LogosText {
                                    objectName: "operatorShort"
                                    text: item.row ? item.row.short : ""
                                    font.family: Theme.typography.mono
                                    color: Theme.palette.textSecondary
                                    font.pixelSize: Theme.typography.secondaryText
                                }
                                Item { Layout.fillWidth: true }
                                // What opening the row offers: without it nothing says that the row opens.
                                LogosText {
                                    objectName: "operatorOpens"
                                    visible: !item.open
                                    text: (item.row && item.row.actions.length > 0 ? item.row.actions[0].label : qsTr("Details")) + " ›"
                                    color: Theme.palette.primary
                                    font.pixelSize: Theme.typography.secondaryText
                                }
                            }
                            LogosText {
                                objectName: "operatorSummary"
                                Layout.fillWidth: true
                                visible: !card.compact && item.row !== null && item.row.summary !== ""
                                text: item.row ? item.row.summary : ""
                                wrapMode: Text.Wrap
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                            LogosText {
                                objectName: "operatorStatus"
                                Layout.fillWidth: true
                                text: item.row ? item.row.statusText : ""
                                wrapMode: Text.Wrap
                                color: item.row ? list.toneColor(item.row.tone) : Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                        }

                        // Its panel: what to know, and what can be done now.
                        ColumnLayout {
                            id: panel
                            objectName: "operatorPanel"
                            Layout.fillWidth: true
                            visible: item.open
                            spacing: Theme.spacing.small

                            Rectangle { Layout.fillWidth: true; height: 1; color: Theme.palette.borderHairline }
                            LogosText {
                                objectName: "operatorHelp"
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                text: item.row ? item.row.help : ""
                            }
                            Repeater {
                                model: item.row ? item.row.facts.length : 0
                                delegate: Field {
                                    required property int index
                                    readonly property var fact: item.row && index < item.row.facts.length ? item.row.facts[index] : ({ label: "", value: "" })
                                    objectName: "fact_" + fact.label
                                    label: fact.label
                                    value: fact.value
                                    labelWidth: 130
                                    mono: fact.copy !== undefined
                                    copyable: fact.copy !== undefined
                                    copyValue: fact.copy !== undefined ? fact.copy : ""
                                }
                            }
                            LogosText {
                                objectName: "operatorNoActions"
                                Layout.fillWidth: true
                                visible: item.actionKeys.length === 0
                                text: qsTr("Nothing to do for it now.")
                                color: Theme.palette.textTertiary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                            ActionRow {
                                objectName: "operatorActions"
                                visible: item.actionKeys.length > 0
                                // Said once, at the top of the page.
                                reason: list.curatorReason
                                showReason: false
                                Repeater {
                                    model: item.actionKeys
                                    delegate: ActionButton {
                                        id: button
                                        required property string modelData
                                        readonly property var spec: item.row ? item.row.actions.find(a => a.key === modelData) || null : null
                                        objectName: "action_" + modelData
                                        text: spec ? spec.label : ""
                                        primary: spec !== null && spec.primary
                                        onClicked: {
                                            const a = button.spec
                                            list.act({ title: a.title, intro: a.intro, cancels: a.action === "cancel", fields: [],
                                                       request: v => list.planRequest(a.action, a.args) })
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // The row's head opens and closes its panel; the panel's own buttons are above it.
                    MouseArea {
                        id: head
                        objectName: "operatorHead"
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        height: header.height + 2 * Theme.spacing.medium
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: list.openKey = item.open ? "" : item.modelData
                    }
                }
            }
            LogosLink {
                objectName: "showAllEnded"
                visible: card.group !== null && card.group.shown !== null && card.rowKeys.length > card.group.shown
                text: card.showAll ? qsTr("Show fewer") : qsTr("Show all %1").arg(card.rowKeys.length)
                onActivated: card.showAll = !card.showAll
            }
        }
    }
}
