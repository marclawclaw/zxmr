import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A list that starts short: its first `few` rows, and a link to all of them when there are more.
ColumnLayout {
    id: list

    property var rows: []
    property int few: 5
    property bool all: false
    // A row, with `required property var modelData`.
    property Component delegate

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    Repeater {
        model: list.all ? list.rows : list.rows.slice(0, list.few)
        delegate: list.delegate
    }
    LogosLink {
        objectName: list.objectName + "All"
        visible: list.rows.length > list.few
        text: list.all ? qsTr("Show fewer") : qsTr("Show all %1").arg(list.rows.length)
        onActivated: list.all = !list.all
    }
}
