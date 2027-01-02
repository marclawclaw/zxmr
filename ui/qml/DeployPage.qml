import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Deploy (Settings → Advanced): put the five programs on the LEZ network the
// wallet is connected to (a devnet's sequencer now, a testnet's later) and
// start the two that have state ("start" is the one word for what the
// programs call initializing). It is a page of its own, outside the four roles: it reads and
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
    // The attestation is started by the relayer's account, the rest is the curator's.
    readonly property string relayerReason: status && status.relayerReady && !status.relayerReady.ok ? status.relayerReady.reason : ""

    title: qsTr("Deploy programs")
    subtitle: qsTr("For a test network of your own: put the zXMR programs on the network your wallet is connected to, then start them. You need the curator's account (selected on Curate) with funds to pay with, and the program files on this computer.")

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
        // It passes too under the image id Settings name, which vouches for no review.
        if (c.code === "ok" && c.expectedFrom === "override") return { text: qsTr("This network's own build, not the reviewed one"), tone: "wait" }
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
        if (client.config.account === undefined || client.config.account === "") return qsTr("Save Settings first: they hold the bridge's program.")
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
        if (anyDeploying) return qsTr("A program is uploading: start this once it is done.")
        if (running !== "") return qsTr("Another call is running.")
        const ready = name === "attestation" ? relayerReason : readyReason
        if (ready !== "") return ready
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

    Connections {
        target: page.client
        function onReadAgain() { if (page.statusError !== "") page.read() }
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
            client.callJob("initialize", ["", ""], finish)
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
        title: qsTr("Program files")
        subtitle: qsTr("The folder with the compiled zXMR programs.")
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
        Details {
            objectName: "deployFiles"
            LogosText {
                Layout.fillWidth: true
                text: qsTr("The folder holds zxmr.bin, attestation.bin, token.bin, ata.bin and feed.bin (the manual price feed, test networks only). The reviewed builds of the bridge and the attestation come from their repositories' reproducible builds.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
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
            // What deploying the file would send, read as the person is asked (zxmr_module's deploy_plan), or why it
            // cannot be: the file, or an account that holds too little for all its parts.
            property string plan: ""
            property string problem: ""
            property int segments: 0
            function readPlan() {
                plan = qsTr("Reading the file…")
                problem = ""
                segments = 0
                page.client.call("deploy_plan", [page.pathOf(p.name)], function (err, r) {
                    row.plan = err ? "" : r.text
                    row.problem = err || r.reason || ""
                    row.segments = err ? 0 : Z.num(r.segments)
                })
            }
            objectName: "deployRow_" + p.name
            Layout.maximumWidth: 760
            title: p.label
            // The state in words; coloured only where it needs a look (failed, interrupted).
            subtitle: p.state === "deployed" ? (p.initialized === true ? qsTr("Deployed and started.") : qsTr("Deployed."))
                    : p.state === "deploying" ? qsTr("Uploading.")
                    : p.state === "failed" || p.state === "interrupted" ? ""
                    : qsTr("Not deployed.")
            trailing: [
                Tone {
                    objectName: "deployState"
                    visible: p.state === "failed" || p.state === "interrupted"
                    text: p.state === "failed" ? qsTr("Failed") : qsTr("Interrupted")
                    tone: "bad"
                }
            ]

            Details {
                visible: !!p.program
                Field {
                    label: qsTr("Program id")
                    value: p.programAddress ? p.programAddress.address : ""
                    copyValue: p.programAddress ? p.programAddress.address : ""
                    copyable: true
                    mono: true
                }
            }
            RowLayout {
                visible: p.state === "deploying"
                spacing: Theme.spacing.small
                LogosSpinner { implicitWidth: 20; implicitHeight: 20; running: visible }
                LogosText {
                    objectName: "deployProgress"
                    text: qsTr("Uploading, %2 s so far (%1 parts). This can take a few minutes.")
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

            ActionRow {
                ConfirmButton {
                    objectName: "deployButton"
                    width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                    text: p.state === "failed" || p.state === "interrupted" ? qsTr("Deploy again") : qsTr("Deploy")
                    confirmText: qsTr("Deploy")
                    primary: p.state !== "deployed"
                    reason: page.deployReason(p)
                    // Confirm waits for a file that can be sent; Cancel and a new Deploy read it again.
                    busy: asking && (row.segments === 0 || row.problem !== "")
                    busyText: ""
                    detail: row.problem !== "" ? row.problem
                          : qsTr("Your node puts this program on LEZ for good, signed by %1, which pays for it.").arg(page.client.nameOf(page.client.curatorAccount))
                            + " " + row.plan
                    client: page.client
                    spend: row.segments > 0 ? [{ spend: "deploy_segment", count: row.segments }] : []
                    onAskingChanged: if (asking) row.readPlan()
                    onConfirmed: page.deploy(p)
                }
                ActionButton {
                    objectName: "useButton"
                    visible: row.hasUse
                    text: qsTr("Use in Settings")
                    reason: page.useReason(p.name)
                    onClicked: page.useInSettings(p.name)
                }
                ConfirmButton {
                    objectName: "initializeButton"
                    width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                    visible: row.hasState
                    client: page.client
                    text: qsTr("Start")
                    confirmText: qsTr("Start")
                    primary: p.state === "deployed" && p.initialized !== true
                    reason: page.initializeReason(p.name)
                    detail: p.name === "zxmr"
                        ? qsTr("Your node sends one LEZ transaction that starts the bridge, signed by %1. A program is started once.").arg(page.client.nameOf(page.client.curatorAccount))
                        : qsTr("Your node sends one LEZ transaction that starts the attestation with the checkpoint and the proof of work chosen below, signed by %1. A program is started once, and what it starts with stays.").arg(page.client.nameOf(page.client.relayerAccount))
                    spend: [{ spend: p.name === "zxmr" ? "start_bridge" : "start_attestation" }]
                    onConfirmed: page.initialize(p)
                }
            }
            RowLayout {
                visible: page.running === "deploy:" + p.name || page.running === "initialize:" + p.name
                LogosSpinner { implicitWidth: 20; implicitHeight: 20; running: visible }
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
        subtitle: qsTr("Start on the attestation above begins it at a checkpoint of Monero's chain.")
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
