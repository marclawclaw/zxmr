import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Relay: the attestation program monero_attestation_module feeds and reads,
// the Monero chain as LEZ knows it. A relayer's node pushes headers on its own server; this screen
// shows how far the chain on LEZ has got.
Page {
    id: page

    required property ZxmrClient client
    signal settingsRequested()

    // No attestation configured, as monero_attestation_module says; an error
    // reaching that module shows as one.
    readonly property bool unset: !client.attestationProgram && client.attestationError === ""

    readonly property var head: client.attestation
    readonly property var chain: head ? head.chain : null
    readonly property var config: head ? head.config : null
    readonly property var fraud: config && Z.tag(config.pow) === "FraudProof" ? Z.body(config.pow) : null
    readonly property real second: config ? Z.num(config.second || 1000) : 1000

    function clock(units) { return Z.num(units) * 1000 / second }

    title: qsTr("Headers and disputes")
    subtitle: qsTr("The attestation program monero_attestation_module relays to: Monero's chain as LEZ knows it. Every market names one as its source of chain state; a relayer's node pushes its headers.")

    // In place of the chain: why there is none. A plain empty state when no
    // attestation is configured (nothing is being read, so no spinner); the
    // spinner only while one is configured and being read.
    LogosStateView {
        objectName: "relayState"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.head === null
        kind: page.unset ? LogosStateView.Empty
            : page.client.attestationError !== "" ? LogosStateView.Error
            : page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.unset ? qsTr("No attestation configured")
             : page.client.attestationError !== "" ? qsTr("Could not read the attestation")
             : page.client.loading ? qsTr("Reading the attestation") : qsTr("Not read yet")
        message: page.unset ? qsTr("Set the attestation program in Settings to see Monero's chain as LEZ knows it.")
               : page.client.attestationError !== "" ? page.client.attestationError
               : page.client.loading ? "" : qsTr("Refresh to read it.")
        rightActions: [
            LogosButton {
                objectName: "relaySettingsButton"
                visible: page.unset
                text: qsTr("Open Settings")
                onClicked: page.settingsRequested()
            }
        ]
    }

    LogosCardGrid {
        Layout.fillWidth: true
        visible: page.head !== null
        LogosStatCard {
            label: qsTr("Tip")
            value: page.chain ? Z.group(String(page.chain.tip.height)) : ""
            caption: page.chain ? qsTr("Mined %1").arg(Z.relative(Z.num(page.chain.tip.timestamp) * 1000, page.client.now)) : ""
        }
        LogosStatCard {
            label: qsTr("Last advanced")
            value: page.head ? Z.relative(page.clock(page.head.stalls.advanced_at), page.client.now) : ""
            caption: qsTr("When the tip last moved on LEZ")
        }
        LogosStatCard {
            label: qsTr("Proof of work")
            value: page.fraud ? qsTr("Fraud proofs") : qsTr("Not checked")
            caption: page.fraud ? qsTr("Challenge window %1").arg(Z.duration(page.clock(page.fraud.challenge_window)))
                                : qsTr("Devnet: headers are taken as relayed")
            valueColor: page.fraud ? Theme.palette.text : Theme.palette.warning
        }
        LogosStatCard {
            label: qsTr("Fork depth")
            value: page.chain ? String(page.chain.max_fork_depth) : ""
            caption: page.config ? qsTr("Keeps %1 blocks of evidence").arg(Z.group(String(page.config.retention))) : ""
        }
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.head !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            Layout.alignment: Qt.AlignTop
            title: qsTr("The attestation")
            Field { label: qsTr("Program"); mono: true; copyable: true; value: page.client.attestationProgram }
            Field { label: qsTr("Config hash"); mono: true; copyable: true; value: page.head && page.head.configHash ? Z.hex(page.head.configHash) : "" }
            Field { label: qsTr("Monero network"); value: page.config ? String(page.config.network) : "" }
            Field { label: qsTr("Tip hash"); mono: true; copyable: true; value: page.chain ? Z.hex(page.chain.tip.hash) : "" }
            Field { label: qsTr("Checkpoint"); value: page.config ? qsTr("height %1").arg(Z.group(String(page.config.checkpoint.height))) : "" }
            Field { label: qsTr("Checkpoint hash"); mono: true; copyable: true; value: page.config ? Z.hex(page.config.checkpoint.hash) : "" }
            Field {
                visible: page.fraud !== null
                label: qsTr("Relayer stake")
                value: page.fraud ? qsTr("%1 native units; a challenger's bond %2").arg(Z.group(String(page.fraud.stake))).arg(Z.group(String(page.fraud.challenger_bond))) : ""
            }
            Field {
                visible: page.fraud !== null
                label: qsTr("Response window")
                value: page.fraud ? qsTr("%1 per move; unstaking waits %2").arg(Z.duration(page.clock(page.fraud.response_window))).arg(Z.duration(page.clock(page.fraud.withdraw_delay))) : ""
            }
        }

        Card {
            id: stalls
            Layout.alignment: Qt.AlignTop
            title: qsTr("Catch-ups")
            subtitle: qsTr("When the tip caught up after falling behind, and how far behind it was: markets read this to extend deadlines that fell in a stall.")
            readonly property var items: page.head ? page.head.stalls.stalls.slice().reverse() : []
            LogosText {
                visible: stalls.items.length === 0
                text: qsTr("No stalls recorded.")
                color: Theme.palette.textTertiary
            }
            Repeater {
                model: stalls.items.slice(0, 8)
                delegate: Field {
                    required property var modelData
                    labelWidth: 160
                    label: Z.relative(page.clock(modelData[0]), page.client.now)
                    value: qsTr("caught up after %1 behind").arg(Z.duration(page.clock(modelData[1])))
                }
            }
        }
    }

    Gap {
        message: qsTr("Disputes, relayers' stakes and who pushed which header are not readable yet: the devnet attestation checks no proof of work, and monero_attestation_module has no call for a fraud-proof attestation's claims and disputes. A relayer's node, which would report its own, does not exist yet.")
    }
}
