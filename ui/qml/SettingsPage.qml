import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Settings: which bridge, on which network, as which LEZ account, and which
// attestation to watch. Stored by zxmr_module and monero_attestation_module
// (configure), so every app that uses the modules shares them. Then the
// Monero node of that network (monero_node_module, shared too), and where the
// LEZ wallet that signs is opened.
Page {
    id: page
    objectName: "settingsPage"

    required property ZxmrClient client
    signal done()

    readonly property var networks: ["regtest", "stagenet", "testnet", "mainnet"]
    property string saveError: ""
    property bool saving: false

    title: qsTr("Settings")
    subtitle: client.configured ? qsTr("The bridge this app talks to, through zxmr_module.")
                                : qsTr("Tell zxmr_module which bridge to use and which LEZ account you are. Ask the bridge's deployer for its program ids.")

    function load() {
        const c = client.config || {}
        network.currentIndex = Math.max(0, networks.indexOf(c.network || "regtest"))
        programId.text = c.programId || ""
        stateAccount.text = c.stateAccount || ""
        account.text = c.account || ""
        attestation.text = client.attestationProgram
        zxmrImage.text = c.expectedImageId || ""
        attestationImage.text = client.attestationConfig.expectedImageId || ""
    }
    Component.onCompleted: { load(); if (visible) readNode() }
    onVisibleChanged: if (visible) { load(); readNode() }

    // The network chosen above: its node is the one shown and set below.
    readonly property string chosenNetwork: networks[Math.max(0, network.currentIndex)]
    property string nodeError: ""
    property bool nodeSaving: false
    // Later, not from inside the binding that changed the network.
    onChosenNetworkChanged: if (visible) Qt.callLater(readNode)
    // The network whose node the field was filled with: what a person typed
    // stays until they pick another network.
    property string nodeFilledFor: ""
    function readNode() {
        const network = chosenNetwork
        client.readNode(network, function () {
            if (network !== chosenNetwork) return
            const url = client.node && client.node.url ? client.node.url : ""
            if (nodeFilledFor !== network) {
                nodeUrl.text = url
                // A read that failed fills nothing: the next one does.
                if (url) nodeFilledFor = network
            } else if (nodeUrl.text === "") {
                nodeUrl.text = url
            }
        })
    }

    function isNodeUrl(s) { return /^https?:\/\/[^\s\/]+(:[0-9]+)?\/?$/.test(s.trim()) }

    function isHex32(s) { return /^(0x)?[0-9a-fA-F]{64}$/.test(s.trim()) }

    Card {
        Layout.maximumWidth: 760
        LogosFormLayout {
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Monero network")
                LogosComboBox { id: network; model: page.networks }
            }
            LogosFormField {
                label: qsTr("Bridge program id")
                help: qsTr("The zXMR program's account on LEZ, hex.")
                error: programId.text !== "" && !page.isHex32(programId.text) ? qsTr("32 bytes of hex") : ""
                LogosTextField { id: programId; objectName: "programIdField"; placeholderText: "ab12…" }
            }
            LogosFormField {
                label: qsTr("Bridge root account")
                help: qsTr("Empty for the program's own PDA.")
                LogosTextField { id: stateAccount }
            }
            LogosFormField {
                label: qsTr("Your LEZ account")
                help: qsTr("The account that signs your deposits and redemptions, from the LEZ wallet.")
                error: account.text !== "" && !page.isHex32(account.text) ? qsTr("32 bytes of hex") : ""
                LogosTextField { id: account }
            }
            LogosFormField {
                label: qsTr("Attestation program")
                help: qsTr("The Monero light client monero_attestation_module relays headers to and Relay shows. Optional; shared with other apps that read Monero through that module.")
                LogosTextField { id: attestation }
            }
            LogosFormField {
                label: qsTr("Bridge image id (devnet build)")
                help: qsTr("Empty to require the reviewed build zxmr_module ships. A devnet that deploys its own build gives that build's image id; the program check then reports it as the devnet's own.")
                error: zxmrImage.text !== "" && !page.isHex32(zxmrImage.text) ? qsTr("32 bytes of hex") : ""
                LogosTextField { id: zxmrImage; objectName: "zxmrImageField" }
            }
            LogosFormField {
                label: qsTr("Attestation image id (devnet build)")
                help: qsTr("Likewise for the attestation program, checked by monero_attestation_module.")
                error: attestationImage.text !== "" && !page.isHex32(attestationImage.text) ? qsTr("32 bytes of hex") : ""
                LogosTextField { id: attestationImage; objectName: "attestationImageField" }
            }
            rightActions: [
                LogosButton {
                    text: page.saving ? qsTr("Saving…") : qsTr("Save")
                    variant: LogosButton.Variant.Primary
                    enabled: !page.saving && page.isHex32(programId.text) && page.isHex32(account.text)
                             && (zxmrImage.text === "" || page.isHex32(zxmrImage.text))
                             && (attestationImage.text === "" || page.isHex32(attestationImage.text))
                    onClicked: {
                        page.saving = true
                        page.saveError = ""
                        page.client.configure({
                            network: page.networks[network.currentIndex],
                            programId: Z.hex(programId.text.trim()),
                            stateAccount: Z.hex(stateAccount.text.trim()),
                            account: Z.hex(account.text.trim()),
                            expectedImageId: Z.hex(zxmrImage.text.trim())
                        }, Z.hex(attestation.text.trim()), function (err) {
                            page.saving = false
                            if (err) page.saveError = err
                            else page.done()
                        }, Z.hex(attestationImage.text.trim()))
                    }
                }
            ]
            leftActions: [
                LogosButton { text: qsTr("Cancel"); visible: page.client.configured; onClicked: page.done() }
            ]
        }
        LogosText {
            Layout.fillWidth: true
            visible: page.saveError !== ""
            text: page.saveError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
    }

    Card {
        objectName: "nodeCard"
        Layout.maximumWidth: 760
        title: qsTr("Monero node")
        subtitle: qsTr("Where Monero is read on %1: headers to relay, payments to prove. monero_node_module keeps it for every app on this device.").arg(page.chosenNetwork)
        LogosFormLayout {
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Node address")
                help: qsTr("A monerod you run, or your devnet's: http://127.0.0.1:18081 for a local regtest.")
                error: nodeUrl.text !== "" && !page.isNodeUrl(nodeUrl.text) ? qsTr("http://host:port") : ""
                LogosTextField { id: nodeUrl; objectName: "nodeUrlField"; placeholderText: "http://127.0.0.1:18081" }
            }
            rightActions: [
                LogosButton {
                    objectName: "saveNodeButton"
                    text: page.nodeSaving ? qsTr("Saving…") : qsTr("Use this node")
                    enabled: !page.nodeSaving && page.isNodeUrl(nodeUrl.text)
                    onClicked: {
                        page.nodeSaving = true
                        page.nodeError = ""
                        page.client.setNode(page.chosenNetwork, nodeUrl.text.trim(), function (err) {
                            page.nodeSaving = false
                            page.nodeError = err
                        })
                    }
                }
            ]
        }
        LogosText {
            objectName: "nodeStatus"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: page.nodeError !== "" ? page.nodeError
                  : page.client.nodeInfo ? qsTr("Reached: height %1.").arg(page.client.nodeInfo.height !== undefined ? page.client.nodeInfo.height : "?")
                  : page.client.nodeInfoError !== "" ? qsTr("Not reached: %1").arg(page.client.nodeInfoError)
                  : ""
            color: page.nodeError !== "" || (!page.client.nodeInfo && page.client.nodeInfoError !== "") ? Theme.palette.error : Theme.palette.textSecondary
            visible: text !== ""
        }
    }

    Card {
        objectName: "lezWalletCard"
        Layout.maximumWidth: 760
        title: qsTr("LEZ wallet")
        subtitle: qsTr("zxmr_module signs your deposits and redemptions with the wallet open in lez_core, for the account above. Open it in the LEZ Wallet app: \"I already have a wallet\", then its config and storage files. Nothing here holds its keys.")
    }

    LogosNotice {
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.client.fixtureMode
        severity: LogosNotice.Warning
        title: qsTr("Fixture mode")
        message: qsTr("This view reads a fixture file in place of zxmr_module: for tests and screenshots only.")
    }
}
