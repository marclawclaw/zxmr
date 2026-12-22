import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// When this node's access to the operator's reserve wallet ends, at the top of a role's pages, and Renew.
// Layout only: what it says is zxmr_module's (wallet_automation's `expiry`, worded in Rust: the wallet, the
// date, "in N days", what letting it lapse costs), and what Renew asks of the Monero wallet app and what it
// answered are the backend's (src/grant_logic.h). One component for Operate, Relay and Curate, each with its
// own copy; it depends on the client alone.
//
// Shown while the access has an end, or has ended; not shown when there is none or it has no end date (the
// Dashboard's Reserve wallet card says "no end date"). A read that fails or is under way changes nothing: the
// client keeps the last `expiry`. A quiet tone while ok, a warning when soon, red when urgent or expired.
//
// Renew raises the same request as the Dashboard's (the wallet app shows its review, with the end date to
// choose); it is greyed, with the reason written, while the wallet app cannot be reached or is being waited
// on. Its outcome shows here, and keeps the banner on screen until the role is left, since a renewal with
// no end date takes the banner's reason away.
Item {
    id: root

    required property ZxmrClient client
    // Relay and Curate: say that this is the operator's reserve wallet.
    property bool named: false
    // In the page's setup block (AccountSelect), as its last step, with no frame of its own: it shows only while
    // the block says `attention` (the access needs the person, or a renewal's answer is on show), and the quiet
    // line of the block says the rest ("reserve access until 12 Jan").
    property bool embedded: false
    property bool attention: false

    readonly property var e: client.expiry
    readonly property var asked: client.automate
    readonly property bool dated: e !== null && e !== undefined && ["ok", "soon", "urgent", "expired"].indexOf(e.state) >= 0
    // Renew was pressed here, and the answer is on show.
    property bool raised: false
    readonly property bool hasWallet: e !== null && e !== undefined && e.wallet !== null && e.wallet !== undefined && e.wallet !== ""
    readonly property bool outcome: raised && hasWallet && asked !== null && asked.wallet === e.wallet && asked.text !== ""
    readonly property bool shown: embedded ? attention : (dated || outcome)
    readonly property string standing: dated ? e.state : "ok"
    // The wallet app has no such request: the renewal is made by hand there.
    readonly property bool manual: hasWallet && asked !== null && asked.wallet === e.wallet && asked.fallback === true
    readonly property bool mustCheck: hasWallet && asked !== null && asked.wallet === e.wallet && asked.canAsk === false && asked.state !== "asking"
    // Why Renew cannot be pressed now; "" when it can. The wallet app out of reach is said once for the row.
    readonly property string unreachable: client.backendReady ? "" : qsTr("The app cannot reach the Monero wallet app right now.")
    readonly property string reason: {
        if (!hasWallet) return ""
        if (asked !== null && asked.state === "asking") return qsTr("Waiting for you in the Monero wallet app.")
        if (mustCheck) return qsTr("Check first whether the last request went through.")
        return ""
    }
    readonly property color accent: standing === "urgent" || standing === "expired" ? Theme.palette.error
                                  : standing === "soon" ? Theme.palette.warning : Theme.palette.text
    readonly property alias renewButton: renew
    readonly property alias checkButton: check

    onVisibleChanged: if (!visible) raised = false

    visible: shown
    implicitHeight: shown ? bar.implicitHeight : 0
    height: implicitHeight
    Layout.fillWidth: true

    Rectangle {
        id: bar
        anchors.left: parent.left
        anchors.right: parent.right
        implicitHeight: grid.implicitHeight + (root.embedded ? 0 : 2 * Theme.spacing.medium)
        color: root.embedded ? "transparent" : Theme.palette.surface
        border.width: root.embedded ? 0 : Theme.size.borderWidth
        border.color: root.standing === "ok" ? Theme.palette.borderHairline : root.accent

        GridLayout {
            id: grid
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.leftMargin: root.embedded ? 0 : Theme.spacing.large
            anchors.rightMargin: root.embedded ? 0 : Theme.spacing.large
            columns: root.width >= 640 ? 2 : 1
            columnSpacing: Theme.spacing.large
            rowSpacing: Theme.spacing.small

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                spacing: Theme.spacing.tiny

                LogosText {
                    objectName: root.objectName + "Kicker"
                    Layout.fillWidth: true
                    visible: root.named && root.hasWallet
                    text: root.e && root.e.kicker ? root.e.kicker : ""
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                LogosText {
                    objectName: root.objectName + "Title"
                    Layout.fillWidth: true
                    text: root.dated ? root.e.title : root.outcome ? root.asked.wallet : ""
                    color: root.accent
                    font.weight: Theme.typography.weightMedium
                    wrapMode: Text.Wrap
                }
                LogosText {
                    objectName: root.objectName + "Text"
                    Layout.fillWidth: true
                    visible: root.dated
                    text: root.dated ? root.e.text : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                // What the wallet app answered to Renew: only what its status shows is said to be granted.
                Tone {
                    objectName: root.objectName + "Outcome"
                    Layout.fillWidth: true
                    visible: root.outcome
                    wrapMode: Text.Wrap
                    text: root.outcome ? root.asked.text : ""
                    tone: !root.outcome ? "info" : root.asked.state === "granted" ? "info"
                          : root.asked.state === "failed" || root.asked.state === "refused" ? "bad" : "wait"
                }
            }

            ActionRow {
                objectName: root.objectName + "Row"
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: root.width < 640
                reason: root.hasWallet ? root.unreachable : ""
                ActionButton {
                    id: renew
                    objectName: root.objectName + "Renew"
                    reason: root.reason
                    visible: root.dated
                    primary: root.standing !== "ok"
                    text: root.manual ? qsTr("Renew in the Monero wallet app") : qsTr("Renew")
                    onClicked: {
                        root.raised = true
                        if (root.manual) root.client.manageWallets()
                        else root.client.automateWallet(root.e.wallet)
                    }
                }
                ActionButton {
                    id: check
                    objectName: root.objectName + "Check"
                    visible: root.hasWallet && root.asked !== null && root.asked.wallet === root.e.wallet
                             && (root.asked.state === "failed" || root.asked.state === "unconfirmed")
                    text: qsTr("Check access again")
                    onClicked: root.client.checkAutomation(root.asked.wallet)
                }
            }
        }
    }
}
