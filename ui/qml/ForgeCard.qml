import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Relay · Headers: "Try the protocol". A button that pushes a header that is false on purpose, so a
// person can play with the fraud-proof protocol: their node's watcher flags it, they challenge it
// from Disputes, and the throwaway relayer that pushed it loses its stake. What it does, costs and
// says is zxmr_module's (`forge_status`, `forge_header`, forge.rs); this card draws it.
//
// The one exception to "greyed, never hidden" (README, Shared patterns), and the person's own: on
// mainnet there is nothing to play with, and the card is not shown at all. Anywhere else it is
// shown and greyed with the reason when it cannot run (the wallet is locked, no FraudProof
// attestation, the node has no block above the attestation's tip yet, too little to pay for it).
Card {
    id: card

    required property ZxmrClient client
    readonly property var status: client.forge
    // Mainnet, by the module's own word and by the network this view is configured for.
    readonly property bool mainnet: client.headersNetwork.toLowerCase() === "mainnet"
                                    || (status !== null && status.hidden === true)
    property string error: ""
    // Settings, when the account or the attestation is what is missing.
    signal settingsRequested()
    // Disputes, where the watcher lists the false header once it has checked it.
    signal disputesRequested()

    objectName: "forgeCard"
    visible: client.attestation !== null && status !== null && !mainnet
    title: qsTr("Try the protocol")
    subtitle: qsTr("Push a false header on purpose, from a new throwaway relayer account, to watch your node flag it and to challenge it in Disputes.")

    // Why it cannot be pushed now, or "".
    readonly property string blocked: status !== null && status.available !== true ? status.reason : ""

    function push() {
        card.error = ""
        client.pushFalseHeader(function (err) {
            if (err) card.error = Z.busyText(err)
        })
    }

    ActionRow {
        objectName: "forgeRow"
        ConfirmButton {
            objectName: "forgeButton"
            client: card.client
            role: "relayer"
            text: card.client.forging ? qsTr("Pushing a false header…") : qsTr("Push a false header")
            confirmText: card.status && card.status.confirm ? card.status.confirm.button : qsTr("Push the false header")
            detail: card.status && card.status.confirm ? card.status.confirm.title + "\n\n" + card.status.confirm.lines.join("\n\n") : ""
            reason: card.client.configProblem || card.blocked
            linkText: card.status && card.status.action === "settings" ? qsTr("Open Settings ›") : ""
            busy: card.client.forging
            busyText: ""
            onLinked: card.settingsRequested()
            onConfirmed: card.push()
        }
    }

    LogosText {
        objectName: "forgeProgress"
        Layout.fillWidth: true
        visible: card.client.forging
        // What the module's job says it is doing now; before it says, what the whole takes.
        text: card.client.forgeText !== "" ? card.client.forgeText
              : qsTr("Your node is making the throwaway account, paying it, staking it and pushing the header: a few LEZ blocks, about a minute.")
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }

    LogosText {
        objectName: "forgeError"
        Layout.fillWidth: true
        visible: card.error !== ""
        text: card.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }

    // What the push made.
    ColumnLayout {
        objectName: "forgeResult"
        Layout.fillWidth: true
        visible: card.client.forged !== null && card.error === "" && !card.client.forging
        spacing: Theme.spacing.small

        LogosText {
            objectName: "forgeDone"
            Layout.fillWidth: true
            text: card.client.forged ? card.client.forged.text : ""
            color: Theme.palette.success
            wrapMode: Text.Wrap
        }
        Field {
            objectName: "forgeHeight"
            label: qsTr("Height")
            value: card.client.forged ? Z.count(Z.num(card.client.forged.height)) : ""
        }
        Field {
            objectName: "forgeForger"
            label: qsTr("Throwaway account")
            value: card.client.forged ? card.client.nameOf(card.client.forged.forger, card.client.forged.forgerAddress) : ""
            copyValue: card.client.forged ? card.client.fullAddressOf(card.client.forged.forger, card.client.forged.forgerAddress) : ""
            copyable: true
            mono: false
        }
        LogosLink {
            objectName: "forgeDisputesLink"
            text: qsTr("Open Disputes ›")
            onActivated: card.disputesRequested()
        }
    }
}
