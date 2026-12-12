import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "Zxmr.js" as Z

// zXMR in Basecamp: one app, a tab for each role. Use is for holders: mint
// zXMR through a market's operator, follow a deposit, redeem, and read the
// token's details. Operate, Curate and Relay show the status of what an
// operator's, a curator's or a relayer's node does on its own server; what
// only an owner's key may sign stays on this device.
Rectangle {
    id: root
    objectName: "zxmrRoot"

    // Tests and the screenshot harness hand a fixture in place of the module
    // (ZxmrClient). Basecamp never sets it.
    property var fixture: null
    readonly property alias client: client
    property alias role: roles.currentIndex
    property bool settingsOpen: false
    readonly property bool narrow: width < 760

    color: Theme.palette.background
    implicitWidth: 1280
    implicitHeight: 900

    ZxmrClient {
        id: client
        fixture: root.fixture
    }

    Component.onCompleted: client.refresh()

    // Open a screen by name: "markets", "market/<id>", "deposits",
    // "deposit/<id>", "redeem", "tokens", "operate", "curate", "relay",
    // "settings". For the harness, and for links between screens.
    function show(screen) {
        const parts = String(screen).split("/")
        settingsOpen = parts[0] === "settings"
        if (settingsOpen) return
        const use = ["markets", "market", "tokens", "deposits", "deposit", "redeem"]
        if (use.indexOf(parts[0]) >= 0) {
            role = 0
            useView.show(parts[0], parts.length > 1 ? Number(parts[1]) : -1)
        } else {
            role = ["use", "operate", "curate", "relay"].indexOf(parts[0])
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // The app's bar: its name, the roles, and whose account it acts as.
        // On a phone the roles take a row of their own.
        GridLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.pageMargin(root.width)
            Layout.rightMargin: Theme.pageMargin(root.width)
            Layout.topMargin: Theme.spacing.medium
            columns: root.narrow ? 5 : 6
            columnSpacing: Theme.spacing.large
            rowSpacing: 0

            LogosText {
                Layout.row: 0
                Layout.column: 0
                text: "zXMR"
                font.pixelSize: Theme.typography.panelTitleText
                font.weight: Theme.typography.weightBold
            }

            LogosTabBar {
                id: roles
                objectName: "roleTabs"
                Layout.row: root.narrow ? 1 : 0
                Layout.column: root.narrow ? 0 : 1
                Layout.columnSpan: root.narrow ? 5 : 1
                Layout.preferredWidth: 4 * 92
                Layout.alignment: Qt.AlignBottom
                LogosTabButton { text: qsTr("Use") }
                LogosTabButton { text: qsTr("Operate") }
                LogosTabButton { text: qsTr("Curate") }
                LogosTabButton { text: qsTr("Relay") }
                onCurrentIndexChanged: root.settingsOpen = false
            }

            Item { Layout.row: 0; Layout.column: root.narrow ? 1 : 2; Layout.fillWidth: true }

            ColumnLayout {
                Layout.row: 0
                Layout.column: root.narrow ? 2 : 3
                spacing: 0
                visible: client.configured && root.width >= 520
                LogosText {
                    Layout.alignment: Qt.AlignRight
                    text: qsTr("LEZ account")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                }
                LogosText {
                    objectName: "accountLabel"
                    Layout.alignment: Qt.AlignRight
                    text: Z.short(client.account) + " · " + (client.config.network || "")
                    font.family: Theme.typography.mono
                }
            }

            LogosSpinner {
                Layout.row: 0
                Layout.column: root.narrow ? 3 : 4
                visible: client.loading
                implicitWidth: 20
                implicitHeight: 20
            }

            LogosIconButton {
                Layout.row: 0
                Layout.column: root.narrow ? 3 : 4
                visible: !client.loading
                objectName: "refreshButton"
                iconSource: LogosIcons.refresh
                enabled: !client.loading
                onClicked: client.refresh()
            }

            LogosButton {
                Layout.row: 0
                Layout.column: root.narrow ? 4 : 5
                objectName: "settingsButton"
                text: qsTr("Settings")
                compact: true
                onClicked: root.settingsOpen = !root.settingsOpen
            }
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: Theme.size.borderWidth
            color: Theme.palette.borderHairline
        }

        LogosNotice {
            objectName: "errorNotice"
            Layout.fillWidth: true
            Layout.leftMargin: Theme.pageMargin(root.width)
            Layout.rightMargin: Theme.pageMargin(root.width)
            Layout.topMargin: Theme.spacing.medium
            visible: client.error !== ""
            severity: LogosNotice.Error
            title: qsTr("zxmr_module answered with an error")
            message: client.error
        }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: root.settingsOpen || (!client.configured && !client.loading && client.refreshedAt > 0) ? 4 : roles.currentIndex

            UseView { id: useView; client: client; onSettingsRequested: root.settingsOpen = true }
            OperateView { client: client }
            CurateView { client: client }
            RelayView { client: client }
            SettingsPage {
                client: client
                onDone: root.settingsOpen = false
            }
        }
    }
}
