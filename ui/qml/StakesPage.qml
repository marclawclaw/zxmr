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
//    account claims, until the claim's challenge window has passed. Leaving
//    is two steps: unstake (no new claims), then withdraw once the wait has
//    run and no claim of the account is pending.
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

    title: qsTr("Stakes")
    subtitle: qsTr("A relayer stakes before it claims headers, and the stake answers for each claim until its challenge window passes. A challenger posts a bond with each challenge, from its balance. Here is what this account holds for each, and what is missing.")

    // Why each action cannot be done now, or "".
    readonly property var reasons: S.stakeReason(client.readiness, page.stake)
    readonly property string stakeBlocked: reasons.stake
    readonly property string unstakeBlocked: reasons.unstake !== "" ? reasons.unstake
        : client.autoRelay ? qsTr("Automatic pushing is on: turn it off on Headers first, or your node keeps claiming against a stake that is leaving.")
        : ""
    readonly property string withdrawBlocked: reasons.withdraw

    function doStake() {
        page.error = ""
        page.done = ""
        page.busy = true
        client.stake(function (err, r) {
            page.busy = false
            confirmStake.close()
            if (err) { page.error = Z.busyText(err); return }
            page.done = qsTr("Staked %1: your account can claim headers.").arg(S.lgo(r && r.amount !== undefined ? r.amount : page.fraud.stake))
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
            page.done = qsTr("Leaving: no new claims. Withdraw once the wait has run (%1).")
                .arg(Z.duration(client.attestationMs(page.fraud.withdraw_delay)))
        })
    }
    function doWithdraw() {
        page.error = ""
        page.done = ""
        page.busy = true
        client.withdraw(function (err, r) {
            page.busy = false
            if (err) { page.error = Z.busyText(err); return }
            page.done = qsTr("Withdrew %1 to your account.").arg(S.lgo(r && r.amount !== undefined ? r.amount : 0))
        })
    }

    // The attestation program is not deployed or initialized: a state to set up, not an error.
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
               : qsTr("This attestation does not verify proof of work (a devnet's), so a relayer needs no stake and a challenge has nothing to post a bond for.")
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
        property string label: ""
        property string objectPrefix: ""
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        Tone {
            objectName: row.objectPrefix + "Tone"
            text: row.readiness.ok ? qsTr("Ready") : qsTr("Not ready")
            tone: row.readiness.ok ? "ok" : "wait"
        }
        LogosText {
            objectName: row.objectPrefix + "Text"
            Layout.fillWidth: true
            text: row.readiness.text
            wrapMode: Text.Wrap
        }
    }

    // ── Ready? ───────────────────────────────────────────────────────────

    Card {
        objectName: "readyCard"
        visible: page.fraud !== null
        title: qsTr("Ready?")
        Readiness { objectPrefix: "readyPush"; readiness: page.client.pushReady }
        Readiness { objectPrefix: "readyChallenge"; readiness: page.client.challengeReady }
        Field { label: qsTr("Account"); mono: true; copyable: true; value: page.account ? Z.hex(page.account) : qsTr("none: set one in Settings") }
        Field {
            objectName: "balanceField"
            label: qsTr("Free balance")
            value: page.client.accountBalance === null ? qsTr("not read") : S.lgo(page.client.accountBalance)
        }
    }

    // ── The relayer's stake ──────────────────────────────────────────────

    Card {
        objectName: "relayerCard"
        visible: page.fraud !== null
        title: qsTr("Relayer stake")
        subtitle: page.fraud ? qsTr("Staking %1 lets this account claim headers. If a claim is proven false the stake is slashed; claims that stand free it again. Unstaking stops new claims, and the stake can be withdrawn after waiting %2, once none of its claims is pending.")
                                   .arg(S.lgo(page.fraud.stake)).arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))) : ""

        Field {
            objectName: "requiredStakeField"
            label: qsTr("Required stake")
            value: page.fraud ? S.lgo(page.fraud.stake) : ""
        }
        Field {
            objectName: "heldStakeField"
            label: qsTr("Your stake")
            value: !page.stake ? qsTr("not read")
                 : page.stake.state === "none" ? qsTr("not staked")
                 : qsTr("%1, %2").arg(S.lgo(page.stake.amount)).arg(page.client.standing.status)
            valueColor: page.stake && page.stake.state === "slashed" ? Theme.palette.error : Theme.palette.text
        }
        Field {
            objectName: "lockedStakeField"
            visible: page.stake !== null && page.stake.state !== "none"
            label: qsTr("Locked")
            value: page.stake ? (page.stake.locked > 0 ? S.lgo(page.stake.locked) : qsTr("nothing")) : ""
        }
        Field {
            objectName: "freeStakeField"
            visible: page.stake !== null && page.stake.state !== "none"
            label: qsTr("Free to withdraw")
            value: page.stake ? (page.stake.free > 0 ? S.lgo(page.stake.free) : qsTr("nothing")) : ""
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
            label: qsTr("Claims")
            value: page.client.standing
                   ? qsTr("%1 in their challenge window, %2 made, %3 final").arg(Z.num(page.client.standing.pending)).arg(Z.num(page.client.standing.claimed)).arg(Z.num(page.client.standing.finalized))
                   : ""
        }
        Field {
            objectName: "challengedField"
            visible: page.challenged > 0
            label: qsTr("In dispute")
            value: qsTr("%1 of your claims are challenged: their windows are paused, and your node defends them").arg(page.challenged)
            valueColor: Theme.palette.error
        }
        Field {
            objectName: "waitField"
            visible: page.fraud !== null
            label: qsTr("Unstaking wait")
            value: !page.fraud ? ""
                 : page.stake && page.stake.state === "leaving" && page.stake.waitLeft > 0
                   ? qsTr("%1 left (of %2)").arg(Z.duration(page.stake.waitLeft)).arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay)))
                 : page.stake && page.stake.state === "leaving" ? qsTr("over: it can be withdrawn once no claim is pending")
                 : Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.medium
            ActionButton {
                objectName: "stakeButton"
                variant: LogosButton.Variant.Primary
                text: page.fraud ? qsTr("Stake %1").arg(S.lgo(page.fraud.stake)) : qsTr("Stake")
                reason: page.busy ? qsTr("Waiting for the last transaction.") : page.stakeBlocked
                onClicked: { page.error = ""; page.done = ""; confirmStake.open() }
            }
            ActionButton {
                objectName: "unstakeButton"
                text: qsTr("Unstake")
                reason: page.busy ? qsTr("Waiting for the last transaction.") : page.unstakeBlocked
                onClicked: { page.error = ""; page.done = ""; confirmUnstake.open() }
            }
            ActionButton {
                objectName: "withdrawButton"
                text: page.stake && page.stake.free > 0 ? qsTr("Withdraw %1").arg(S.lgo(page.stake.free)) : qsTr("Withdraw")
                reason: page.busy ? qsTr("Waiting for the last transaction.") : page.withdrawBlocked
                onClicked: page.doWithdraw()
            }
        }
        // The reasons, in words: a tooltip alone is missed.
        LogosText {
            objectName: "stakeBlocked"
            Layout.fillWidth: true
            visible: text !== ""
            text: page.stakeBlocked !== "" && page.stake && page.stake.state === "none" ? page.stakeBlocked : ""
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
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
        title: qsTr("Challenger bonds")
        subtitle: qsTr("Challenging needs no stake and no deposit: the bond is posted with each challenge, from your account's free balance, and comes back with part of the relayer's stake if the header is proven false.")

        Field {
            objectName: "bondPerChallengeField"
            label: qsTr("Bond per challenge")
            value: page.fraud ? S.lgo(page.fraud.challenger_bond) : ""
        }
        Field {
            objectName: "bondBalanceField"
            label: qsTr("Free balance")
            value: page.client.accountBalance === null ? qsTr("not read") : S.lgo(page.client.accountBalance)
        }
        Field {
            objectName: "bondCoverField"
            label: qsTr("Covers")
            readonly property var n: S.bondsCovered(page.client.accountBalance, page.fraud)
            value: n === null ? qsTr("not read") : n === 0 ? qsTr("no challenge: the balance is below one bond")
                 : n === 1 ? qsTr("1 challenge at a time") : qsTr("%1 challenges at a time").arg(n)
            valueColor: n === 0 ? Theme.palette.error : Theme.palette.text
        }
        Field {
            objectName: "bondLockedField"
            label: qsTr("Locked in open disputes")
            value: page.bonds.count === 0 ? qsTr("nothing")
                 : qsTr("%1, in %2 dispute%3").arg(S.lgo(page.bonds.amount)).arg(page.bonds.count).arg(page.bonds.count === 1 ? "" : "s")
        }
        LogosText {
            Layout.fillWidth: true
            text: page.fraud ? qsTr("Your node plays each move of a dispute you started within %1; a round it misses forfeits the bond, as does a header that turns out true.")
                                   .arg(Z.duration(page.client.attestationMs(page.fraud.response_window))) : ""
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
            "Claiming headers needs a stake: %1 move from your account %2 into the attestation. "
            + "It answers for every header your node claims: if one is proven false, you lose it. "
            + "You can unstake later; withdrawing waits %3 and until no claim of yours is pending.")
            .arg(S.lgo(page.fraud.stake)).arg(Z.short(page.account))
            .arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay)))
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
            "Your stake of %1 stops backing new claims: your node can no longer claim headers as %2. "
            + "Claims already made stay open and your node keeps defending them. "
            + "You can withdraw after waiting %3, once none of them is pending (%4 now). To relay again you stake again.")
            .arg(S.lgo(page.stake.amount)).arg(Z.short(page.account))
            .arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))).arg(page.stake.pending)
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
}
