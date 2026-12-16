import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A choice in a list of one: a market to open a vault in. Three states, told apart by more than
// colour: the one chosen has an accent border and a filled radio mark; the one under the pointer
// has a lighter fill; every other is plain. What is wrong with a choice (not approved yet) is a
// word in its own line, never a dimmed row: a choice that can be taken looks like one.
//
//     MarketRow { title: "Market 1 · curated by …"; subtitle: "…"; status: "Not approved yet"; statusTone: "wait"
//                 hint: "Selected: ask its curator below."; selected: true; onClicked: … }
Item {
    id: row

    property string title: ""
    property string subtitle: ""
    // A word on the right that needs a look, in its tone (Tone.qml), and a line shown only while the row
    // is the one chosen: what choosing it does next.
    property string status: ""
    property string statusTone: "wait"
    property string hint: ""
    property bool selected: false
    readonly property bool hovered: area.containsMouse
    readonly property alias statusItem: statusText
    readonly property alias hintItem: hintText
    readonly property alias titleItem: titleText
    readonly property alias subtitleItem: subtitleText
    readonly property alias frame: frame

    signal clicked()

    implicitHeight: body.implicitHeight + 2 * Theme.spacing.medium
    Layout.fillWidth: true

    Accessible.role: Accessible.RadioButton
    Accessible.name: title
    Accessible.description: [status, subtitle].filter(t => t !== "").join(", ")
    Accessible.checked: selected
    Accessible.onPressAction: row.clicked()

    Rectangle {
        id: frame
        objectName: "rowFrame"
        anchors.fill: parent
        radius: Theme.spacing.radiusMedium
        color: row.selected ? Theme.colors.getColor(Theme.palette.primary, 0.12)
             : row.hovered ? Theme.palette.hover : "transparent"
        border.width: row.selected ? 2 : Theme.size.borderWidth
        border.color: row.selected ? Theme.palette.primary : row.hovered ? Theme.palette.borderTertiary : Theme.palette.borderHairline
    }

    RowLayout {
        id: body
        anchors.fill: parent
        anchors.margins: Theme.spacing.medium
        spacing: Theme.spacing.medium

        // The radio mark: an empty ring, or a ring with a dot.
        Rectangle {
            objectName: "rowMark"
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: 20
            Layout.preferredHeight: 20
            radius: 10
            color: "transparent"
            border.width: 2
            border.color: row.selected ? Theme.palette.primary : Theme.palette.borderTertiary
            Rectangle {
                anchors.centerIn: parent
                width: 10
                height: 10
                radius: 5
                visible: row.selected
                color: Theme.palette.primary
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.tiny / 2
            LogosText {
                id: titleText
                Layout.fillWidth: true
                text: row.title
                wrapMode: Text.Wrap
                font.weight: row.selected ? Theme.typography.weightBold : Theme.typography.weightRegular
            }
            LogosText {
                id: subtitleText
                Layout.fillWidth: true
                visible: row.subtitle !== ""
                text: row.subtitle
                wrapMode: Text.Wrap
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosText {
                id: hintText
                objectName: "rowHint"
                Layout.fillWidth: true
                visible: row.selected && row.hint !== ""
                text: row.hint
                wrapMode: Text.Wrap
                color: Theme.palette.text
                font.pixelSize: Theme.typography.secondaryText
            }
        }
        Tone {
            id: statusText
            objectName: "rowStatus"
            Layout.alignment: Qt.AlignTop
            visible: row.status !== ""
            text: row.status
            tone: row.statusTone
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: row.clicked()
    }
}
