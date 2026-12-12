import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Deploy: put the five programs on the LEZ network the wallet is connected
// to (a devnet's sequencer now, a testnet's later) and start the two that
// have state. It is a page of its own, outside the four roles: it reads and
// calls nothing but zxmr_module (`deploy_status`, `deploy`, `initialize`) and
// monero_attestation_module (`initialize`), through the client, and writes
// the resulting ids to Settings with the client's `configure`.
//
// The programs are RISC Zero binaries on this machine, one file each
// (`<folder>/zxmr.bin`, `attestation.bin`, `token.bin`, `ata.bin`, `feed.bin`: the
// manual price-feed program, testnet only). The
// module deploys them immutable, and the chain says what is deployed and
// whether each is the build this app expects; a build that is not the
// reviewed one (a devnet's own) is accepted only under its own image id,
// which Settings then holds. lez_core uploads a program in one call, so the
// page shows the segments and the elapsed time, not a count of segments done.
Page {
    id: page
    objectName: "deployPage"

    required property ZxmrClient client
    signal done()

    // The last `deploy_status` (null until read), and why it is not there.
    property var status: null
    property string statusError: ""
    // What this page started and is waiting for: "deploy:<name>" or
    // "initialize:<name>".
    property string running: ""
    property string message: ""
    property string callError: ""
    // The programs seen uploading, to fill Settings when one is done.
    property var seenDeploying: ({})

    readonly property var programs: status && status.programs ? status.programs : []
    readonly property bool anyDeploying: programs.some(p => p.state === "deploying")
    readonly property string folder: folderField.text.trim().replace(/\/+$/, "")
    readonly property string readyReason: status && status.ready && !status.ready.ok ? status.ready.reason : ""

    title: qsTr("Deploy")
    subtitle: qsTr("Put the zXMR programs on the LEZ network your wallet is connected to, then start them. Needs a LEZ account with funds to pay with (chosen in the sidebar), and the program binaries on this machine.")

    function byName(name) {
        return programs.find(p => p.name === name) || null
    }

    function deployed(name) {
        const p = byName(name)
        return p !== null && p.state === "deployed"
    }

    function pathOf(name) {
        return folder + "/" + name + ".bin"
    }

    // Why `p` cannot be deployed now, or "".
    function deployReason(p) {
        if (status === null) return statusError !== "" ? qsTr("LEZ was not read: %1").arg(statusError) : qsTr("Reading LEZ…")
        if (p.state === "deployed") return qsTr("Already deployed.")
        if (anyDeploying || running !== "") return qsTr("A program is uploading: one at a time.")
        if (readyReason !== "") return readyReason
        if (folder === "") return qsTr("Enter the folder with the program binaries.")
        return ""
    }

    // The check of a deployed program, as a line and a tone.
    function checkLine(p) {
        const c = p.check
        if (!c || p.state !== "deployed") return null
        if (c.code === "ok") return { text: qsTr("The reviewed build"), tone: "ok" }
        if (c.code === "unchecked") return { text: qsTr("Immutable; no reviewed build to compare with"), tone: "info" }
        if (c.code === "wrong_image_id")
            return { text: qsTr("Not the reviewed build: a devnet's own, image id %1").arg(Z.short(c.imageId || "", 6)), tone: "wait" }
        if (c.code === "mutable") return { text: qsTr("Its deployer can replace it: refused"), tone: "bad" }
        return { text: qsTr("Not checked: %1").arg(c.code || "?"), tone: "bad" }
    }

    // Whether `name`'s program is what Settings holds.
    function inSettings(name) {
        const p = byName(name)
        if (!p || !p.program) return false
        if (name === "zxmr") return Z.hex(client.config.programId || "") === Z.hex(p.program)
        if (name === "attestation") return client.attestationProgram === Z.hex(p.program)
        if (name === "feed") return Z.hex(client.config.feedProgram || "") === Z.hex(p.program)
        return true
    }

    function useReason(name) {
        const p = byName(name)
        if (!p || p.state !== "deployed") return qsTr("Deploy it first.")
        if (inSettings(name)) return qsTr("Settings already hold it.")
        if (client.config.account === undefined || client.config.account === "") return qsTr("Choose your LEZ account in the sidebar first.")
        return ""
    }

    // Settings' ids from the deployed program: its id, and, for a build that
    // is not the reviewed one, its image id (a devnet's own).
    function useInSettings(name, then) {
        const p = byName(name)
        if (!p || !p.program) return
        const own = p.check && p.check.code === "wrong_image_id" ? Z.hex(p.check.imageId || "") : null
        if (name === "zxmr") {
            const cfg = Object.assign({}, client.config, { programId: Z.hex(p.program) })
            if (own) cfg.expectedImageId = own
            client.configure(cfg, client.attestationProgram, function (err) { callError = err; if (then) then() })
        } else if (name === "attestation") {
            client.configure(Object.assign({}, client.config), Z.hex(p.program), function (err) { callError = err; if (then) then() },
                             own || client.attestationConfig.expectedImageId || "")
        } else if (name === "feed") {
            // The price-feed program the markets name and the oracle reads, and its own image id if it is not the reviewed build.
            const cfg = Object.assign({}, client.config, { feedProgram: Z.hex(p.program) })
            if (own) cfg.expectedFeedImageId = own
            client.configure(cfg, client.attestationProgram, function (err) { callError = err; if (then) then() })
        }
    }

    function initializeReason(name) {
        const p = byName(name)
        if (status === null) return qsTr("Reading LEZ…")
        if (running !== "") return qsTr("Another call is running.")
        if (readyReason !== "") return readyReason
        if (!p || p.state !== "deployed") return qsTr("Deploy it first.")
        if (p.initialized === true) return qsTr("Already started.")
        if (p.check && p.check.code === "mutable") return qsTr("Its deployer can replace it: it is refused.")
        if (name === "zxmr") {
            if (!deployed("token") || !deployed("ata")) return qsTr("Deploy the token and associated token programs first: the bridge calls them.")
            if (!inSettings("zxmr")) return qsTr("Use it in Settings first: the bridge in Settings is the one that is started.")
            if (p.check && p.check.code === "wrong_image_id" && !client.config.expectedImageId)
                return qsTr("Use it in Settings first, with its image id.")
        } else {
            if (!inSettings("attestation")) return qsTr("Use it in Settings first: the attestation in Settings is the one that is started.")
            if (p.check && p.check.code === "wrong_image_id" && !client.attestationConfig.expectedImageId)
                return qsTr("Use it in Settings first, with its image id.")
            if (powMode.currentIndex === 1 && !page.powJsonOk()) return qsTr("The fraud-proof parameters are not JSON.")
        }
        return ""
    }

    function powJsonOk() {
        try { return typeof JSON.parse(powJson.text) === "object" } catch (e) { return false }
    }

    function read() {
        client.call("deploy_status", [], function (err, s) {
            if (err) { statusError = err; return }
            statusError = ""
            // A program that was uploading and is deployed now: its id goes to Settings.
            const seen = Object.assign({}, seenDeploying)
            const fresh = []
            for (const p of (s.programs || [])) {
                if (p.state === "deploying") seen[p.name] = true
                else if (seen[p.name]) {
                    delete seen[p.name]
                    if (p.state === "deployed") fresh.push(p.name)
                }
            }
            seenDeploying = seen
            status = s
            for (const name of fresh)
                if (name === "zxmr" || name === "attestation" || name === "feed") useInSettings(name)
        }, 20000)
    }

    function deploy(p) {
        callError = ""
        message = ""
        running = "deploy:" + p.name
        client.call("deploy", [p.name, pathOf(p.name)], function (err, r) {
            running = ""
            if (err) callError = err
            else message = qsTr("%1: uploading %2 segments.").arg(p.label).arg(r.segments)
            read()
        }, 60000)
    }

    function initialize(p) {
        callError = ""
        message = ""
        running = "initialize:" + p.name
        const finish = function (err, r) {
            running = ""
            if (err) callError = err
            else message = qsTr("%1 is started.").arg(p.label)
            read()
            client.refresh()
        }
        if (p.name === "zxmr")
            client.call("initialize", ["", ""], finish, 0)
        else
            client.callModule(client.attestationModule, "initialize",
                              [checkpointField.text.trim(), powMode.currentIndex === 0 ? "unchecked" : powJson.text.trim()], finish, 0)
    }

    Component.onCompleted: if (visible) read()
    onVisibleChanged: if (visible) read()

    Timer {
        interval: 2500
        repeat: true
        running: page.visible && (page.anyDeploying || page.running !== "")
        onTriggered: page.read()
    }

    Card {
        Layout.maximumWidth: 760
        title: qsTr("Programs folder")
        subtitle: qsTr("Where the program binaries are: zxmr.bin, attestation.bin, token.bin, ata.bin and feed.bin (the manual price-feed program, testnet only; tools/lez-build.sh builds it beside zxmr.bin). The reviewed bridge and attestation builds come from the repositories' reproducible Docker builds.")
        LogosFormLayout {
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Folder")
                LogosTextField { id: folderField; objectName: "deployFolderField"; placeholderText: "/path/to/guests" }
            }
            leftActions: [
                LogosButton { text: qsTr("Back"); onClicked: page.done() }
            ]
        }
        LogosText {
            objectName: "deployReady"
            Layout.fillWidth: true
            visible: text !== ""
            text: page.statusError !== "" ? qsTr("LEZ did not answer: %1").arg(page.statusError) : page.readyReason
            color: Theme.palette.warning
            wrapMode: Text.Wrap
        }
    }

    // The five rows stay as they are while the status changes: a row is
    // not made again each time it is read.
    Repeater {
        model: ["zxmr", "attestation", "token", "ata", "feed"]
        delegate: Card {
            id: row
            required property string modelData
            readonly property var p: page.byName(modelData) || ({ name: modelData, label: "", state: "not_deployed" })
            visible: page.status !== null
            readonly property bool hasState: p.name === "zxmr" || p.name === "attestation"
            // What Settings can hold of it: the bridge's and the attestation's ids, and the price-feed program's.
            readonly property bool hasUse: hasState || p.name === "feed"
            readonly property var check: page.checkLine(p)
            objectName: "deployRow_" + p.name
            Layout.maximumWidth: 760
            title: p.label
            trailing: [
                Tone {
                    objectName: "deployState"
                    text: p.state === "deployed" ? (p.initialized === true ? qsTr("Deployed, started") : qsTr("Deployed"))
                        : p.state === "deploying" ? qsTr("Uploading")
                        : p.state === "failed" ? qsTr("Failed")
                        : p.state === "interrupted" ? qsTr("Interrupted")
                        : qsTr("Not deployed")
                    tone: p.state === "deployed" ? "ok" : p.state === "failed" || p.state === "interrupted" ? "bad"
                        : p.state === "deploying" ? "wait" : "info"
                }
            ]

            Field {
                visible: !!p.program
                label: qsTr("Program id")
                value: Z.hex(p.program || "")
                copyValue: Z.hex(p.program || "")
                copyable: true
                mono: true
            }
            RowLayout {
                visible: p.state === "deploying"
                spacing: Theme.spacing.small
                LogosSpinner { implicitWidth: 20; implicitHeight: 20 }
                LogosText {
                    objectName: "deployProgress"
                    text: qsTr("Uploading %1 segments, %2 s so far. LEZ takes the upload in one call; the page follows it by the clock.")
                        .arg(p.segments !== null && p.segments !== undefined ? p.segments : "?")
                        .arg(Math.round((p.elapsedMs || 0) / 1000))
                    color: Theme.palette.textSecondary
                    wrapMode: Text.Wrap
                    Layout.fillWidth: true
                }
            }
            Tone {
                visible: row.check !== null
                text: row.check ? row.check.text : ""
                tone: row.check ? row.check.tone : "info"
            }
            LogosText {
                Layout.fillWidth: true
                visible: !!p.error
                text: p.error || ""
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
            LogosText {
                Layout.fillWidth: true
                visible: !!p.readError
                text: qsTr("Not read: %1").arg(p.readError || "")
                color: Theme.palette.warning
                wrapMode: Text.Wrap
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.small
                ActionButton {
                    objectName: "deployButton"
                    text: p.state === "failed" || p.state === "interrupted" ? qsTr("Deploy again") : qsTr("Deploy")
                    variant: LogosButton.Variant.Primary
                    reason: page.deployReason(p)
                    onClicked: page.deploy(p)
                }
                ActionButton {
                    objectName: "useButton"
                    visible: row.hasUse
                    text: qsTr("Use in Settings")
                    reason: page.useReason(p.name)
                    onClicked: page.useInSettings(p.name)
                }
                ActionButton {
                    objectName: "initializeButton"
                    visible: row.hasState
                    text: qsTr("Initialize")
                    variant: LogosButton.Variant.Primary
                    reason: page.initializeReason(p.name)
                    onClicked: page.initialize(p)
                }
                LogosSpinner {
                    visible: page.running === "deploy:" + p.name || page.running === "initialize:" + p.name
                    implicitWidth: 20
                    implicitHeight: 20
                }
            }
            LogosText {
                Layout.fillWidth: true
                objectName: "deployReason"
                visible: text !== ""
                text: p.state === "deployed" ? (row.hasState ? page.initializeReason(p.name) : "") : page.deployReason(p)
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
        }
    }

    // The attestation starts from a checkpoint of Monero's chain, with
    // proofs of work checked as chosen here.
    Card {
        objectName: "attestationStart"
        Layout.maximumWidth: 760
        visible: page.byName("attestation") !== null && page.byName("attestation").state === "deployed"
                 && page.byName("attestation").initialized !== true
        title: qsTr("Starting the attestation")
        subtitle: qsTr("Initialize on the attestation above starts it from a checkpoint of Monero's chain.")
        LogosFormLayout {
            Layout.fillWidth: true
            LogosFormField {
                label: qsTr("Proof of work")
                help: qsTr("Unchecked trusts whoever relays headers: a devnet's. A market on such an attestation is secured by nothing.")
                LogosComboBox {
                    id: powMode
                    objectName: "powMode"
                    model: [qsTr("Unchecked (devnet only)"), qsTr("Fraud proofs (parameters as JSON)")]
                }
            }
            LogosFormField {
                visible: powMode.currentIndex === 1
                label: qsTr("Fraud-proof parameters")
                LogosTextField { id: powJson; objectName: "powJson"; placeholderText: "{ \"FraudProof\": { … } }" }
            }
            LogosFormField {
                label: qsTr("Checkpoint")
                help: qsTr("Empty: Monero's last block as the node gives it, with a fork bound of 100 blocks.")
                LogosTextField { id: checkpointField; objectName: "checkpointField" }
            }
        }
    }

    LogosNotice {
        objectName: "deployMessage"
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.message !== ""
        severity: LogosNotice.Info
        title: page.message
    }

    LogosNotice {
        objectName: "deployError"
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.callError !== ""
        severity: LogosNotice.Error
        title: qsTr("That did not work")
        message: page.callError
    }
}
