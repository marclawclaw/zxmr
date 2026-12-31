import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "Zxmr.js" as Z

// The sidebar's choices over the content, where there is no room beside it
// (a phone, a narrow pane): the app's name, refresh, Overview and Settings; the roles
// in a row; the role's pages in a row when it has more than one.
Rectangle {
    id: bar
    objectName: "switcher"

    required property var app
    readonly property ZxmrClient client: app.client
    readonly property real margin: Theme.pageMargin(width)

    color: Theme.palette.backgroundTertiary
    implicitHeight: column.implicitHeight + Theme.spacing.medium + Theme.spacing.small

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: Theme.size.borderWidth
        color: Theme.palette.borderHairline
    }

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: bar.margin
        anchors.rightMargin: bar.margin
        anchors.topMargin: Theme.spacing.medium
        spacing: Theme.spacing.small

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            LogosText {
                text: "zXMR"
                font.pixelSize: Theme.typography.panelTitleText
                font.weight: Theme.typography.weightBold
            }
            LogosText {
                objectName: "topAccount"
                Layout.fillWidth: true
                Layout.leftMargin: Theme.spacing.small
                visible: bar.client.configured
                // The network's name alone on a phone, where the two together would be cut.
                text: Theme.windowClass(bar.width) === "phone" ? bar.client.config.network || "" : qsTr("Monero %1").arg(bar.client.config.network || "")
                color: Theme.palette.textTertiary
                font.family: Theme.typography.mono
                font.pixelSize: Theme.typography.secondaryText
                elide: Text.ElideRight
            }
            Item { Layout.fillWidth: true; visible: !bar.client.configured }
            LogosText {
                objectName: "topLoadingText"
                visible: bar.client.loading
                text: qsTr("Reading…")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                // Hover for what is being read (the backend's words, read_logic.cpp).
                HoverHandler { id: topLoadingTextHover }
                LogosToolTip {
                    objectName: "topLoadingTextTip"
                    text: bar.client.readingText
                    visible: topLoadingTextHover.hovered && text !== ""
                }
            }
            LogosIconButton {
                objectName: "topRefresh"
                visible: !bar.client.loading
                iconSource: LogosIcons.refresh
                size: 32
                iconSize: 16
                flat: true
                onClicked: bar.client.refresh()
            }
            LogosButton {
                objectName: "topOverview"
                text: qsTr("Overview")
                compact: true
                enabled: bar.app.navEnabled
                variant: bar.app.overviewShown ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
                onClicked: bar.app.openOverview()
            }
            LogosButton {
                objectName: "topSettings"
                text: qsTr("Settings")
                compact: true
                variant: bar.app.settingsShown ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
                onClicked: {
                    if (bar.app.settingsShown && bar.app.navEnabled) { bar.app.place = ""; bar.app.deployOpen = false }
                    else bar.app.openSettings()
                }
            }
        }

        // The roles.
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: roles.implicitHeight + 2 * Theme.spacing.tiny
            radius: Theme.spacing.radiusLarge
            color: Theme.palette.backgroundInset

            RowLayout {
                id: roles
                anchors.fill: parent
                anchors.margins: Theme.spacing.tiny
                spacing: Theme.spacing.tiny
                Repeater {
                    model: bar.app.roles
                    delegate: NavButton {
                        required property string modelData
                        required property int index
                        objectName: "topRole" + index
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        text: modelData
                        centered: true
                        enabled: bar.app.navEnabled
                        current: bar.app.roleShown && bar.app.role === index
                        onClicked: bar.app.openRole(index)
                    }
                }
            }
        }

        // The role's pages, when there is more than one.
        RowLayout {
            Layout.fillWidth: true
            visible: bar.app.navEnabled && bar.app.pages.length > 1
            spacing: Theme.spacing.tiny
            Repeater {
                model: bar.app.pages
                delegate: NavButton {
                    required property var modelData
                    required property int index
                    objectName: "topPage" + index
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    text: modelData.short || modelData.title
                    font.pixelSize: Theme.typography.secondaryText
                    centered: true
                    enabled: !modelData.reason
                    current: bar.app.roleShown && bar.app.page === index
                    onClicked: bar.app.openPage(index)
                }
            }
        }

        // Why a page above is greyed out, written out.
        LogosText {
            objectName: "topPagesNote"
            Layout.fillWidth: true
            visible: bar.app.navEnabled && bar.app.pagesNote !== ""
            text: bar.app.pagesNote
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }

        LogosText {
            objectName: "topSetupNote"
            Layout.fillWidth: true
            visible: !bar.app.navEnabled && bar.client.refreshedAt > 0
            text: qsTr("Set up the bridge first: the roles open once Settings is saved.")
            color: Theme.palette.warning
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }
}
