import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// A program that is not there yet is a state to set up, not an error: the
// card says so, names the program Settings points at, and offers what
// to do about it. `code` is the module's (`not_deployed`, `not_initialized`,
// `wallet_closed`; ZxmrClient `setup` and `attestationNeeds`). No LEZ wallet
// open is its own state: nothing on LEZ can be read until the person opens it.
// With no LEZ wallet unlocked, the card unlocks it here (the password, Unlock): the LEZ Wallet app's
// wallet, opened by the backend. Greyed with its reason when that app has no wallet saved.
// "Initialized" is said "started" here and on the Deploy page.
Card {
    id: card

    // not_deployed | not_initialized | wallet_closed.
    property string code: ""
    // The attestation program (Relay), not the bridge.
    property bool attestation: false
    // The program's id (hex) Settings names.
    property string program: ""
    property ZxmrClient client: null

    signal settingsRequested()
    signal deployRequested()
    signal retryRequested()

    readonly property bool walletClosed: code === "wallet_closed"
    readonly property string what: attestation ? qsTr("attestation program") : qsTr("bridge program")

    // zxmr_ui's unlockJson (ZxmrClient lezUnlock): { state, error, saved, reason }; null until read.
    readonly property var unlock: client ? client.lezUnlock : null
    readonly property bool unlocking: unlock !== null && unlock.state === "working"
    readonly property bool walletSaved: unlock !== null && unlock.saved === true
    readonly property string unlockBlocked: unlock === null ? qsTr("Checking for your LEZ wallet…")
                                          : walletSaved ? "" : unlock.reason

    // The wallet opened: the password is not kept.
    onUnlockChanged: if (unlock && unlock.state === "ok" && passwordLoader.item) passwordLoader.item.text = ""
    onVisibleChanged: if (visible && walletClosed && client) client.checkLezWallet()
    Component.onCompleted: if (visible && walletClosed && client) client.checkLezWallet()

    title: walletClosed ? qsTr("Your LEZ wallet is locked")
         : code === "not_initialized" ? qsTr("The %1 isn't started yet").arg(what)
         : qsTr("The %1 isn't deployed yet").arg(what)

    LogosText {
        objectName: "setupMessage"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
        text: card.walletClosed
              ? (card.walletSaved || card.unlock === null
                 ? qsTr("Unlock your LEZ wallet: zXMR reads LEZ through it.")
                 : qsTr("Unlock your LEZ wallet: zXMR reads LEZ through it. There is none yet: create one in the LEZ Wallet app."))
              : card.code === "not_initialized"
              ? qsTr("The %1 chosen in Settings is deployed on this network, but not started. Start it from Settings, under Advanced, or choose one that is.").arg(card.what)
              : qsTr("The %1 chosen in Settings isn't deployed on this network (a fresh network, or a program of an older one). Deploy and start it from Settings, under Advanced, or choose the right one.").arg(card.what)
    }

    Field {
        objectName: "setupProgram"
        visible: !card.walletClosed && card.program !== ""
        label: qsTr("Program in Settings")
        value: Z.short(card.program, 8)
        copyValue: Z.hex(card.program)
        copyable: true
        mono: true
    }

    // Made only while the wallet is locked: no password field exists in the view otherwise (the
    // Monero wallet's password is never asked here; this is the LEZ wallet's).
    Loader {
        id: passwordLoader
        active: card.walletClosed
        visible: active
        Layout.fillWidth: true
        Layout.maximumWidth: 360
        sourceComponent: LogosTextField {
            id: passwordField
            objectName: "setupPassword"
            placeholderText: qsTr("Wallet password (empty if it has none)")
            echoMode: TextInput.Password
            enabled: card.walletSaved && !card.unlocking
            // Enter unlocks, as the button does.
            Connections {
                target: passwordField.textInput
                function onAccepted() { if (card.unlockBlocked === "" && !card.unlocking) unlockButton.clicked() }
            }
        }
    }

    LogosText {
        objectName: "setupUnlockError"
        visible: card.walletClosed && card.walletSaved && card.unlock.state === "failed" && card.unlock.error !== ""
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.error
        text: card.unlock ? card.unlock.error : ""
    }

    ActionRow {
        ActionButton {
            id: unlockButton
            objectName: "setupUnlock"
            visible: card.walletClosed
            primary: true
            text: card.unlocking ? qsTr("Unlocking…") : qsTr("Unlock")
            reason: card.unlocking ? qsTr("Waiting for the wallet to unlock.") : card.unlockBlocked
            showReason: !card.unlocking
            onClicked: card.client.unlockLezWallet(passwordLoader.item ? passwordLoader.item.text : "")
        }
        LogosButton {
            objectName: "setupDeploy"
            visible: !card.walletClosed
            variant: LogosButton.Variant.Primary
            compact: true
            text: qsTr("Deploy and start")
            onClicked: card.deployRequested()
        }
        LogosButton {
            objectName: "setupSettings"
            visible: !card.walletClosed
            compact: true
            text: qsTr("Open Settings")
            onClicked: card.settingsRequested()
        }
        LogosButton {
            objectName: "setupRetry"
            visible: card.walletClosed
            compact: true
            text: card.client && card.client.loading ? qsTr("Reading…") : qsTr("Check again")
            enabled: !(card.client && card.client.loading)
            onClicked: { card.client.checkLezWallet(); card.retryRequested() }
        }
    }
}
