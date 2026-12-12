import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Relay · Disputes, a FraudProof attestation's: headers are verified
// optimistically, and a watcher (monero_attestation_module with autoWatch)
// checks every pending claim against RandomX and its node's chain and lists
// the false ones (`suspicious_headers("")`). It never challenges on its own:
// a person does, here, and from then on the module plays every round
// (`disputes()`); a round missed loses the bond.
Page {
    id: page

    required property ZxmrClient client
    // A claim (hex) to show first: from a flagged row of the Headers table.
    property string focusClaim: ""
    signal settingsRequested()
    signal deployRequested()

    readonly property bool unset: !client.attestationProgram && client.attestationError === ""
    readonly property var head: client.attestation
    readonly property var fraud: client.fraudParams
    readonly property var ongoing: client.disputes.filter(d => d.outcome === "open")
    readonly property var past: client.disputes.filter(d => d.outcome !== "open")

    title: qsTr("Disputes")
    subtitle: qsTr("Headers are verified optimistically: a relayer stakes on each header it claims, and it becomes final once its challenge window passes unchallenged. Your node checks every pending claim against Monero's RandomX and its own chain; a false one shows here, for you to challenge with a fraud proof.")

    // Scroll to the entry of `claim` once it is laid out.
    function reveal(claim) {
        Qt.callLater(function () {
            for (let i = 0; i < suspiciousList.count; ++i) {
                const item = suspiciousList.itemAt(i)
                if (item && item.matches(claim)) {
                    const f = page.flickable.contentItem
                    const y = item.mapToItem(f.contentItem, 0, 0).y
                    f.contentY = Math.max(0, Math.min(y - Theme.spacing.large, f.contentHeight - f.height))
                    return
                }
            }
        })
    }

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
             : r === "not_on_main_chain" ? qsTr("Its proof of work is real, but your node has another block at this height: an orphan or a private fork. That is settled by the attestation's heaviest-chain rule rather than a fraud proof, so there is nothing to challenge; its reorg limit bounds how far back a fork can reach.")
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

    // The attestation program is not deployed or initialized: a state to
    // set up, not an error. (No LEZ wallet open is the app-wide card's.)
    SetupCard {
        objectName: "attestationSetup"
        visible: page.client.attestationSetup !== "" && !page.unset
        client: page.client
        attestation: true
        code: page.client.attestationSetup
        program: page.client.attestationProgram
        onSettingsRequested: page.settingsRequested()
        onDeployRequested: page.deployRequested()
        onRetryRequested: page.client.refresh()
    }

    LogosStateView {
        objectName: "disputesState"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.fraud === null && page.client.attestationNeeds === ""
        kind: page.head === null && !page.unset && page.client.attestationError !== "" ? LogosStateView.Error : LogosStateView.Empty
        title: page.unset ? qsTr("No attestation configured")
             : page.head === null ? (page.client.attestationError !== "" ? qsTr("Could not read the attestation") : qsTr("Not read yet"))
             : qsTr("Devnet mode")
        message: page.unset ? qsTr("Set the attestation program in Settings to watch its headers.")
               : page.head === null ? page.client.attestationError
               : qsTr("Proof of work isn't verified on this test attestation; production attestations verify it with fraud proofs. On one, the claims your node finds false, and your disputes, show here.")
        rightActions: [
            LogosButton {
                visible: page.unset
                text: qsTr("Open Settings")
                onClicked: page.settingsRequested()
            }
        ]
    }

    LogosNotice {
        Layout.fillWidth: true
        visible: page.fraud !== null && page.client.disputesError !== ""
        severity: LogosNotice.Error
        title: qsTr("Could not read the disputes")
        message: page.client.disputesError
    }

    // ── Suspicious claims ────────────────────────────────────────────────

    // The module's own watcher: it checks every pending claim and lists the
    // false ones here; challenging stays a person's decision.
    Card {
        objectName: "watchCard"
        visible: page.fraud !== null
        property string error: ""
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.medium
            LogosSwitch {
                objectName: "autoWatchSwitch"
                checked: page.client.autoWatch
                onToggled: {
                    const on = checked
                    checked = Qt.binding(() => page.client.autoWatch)
                    page.client.setAuto({ autoWatch: on }, function (err) { watchError.text = err || "" })
                }
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                LogosText { text: qsTr("Watch for forged claims"); font.weight: Theme.typography.weightBold }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("Your node checks every pending header claim against your Monero node and RandomX, and lists the false ones below. It never challenges on its own: you do.")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
        LogosText { id: watchError; Layout.fillWidth: true; visible: text !== ""; color: Theme.palette.error; wrapMode: Text.Wrap }
    }

    Card {
        id: disputes
        objectName: "disputesCard"
        visible: page.fraud !== null
        title: qsTr("Suspicious claims")
        subtitle: qsTr("Pending claims your node finds false. Challenge one to post a bond; your node then plays every round of the dispute for you until it ends.")

        LogosText {
            objectName: "noSuspicious"
            Layout.fillWidth: true
            visible: page.client.suspicious.length === 0
            text: qsTr("None: every pending header checks out against your node.")
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        Repeater {
            id: suspiciousList
            objectName: "suspiciousList"
            model: page.client.suspicious
            delegate: Rectangle {
                id: entry
                required property var modelData
                required property int index
                objectName: "suspicious" + index
                readonly property bool challengeable: !!modelData.challengeable
                readonly property string target: modelData.challengeClaim ? Z.hex(modelData.challengeClaim) : ""
                readonly property bool started: target !== "" && page.mine(target)
                readonly property bool focused: page.focusClaim !== "" && matches(page.focusClaim)
                function matches(claim) {
                    const c = Z.hex(claim)
                    return c === Z.hex(modelData.claimHash) || (target !== "" && c === target)
                }
                Layout.fillWidth: true
                implicitHeight: entryColumn.implicitHeight + 2 * Theme.spacing.medium
                color: focused ? Theme.palette.backgroundInset : "transparent"
                radius: Theme.spacing.radiusSmall
                border.width: focused ? 2 * Theme.size.borderWidth : Theme.size.borderWidth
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
                    Field { visible: !!entry.modelData.blockHash; label: qsTr("Claimed block hash"); mono: true; copyable: true; value: entry.modelData.blockHash ? Z.hex(entry.modelData.blockHash) : "" }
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
    }

    // ── Disputes: ongoing, then past ─────────────────────────────────────

    component DisputeEntry: Rectangle {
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

    Card {
        objectName: "ongoingCard"
        visible: page.fraud !== null
        title: qsTr("Ongoing disputes")
        subtitle: page.fraud ? qsTr("Your node plays each move within the response window (%1). Keep it running until a dispute ends.")
                                   .arg(Z.duration(page.client.attestationMs(page.fraud.response_window))) : ""
        LogosText {
            objectName: "noDisputes"
            Layout.fillWidth: true
            visible: page.ongoing.length === 0
            text: qsTr("None. A dispute starts when you challenge a claim, or when someone challenges one your node relayed; your node then plays it.")
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        Repeater {
            objectName: "disputeList"
            model: page.ongoing
            delegate: DisputeEntry {}
        }
    }

    Card {
        objectName: "pastCard"
        visible: page.fraud !== null
        title: qsTr("Past outcomes")
        LogosText {
            objectName: "noPastDisputes"
            Layout.fillWidth: true
            visible: page.past.length === 0
            text: qsTr("None yet.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            objectName: "pastList"
            model: page.past
            delegate: DisputeEntry {}
        }
    }

    LogosWarningDialog {
        id: confirmChallenge
        objectName: "confirmChallenge"
        parent: QQC.Overlay.overlay
        accentColor: Theme.palette.error
        title: qsTr("Challenge this header?")
        message: page.challengeTarget === null ? "" : qsTr(
            "This posts a bond of %1 native units from your account %2. Your node then plays every round of the dispute for you, each within %3. "
            + "Keep it running until the dispute ends: if a round's deadline passes while it is stopped or offline, you lose the bond. "
            + "If the header turns out to be true, you lose the bond too. If it is forged, you get the bond back and part of the relayer's stake.")
            .arg(page.units(page.challengeTarget.challengeBond))
            .arg(Z.short(page.client.attestationConfig.account || ""))
            .arg(page.fraud ? Z.duration(page.client.attestationMs(page.fraud.response_window)) : "")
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
                        if (err) { page.challengeError = Z.busyText(err); return }
                        confirmChallenge.close()
                    })
                }
            }
        ]
    }

    Gap {
        visible: page.fraud !== null
        message: qsTr("Relayers' stakes and who relayed which header are not shown yet: monero_attestation_module reads one relayer at a time.")
    }
}
