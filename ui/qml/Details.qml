import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// What only someone checking needs (ids, hashes, program accounts, raw
// values), folded away: a line "Technical details ⌄" that opens to the
// facts inside it (Field rows, usually). Closed by default, so a page reads
// in words first. Put ids here, never in the card's main text.
//
//     Details {
//         Field { label: qsTr("Market id"); value: Z.short(id, 8); copyValue: id; copyable: true; mono: true }
//     }
ColumnLayout {
    id: root

    property string title: qsTr("Technical details")
    property bool expanded: false
    default property alias content: body.data
    readonly property alias header: header

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    LogosLink {
        id: header
        objectName: root.objectName + "Toggle"
        text: root.title + (root.expanded ? "  ⌃" : "  ⌄")
        underline: false
        onActivated: root.expanded = !root.expanded
        Accessible.description: root.expanded ? qsTr("Hide") : qsTr("Show")
    }
    ColumnLayout {
        id: body
        objectName: root.objectName + "Body"
        Layout.fillWidth: true
        visible: root.expanded
        spacing: Theme.spacing.small
    }
}
