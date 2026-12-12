import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A titled section of a page.
Rectangle {
    id: card

    property string title: ""
    property string subtitle: ""
    property string note: ""
    default property alias content: body.data
    property alias trailing: trailingRow.data

    Layout.fillWidth: true
    implicitHeight: column.implicitHeight + 2 * Theme.spacing.large
    color: Theme.palette.surface
    radius: Theme.spacing.radiusLarge
    border.width: Theme.size.borderWidth
    border.color: Theme.palette.borderHairline

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: Theme.spacing.large
        spacing: Theme.spacing.medium

        RowLayout {
            Layout.fillWidth: true
            visible: card.title !== "" || trailingRow.children.length > 0
            spacing: Theme.spacing.medium
            LogosText {
                Layout.fillWidth: true
                text: card.title
                font.pixelSize: Theme.typography.subtitleText
                font.weight: Theme.typography.weightBold
                wrapMode: Text.Wrap
            }
            RowLayout { id: trailingRow; spacing: Theme.spacing.small }
        }
        LogosText {
            Layout.fillWidth: true
            visible: card.subtitle !== ""
            text: card.subtitle
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        ColumnLayout {
            id: body
            Layout.fillWidth: true
            spacing: Theme.spacing.medium
        }
        LogosText {
            Layout.fillWidth: true
            visible: card.note !== ""
            text: card.note
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }
}
