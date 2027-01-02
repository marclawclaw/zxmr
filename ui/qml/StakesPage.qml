import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Stakes.js" as S

// Relay · Stakes, a FraudProof attestation's: what the relayer account puts
// up and what a challenge costs.
//
//  * A relayer's stake (`stake`, `unstake`, `withdraw`) moves from the
//    account's balance into the attestation and answers for every header the
//    account pushes, until the header's challenge window has passed. Leaving
//    is two steps: unstake (no new headers), then withdraw once the wait has
//    run and no header of the account is still in its window.
//  * A challenger has no stake. Its bond is posted with each challenge from
//    the account's balance (`challenge`, on Disputes), so what it needs here
//    is a balance that covers one.
//
// A summary says whether the account is ready to push headers and to
// challenge, or what is missing; Headers and Disputes grey out their buttons
// with the same words and a link here.
Page {
    id: page

    required property ZxmrClient client
    signal settingsRequested()
    signal deployRequested()
    // The Disputes page, where a dispute that awaits your move is answered.
    signal disputesRequested()

    readonly property bool unset: !client.attestationProgram && client.attestationError === ""
    readonly property var head: client.attestation
    readonly property var fraud: client.fraudParams
    readonly property var stake: client.stakeState
    readonly property var bonds: S.lockedBonds(client.disputes)
    readonly property int challenged: S.claimsChallenged(client.disputes)
    readonly property string account: client.attestationConfig.account || ""
    property string error: ""
    property string done: ""
    property bool busy: false

    // For tests: the confirmations, popups outside the item tree.
    readonly property alias stakeDialog: confirmStake
    readonly property alias unstakeDialog: confirmUnstake
    readonly property alias withdrawDialog: confirmWithdraw

    title: qsTr("Stakes")
    subtitle: qsTr("A relayer stakes before it pushes headers, and the stake stands behind each header until its challenge window has passed. A challenger posts a bond with each challenge. Here is what this account holds for each, and what is missing.")

    // Why each action cannot be done now, or "".
    readonly property var reasons: S.stakeReason(client.readiness, page.stake)
    readonly property string roleBlocked: client.roleReason("relayer")
    readonly property string stakeBlocked: reasons.stake
    readonly property string unstakeBlocked: reasons.unstake !== "" ? reasons.unstake
        : client.autoRelay ? qsTr("Automatic pushing is on: turn it off on Headers first, or your node keeps pushing headers against a stake that is leaving.")
        : client.roleReason("relayer", ["unstake"])
    readonly property string withdrawBlocked: reasons.withdraw || client.roleReason("relayer", ["withdraw"])
    // What each button waits for, a transaction in flight first, then what stops every send of the relayer's; said
    // once when all three wait for the same.
    readonly property string waitingText: qsTr("Waiting for the last transaction.")
    readonly property string stakeWhy: busy ? waitingText : roleBlocked || stakeBlocked
    readonly property string unstakeWhy: busy ? waitingText : roleBlocked || unstakeBlocked
    readonly property string withdrawWhy: busy ? waitingText : roleBlocked || withdrawBlocked
    readonly property string sharedWhy: stakeWhy !== "" && stakeWhy === unstakeWhy && unstakeWhy === withdrawWhy ? stakeWhy : ""

    function doStake() {
        page.error = ""
        page.done = ""
        page.busy = true
        client.stake(function (err, r) {
            page.busy = false
            confirmStake.close()
            if (err) { page.error = Z.busyText(err); return }
            page.done = qsTr("Staked %1: your account can push headers.").arg(S.lgo(r && r.amount !== undefined ? r.amount : page.fraud.stake))
        })
    }
    function doUnstake() {
        page.error = ""
        page.done = ""
        page.busy = true
        client.unstake(function (err) {
            page.busy = false
            confirmUnstake.close()
            if (err) { page.error = Z.busyText(err); return }
            page.done = qsTr("Leaving: no new headers. Withdraw once the wait has run (%1).")
                .arg(Z.duration(client.attestationMs(page.fraud.withdraw_delay)))
        })
    }
    function doWithdraw() {
        page.error = ""
        page.done = ""
        page.busy = true
        client.withdraw(function (err, r) {
            page.busy = false
            confirmWithdraw.close()
            if (err) { page.error = Z.busyText(err); return }
            page.done = qsTr("Withdrew %1 to your account.").arg(S.lgo(r && r.amount !== undefined ? r.amount : 0))
        })
    }

    // A dispute awaits your move and your node does not answer for you: said first, with the deadline.
    AnswerAttention {
        client: page.client
        prefix: "stakes"
        linkText: qsTr("Go to Disputes ›")
        onLinked: page.disputesRequested()
    }

    // The attestation program is not deployed or initialized: a state to set up, not an error.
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
        objectName: "stakesState"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.fraud === null && page.client.attestationNeeds === ""
        kind: page.head === null && !page.unset && page.client.attestationError !== "" ? LogosStateView.Error : LogosStateView.Empty
        title: page.unset ? qsTr("No attestation configured")
             : page.head === null ? (page.client.attestationError !== "" ? qsTr("Could not read the attestation") : qsTr("Not read yet"))
             : qsTr("Nothing to stake")
        message: page.unset ? qsTr("Set the attestation program in Settings to see its stakes.")
               : page.head === null ? page.client.attestationError
               : qsTr("This test attestation does not check proof of work, so a relayer needs no stake and a challenge has no bond to post.")
        rightActions: [
            LogosButton {
                visible: page.unset
                text: qsTr("Open Settings")
                onClicked: page.settingsRequested()
            }
        ]
    }

    component Readiness: RowLayout {
        id: row
        required property var readiness
        property string objectPrefix: ""
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosText {
            objectName: row.objectPrefix + "Text"
            Layout.fillWidth: true
            text: row.readiness.text
            wrapMode: Text.Wrap
        }
    }

    // ── Ready? ───────────────────────────────────────────────────────────

    // Words only: what the account can do now, or what is missing. Its own
    // balance is under Challenging, its account at the top of this page.
    Card {
        objectName: "readyCard"
        visible: page.fraud !== null
        title: qsTr("What this account can do")
        Readiness { objectPrefix: "readyPush"; readiness: page.client.pushReady }
        Readiness { objectPrefix: "readyChallenge"; readiness: page.client.challengeReady }
        Details {
            objectName: "accountDetails"
            Field { label: qsTr("Account"); mono: true; copyable: true; value: page.account ? page.client.fullAddressOf(page.account) : qsTr("none: select one at the top of this page") }
        }
    }

    // ── The relayer's stake ──────────────────────────────────────────────

    Card {
        objectName: "relayerCard"
        visible: page.fraud !== null
        title: qsTr("Relayer stake")
        subtitle: page.fraud ? qsTr("Staking %1 lets this account push headers. Unstaking stops new headers.").arg(S.lgo(page.fraud.stake)) : ""

        StakeExplainer {
            wait: page.fraud ? Z.duration(page.client.attestationMs(page.fraud.withdraw_delay)) : ""
        }
        Field {
            objectName: "heldStakeField"
            label: qsTr("Your stake")
            value: !page.stake ? qsTr("not read")
                 : page.stake.state === "none" ? qsTr("not staked")
                 : qsTr("%1, %2").arg(S.lgo(page.stake.amount)).arg(S.statusText(page.client.standing.status))
            valueColor: page.stake && page.stake.state === "slashed" ? Theme.palette.error : Theme.palette.text
        }
        Field {
            objectName: "freeStakeField"
            visible: page.stake !== null && page.stake.state !== "none"
            label: qsTr("Free to withdraw")
            value: page.stake ? (page.stake.free > 0 ? S.lgo(page.stake.free) : qsTr("nothing yet")) : ""
        }
        LogosText {
            objectName: "stakeWhy"
            Layout.fillWidth: true
            visible: page.stake !== null && page.stake.why !== ""
            text: page.stake ? page.stake.why : ""
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        Field {
            objectName: "claimsField"
            visible: page.stake !== null && page.stake.state !== "none"
            label: qsTr("Headers pushed")
            value: page.client.standing
                   ? qsTr("%1 in their challenge window, %2 pushed, %3 final").arg(Z.num(page.client.standing.pending)).arg(Z.num(page.client.standing.claimed)).arg(Z.num(page.client.standing.finalized))
                   : ""
        }
        Field {
            objectName: "challengedField"
            visible: page.challenged > 0
            label: qsTr("In dispute")
            value: page.client.answers.texts.challengedNote || ""

            valueColor: Theme.palette.error
        }
        Field {
            objectName: "waitField"
            visible: page.fraud !== null
            label: qsTr("Wait before withdrawing")
            value: !page.fraud ? ""
                 : page.stake && page.stake.state === "leaving" && page.stake.waitLeft > 0
                   ? qsTr("%1 left (of %2)").arg(Z.duration(page.stake.waitLeft)).arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay)))
                 : page.stake && page.stake.state === "leaving" ? qsTr("over: it can be withdrawn once none of its headers is in its window")
                 : Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))
        }

        // Whether your node answers a challenge of your headers (and plays the disputes you start) on its own,
        // or you respond yourself: the stake answers for it, so it is decided here, and mirrored on Headers and Disputes.
        AnswerSwitch { client: page.client; prefix: "stakes" }

        // Each button's reason is written under it; when all three wait for the same, once above them.
        // One column on a phone, side by side beyond.
        Reason { objectName: "stakeSharedReason"; Layout.fillWidth: true; text: page.sharedWhy }
        GridLayout {
            Layout.fillWidth: true
            columns: Theme.windowClass(page.width) === "phone" ? 1 : 3
            columnSpacing: Theme.spacing.small
            rowSpacing: Theme.spacing.medium
            ActionButton {
                objectName: "stakeButton"
                Layout.alignment: Qt.AlignTop | Qt.AlignLeft
                // A column of its own on a phone: the reason wraps at the card's width, not at the button's.
                Layout.fillWidth: Theme.windowClass(page.width) === "phone"
                primary: true
                text: page.fraud ? qsTr("Stake %1").arg(S.lgo(page.fraud.stake)) : qsTr("Stake")
                sharedReason: page.sharedWhy
                reason: page.sharedWhy !== "" ? "" : page.stakeWhy
                onClicked: { page.error = ""; page.done = ""; confirmStake.open() }
            }
            ActionButton {
                objectName: "unstakeButton"
                Layout.alignment: Qt.AlignTop | Qt.AlignLeft
                // A column of its own on a phone: the reason wraps at the card's width, not at the button's.
                Layout.fillWidth: Theme.windowClass(page.width) === "phone"
                reasonWidth: 220
                text: qsTr("Unstake")
                sharedReason: page.sharedWhy
                reason: page.sharedWhy !== "" ? "" : page.unstakeWhy
                onClicked: { page.error = ""; page.done = ""; confirmUnstake.open() }
            }
            ActionButton {
                objectName: "withdrawButton"
                Layout.alignment: Qt.AlignTop | Qt.AlignLeft
                // A column of its own on a phone: the reason wraps at the card's width, not at the button's.
                Layout.fillWidth: Theme.windowClass(page.width) === "phone"
                // The same reason as Unstake's is written once, under Unstake.
                showReason: page.withdrawWhy !== page.unstakeWhy
                text: page.stake && page.stake.free > 0 ? qsTr("Withdraw %1").arg(S.lgo(page.stake.free)) : qsTr("Withdraw")
                sharedReason: page.sharedWhy
                reason: page.sharedWhy !== "" ? "" : page.withdrawWhy
                onClicked: { page.error = ""; page.done = ""; confirmWithdraw.open() }
            }
        }
        LogosText {
            objectName: "stakeError"
            Layout.fillWidth: true
            visible: page.error !== ""
            text: page.error
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        LogosText {
            objectName: "stakeDone"
            Layout.fillWidth: true
            visible: page.done !== "" && page.error === ""
            text: page.done
            color: Theme.palette.success
            wrapMode: Text.Wrap
        }
    }

    // ── A challenger's bond ──────────────────────────────────────────────

    Card {
        objectName: "challengerCard"
        visible: page.fraud !== null
        title: qsTr("Challenging")
        subtitle: qsTr("To challenge a forged header you post a bond with the challenge, from your account's balance. It comes back, with part of the relayer's stake, if the header is proven forged; you lose it if the header was true.")

        Field {
            objectName: "bondPerChallengeField"
            label: qsTr("Bond per challenge")
            value: page.fraud ? S.lgo(page.fraud.challenger_bond) : ""
        }
        Field {
            objectName: "bondBalanceField"
            label: qsTr("Your balance")
            value: page.client.accountBalance === null ? qsTr("not read") : S.lgo(page.client.accountBalance)
        }
        Field {
            objectName: "bondCoverField"
            label: qsTr("You can start")
            readonly property var n: S.bondsCovered(page.client.readiness)
            value: n === null ? qsTr("not read") : n === 0 ? qsTr("no challenge: the balance does not cover one bond and its fee")
                 : n === 1 ? qsTr("1 challenge at a time") : qsTr("%1 challenges at a time").arg(n)
            valueColor: n === 0 ? Theme.palette.error : Theme.palette.text
        }
        Field {
            objectName: "bondLockedField"
            label: qsTr("Held in open disputes")
            value: page.bonds.count === 0 ? qsTr("nothing")
                 : qsTr("%1, in %2 dispute%3").arg(S.lgo(page.bonds.amount)).arg(page.bonds.count).arg(page.bonds.count === 1 ? "" : "s")
        }
        LogosText {
            Layout.fillWidth: true
            text: page.fraud ? page.client.answers.texts.bondNote || "" : ""
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    // ── Confirmations ────────────────────────────────────────────────────

    LogosWarningDialog {
        id: confirmStake
        objectName: "confirmStake"
        parent: QQC.Overlay.overlay
        title: qsTr("Stake to relay?")
        message: page.fraud === null ? "" : qsTr(
            "Pushing headers needs a stake: %1 move from your account %2 into the attestation. "
            + "It stands behind every header your node pushes: if one is proven forged, you lose it. "
            + "You can unstake later; withdrawing waits %3 and until none of your headers is still in its challenge window.")
            .arg(S.lgo(page.fraud.stake)).arg(page.client.nameOf(page.account))
            .arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay)))
        body: SpendLine {
            objectName: "confirmStakeFee"
            client: page.client
            spend: [{ spend: "stake" }]
            asked: confirmStake.visible
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirmStake.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "confirmStakeButton"
                enabled: !page.busy
                text: page.busy ? qsTr("Staking…") : qsTr("Stake %1").arg(page.fraud ? S.lgo(page.fraud.stake) : "")
                onClicked: page.doStake()
            }
        ]
    }

    LogosWarningDialog {
        id: confirmUnstake
        objectName: "confirmUnstake"
        parent: QQC.Overlay.overlay
        title: qsTr("Unstake?")
        message: page.fraud === null || !page.stake ? "" : qsTr(
            "Your stake of %1 stops backing new headers: your node can no longer push headers as %2. "
            + "%5 "
            + "You can withdraw after waiting %3, once none of them is in its challenge window (%4 now). To relay again you stake again.")
            .arg(S.lgo(page.stake.amount)).arg(page.client.nameOf(page.account))
            .arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))).arg(page.stake.pending)
            .arg(page.client.answers.texts.unstake || "")
        body: SpendLine {
            objectName: "confirmUnstakeFee"
            client: page.client
            spend: [{ spend: "unstake" }]
            asked: confirmUnstake.visible
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirmUnstake.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "confirmUnstakeButton"
                enabled: !page.busy
                text: page.busy ? qsTr("Unstaking…") : qsTr("Unstake")
                onClicked: page.doUnstake()
            }
        ]
    }

    LogosWarningDialog {
        id: confirmWithdraw
        objectName: "confirmWithdraw"
        parent: QQC.Overlay.overlay
        title: qsTr("Withdraw your stake?")
        message: page.stake ? qsTr("%1 move from the attestation back to your account %2, which signs for it. To push headers again you stake again.")
            .arg(S.lgo(page.stake.free)).arg(page.client.nameOf(page.account)) : ""
        body: SpendLine {
            objectName: "confirmWithdrawFee"
            client: page.client
            spend: [{ spend: "withdraw" }]
            asked: confirmWithdraw.visible
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirmWithdraw.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "confirmWithdrawButton"
                enabled: !page.busy
                text: page.busy ? qsTr("Withdrawing…") : qsTr("Withdraw")
                onClicked: page.doWithdraw()
            }
        ]
    }
}
