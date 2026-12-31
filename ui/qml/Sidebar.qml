import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "Zxmr.js" as Z

// The app's sidebar: Overview, the four roles as a 2×2 grid, the role's pages under it,
// then "Your account" (with the Monero network: the one place it is shown) and
// Settings. Overview, and Settings with Deploy under it, are the current place while open:
// no role or page stays lit. Before setup
// Overview, the roles and pages are disabled, with a line saying why.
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
            // Plain words, not a spinner: an animation keeps the whole window redrawing for as long as
            // it runs (in software rendering that is several cores), and a read can take a minute.
            LogosText {
                objectName: "loadingText"
                visible: bar.client.loading
                text: qsTr("Reading…")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                // Hover for what is being read (the backend's words, read_logic.cpp).
                HoverHandler { id: loadingTextHover }
                LogosToolTip {
                    objectName: "loadingTextTip"
                    text: bar.client.readingText
                    visible: loadingTextHover.hovered && text !== ""
                }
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

        NavButton {
            objectName: "sideOverview"
            Layout.fillWidth: true
            Layout.bottomMargin: Theme.spacing.small
            text: qsTr("Overview")
            enabled: bar.app.navEnabled
            current: bar.app.navEnabled && bar.app.overviewShown
            onClicked: bar.app.openOverview()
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
                        current: bar.app.roleShown && bar.app.role === index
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
                // A page can be greyed out with a `reason` (Relay's, on a test attestation).
                enabled: bar.app.navEnabled && !modelData.reason
                current: bar.app.roleShown && bar.app.page === index
                onClicked: bar.app.openPage(index)
            }
        }

        // Why a page above is greyed out, written out.
        LogosText {
            objectName: "sidePagesNote"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: bar.app.navEnabled && bar.app.pagesNote !== ""
            text: bar.app.pagesNote
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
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

        // Which network. The accounts are not chosen here: each role selects its own at the top of
        // its pages (AccountSelect), so there is one choice per role and none that competes with it.
        ColumnLayout {
            objectName: "accountsNote"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            spacing: 2
            LogosText {
                objectName: "accountNetwork"
                visible: bar.client.configured
                text: qsTr("Monero %1").arg(bar.client.config.network || "")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosText {
                objectName: "accountsHint"
                Layout.fillWidth: true
                visible: bar.client.configured
                text: qsTr("Each role acts as its own LEZ account, selected at the top of its pages.")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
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
