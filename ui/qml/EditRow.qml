import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// One value of a market or an operator, what is pending for it, and its
// actions. The label, then the value with its note under it, then the
// buttons; on a narrow row the buttons go under. Every action is listed: one
// that cannot be done now is greyed out with its reason (ActionButton).
GridLayout {
    id: row

    property string label: ""
    property string value: ""
    // What the value is, in a line, under it.
    property string help: ""
    // A change waiting for it ("Pending: 12% from #22, executes in 3 days").
    property string pendingText: ""
    // The value's tone: "" (text), "ok", "wait" or "bad".
    property string tone: ""
    // The first action, and why it cannot be done ("" if it can).
    property bool showEdit: false
    property string actionText: qsTr("Edit")
    property string editReason: ""
    // A second and a third action, if any.
    property bool showAlso: false
    property string alsoText: ""
    property string alsoReason: ""
    property bool showThird: false
    property string thirdText: ""
    property string thirdReason: ""
    // One reason for every action (a page says it once, above): greys the buttons
    // out without writing it under each row. Their own reasons are still written.
    property string sharedReason: ""
    // The same for one action, where a page's reason does not hold for all of them.
    property string editShared: sharedReason
    property string alsoShared: sharedReason
    property string thirdShared: sharedReason
    property real labelWidth: 200
    readonly property bool narrow: width > 0 && width < 520
    readonly property alias editButton: editButton
    readonly property alias alsoButton: alsoButton
    readonly property alias thirdButton: thirdButton

    signal edit()
    signal also()
    signal third()

    Layout.fillWidth: true
    columns: narrow ? 1 : 3
    columnSpacing: Theme.spacing.medium
    rowSpacing: Theme.spacing.tiny

    LogosText {
        Layout.preferredWidth: row.narrow ? -1 : row.labelWidth
        Layout.fillWidth: row.narrow
        Layout.alignment: Qt.AlignTop
        text: row.label
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignTop
        spacing: 2
        LogosText {
            objectName: "rowValue"
            Layout.fillWidth: true
            text: row.value
            color: row.tone === "bad" ? Theme.palette.error : row.tone === "wait" ? Theme.palette.warning
                 : row.tone === "ok" ? Theme.palette.success : Theme.palette.text
            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
        }
        LogosText {
            objectName: "rowPending"
            Layout.fillWidth: true
            visible: row.pendingText !== ""
            text: row.pendingText
            color: Theme.palette.warning
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        // Why an action is greyed out, written, not only in a tooltip.
        LogosText {
            objectName: "rowReasons"
            Layout.fillWidth: true
            visible: text !== ""
            text: {
                const r = []
                if (row.showEdit && row.editReason !== "") r.push(row.actionText + ": " + row.editReason)
                if (row.showAlso && row.alsoReason !== "") r.push(row.alsoText + ": " + row.alsoReason)
                if (row.showThird && row.thirdReason !== "") r.push(row.thirdText + ": " + row.thirdReason)
                return r.join("\n")
            }
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText {
            Layout.fillWidth: true
            visible: row.help !== ""
            text: row.help
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }
    Flow {
        Layout.alignment: Qt.AlignTop
        Layout.maximumWidth: row.narrow ? row.width : 300
        spacing: Theme.spacing.small
        visible: row.showEdit || row.showAlso || row.showThird
        ActionButton {
            id: editButton
            showReason: false
            sharedReason: row.editShared
            objectName: "rowEdit"
            visible: row.showEdit
            text: row.actionText
            reason: row.editReason
            onClicked: row.edit()
        }
        ActionButton {
            id: alsoButton
            showReason: false
            sharedReason: row.alsoShared
            objectName: "rowAlso"
            visible: row.showAlso
            text: row.alsoText
            reason: row.alsoReason
            onClicked: row.also()
        }
        ActionButton {
            id: thirdButton
            showReason: false
            sharedReason: row.thirdShared
            objectName: "rowThird"
            visible: row.showThird
            text: row.thirdText
            reason: row.thirdReason
            onClicked: row.third()
        }
    }
}
