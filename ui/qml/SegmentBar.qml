import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Chart.js" as Chart

// How a whole splits: a thin bar of its parts, and under it a row a part with its colour, its name, how many
// and, where it has one, its amount. `parts` are the module's: `[{ text, count, share, tone, amount? }]`,
// `share` from 0 to 1. A part with none draws nothing in the bar and keeps its row.
ColumnLayout {
    id: root

    property var parts: []
    readonly property var drawn: Chart.colored(parts, Theme.palette.error)
    readonly property int count: parts.filter(p => p.count > 0).length

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    Item {
        id: bar
        Layout.fillWidth: true
        implicitHeight: 24
        Accessible.role: Accessible.Chart
        Accessible.name: root.parts.map(p => p.text + ": " + p.count).join(", ")

        // An empty track while there is nothing to split.
        Rectangle {
            visible: root.count === 0
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 8
            radius: 4
            color: Theme.palette.borderHairline
        }
        Row {
            anchors.fill: parent
            spacing: 2
            Repeater {
                model: root.drawn
                delegate: Item {
                    id: part
                    required property var modelData
                    required property int index
                    objectName: "segment" + index
                    visible: modelData.count > 0
                    width: Math.max(4, (bar.width - 2 * (root.count - 1)) * modelData.share)
                    height: bar.height
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        height: hover.hovered ? 12 : 8
                        radius: height / 2
                        color: part.modelData.color
                    }
                    HoverHandler { id: hover }
                    LogosToolTip {
                        text: part.modelData.text + ": " + part.modelData.count + (part.modelData.amount ? ", " + part.modelData.amount.text : "")
                        visible: hover.hovered
                    }
                }
            }
        }
    }

    Repeater {
        model: root.drawn
        delegate: RowLayout {
            required property var modelData
            required property int index
            objectName: "part_" + modelData.key
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            Rectangle { implicitWidth: 10; implicitHeight: 10; radius: 2; color: modelData.color }
            LogosText {
                Layout.fillWidth: true
                text: modelData.text
                wrapMode: Text.Wrap
            }
            LogosText {
                visible: modelData.amount !== undefined
                text: modelData.amount ? modelData.amount.text : ""
                color: Theme.palette.textSecondary
            }
            LogosText {
                objectName: "partCount"
                Layout.preferredWidth: 32
                horizontalAlignment: Text.AlignRight
                text: modelData.count
                font.weight: Theme.typography.weightBold
            }
        }
    }
}
