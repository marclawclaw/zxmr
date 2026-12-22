import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// A program that is not there yet is a state to set up, not an error: the
// card says so, names the program Settings points at, and offers what
// to do about it. `code` is the module's (`not_deployed`, `not_initialized`;
// ZxmrClient `setup` and `attestationNeeds`). "Initialized" is said "started" here and on the
// Deploy page.
//
// A LEZ wallet that is locked is not this card's: nothing on LEZ can be read, so whether a program is
// there is not known, and the page's setup block (AccountSelect) says so first, with the one button
// that unlocks it (Open LEZ App). This card only shows once LEZ answers.
Card {
    id: card

    // not_deployed | not_initialized.
    property string code: ""
    // The attestation program (Relay), not the bridge.
    property bool attestation: false
    // The program's id (hex) Settings names, and its `{ address, short }` when the module said it beside the id.
    property string program: ""
    property var programAddress: null
    property ZxmrClient client: null

    signal settingsRequested()
    signal deployRequested()
    signal retryRequested()

    readonly property string what: attestation ? qsTr("attestation program") : qsTr("bridge program")

    title: code === "not_initialized" ? qsTr("The %1 isn't started yet").arg(what)
         : qsTr("The %1 isn't deployed yet").arg(what)

    LogosText {
        objectName: "setupMessage"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
        text: card.code === "not_initialized"
              ? qsTr("The %1 chosen in Settings is deployed on this network, but not started. Start it from Settings, under Advanced, or choose one that is.").arg(card.what)
              : qsTr("The %1 chosen in Settings isn't deployed on this network (a fresh network, or a program of an older one). Deploy and start it from Settings, under Advanced, or choose the right one.").arg(card.what)
    }

    Field {
        objectName: "setupProgram"
        visible: card.program !== ""
        label: qsTr("Program in Settings")
        value: card.client ? card.client.addressOf(card.program, card.programAddress) : ""
        copyValue: card.client ? card.client.fullAddressOf(card.program, card.programAddress) : ""
        copyable: true
        mono: true
    }

    ActionRow {
        LogosButton {
            objectName: "setupDeploy"
            variant: LogosButton.Variant.Primary
            compact: true
            text: qsTr("Deploy and start")
            onClicked: card.deployRequested()
        }
        LogosButton {
            objectName: "setupSettings"
            compact: true
            text: qsTr("Open Settings")
            onClicked: card.settingsRequested()
        }
    }
}
