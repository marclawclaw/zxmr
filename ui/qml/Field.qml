import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// One fact: its label, its value, and a copy button for what is copied
// rather than retyped (ids, addresses). Narrower than `stackBelow`, the
// label is over the value, which then has the row's width.
GridLayout {
    id: field

    property string label: ""
    property string value: ""
    property string copyValue: ""
    property bool copyable: false
    property bool mono: false
    property color valueColor: Theme.palette.text
    property real labelWidth: 200
    property real stackBelow: 380
    readonly property bool stacked: width > 0 && width < stackBelow

    Layout.fillWidth: true
    columns: stacked ? 2 : 3
    columnSpacing: Theme.spacing.medium
    rowSpacing: Theme.spacing.tiny

    LogosText {
        Layout.preferredWidth: field.stacked ? -1 : field.labelWidth
        Layout.fillWidth: field.stacked
        Layout.columnSpan: field.stacked ? 2 : 1
        Layout.alignment: Qt.AlignTop
        text: field.label
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "fieldValue"
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignTop
        text: field.value
        color: field.valueColor
        font.family: field.mono ? Theme.typography.mono : Theme.typography.publicSans
        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
    }
    LogosCopyButton {
        Layout.alignment: Qt.AlignTop
        visible: field.copyable && (field.copyValue || field.value) !== ""
        value: field.copyValue || field.value
    }
}
