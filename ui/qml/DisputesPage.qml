import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Stakes.js" as S

// Relay · Disputes, a FraudProof attestation's: headers are verified
// optimistically, and the module's watcher (autoWatch, always on while an
// attestation is configured: ZxmrClient.ensureWatching) checks every pending
// header against RandomX and its node's chain and lists the forged ones
// (`suspicious_headers("")`). Checking costs nothing; challenging posts a
// bond, so it never challenges on its own: a person does, here. From then on
// the module plays every round (`disputes()`) only if "Answer disputes
// automatically" is on (autoDefend, off by default); otherwise each move
// awaits a Respond button here (or on Headers), and a round missed loses the
// bond. Without the balance for a bond the Challenge button is greyed out,
// with why and a link to Stakes.
Page {
    id: page

    required property ZxmrClient client
    // A header's claim id (hex) to show first: from a flagged row of the Headers table.
    property string focusClaim: ""
    signal settingsRequested()
    signal deployRequested()
    // The Stakes page, when a challenge waits for the bond.
    signal stakesRequested()

    readonly property bool unset: !client.attestationProgram && client.attestationError === ""
    readonly property var head: client.attestation
    readonly property var fraud: client.fraudParams
    readonly property var ongoing: client.disputes.filter(d => d.outcome === "open")
    readonly property var past: client.disputes.filter(d => d.outcome !== "open")

    title: qsTr("Disputes")
    subtitle: qsTr("A header stands unless someone challenges it before its challenge window ends. Your node checks every pending header against Monero's proof of work and its own chain; a forged one shows here, for you to challenge with a fraud proof.")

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
        return r === "invalid_pow" ? qsTr("Its proof of work does not match the header: the work was never done. A fraud proof shows it.")
             : r === "invalid_cache" ? qsTr("The data its proof of work is checked against is not the real one. A fraud proof shows it, and takes down every header that relies on it.")
             : r === "forged_cache" ? qsTr("It relies on forged data. Challenge that data: this header falls with it.")
             : r === "not_on_main_chain" ? qsTr("Its proof of work is real, but your node has another block at this height: an orphan or a private fork. The attestation settles that by following the heaviest chain, not by a fraud proof, so there is nothing to challenge.")
             : ""
    }
    function outcomeText(d) {
        const challenger = d.role === "challenger"
        return d.outcome === "won" ? (challenger ? qsTr("You won: your bond is returned, with part of the relayer's stake.") : qsTr("You won: the challenger's bond is yours."))
             : d.outcome === "lost" ? (challenger ? qsTr("You lost: the bond is gone.") : qsTr("You lost: the header was proven forged."))
             : d.outcome === "closed" ? qsTr("Closed: the bond was returned.")
             : d.turn === "ours" ? qsTr("Your move") : qsTr("Their move")
    }
    // Only what needs a look is coloured: a move that is yours, a loss.
    function outcomeTone(d) {
        return d.outcome === "lost" ? "bad" : d.outcome === "open" && d.turn === "ours" ? "wait" : "info"
    }
    function mine(claim) {
        return page.client.disputes.some(d => Z.hex(d.claim) === Z.hex(claim) && d.role === "challenger")
    }

    // For tests: the confirmations, popups outside the item tree.
    readonly property alias challengeDialog: confirmChallenge
    readonly property alias respondDialog: respond
    property var challengeTarget: null
    property string challengeError: ""
    property bool challenging: false

    // The attestation program is not deployed or initialized: a state to
    // set up, not an error. (A locked LEZ wallet is the page's setup block's.)
    SetupCard {
        objectName: "attestationSetup"
        visible: page.client.attestationSetup !== "" && page.client.attestationSetup !== "wallet_closed" && !page.unset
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
             : qsTr("Nothing to dispute")
        message: page.unset ? qsTr("Set the attestation program in Settings to watch its headers.")
               : page.head === null ? page.client.attestationError
               : qsTr("This is a test attestation: it does not check proof of work, so no header is challenged. On a production attestation, the forged headers your node finds, and your disputes, show here.")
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

    // A dispute awaits your move and your node does not answer for you: said first, with the deadline.
    AnswerAttention { client: page.client; prefix: "disputes" }

    // ── Suspicious claims ────────────────────────────────────────────────

    // The module's own watcher: it is always on, not a choice. It checks
    // every pending header and lists the forged ones here; challenging stays a
    // person's decision.
    Card {
        objectName: "watchCard"
        visible: page.fraud !== null
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.medium
            Tone {
                objectName: "watchTone"
                visible: page.client.watchError !== ""
                text: qsTr("Not watching")
                tone: "bad"
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                LogosText { text: qsTr("Your node checks every header pushed"); font.weight: Theme.typography.weightBold }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("It compares each pending header with your Monero node and checks its proof of work, and lists the forged ones below. Only a challenge posts a bond.")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
        LogosText {
            objectName: "watchError"
            Layout.fillWidth: true
            visible: page.client.watchError !== ""
            text: qsTr("Your node could not start watching: %1").arg(page.client.watchError)
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
    }

    Card {
        id: disputes
        objectName: "disputesCard"
        visible: page.fraud !== null
        title: qsTr("Suspicious headers")
        subtitle: page.client.answers.texts.suspicious || ""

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
                            text: entry.modelData.kind === "cache" ? qsTr("Data its headers rely on")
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
                    Field { label: qsTr("Pushed by"); value: page.client.nameOf(entry.modelData.relayer) }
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
                    Details {
                        objectName: "suspiciousDetails" + entry.index
                        Field { visible: !!entry.modelData.blockHash; label: qsTr("Header's block hash"); mono: true; copyable: true; value: entry.modelData.blockHash ? Z.hex(entry.modelData.blockHash) : "" }
                        Field { label: qsTr("Relayer account"); mono: true; copyable: true; value: page.client.fullAddressOf(entry.modelData.relayer) }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        visible: entry.challengeable
                        spacing: Theme.spacing.medium
                        LogosButton {
                            objectName: "challengeButton" + entry.index
                            enabled: !entry.started && !page.challenging && page.client.challengeReady.ok
                            text: entry.started ? qsTr("Challenged")
                                : qsTr("Challenge · bond %1").arg(S.lgo(entry.modelData.challengeBond))
                            onClicked: {
                                page.challengeTarget = entry.modelData
                                page.challengeError = ""
                                confirmChallenge.open()
                            }
                        }
                        LogosText {
                            Layout.fillWidth: true
                            visible: entry.modelData.reason === "forged_cache"
                            text: qsTr("Challenges the data it relies on")
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                    // Why Challenge is greyed out, and where to go about it.
                    RowLayout {
                        Layout.fillWidth: true
                        visible: entry.challengeable && !entry.started && !page.client.challengeReady.ok
                        spacing: Theme.spacing.small
                        LogosText {
                            objectName: "challengeBlocked" + entry.index
                            Layout.fillWidth: true
                            text: page.client.challengeReady.text
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                        LogosLink {
                            objectName: "goToStakesLink" + entry.index
                            visible: page.client.challengeReady.action === "stakes"
                            text: qsTr("Go to Stakes ›")
                            onActivated: page.stakesRequested()
                        }
                        LogosLink {
                            objectName: "challengeSettingsLink" + entry.index
                            visible: page.client.challengeReady.action === "settings"
                            text: qsTr("Open Settings ›")
                            onActivated: page.settingsRequested()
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
        // What zxmr_module says of the move this dispute awaits, if it awaits one (headers_answers).
        // zxmr_module's headers_answers, passed in: an inline component's own bindings do not see the page's id.
        required property var answers
        readonly property string blocked: answers.blocked || ""
        readonly property var answer: open ? answers.byKey[String(modelData.claim) + ":" + String(modelData.challenger)] : undefined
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
            LogosText {
                Layout.fillWidth: true
                text: (dispute.modelData.role === "challenger" ? qsTr("You challenged %1") : qsTr("Your header for %1 was challenged"))
                      .arg(dispute.modelData.height !== null && dispute.modelData.height !== undefined
                           ? qsTr("block %1").arg(Z.count(dispute.modelData.height)) : qsTr("the data its headers rely on"))
                font.weight: Theme.typography.weightBold
                wrapMode: Text.Wrap
            }
            // Whose move and by when, or how it ended: said in words.
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.small
                Tone {
                    objectName: "disputeStatus"
                    Layout.fillWidth: !dispute.open
                    text: page.outcomeText(dispute.modelData)
                    tone: page.outcomeTone(dispute.modelData)
                    wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: dispute.open && dispute.modelData.deadline !== null && dispute.modelData.deadline !== undefined
                    text: dispute.modelData.deadline ? qsTr("due %1").arg(Z.relative(Z.num(dispute.modelData.deadline), page.client.now)) : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
            }
            LogosProgressBar {
                Layout.fillWidth: true
                visible: dispute.open
                value: dispute.rounds + dispute.remaining > 0 ? dispute.rounds / (dispute.rounds + dispute.remaining) : 0
            }
            LogosText {
                objectName: "disputeProgress"
                Layout.fillWidth: true
                visible: dispute.open
                text: qsTr("%1 of about %2 rounds played").arg(dispute.rounds).arg(dispute.rounds + dispute.remaining)
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
            // Awaiting your move, with your node not answering: when, what it costs, and the button.
            ColumnLayout {
                objectName: "respondBox"
                Layout.fillWidth: true
                visible: dispute.answer !== undefined
                spacing: Theme.spacing.small
                Tone {
                    objectName: dispute.answer !== undefined ? "respondLine" : ""
                    Layout.fillWidth: true
                    text: dispute.answer ? dispute.answer.line : ""
                    tone: dispute.answer ? dispute.answer.tone : "info"
                    wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    text: dispute.answer ? dispute.answer.moveText : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                ActionRow {
                    reason: dispute.blocked
                    ActionButton {
                        objectName: dispute.answer !== undefined ? "respondButton" : ""
                        primary: true
                        text: dispute.answer ? dispute.answer.buttonText : ""
                        onClicked: respond.ask(dispute.answer.key)
                    }
                }
            }
            Field { label: qsTr("Bond"); value: S.lgo(dispute.modelData.bond) }
            Field { visible: !!dispute.modelData.reason; label: qsTr("Why"); value: page.reasonText(dispute.modelData.reason) }
            Details {
                Field { label: qsTr("Rounds played"); value: String(dispute.rounds) }
                Field { visible: String(dispute.modelData.note || "") !== ""; label: qsTr("Last move"); value: String(dispute.modelData.note || "") }
            }
        }
    }

    Card {
        objectName: "ongoingCard"
        visible: page.fraud !== null
        title: qsTr("Ongoing disputes")
        subtitle: page.fraud ? page.client.answers.texts.ongoing || "" : ""
        AnswerSwitch { client: page.client; prefix: "disputes" }
        LogosText {
            objectName: "noDisputes"
            Layout.fillWidth: true
            visible: page.ongoing.length === 0
            text: page.client.answers.texts.noDisputes || ""
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        Repeater {
            objectName: "disputeList"
            model: page.ongoing
            delegate: DisputeEntry { answers: page.client.answers }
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
            delegate: DisputeEntry { answers: page.client.answers }
        }
    }

    RespondDialog { id: respond; objectName: "respondDialog"; client: page.client }

    LogosWarningDialog {
        id: confirmChallenge
        objectName: "confirmChallenge"
        parent: QQC.Overlay.overlay
        accentColor: Theme.palette.error
        title: qsTr("Challenge this header?")
        // What follows the bond depends on who answers the disputes: zxmr_module's words.
        message: page.challengeTarget === null ? "" : qsTr("This posts a bond of %1 from your account %2. ")
            .arg(S.lgo(page.challengeTarget.challengeBond))
            .arg(page.client.nameOf(page.client.attestationConfig.account)) + (page.client.answers.texts.challengeAfter || "")
        body: ColumnLayout {
            spacing: Theme.spacing.small
            SpendLine {
                objectName: "confirmChallengeFee"
                Layout.fillWidth: true
                client: page.client
                spend: [{ spend: "challenge" }]
                asked: confirmChallenge.visible
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.challengeError !== ""
                text: page.challengeError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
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

}
