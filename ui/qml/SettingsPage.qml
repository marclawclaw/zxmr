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
// ("Select account"). Stored by the modules, so every app that uses them shares it.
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
    // The time zone times are shown in (zxmr_module's config `timeZone`): the machine's own, UTC, or an
    // IANA name, which the module checks when it is saved.
    property int zoneMode: 0
    readonly property string zoneSetting: zoneMode === 0 ? "" : zoneMode === 1 ? "UTC" : zoneName.text.trim()
    readonly property string localZone: (client.config || {}).localTimeZone || ""
    property string saveError: ""
    property bool saving: false

    title: qsTr("Settings")
    subtitle: client.configured ? qsTr("How this app reaches Monero and the zXMR bridge.")
                                : qsTr("A few things to set before zXMR can work.")

    function load() {
        const c = client.config || {}
        networkIndex = Math.max(0, networks.indexOf(c.network || "regtest"))
        const zone = c.timeZone || ""
        zoneMode = zone === "" ? 0 : zone === "UTC" ? 1 : 2
        zoneName.text = zoneMode === 2 ? zone : ""
        // The stored ids are hex, as the module keeps them: shown as the addresses the module made of them.
        loadedProgram = c.programIdAddress ? c.programIdAddress.address : (c.programId || "")
        programId.text = loadedProgram
        loadedState = c.stateAccountAddress ? c.stateAccountAddress.address : (c.stateAccount || "")
        stateAccount.text = loadedState
        // The stored attestation program is hex too: shown as its address as soon as the module has said it.
        loadedAttestation = client.attestationProgram
        attestation.text = loadedAttestation
        loadedFeed = c.feedProgramAddress ? c.feedProgramAddress.address : (c.feedProgram || "")
        feedProgram.text = loadedFeed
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

    // The attestation this node relays for, as a LEZ address (base58) or, from an older config, 64 hex digits:
    // the module reads what was typed (address_of) and answers the id and its address.
    property string loadedAttestation: ""
    // The bridge program, its state account and the price-feed program as they were shown when the page was loaded, and what the
    // module says of what is typed now (an address, or hex); what is untouched stands as it is stored.
    property string loadedProgram: ""
    property string loadedState: ""
    property string loadedFeed: ""
    AddressOf { id: programAnswer; client: page.client; text: programId.text }
    AddressOf { id: stateAnswer; client: page.client; text: stateAccount.text }
    AddressOf { id: feedAnswer; client: page.client; text: feedProgram.text }
    readonly property var programParsed: programAnswer
    readonly property bool programUnchanged: programId.text.trim() === loadedProgram
    readonly property bool stateUnchanged: stateAccount.text.trim() === loadedState
    readonly property bool feedUnchanged: feedProgram.text.trim() === loadedFeed
    readonly property string feedHex: feedProgram.text.trim() === "" ? ""
        : feedUnchanged ? Z.hex((client.config || {}).feedProgram || "") : feedAnswer.hex
    readonly property string programHex: programId.text.trim() === "" ? ""
        : programUnchanged ? Z.hex((client.config || {}).programId || "") : programAnswer.hex
    readonly property string stateHex: stateAccount.text.trim() === "" ? ""
        : stateUnchanged ? Z.hex((client.config || {}).stateAccount || "") : stateAnswer.hex
    readonly property string attText: attestation.text.trim()
    CurateQuery {
        id: attAnswer
        client: page.client
        request: page.attText === "" ? null : { method: "address_of", args: [page.attText] }
    }
    // What the module said of this very text; none while it is being asked.
    readonly property var attParsed: attAnswer.result && attAnswer.result.text === attText ? attAnswer.result : null
    // The stored value, untouched, stands as it is: nothing is asked for it to be saved again.
    readonly property bool attUnchanged: attText === loadedAttestation
    readonly property bool attValid: attText === "" || attUnchanged || (attParsed !== null && attParsed.ok === true)
    readonly property string attHex: attText === "" ? ""
        : attUnchanged ? Z.hex(client.attestationProgram || "")
        : attParsed !== null && attParsed.ok === true ? attParsed.hex : ""
    // The stored one is shown as an address once the module has said it, if it was not changed by then.
    function showStoredAddress() {
        const r = attParsed
        if (r && r.ok && loadedAttestation !== "" && attText === loadedAttestation && r.address !== attText) {
            loadedAttestation = r.address
            attestation.text = r.address
        }
    }
    // Later, not from inside the binding that read the answer.
    Connections {
        target: attAnswer
        function onResultChanged() { Qt.callLater(page.showStoredAddress) }
    }

    readonly property string attestationHelp: qsTr("The attestation your node pushes Monero's headers to and watches, which Relay shows. It is not what every market uses: each market names its own, and you choose one when you open a market. Optional; other apps on this node share it. A LEZ address (base58); 64 hexadecimal digits are accepted too.")

    function isHex32(s) { return /^(0x)?[0-9a-fA-F]{64}$/.test(s.trim()) }

    // What the form holds against what is saved.
    readonly property bool valid: (programId.text.trim() === "" || programUnchanged || programAnswer.ok)
                                  && (stateAccount.text.trim() === "" || stateUnchanged || stateAnswer.ok)
                                  && (feedProgram.text.trim() === "" || feedUnchanged || feedAnswer.ok)
                                  && (zoneMode !== 2 || zoneSetting !== "")
                                  && attValid
                                  && (zxmrImage.text === "" || isHex32(zxmrImage.text))
                                  && (attestationImage.text === "" || isHex32(attestationImage.text))
    readonly property bool changed: {
        const c = client.config || {}
        return networks[networkIndex] !== (c.network || "regtest")
            || zoneSetting !== (c.timeZone || "")
            || programHex !== Z.hex(c.programId || "")
            || stateHex !== Z.hex(c.stateAccount || "")
            || feedHex !== Z.hex(c.feedProgram || "")
            || attHex !== Z.hex(client.attestationProgram || "")
            || Z.hex(zxmrImage.text.trim()) !== Z.hex(c.expectedImageId || "")
            || Z.hex(attestationImage.text.trim()) !== Z.hex(client.attestationConfig.expectedImageId || "")
    }
    // Why Save is greyed out: nothing to save, or something that cannot be saved.
    readonly property string saveReason: saving ? qsTr("Saving…")
        : !valid ? (zoneMode === 2 && zoneSetting === "" ? qsTr("Type the name of a time zone, such as Europe/Paris, or choose another.")
                                                         : qsTr("Check the ids marked below: an address is about 44 letters and digits, a build id is 64 hexadecimal digits."))
        : !changed && client.configured ? qsTr("Nothing has changed.") : ""

    function save() {
        page.saving = true
        page.saveError = ""
        page.client.configure({
            network: page.networks[page.networkIndex],
            programId: page.programHex,
            stateAccount: page.stateHex,
            feedProgram: page.feedHex,
            // The old single account, kept as it is stored (no role acts as it: each chooses its own); none is the all-zero account.
            account: Z.hex(page.client.config.account || "") || page.client.noAccount,
            expectedImageId: Z.hex(zxmrImage.text.trim()),
            timeZone: page.zoneSetting
        }, attHex, function (err) {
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
            text: qsTr("1. Open the LEZ App and open (or create) your wallet, with a public account.\n"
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
                ActionButton {
                    objectName: "saveNodeButton"
                    compact: false
                    text: page.nodeSaving ? qsTr("Saving…") : qsTr("Use this node")
                    reason: page.nodeSaving ? qsTr("Saving…")
                          : !page.isNodeUrl(nodeUrl.text) ? qsTr("Type an address like http://host:port.")
                          : nodeUrl.text.trim() === page.nodeShown ? qsTr("This node is already in use.") : ""
                    // Not what the field or the button says already.
                    showReason: !page.nodeSaving && (nodeUrl.text === "" || page.isNodeUrl(nodeUrl.text))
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
        objectName: "timeZoneCard"
        Layout.maximumWidth: 760
        title: qsTr("Time zone")
        subtitle: qsTr("The zone every date and time in zXMR is shown in. How long ago or to come (\"in 7 min\") does not depend on it.")
        ColumnLayout {
            objectName: "timeZoneChoices"
            Layout.fillWidth: true
            spacing: 0
            LogosRadioButton {
                objectName: "timeZone_local"
                text: page.localZone !== "" ? qsTr("Local (%1)").arg(page.localZone) : qsTr("Local: this computer's time zone")
                checked: page.zoneMode === 0
                onClicked: page.zoneMode = 0
            }
            LogosRadioButton {
                objectName: "timeZone_utc"
                text: qsTr("UTC")
                checked: page.zoneMode === 1
                onClicked: page.zoneMode = 1
            }
            LogosRadioButton {
                objectName: "timeZone_named"
                text: qsTr("Another time zone")
                checked: page.zoneMode === 2
                onClicked: { page.zoneMode = 2; zoneName.forceActiveFocus() }
            }
        }
        LogosFormLayout {
            Layout.fillWidth: true
            visible: page.zoneMode === 2
            LogosFormField {
                objectName: "timeZoneFormField"
                label: qsTr("Time zone name")
                help: qsTr("An IANA name, such as Europe/Paris, America/New_York or Asia/Kolkata. It is checked when you save.")
                error: page.saveError.indexOf("Unknown time zone") === 0 ? page.saveError : ""
                LogosTextField { id: zoneName; objectName: "timeZoneField"; placeholderText: "Europe/Paris" }
            }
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
                help: qsTr("Its address on LEZ (base58, as the LEZ App shows it; 64 hexadecimal digits are accepted too). Ask whoever runs the bridge; empty until one is deployed.")
                error: !page.programUnchanged && programAnswer.answered && !programAnswer.ok ? programAnswer.error : ""
                LogosTextField { id: programId; objectName: "programIdField"; placeholderText: qsTr("The bridge's address on LEZ") }
            }
            LogosFormField {
                label: qsTr("Attestation your node relays for")
                help: page.attestationHelp
                error: !page.attUnchanged && page.attParsed !== null && !page.attParsed.ok ? qsTr("Not an address: a LEZ address (base58, as the LEZ App shows it), or 64 hexadecimal digits") : ""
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
                    help: qsTr("Empty to use the bridge program's own. A LEZ address, or 64 hexadecimal digits.")
                    error: !page.stateUnchanged && stateAnswer.answered && !stateAnswer.ok ? stateAnswer.error : ""
                    LogosTextField { id: stateAccount; objectName: "stateAccountField" }
                }
                LogosFormField {
                    label: qsTr("Price-feed program")
                    help: qsTr("One that is deployed already (test networks only); empty to use the one deployed from the Deploy page. A LEZ address, or 64 hexadecimal digits.")
                    error: !page.feedUnchanged && feedAnswer.answered && !feedAnswer.ok ? feedAnswer.error : ""
                    LogosTextField { id: feedProgram; objectName: "feedProgramField" }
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
        subtitle: qsTr("zXMR signs with the wallet unlocked in the LEZ App, for the account each role selects on its page. Unlock it there.")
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
