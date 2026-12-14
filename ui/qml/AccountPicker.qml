import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// The account a role acts as ("Your account"): the one shown, and a list of
// the open LEZ wallet's public accounts (read only), each with its name when
// the app knows one and its balance in LGO, to choose another from. A choice
// saves the configuration with the account changed and the rest kept. Every role app has its own picker (this component is
// shared, each app's config is its own). With no wallet open it says so and
// points to the LEZ Wallet app.
ColumnLayout {
    id: picker

    required property ZxmrClient client
    // Whether to show the Monero network under the account: the one place the app shows it.
    property bool showNetwork: true
    property string error: ""
    property bool saving: false
    readonly property alias dialog: dlg
    readonly property alias changeButton: change

    spacing: 2

    function open() {
        picker.error = ""
        dlg.open()
        client.readWalletAccounts()
    }

    function choose(id) {
        if (saving) return
        saving = true
        error = ""
        client.chooseAccount(id, function (err) {
            saving = false
            if (err) error = err
            else dlg.close()
        })
    }

    LogosText {
        text: qsTr("Your account")
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
    }
    LogosText {
        objectName: "accountLabel"
        Layout.fillWidth: true
        text: picker.client.hasAccount ? Z.short(picker.client.account) : qsTr("Not set")
        font.family: picker.client.hasAccount ? Theme.typography.mono : Theme.typography.publicSans
        color: picker.client.hasAccount ? Theme.palette.text : Theme.palette.textTertiary
        elide: Text.ElideRight
    }
    LogosText {
        objectName: "accountNetwork"
        visible: picker.showNetwork && picker.client.configured
        text: qsTr("Monero %1").arg(picker.client.config.network || "")
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
    }
    LogosButton {
        id: change
        objectName: "accountChange"
        compact: true
        text: picker.client.hasAccount ? qsTr("Change") : qsTr("Choose")
        onClicked: picker.open()
    }

    LogosDialog {
        id: dlg
        objectName: "accountDialog"
        parent: Overlay.overlay
        title: qsTr("Your account")
        preferredWidth: 520

        readonly property alias list: accounts

        body: ColumnLayout {
            spacing: Theme.spacing.medium

            LogosText {
                Layout.fillWidth: true
                text: qsTr("The account this app acts as: it pays for your deposits and redemptions, and is the curator or operator of what you open. These are the accounts of the wallet open in the LEZ Wallet app.")
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "accountsReading"
                visible: picker.client.walletAccountsReading
                text: qsTr("Reading the wallet…")
                color: Theme.palette.textTertiary
            }
            // What the wallet read is doing (the backend's words).
            ReadingLine {
                objectName: "accountsReadingLine"
                client: picker.client
                failures: false
                visible: picker.client.walletAccountsReading && readState === "reading" && text !== ""
            }
            LogosText {
                objectName: "accountsError"
                Layout.fillWidth: true
                visible: !picker.client.walletAccountsReading && picker.client.walletAccountsError !== ""
                text: qsTr("The wallet could not be read: %1").arg(picker.client.walletAccountsError)
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
            LogosNotice {
                objectName: "noWallet"
                Layout.fillWidth: true
                visible: !picker.client.walletAccountsReading && picker.client.walletAccountsError === "" && picker.client.walletAccounts.length === 0
                severity: LogosNotice.Info
                title: qsTr("Your LEZ wallet is locked")
                message: qsTr("Open the LEZ Wallet app, choose \"I already have a wallet\" (or create one) and open its config and storage files, unlock it, make a public account if it has none, then check again.")
            }
            Repeater {
                id: accounts
                model: picker.client.walletAccounts
                delegate: LogosButton {
                    id: row
                    required property var modelData
                    objectName: "account_" + modelData.id
                    Layout.fillWidth: true
                    readonly property bool current: modelData.id === picker.client.account
                    enabled: !picker.saving
                    // Name or short id, what it holds, and whether it is the one in use: words.
                    text: picker.client.nameOf(modelData.id)
                          + (modelData.balance !== "" ? "  ·  " + Z.amount(modelData.balance, Z.tokenMeta(Z.NATIVE_TOKEN, null)) : "")
                          + (current ? "  ·  " + qsTr("in use") : "")
                    onClicked: picker.choose(modelData.id)
                }
            }
            LogosText {
                objectName: "accountError"
                Layout.fillWidth: true
                visible: picker.error !== ""
                text: picker.error
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }
        leftActions: [
            LogosButton { objectName: "accountClose"; text: qsTr("Close"); onClicked: dlg.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "accountCheck"
                text: picker.client.walletAccountsReading ? qsTr("Reading…") : qsTr("Check again")
                enabled: !picker.client.walletAccountsReading
                onClicked: picker.client.readWalletAccounts()
            }
        ]
    }
}
