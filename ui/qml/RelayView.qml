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
            Field {
                objectName: "attestationCheck"
                readonly property var line: Z.programCheckLine(page.client.attestationCheck)
                label: qsTr("Program check")
                value: line.text
                valueColor: line.tone === "ok" ? Theme.palette.success : line.tone === "bad" ? Theme.palette.error : Theme.palette.warning
            }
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

    // ── Disputes (a FraudProof attestation's) ───────────────────────────
    //
    // monero_attestation_module checks every pending header against
    // RandomX and its node's chain and lists the false ones. It never
    // challenges on its own: a person does, here, and from then on the
    // module plays every round; a round missed loses the bond.

    function reasonText(r) {
        return r === "invalid_pow" ? qsTr("Forged proof of work")
             : r === "invalid_cache" ? qsTr("Forged RandomX cache")
             : r === "forged_cache" ? qsTr("Relies on a forged cache")
             : r === "not_on_main_chain" ? qsTr("Off your node's chain")
             : String(r)
    }
    function reasonDetail(r) {
        return r === "invalid_pow" ? qsTr("Its RandomX hash is not the header's: the work was never done. A fraud proof shows it.")
             : r === "invalid_cache" ? qsTr("The RandomX cache it claims for this seed is not the real one. A fraud proof shows it, and takes down every header that relies on it.")
             : r === "forged_cache" ? qsTr("It names a forged cache claim. Challenge that claim: this header falls with it.")
             : r === "not_on_main_chain" ? qsTr("Its proof of work is real, but your node has another block at this height: an orphan or a private fork. No fraud proof can show that, so it cannot be challenged. The attestation keeps the heaviest chain, and its fork limit bounds how far back a fork can reach.")
             : ""
    }
    function outcomeText(d) {
        return d.outcome === "won" ? qsTr("Won")
             : d.outcome === "lost" ? qsTr("Lost")
             : d.outcome === "closed" ? qsTr("Closed, bond returned")
             : d.turn === "ours" ? qsTr("Our move") : qsTr("Their move")
    }
    function outcomeTone(d) {
        return d.outcome === "won" ? "ok" : d.outcome === "lost" ? "bad" : d.outcome === "closed" ? "info" : "wait"
    }
    function units(v) { return Z.group(String(v || "0")) }
    function mine(claim) {
        return page.client.disputes.some(d => Z.hex(d.claim) === Z.hex(claim) && d.role === "challenger")
    }

    // For tests: the confirmation, a popup outside the item tree.
    readonly property alias challengeDialog: confirmChallenge
    property var challengeTarget: null
    property string challengeError: ""
    property bool challenging: false

    Card {
        id: disputes
        objectName: "disputesCard"
        visible: page.fraud !== null
        title: qsTr("Disputes")
        subtitle: qsTr("Your node checks every pending header against Monero's RandomX and its own chain, and lists the false ones here. It never challenges on its own: you decide. Once you challenge, it plays every round of the dispute for you until it ends.")

        LogosNotice {
            Layout.fillWidth: true
            visible: page.client.disputesError !== ""
            severity: LogosNotice.Error
            title: qsTr("Could not read the disputes")
            message: page.client.disputesError
        }

        LogosText {
            text: qsTr("Suspicious headers")
            font.weight: Theme.typography.weightBold
        }
        LogosText {
            objectName: "noSuspicious"
            Layout.fillWidth: true
            visible: page.client.suspicious.length === 0
            text: qsTr("None: every pending header checks out against your node.")
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        Repeater {
            objectName: "suspiciousList"
            model: page.client.suspicious
            delegate: Rectangle {
                id: entry
                required property var modelData
                required property int index
                readonly property bool challengeable: !!modelData.challengeable
                readonly property string target: modelData.challengeClaim ? Z.hex(modelData.challengeClaim) : ""
                readonly property bool started: target !== "" && page.mine(target)
                Layout.fillWidth: true
                implicitHeight: entryColumn.implicitHeight + 2 * Theme.spacing.medium
                color: "transparent"
                radius: Theme.spacing.radiusSmall
                border.width: Theme.size.borderWidth
                border.color: challengeable ? Theme.palette.error : Theme.palette.borderHairline
                ColumnLayout {
                    id: entryColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: Theme.spacing.medium
                    spacing: Theme.spacing.small
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.small
                        LogosText {
                            Layout.fillWidth: true
                            text: entry.modelData.kind === "cache" ? qsTr("RandomX cache claim")
                                : qsTr("Block %1").arg(Z.group(String(entry.modelData.height)))
                            font.weight: Theme.typography.weightBold
                            wrapMode: Text.Wrap
                        }
                        Tone {
                            text: page.reasonText(entry.modelData.reason)
                            tone: entry.challengeable ? "bad" : "info"
                        }
                    }
                    LogosText {
                        Layout.fillWidth: true
                        text: page.reasonDetail(entry.modelData.reason)
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    Field { visible: !!entry.modelData.blockHash; label: qsTr("Block hash"); mono: true; copyable: true; value: entry.modelData.blockHash ? Z.hex(entry.modelData.blockHash) : "" }
                    Field { label: qsTr("Relayer"); mono: true; copyable: true; value: Z.hex(entry.modelData.relayer) }
                    Field {
                        label: qsTr("Challenge window")
                        value: entry.modelData.windowEndsAt ? qsTr("ends %1").arg(Z.relative(Z.num(entry.modelData.windowEndsAt), page.client.now))
                                                            : qsTr("paused while a dispute is open")
                    }
                    Field {
                        visible: (entry.modelData.challengers || []).length > 0
                        label: qsTr("Challenged by")
                        readonly property int n: (entry.modelData.challengers || []).length
                        value: (entry.started ? (n === 1 ? qsTr("you") : qsTr("you and %1 more").arg(n - 1))
                                              : (n === 1 ? qsTr("1 account") : qsTr("%1 accounts").arg(n)))
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        visible: entry.challengeable
                        spacing: Theme.spacing.medium
                        LogosButton {
                            objectName: "challengeButton" + entry.index
                            enabled: !entry.started && !page.challenging && page.client.attestationConfig.account !== undefined
                                     && page.client.attestationConfig.account !== ""
                            text: entry.started ? qsTr("Challenged")
                                : qsTr("Challenge · bond %1").arg(page.units(entry.modelData.challengeBond))
                            onClicked: {
                                page.challengeTarget = entry.modelData
                                page.challengeError = ""
                                confirmChallenge.open()
                            }
                        }
                        LogosText {
                            Layout.fillWidth: true
                            visible: entry.modelData.reason === "forged_cache"
                            text: qsTr("Challenges its cache claim")
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }

        LogosText {
            text: qsTr("Your disputes")
            font.weight: Theme.typography.weightBold
        }
        LogosText {
            objectName: "noDisputes"
            Layout.fillWidth: true
            visible: page.client.disputes.length === 0
            text: qsTr("None. A dispute starts when you challenge a header, or when someone challenges one your node relayed; your node then plays it.")
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        Repeater {
            objectName: "disputeList"
            model: page.client.disputes
            delegate: Rectangle {
                id: dispute
                required property var modelData
                readonly property bool open: modelData.outcome === "open"
                readonly property int rounds: Z.num(modelData.rounds)
                readonly property int remaining: modelData.roundsLeft === null || modelData.roundsLeft === undefined ? 0 : Z.num(modelData.roundsLeft)
                Layout.fillWidth: true
                implicitHeight: disputeColumn.implicitHeight + 2 * Theme.spacing.medium
                color: "transparent"
                radius: Theme.spacing.radiusSmall
                border.width: Theme.size.borderWidth
                border.color: Theme.palette.borderHairline
                ColumnLayout {
                    id: disputeColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: Theme.spacing.medium
                    spacing: Theme.spacing.small
                    RowLayout {
                        Layout.fillWidth: true
                        LogosText {
                            Layout.fillWidth: true
                            text: (dispute.modelData.role === "challenger" ? qsTr("You challenged %1") : qsTr("Your claim on %1 was challenged"))
                                  .arg(dispute.modelData.height !== null && dispute.modelData.height !== undefined
                                       ? qsTr("block %1").arg(Z.group(String(dispute.modelData.height))) : qsTr("a RandomX cache"))
                            font.weight: Theme.typography.weightBold
                            wrapMode: Text.Wrap
                        }
                        Tone { text: page.outcomeText(dispute.modelData); tone: page.outcomeTone(dispute.modelData) }
                    }
                    LogosProgressBar {
                        Layout.fillWidth: true
                        visible: dispute.open
                        value: dispute.rounds + dispute.remaining > 0 ? dispute.rounds / (dispute.rounds + dispute.remaining) : 0
                    }
                    Field {
                        label: qsTr("Rounds")
                        value: dispute.open ? qsTr("%1 played, about %2 to go").arg(dispute.rounds).arg(dispute.remaining)
                                            : qsTr("%1 played").arg(dispute.rounds)
                    }
                    Field {
                        visible: dispute.open && dispute.modelData.deadline !== null && dispute.modelData.deadline !== undefined
                        label: dispute.modelData.turn === "ours" ? qsTr("Our move, due") : qsTr("Their move, due")
                        value: dispute.modelData.deadline ? Z.relative(Z.num(dispute.modelData.deadline), page.client.now) : ""
                    }
                    Field { label: qsTr("Bond"); value: page.units(dispute.modelData.bond) }
                    Field { visible: !!dispute.modelData.reason; label: qsTr("Why"); value: page.reasonText(dispute.modelData.reason) }
                    Field { label: qsTr("Last"); value: String(dispute.modelData.note || "") }
                }
            }
        }
    }

    LogosWarningDialog {
        id: confirmChallenge
        objectName: "confirmChallenge"
        parent: page
        accentColor: Theme.palette.error
        title: qsTr("Challenge this header?")
        message: page.challengeTarget === null ? "" : qsTr(
            "This posts a bond of %1 native units from your account %2. Your node then plays every round of the dispute for you, each within %3. "
            + "Keep it running until the dispute ends: if a round's deadline passes while it is stopped or offline, you lose the bond. "
            + "If the header turns out to be true, you lose the bond too. If it is forged, you get the bond back and part of the relayer's stake.")
            .arg(page.units(page.challengeTarget.challengeBond))
            .arg(Z.short(page.client.attestationConfig.account || ""))
            .arg(page.fraud ? Z.duration(page.clock(page.fraud.response_window)) : "")
        body: LogosText {
            visible: page.challengeError !== ""
            text: page.challengeError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirmChallenge.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "confirmChallengeButton"
                enabled: !page.challenging
                text: page.challenging ? qsTr("Challenging…") : qsTr("Post the bond and challenge")
                onClicked: {
                    page.challenging = true
                    page.client.challenge(Z.hex(page.challengeTarget.challengeClaim), function (err) {
                        page.challenging = false
                        if (err) { page.challengeError = err; return }
                        confirmChallenge.close()
                    })
                }
            }
        ]
    }

    Gap {
        message: page.fraud !== null
            ? qsTr("Relayers' stakes and who relayed which header are not shown yet: monero_attestation_module reads one relayer at a time.")
            : qsTr("This attestation runs in Unchecked mode, a devnet's: it takes no challenges, so there are no disputes to show. A FraudProof attestation shows its suspicious headers and your disputes here.")
    }
}
