import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// One fact: its label, its value, and a copy button for what is copied
// rather than retyped (ids, addresses).
RowLayout {
    id: field

    property string label: ""
    property string value: ""
    property string copyValue: ""
    property bool copyable: false
    property bool mono: false
    property color valueColor: Theme.palette.text
    property real labelWidth: 200

    Layout.fillWidth: true
    spacing: Theme.spacing.medium

    LogosText {
        Layout.preferredWidth: field.labelWidth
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
