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
// With the LEZ wallet locked, the card does not ask for its password: zXMR never holds it. It
// opens the LEZ Wallet app (Basecamp brings it forward), where the person unlocks the wallet, and
// notices by itself (the backend reads whether the wallet is unlocked while the card shows);
// Check again is the fallback. A read in progress is said under the buttons (ReadingLine).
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

    // The backend reads whether the wallet is unlocked while this card says it is locked.
    readonly property bool watching: visible && walletClosed && client !== null
    onWatchingChanged: if (client) client.watchLezWallet(watching)
    Component.onCompleted: if (watching) client.watchLezWallet(true)
    Component.onDestruction: if (client) client.watchLezWallet(false)

    title: walletClosed ? qsTr("Your LEZ wallet is locked")
         : code === "not_initialized" ? qsTr("The %1 isn't started yet").arg(what)
         : qsTr("The %1 isn't deployed yet").arg(what)

    LogosText {
        objectName: "setupMessage"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
        text: card.walletClosed
              ? qsTr("Your LEZ wallet is locked. Unlock it in the LEZ Wallet app: zXMR reads LEZ through it.")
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

    ActionRow {
        LogosButton {
            objectName: "setupOpenLez"
            visible: card.walletClosed
            variant: LogosButton.Variant.Primary
            compact: true
            text: card.client && card.client.openLez && card.client.openLez.state === "asking" ? qsTr("Opening…") : qsTr("Open LEZ Wallet")
            enabled: !(card.client && card.client.openLez && card.client.openLez.state === "asking")
            onClicked: card.client.openLezWallet()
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
            onClicked: card.retryRequested()
        }
    }

    // Basecamp did not bring the app forward: say what to do instead.
    LogosText {
        objectName: "setupOpenError"
        visible: card.walletClosed && card.client !== null && card.client.openLez !== null && card.client.openLez.state === "failed"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.error
        text: card.client && card.client.openLez ? card.client.openLez.error : ""
    }

    // What is being read while "Check again" runs (the failure is the page's banner's).
    ReadingLine {
        objectName: "setupReading"
        client: card.client
        failures: false
    }
}
