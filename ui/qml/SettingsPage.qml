import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Settings: what every role shares, in titled groups. Monero (the network,
// as a list of choices, and the node that reads it), the Bridge (its program
// and the attestation program Relay shows) and, folded under Advanced, what
// only someone running a test network needs (the bridge's state account, a
// devnet's own build ids, Deploy). Save is enabled when something changed (and
// on first run, until the app is set up); first run is a short numbered
// path. The account is not here: each role selects its own, at the top of its pages
// ("Select account in LEZ wallet"). Stored by the modules, so every app that uses them shares it.
Page {
    id: page
    objectName: "settingsPage"

    required property ZxmrClient client
    signal done()
    signal deployRequested()

    readonly property var networks: ["regtest", "stagenet", "testnet", "mainnet"]
    readonly property var networkNames: [qsTr("Regtest: a test network on this computer"), qsTr("Stagenet"),
                                         qsTr("Testnet"), qsTr("Mainnet: real Monero")]
    property int networkIndex: 0
    property string saveError: ""
    property bool saving: false

    title: qsTr("Settings")
    subtitle: client.configured ? qsTr("How this app reaches Monero and the zXMR bridge.")
                                : qsTr("A few things to set before zXMR can work.")

    function load() {
        const c = client.config || {}
        networkIndex = Math.max(0, networks.indexOf(c.network || "regtest"))
        programId.text = c.programId || ""
        stateAccount.text = c.stateAccount || ""
        attestation.text = client.attestationProgram
        zxmrImage.text = c.expectedImageId || ""
        attestationImage.text = client.attestationConfig.expectedImageId || ""
    }
    Component.onCompleted: { load(); if (visible) readNode() }
    onVisibleChanged: if (visible) { load(); readNode() }

    // The network chosen above: its node is the one shown and set below.
    readonly property string chosenNetwork: networks[Math.max(0, networkIndex)]
    property string nodeError: ""
    property bool nodeSaving: false
    // Later, not from inside the binding that changed the network.
    onChosenNetworkChanged: if (visible) Qt.callLater(readNode)
    // The network whose node the field was filled with: what a person typed
    // stays until they pick another network.
    property string nodeFilledFor: ""
    // The node address as it was read, to tell a change from none.
    property string nodeShown: ""
    function readNode() {
        const network = chosenNetwork
        client.readNode(network, function () {
            if (network !== chosenNetwork) return
            const url = client.node && client.node.url ? client.node.url : ""
            if (nodeFilledFor !== network) {
                nodeUrl.text = url
                // A read that failed fills nothing: the next one does.
                if (url) { nodeFilledFor = network; nodeShown = url }
            } else if (nodeUrl.text === "") {
                nodeUrl.text = url
                nodeShown = url
            }
        })
    }

    function isNodeUrl(s) { return /^https?:\/\/[^\s\/]+(:[0-9]+)?\/?$/.test(s.trim()) }

    function isHex32(s) { return /^(0x)?[0-9a-fA-F]{64}$/.test(s.trim()) }

    // What the form holds against what is saved.
    readonly property bool valid: (programId.text.trim() === "" || isHex32(programId.text))
                                  && (attestation.text.trim() === "" || isHex32(attestation.text))
                                  && (zxmrImage.text === "" || isHex32(zxmrImage.text))
                                  && (attestationImage.text === "" || isHex32(attestationImage.text))
    readonly property bool changed: {
        const c = client.config || {}
        return networks[networkIndex] !== (c.network || "regtest")
            || Z.hex(programId.text.trim()) !== Z.hex(c.programId || "")
            || Z.hex(stateAccount.text.trim()) !== Z.hex(c.stateAccount || "")
            || Z.hex(attestation.text.trim()) !== Z.hex(client.attestationProgram || "")
            || Z.hex(zxmrImage.text.trim()) !== Z.hex(c.expectedImageId || "")
            || Z.hex(attestationImage.text.trim()) !== Z.hex(client.attestationConfig.expectedImageId || "")
    }
    // Why Save is greyed out: nothing to save, or something that cannot be saved.
    readonly property string saveReason: saving ? qsTr("Saving…")
        : !valid ? qsTr("An id is 64 hexadecimal digits: check the ones marked below.")
        : !changed && client.configured ? qsTr("Nothing has changed.") : ""

    function save() {
        page.saving = true
        page.saveError = ""
        page.client.configure({
            network: page.networks[page.networkIndex],
            programId: Z.hex(programId.text.trim()),
            stateAccount: Z.hex(stateAccount.text.trim()),
            // The old single account, kept (a role with none of its own acts as it); none is the all-zero account.
            account: Z.hex(page.client.config.account || "") || page.client.noAccount,
            expectedImageId: Z.hex(zxmrImage.text.trim())
        }, Z.hex(attestation.text.trim()), function (err) {
            page.saving = false
            if (err) page.saveError = err
            else page.done()
        }, Z.hex(attestationImage.text.trim()))
    }

    // First run: what to do, in order.
    Card {
        objectName: "firstRunCard"
        Layout.maximumWidth: 760
        visible: !page.client.configured
        title: qsTr("Getting started")
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            lineHeight: 1.2
            text: qsTr("1. Open the LEZ Wallet app and open (or create) your wallet, with a public account.\n"
                       + "2. Below, choose the Monero network and enter the bridge's program id: whoever runs the bridge gives it to you. Running your own test network? See Advanced.\n"
                       + "3. Save, then select the account each role acts as, at the top of its pages (Use, Operate, Curate, Relay).")
        }
    }

    Card {
        objectName: "networkCard"
        Layout.maximumWidth: 760
        title: qsTr("Monero")
        subtitle: qsTr("The network zXMR reads and pays on. Everyone you trade with uses the same one.")
        ColumnLayout {
            objectName: "networkChoices"
            Layout.fillWidth: true
            spacing: 0
            Repeater {
                model: page.networkNames
                delegate: LogosRadioButton {
                    required property string modelData
                    required property int index
                    objectName: "network_" + page.networks[index]
                    text: modelData
                    checked: page.networkIndex === index
                    onClicked: page.networkIndex = index
                }
            }
        }
        LogosFormLayout {
            objectName: "nodeCard"
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Monero node")
                help: qsTr("The address of a Monero node (monerod) you run, or your test network's: http://127.0.0.1:18081 for a local regtest. Kept for every app on this device.")
                error: nodeUrl.text !== "" && !page.isNodeUrl(nodeUrl.text) ? qsTr("An address like http://host:port") : ""
                LogosTextField { id: nodeUrl; objectName: "nodeUrlField"; placeholderText: "http://127.0.0.1:18081" }
            }
            rightActions: [
                LogosButton {
                    objectName: "saveNodeButton"
                    text: page.nodeSaving ? qsTr("Saving…") : qsTr("Use this node")
                    enabled: !page.nodeSaving && page.isNodeUrl(nodeUrl.text)
                             && nodeUrl.text.trim() !== page.nodeShown
                    onClicked: {
                        page.nodeSaving = true
                        page.nodeError = ""
                        page.client.setNode(page.chosenNetwork, nodeUrl.text.trim(), function (err) {
                            page.nodeSaving = false
                            page.nodeError = err
                            if (!err) page.nodeShown = nodeUrl.text.trim()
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
        objectName: "bridgeCard"
        Layout.maximumWidth: 760
        title: qsTr("Bridge")
        subtitle: qsTr("Which zXMR bridge this app uses.")
        LogosFormLayout {
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Bridge program")
                help: qsTr("Its id on LEZ, 64 hexadecimal digits. Ask whoever runs the bridge; empty until one is deployed.")
                error: programId.text !== "" && !page.isHex32(programId.text) ? qsTr("64 hexadecimal digits") : ""
                LogosTextField { id: programId; objectName: "programIdField"; placeholderText: "ab12…" }
            }
            LogosFormField {
                label: qsTr("Attestation program")
                help: qsTr("The program that keeps Monero's chain on LEZ, which Relay shows. Optional; other apps that read Monero through it share it.")
                error: attestation.text !== "" && !page.isHex32(attestation.text) ? qsTr("64 hexadecimal digits") : ""
                LogosTextField { id: attestation; objectName: "attestationField" }
            }
        }
    }

    Details {
        id: advanced
        objectName: "advanced"
        Layout.maximumWidth: 760
        title: qsTr("Advanced")
        Card {
            title: qsTr("For a test network of your own")
            subtitle: qsTr("Most people never need these.")
            LogosFormLayout {
                Layout.fillWidth: true
                LogosFormField {
                    label: qsTr("Bridge state account")
                    help: qsTr("Empty to use the bridge program's own.")
                    LogosTextField { id: stateAccount }
                }
                LogosFormField {
                    label: qsTr("Bridge build id")
                    help: qsTr("Empty to require the reviewed build. A test network that deploys its own build gives that build's id here.")
                    error: zxmrImage.text !== "" && !page.isHex32(zxmrImage.text) ? qsTr("64 hexadecimal digits") : ""
                    LogosTextField { id: zxmrImage; objectName: "zxmrImageField" }
                }
                LogosFormField {
                    label: qsTr("Attestation build id")
                    help: qsTr("The same for the attestation program.")
                    error: attestationImage.text !== "" && !page.isHex32(attestationImage.text) ? qsTr("64 hexadecimal digits") : ""
                    LogosTextField { id: attestationImage; objectName: "attestationImageField" }
                }
            }
            LogosText {
                Layout.fillWidth: true
                text: qsTr("No bridge yet? Put the zXMR programs on your own test network and start them. Their ids come back here.")
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosButton {
                objectName: "openDeployButton"
                compact: true
                text: qsTr("Deploy programs…")
                onClicked: page.deployRequested()
            }
        }
    }

    // Save: greyed out, with why, until there is something to save.
    ActionRow {
        Layout.maximumWidth: 760
        ActionButton {
            objectName: "saveSettingsButton"
            text: page.saving ? qsTr("Saving…") : page.client.configured ? qsTr("Save") : qsTr("Save and continue")
            primary: true
            reason: page.saveReason
            onClicked: page.save()
        }
        LogosButton {
            visible: page.client.configured
            compact: true
            text: qsTr("Cancel")
            onClicked: page.done()
        }
    }
    LogosText {
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.saveError !== ""
        text: page.saveError
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }

    Card {
        objectName: "lezWalletCard"
        Layout.maximumWidth: 760
        title: qsTr("Your LEZ wallet")
        subtitle: qsTr("zXMR signs your deposits and redemptions with the wallet unlocked in the LEZ Wallet app, for the account each role selects on its page. Unlock it there (\"I already have a wallet\", then its config and storage files). This app never holds its keys.")
    }

    LogosNotice {
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.client.fixtureMode
        severity: LogosNotice.Warning
        title: qsTr("Fixture mode")
        message: qsTr("This view reads a fixture file in place of your node: for tests and screenshots only.")
    }
}
