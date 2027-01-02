import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// The top of a role's page: ONE block for what the person has to do before the page's actions work, in the
// order they have to be done: unlock the LEZ wallet (nothing can be listed or signed from a locked one), select
// the role's account, then, where the node acts on its own, keep its access to the reserve wallet in force
// (ExpiryBanner). It shows the first step that is not done, with its one primary button, and the rest of the
// state as one quiet line ("Relayer account: Relayer · 7VDm7Y…oain · used as a hot wallet · LEZ wallet locked"), which is
// all there is when nothing is left to do: the line, and Change.
//
// What step it is, whether the account is a hot wallet and which buttons can be pressed is the backend's
// (src/setup_logic.h): this page reads the facts (ZxmrClient `setupFacts`: the LEZ wallet's state, whether the
// role's account was read, and what is on) and draws the answer. A remembered account is shown whether or not
// the wallet is open to check it; "no account" is said only when the read found none, and "can't tell" when it
// could not read. One component for every role (curator, operator, oracle, user, relayer); each role's account is
// its own, and zXMR never shares one choice between them (zxmr_module's roles.rs) nor chooses one for it.
//
// Selecting lists the LEZ wallet's accounts, the public ones then the private ones, by the names the person gave them in the LEZ App, else the
// LEZ App's own "Account 7VDm", with their base58 addresses (the backend asks in the shape of the draft LIP's
// `lez.accounts.select`; see src/select_logic.h), nothing preselected, each the role cannot act as greyed with why. What the person picked is checked by
// zxmr_module before anything changes (`account_change`): it is refused with a reason (a relayer with a stake,
// pending headers or a running push; an oracle account whose price is kept fresh; a transaction being sent), or
// allowed with what stays behind with the account left, which the person confirms with "Change anyway".
// Nothing here sends to LEZ or asks for the wallet's password: the LEZ App is opened, and the person unlocks it there.
Item {
    id: root

    required property ZxmrClient client
    // "curator", "operator", "oracle", "user" or "relayer".
    required property string role
    // What the role does with the account, said under the line: "Opens markets, ...".
    property string purpose: ""
    // The node's access to the operator's reserve wallet (ExpiryBanner), on the pages that have it: its objectName
    // (empty: this page has none), and whether it says whose wallet it is (every page but Operate's).
    property string expiryName: ""
    property bool expiryNamed: false

    readonly property string account: client.roleAccount(role)
    readonly property string source: client.roleSource(role)
    readonly property bool selecting: client.selectingRole === role
    readonly property var pick: client.accountSelect && client.accountSelect.role === role ? client.accountSelect : null
    // The accounts are zXMR's own list of the wallet's (no wallet app provides `lez.accounts.select`), not the wallet's choice.
    readonly property bool ownList: pick !== null && pick.via === "zxmr"
    readonly property alias dialog: dlg
    readonly property alias selectButton: select
    readonly property alias expiry: access
    readonly property alias primaryButton: primary
    readonly property alias secondaryButton: secondary

    // What the page read, and what the backend answered to it.
    readonly property var facts: client.setupFacts(role, { renewing: access.outcome })
    readonly property var view: client.setupView(role)
    readonly property string step: view ? view.step : "reading"
    readonly property bool hot: view ? view.hot === true : false
    readonly property bool locked: facts.wallet === "locked"
    readonly property string roleLabel: {
        const n = client.roleName(role)
        return n.charAt(0).toUpperCase() + n.slice(1)
    }

    function ask() { client.describeSetup(role, facts) }
    onFactsChanged: Qt.callLater(ask)
    onRoleChanged: Qt.callLater(ask)

    // While the wallet is locked the backend reads whether it was unlocked (the person does it in the LEZ App).
    readonly property bool watching: visible && step === "unlock"
    onWatchingChanged: client.watchLezWallet(root, watching)
    Component.onDestruction: client.watchLezWallet(root, false)

    // Words for the reasons a button is greyed (the backend's codes).
    function why(code) {
        return code === "locked" ? qsTr("Unlock your LEZ wallet first.")
             : code === "offline" ? qsTr("The app is not connected to your node yet.")
             : code === "reading" ? qsTr("Reading…")
             : code === "busy" ? qsTr("An account is being chosen.")
             : code === "opening" ? qsTr("Opening the LEZ App…") : ""
    }

    onSelectingChanged: {
        autoStopped = false
        waitedLong = false
        if (selecting) dlg.open(); else dlg.close()
    }

    // Why the wallet is slow to answer: the node is sending headers, each in a transaction lez_core serves nothing
    // else during. The sends step aside while the account is chosen (the backend asks them to), after the one in flight.
    readonly property bool waiting: pick !== null && (pick.state === "asking" || pick.state === "failed" && pick.retry === true)
    readonly property bool pushSlows: waiting && client.pushing
    readonly property string pushProgress: {
        const s = client.pushStatus
        return s && s.total ? qsTr(" (%1 of %2 sent)").arg(Z.count(Z.num(s.sent))).arg(Z.count(Z.num(s.total))) : ""
    }
    // Automatic pushing was turned off from the dialog.
    property bool autoStopped: false
    // The wallet has been asked for a while: its chooser may not have opened, or the person is still choosing.
    property bool waitedLong: false
    readonly property bool askedWallet: pick !== null && pick.state === "asking" && !ownList
    onAskedWalletChanged: waitedLong = false
    Timer {
        objectName: "selectLongTimer"
        interval: 20000
        running: root.selecting && root.askedWallet
        onTriggered: root.waitedLong = true
    }
    // A push reads its own status while it shows as running; one that began since is found here.
    Timer {
        interval: 4000
        repeat: true
        triggeredOnStart: true
        running: root.selecting && root.waiting && !root.client.fixtureMode && !root.client.pushing
        onTriggered: root.client.readPush()
    }
    Component.onCompleted: {
        if (selecting) dlg.open()
        if (watching) client.watchLezWallet(root, true)
        ask()
    }

    implicitHeight: bar.implicitHeight
    implicitWidth: bar.implicitWidth
    Layout.fillWidth: true

    Rectangle {
        id: bar
        anchors.left: parent.left
        anchors.right: parent.right
        implicitHeight: column.implicitHeight + 2 * Theme.spacing.small
        color: Theme.palette.surface
        border.width: Theme.size.borderWidth
        border.color: Theme.palette.borderHairline

        ColumnLayout {
            id: column
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.leftMargin: Theme.spacing.large
            anchors.rightMargin: Theme.spacing.large
            spacing: Theme.spacing.small

            // The quiet line: which role, which account, what is on, and Select account / Change.
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.medium

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Flow {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.small
                        LogosText {
                            objectName: "roleAccount"
                            text: root.account !== "" ? qsTr("%1 account: %2").arg(root.roleLabel).arg(root.client.nameOf(root.account))
                                : root.facts.choice === "unknown" ? qsTr("Reading which account the %1 uses…").arg(root.client.roleName(root.role))
                                : root.facts.choice === "unreadable" ? qsTr("%1 account: can't tell").arg(root.roleLabel)
                                : qsTr("%1 account: none selected").arg(root.roleLabel)
                            color: root.account !== "" ? Theme.palette.text : Theme.palette.textTertiary
                            wrapMode: Text.Wrap
                        }
                        LogosText {
                            objectName: "rolePrivate"
                            visible: root.role === "user" && root.client.userPrivate
                            text: qsTr("private")
                            color: Theme.palette.textTertiary
                        }
                        LogosText {
                            objectName: "roleHot"
                            visible: root.hot
                            text: qsTr("used as a hot wallet")
                            color: Theme.palette.warning
                            HoverHandler { id: hotHover }
                            LogosToolTip {
                                parent: parent
                                visible: hotHover.hovered
                                text: qsTr("Your node signs with this account on its own, without asking you. Keep only what it needs in it.")
                            }
                        }
                        LogosText {
                            objectName: "roleLocked"
                            visible: root.locked
                            text: qsTr("LEZ wallet locked")
                            color: Theme.palette.warning
                        }
                        LogosText {
                            objectName: "roleAccess"
                            visible: text !== ""
                            text: root.view && root.view.access ? root.accessText(root.view.access) : ""
                            color: root.view && (root.view.access === "urgent" || root.view.access === "expired") ? Theme.palette.error
                                 : root.view && root.view.access === "soon" ? Theme.palette.warning : Theme.palette.textTertiary
                        }
                    }
                    LogosText {
                        objectName: "roleNote"
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: root.purpose
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
                ActionButton {
                    id: select
                    objectName: "selectAccount"
                    Layout.alignment: Qt.AlignTop
                    text: root.step === "unlisted" ? qsTr("Select another") : root.account === "" ? qsTr("Select account") : qsTr("Change")
                    primary: root.step === "select" || root.step === "unlisted"
                    showReason: false
                    reason: root.view ? root.why(root.view.change.reason) : root.why("reading")
                    onClicked: root.client.selectAccount(root.role)
                }
            }

            // The next step, when there is one: what to do, its one primary button and a secondary.
            ColumnLayout {
                id: stepArea
                objectName: "setupStep"
                Layout.fillWidth: true
                visible: root.stepTitle !== "" || access.shown
                spacing: Theme.spacing.small

                LogosText {
                    objectName: "setupTitle"
                    Layout.fillWidth: true
                    visible: root.stepTitle !== ""
                    text: root.stepTitle
                    font.weight: Theme.typography.weightMedium
                    wrapMode: Text.Wrap
                }
                LogosText {
                    objectName: "setupMessage"
                    Layout.fillWidth: true
                    visible: root.stepText !== ""
                    text: root.stepText
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                ActionRow {
                    visible: primary.spec !== null || secondary.spec !== null
                    ActionButton {
                        id: primary
                        objectName: "setupPrimary"
                        readonly property var spec: root.buttonSpec(root.view ? root.view.primary : null)
                        visible: spec !== null
                        text: spec ? spec.text : ""
                        reason: spec ? spec.reason : ""
                        primary: true
                        onClicked: root.act(spec.id)
                    }
                    ActionButton {
                        id: secondary
                        objectName: "setupSecondary"
                        readonly property var spec: root.buttonSpec(root.view ? root.view.secondary : null)
                        visible: spec !== null
                        text: spec ? spec.text : ""
                        reason: spec ? spec.reason : ""
                        onClicked: root.act(spec.id)
                    }
                }
                // Basecamp did not bring the LEZ App forward: say what to do instead.
                LogosText {
                    objectName: "setupOpenError"
                    Layout.fillWidth: true
                    visible: root.step === "unlock" && root.client.openLez !== null && root.client.openLez.state === "failed"
                    wrapMode: Text.Wrap
                    color: Theme.palette.error
                    text: root.client.openLez ? root.client.openLez.error : ""
                }
                // What is being read while "Check again" runs (the failure is the page's banner's).
                ReadingLine {
                    objectName: "setupReading"
                    suppressed: root.step !== "unlock" && root.step !== "unreadable"
                    client: root.client
                    failures: false
                }
                // The node's access to the operator's reserve wallet, when it needs the person.
                ExpiryBanner {
                    id: access
                    objectName: root.expiryName
                    client: root.client
                    named: root.expiryNamed
                    embedded: true
                    attention: root.expiryName !== "" && root.step === "authorise"
                }
            }
        }
    }

    // The step's words (the backend says which step; the words are the view's).
    readonly property string stepTitle: {
        switch (step) {
        case "unlock": return qsTr("Unlock your LEZ wallet")
        case "select": return qsTr("Select the %1's account").arg(client.roleName(role))
        case "unlisted": return qsTr("This account is not in your open LEZ wallet")
        case "unreadable": return qsTr("Can't tell which account the %1 uses").arg(client.roleName(role))
        default: return ""
        }
    }
    readonly property string stepText: {
        const n = client.roleName(role)
        switch (step) {
        case "unlock":
            return hot ? qsTr("Unlock it in the LEZ App. Until then your node can't sign as the %1.").arg(n)
                 : qsTr("Unlock it in the LEZ App.")
        case "select": return ""
        case "unlisted": return qsTr("Select another, or open the wallet that holds it in the LEZ App.")
        case "unreadable": return qsTr("zXMR could not read its settings. Check again.")
        default: return ""
        }
    }
    function buttonSpec(b) {
        if (!b || !b.id) return null
        const text = b.id === "openLez" ? (facts.opening ? qsTr("Opening…") : qsTr("Open LEZ App"))
                   : b.id === "recheck" ? (facts.reading ? qsTr("Reading…") : qsTr("Check again")) : ""
        // "select" is the bar's own button.
        if (b.id === "select" || text === "") return null
        return { id: b.id, text: text, reason: b.enabled ? "" : why(b.reason) }
    }
    function act(id) {
        if (id === "openLez") client.openLezWallet()
        else if (id === "recheck") client.refresh()
    }
    function accessText(state) {
        const e = client.expiry
        return state === "ok" ? qsTr("reserve access until %1").arg(e && e.when ? e.when : "")
             : state === "no_end" ? qsTr("reserve access has no end date")
             : state === "soon" ? qsTr("reserve access ends soon")
             : state === "urgent" ? qsTr("reserve access ends very soon")
             : state === "expired" ? qsTr("reserve access has ended") : ""
    }

    LogosDialog {
        id: dlg
        objectName: "selectAccountDialog"
        parent: Overlay.overlay
        title: qsTr("Select the %1's account").arg(root.client.roleName(root.role))
        preferredWidth: 520

        readonly property alias list: accounts
        onClosed: if (root.selecting) root.client.cancelSelect()

        body: ColumnLayout {
            spacing: Theme.spacing.medium

            // Who offers the accounts: the LEZ wallet itself, which asks the person (the `lez.accounts.select` intent), or,
            // while no wallet app answers that, zXMR's own list of the wallet's accounts.
            LogosText {
                objectName: "selectIntro"
                Layout.fillWidth: true
                text: root.ownList
                    ? qsTr("The %1 signs and pays with this account. Your LEZ wallet's accounts:").arg(root.client.roleName(root.role))
                    : qsTr("The %1 signs and pays with this account. Choose it in your LEZ wallet.").arg(root.client.roleName(root.role))
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "selectAsking"
                visible: root.pick !== null && root.pick.state === "asking"
                text: root.ownList ? qsTr("Reading your LEZ wallet's accounts…") : qsTr("Waiting for your LEZ wallet: choose the account there…")
                color: Theme.palette.textTertiary
            }
            LogosText {
                objectName: "selectBusy"
                Layout.fillWidth: true
                visible: root.pushSlows
                text: qsTr("Your node is sending headers%1, which keeps your LEZ wallet busy. It finishes the transaction it is on, then waits while you choose.").arg(root.pushProgress)
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosButton {
                objectName: "selectStopAuto"
                text: qsTr("Turn off automatic pushing")
                visible: root.pushSlows && root.client.autoRelay
                onClicked: root.client.setAuto({ autoRelay: false }, function (err) {
                    if (err) root.client.roleChangeError = err
                    else root.autoStopped = true
                })
            }
            LogosText {
                objectName: "selectAutoStopped"
                Layout.fillWidth: true
                visible: root.autoStopped
                text: qsTr("Automatic pushing is off. Turn it on again in Relay, under Headers.")
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "selectWaitedLong"
                Layout.fillWidth: true
                visible: root.waitedLong && root.askedWallet
                text: qsTr("If nothing opened in the LEZ App, ask it again.")
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            // What the wallet named that zXMR does not use (a private account, for a role that takes none).
            LogosText {
                objectName: "selectNote"
                Layout.fillWidth: true
                visible: root.pick !== null && !!root.pick.note
                text: root.pick && root.pick.note ? root.pick.note : ""
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosNotice {
                objectName: "selectFailed"
                Layout.fillWidth: true
                visible: root.pick !== null && root.pick.state === "failed"
                severity: LogosNotice.Info
                // What failed, as the backend says (src/select_logic.h `failed`): the wallet not answering is
                // its own title, "No account to choose from" is only for a wallet with none.
                title: root.pick && root.pick.title ? root.pick.title : qsTr("The account could not be selected")
                message: root.pick ? (root.pick.error || "") : ""
            }
            Repeater {
                id: accounts
                model: root.pick !== null && (root.pick.state === "choosing" || root.pick.state === "ok") ? root.pick.accounts : []
                delegate: ColumnLayout {
                    id: offer
                    required property var modelData
                    required property int index
                    readonly property alias button: pickButton
                    readonly property alias why: whyText
                    readonly property bool isPrivate: modelData.kind === "private"
                    Layout.fillWidth: true
                    spacing: Theme.spacing.tiny
                    // The heading of its kind, over the first of each. Without a private account there is nothing to tell apart.
                    LogosText {
                        id: groupText
                        objectName: "pickGroup_" + offer.index
                        visible: accounts.model.some(a => a.kind === "private") && (offer.index === 0 || accounts.model[offer.index - 1].kind !== offer.modelData.kind)
                        text: offer.isPrivate ? qsTr("Private") : qsTr("Public")
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        font.weight: Theme.typography.weightMedium
                    }
                    // The private ones are greyed for one reason, said once.
                    LogosText {
                        objectName: "groupWhy_" + offer.index
                        Layout.fillWidth: true
                        visible: groupText.visible && offer.isPrivate && text !== ""
                        text: offer.modelData.unusable || ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosButton {
                        id: pickButton
                        objectName: "pick_" + offer.index
                        Layout.fillWidth: true
                        text: offer.modelData.label + "  ·  " + (offer.modelData.short || "")
                        enabled: !offer.modelData.unusable && !root.client.roleChanging && root.client.roleChange === null
                        onClicked: root.client.pickAccount(offer.modelData.ref)
                    }
                    // Why this one cannot be chosen: it cannot sign (zxmr_module's unusable_accounts).
                    LogosText {
                        id: whyText
                        objectName: "unusable_" + offer.index
                        Layout.fillWidth: true
                        visible: text !== "" && !offer.isPrivate
                        text: offer.modelData.unusable || ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
            }
            LogosText {
                objectName: "selectChecking"
                visible: root.client.roleChanging && root.client.roleChange === null
                text: qsTr("Checking what the change does…")
                color: Theme.palette.textTertiary
            }
            // The module's answer to the one picked: refused, with why, nothing changes.
            LogosNotice {
                objectName: "changeRefused"
                Layout.fillWidth: true
                visible: root.client.roleChange !== null && !root.client.roleChange.ok
                severity: LogosNotice.Warning
                title: qsTr("The account is not changed")
                message: root.client.roleChange ? root.client.roleChange.refusal : ""
            }
            // Allowed, with what stays behind: the person decides.
            ColumnLayout {
                objectName: "changeWarnings"
                Layout.fillWidth: true
                visible: root.client.roleChange !== null && root.client.roleChange.ok
                spacing: Theme.spacing.small
                Repeater {
                    model: root.client.roleChange && root.client.roleChange.ok ? root.client.roleChange.warnings : []
                    delegate: LogosText {
                        required property string modelData
                        Layout.fillWidth: true
                        text: modelData
                        wrapMode: Text.Wrap
                        color: Theme.palette.text
                    }
                }
            }
            LogosText {
                objectName: "changeError"
                Layout.fillWidth: true
                visible: root.client.roleChangeError !== ""
                text: root.client.roleChangeError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }
        leftActions: [
            LogosButton { objectName: "selectClose"; text: qsTr("Close"); onClicked: root.client.cancelSelect() }
        ]
        rightActions: [
            LogosButton {
                objectName: "selectAskAgain"
                text: qsTr("Ask again")
                visible: root.waitedLong && root.askedWallet
                onClicked: { root.waitedLong = false; root.client.selectAccount(root.role) }
            },
            LogosButton {
                objectName: "selectOpenWallet"
                text: qsTr("Open the LEZ App")
                visible: root.pick !== null && (root.pick.state === "failed" || root.waitedLong && root.askedWallet)
                onClicked: root.client.openLezWallet()
            },
            // Reads again only what failed, in place: the notice and the dialog stay as they are meanwhile.
            LogosButton {
                id: again
                objectName: "selectAgain"
                readonly property bool reading: root.pick !== null && root.pick.retrying === true
                text: reading ? qsTr("Checking…") : qsTr("Check again")
                visible: root.pick !== null && root.pick.state === "failed"
                enabled: !reading
                // As wide for either label, so the buttons beside it do not move.
                implicitWidth: Math.max(Theme.controls.button.minWidth, Math.max(again.measureIdle.advanceWidth, again.measureBusy.advanceWidth) + leftPadding + rightPadding)
                readonly property TextMetrics measureIdle: TextMetrics { font: again.font; text: qsTr("Check again") }
                readonly property TextMetrics measureBusy: TextMetrics { font: again.font; text: qsTr("Checking…") }
                onClicked: root.client.retrySelect()
            },
            LogosButton {
                objectName: "changeAnyway"
                text: qsTr("Change anyway")
                variant: LogosButton.Variant.Primary
                visible: root.client.roleChange !== null && root.client.roleChange.ok
                enabled: !root.client.roleChanging
                onClicked: root.client.applyChange()
            }
        ]
    }
}
