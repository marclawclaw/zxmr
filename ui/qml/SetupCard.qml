import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// A program that is not there yet is a state to set up, not an error: the
// card says so, names the program Settings points at, and offers what
// to do about it. `code` is zxmr_module's (`not_deployed`, `not_initialized`,
// `wallet_closed`; ZxmrClient `setup` and `attestationNeeds`). No LEZ wallet
// open is its own state: nothing on LEZ can be read until the person opens it.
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

    title: walletClosed ? qsTr("Open your LEZ wallet")
         : code === "not_initialized" ? qsTr("The %1 isn't initialized yet").arg(what)
         : qsTr("The %1 isn't deployed yet").arg(what)

    LogosText {
        objectName: "setupMessage"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
        text: card.walletClosed
              ? qsTr("Open your LEZ wallet in the LEZ Wallet app: zXMR reads LEZ through it. Then check again.")
              : card.code === "not_initialized"
              ? qsTr("The %1 configured in Settings is deployed on this LEZ, but not initialized. Initialize it from the Deploy page, or point Settings at a program that is.").arg(card.what)
              : qsTr("The %1 configured in Settings isn't deployed on this LEZ (a fresh network, or settings that name a program of an older one). Deploy and initialize it, or point Settings at the right program.").arg(card.what)
    }

    Field {
        objectName: "setupProgram"
        visible: !card.walletClosed && card.program !== ""
        label: qsTr("Configured program")
        value: Z.short(card.program, 8)
        copyValue: Z.hex(card.program)
        copyable: true
        mono: true
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosButton {
            objectName: "setupSettings"
            visible: !card.walletClosed
            text: qsTr("Open Settings")
            onClicked: card.settingsRequested()
        }
        LogosButton {
            objectName: "setupDeploy"
            visible: !card.walletClosed
            variant: LogosButton.Variant.Primary
            text: qsTr("Deploy / initialize")
            onClicked: card.deployRequested()
        }
        LogosButton {
            objectName: "setupRetry"
            visible: card.walletClosed
            text: card.client && card.client.loading ? qsTr("Reading…") : qsTr("Check again")
            enabled: !(card.client && card.client.loading)
            onClicked: card.retryRequested()
        }
        Item { Layout.fillWidth: true }
    }
}
