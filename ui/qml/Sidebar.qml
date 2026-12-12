import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "Zxmr.js" as Z

// The app's sidebar: the four roles as a 2×2 grid, the role's pages under it,
// then whose account it acts as, on which network, and Settings. Before setup
// the roles and pages are disabled, with a line saying why.
Rectangle {
    id: bar
    objectName: "sidebar"

    required property var app
    readonly property ZxmrClient client: app.client

    color: Theme.palette.backgroundTertiary

    Rectangle {
        anchors.right: parent.right
        width: Theme.size.borderWidth
        height: parent.height
        color: Theme.palette.borderHairline
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spacing.medium
        anchors.topMargin: Theme.spacing.large
        spacing: Theme.spacing.tiny

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.small
            Layout.bottomMargin: Theme.spacing.medium
            spacing: Theme.spacing.small
            LogosText {
                Layout.fillWidth: true
                text: "zXMR"
                font.pixelSize: Theme.typography.panelTitleText
                font.weight: Theme.typography.weightBold
            }
            LogosSpinner {
                visible: bar.client.loading
                implicitWidth: 20
                implicitHeight: 20
            }
            LogosIconButton {
                objectName: "refreshButton"
                visible: !bar.client.loading
                iconSource: LogosIcons.refresh
                size: 32
                iconSize: 16
                flat: true
                onClicked: bar.client.refresh()
            }
        }

        // The roles.
        Rectangle {
            Layout.fillWidth: true
            Layout.bottomMargin: Theme.spacing.medium
            implicitHeight: roles.implicitHeight + 2 * Theme.spacing.tiny
            radius: Theme.spacing.radiusLarge
            color: Theme.palette.backgroundInset

            GridLayout {
                id: roles
                anchors.fill: parent
                anchors.margins: Theme.spacing.tiny
                columns: 2
                rowSpacing: Theme.spacing.tiny
                columnSpacing: Theme.spacing.tiny
                Repeater {
                    model: bar.app.roles
                    delegate: NavButton {
                        required property string modelData
                        required property int index
                        objectName: "sideRole" + index
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        text: modelData
                        centered: true
                        enabled: bar.app.navEnabled
                        current: bar.app.navEnabled && bar.app.role === index
                        onClicked: bar.app.openRole(index)
                    }
                }
            }
        }

        // The role's pages.
        Repeater {
            model: bar.app.pages
            delegate: NavButton {
                required property var modelData
                required property int index
                objectName: "sidePage" + index
                Layout.fillWidth: true
                text: modelData.title
                enabled: bar.app.navEnabled
                current: bar.app.navEnabled && !bar.app.settingsShown && bar.app.page === index
                onClicked: bar.app.openPage(index)
            }
        }

        LogosText {
            objectName: "sideSetupNote"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: !bar.app.navEnabled && bar.client.refreshedAt > 0
            text: qsTr("Set up the bridge first: these open once Settings is saved.")
            color: Theme.palette.warning
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }

        Item { Layout.fillHeight: true }

        // Whose account, on which network.
        ColumnLayout {
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            spacing: 2
            LogosText {
                text: qsTr("LEZ account")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosText {
                objectName: "accountLabel"
                Layout.fillWidth: true
                text: bar.client.configured ? Z.short(bar.client.account) : qsTr("Not set")
                font.family: bar.client.configured ? Theme.typography.mono : Theme.typography.publicSans
                color: bar.client.configured ? Theme.palette.text : Theme.palette.textTertiary
                elide: Text.ElideRight
            }
            LogosText {
                visible: bar.client.configured
                text: qsTr("Monero %1").arg(bar.client.config.network || "")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
        }

        NavButton {
            objectName: "sideSettings"
            Layout.fillWidth: true
            text: qsTr("Settings")
            current: bar.app.settingsShown
            onClicked: bar.app.openSettings()
        }
    }
}
