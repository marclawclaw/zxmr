import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// The account a role acts as, at the top of its pages: which it is, "Select account in LEZ wallet"
// (or "Change"), and why the role's actions are greyed while it has none. One component for every
// role (curator, operator, oracle, user, relayer); each role's account is its own, and zXMR never
// shares one choice between them (zxmr_module's roles.rs).
//
// Selecting lists the LEZ wallet's public accounts (the backend asks in the shape of the draft LIP's
// `lez.accounts.select`; see src/select_logic.h) with nothing preselected. What the person picked
// is checked by zxmr_module before anything changes (`account_change`): it is refused with a reason
// (a relayer with a stake, pending headers or a running push; an oracle account whose price is kept
// fresh; a transaction being sent), or allowed with what stays behind with the account left, which
// the person confirms with "Change anyway". Without any such warning the change is made at once.
// Nothing here sends to LEZ or asks for the wallet's password.
Item {
    id: root

    required property ZxmrClient client
    // "curator", "operator", "oracle", "user" or "relayer".
    required property string role
    // What the role does with the account, after "Acts as": "Opens markets, ...".
    property string purpose: ""

    readonly property string account: client.roleAccount(role)
    readonly property string source: client.roleSource(role)
    readonly property bool selecting: client.selectingRole === role
    readonly property var pick: client.accountSelect && client.accountSelect.role === role ? client.accountSelect : null
    readonly property alias dialog: dlg
    readonly property alias selectButton: select

    onSelectingChanged: if (selecting) dlg.open(); else dlg.close()
    Component.onCompleted: if (selecting) dlg.open()

    implicitHeight: bar.implicitHeight
    implicitWidth: bar.implicitWidth
    Layout.fillWidth: true

    Rectangle {
        id: bar
        anchors.left: parent.left
        anchors.right: parent.right
        implicitHeight: row.implicitHeight + 2 * Theme.spacing.small
        color: Theme.palette.surface
        border.width: Theme.size.borderWidth
        border.color: Theme.palette.borderHairline

        RowLayout {
            id: row
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.leftMargin: Theme.spacing.large
            anchors.rightMargin: Theme.spacing.large
            spacing: Theme.spacing.medium

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                RowLayout {
                    spacing: Theme.spacing.small
                    LogosText {
                        text: qsTr("Acting as the %1").arg(root.client.roleName(root.role))
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    LogosText {
                        objectName: "roleAccount"
                        text: root.account !== "" ? root.client.nameOf(root.account) : root.client.rolesRead ? qsTr("no account chosen") : qsTr("reading…")
                        font.family: root.account !== "" && root.client.nameOf(root.account) === Z.short(root.account) ? Theme.typography.mono : Theme.typography.publicSans
                        color: root.account !== "" ? Theme.palette.text : Theme.palette.textTertiary
                        elide: Text.ElideRight
                    }
                }
                LogosText {
                    objectName: "roleNote"
                    Layout.fillWidth: true
                    visible: text !== ""
                    text: !root.client.rolesRead ? ""
                        : root.account === "" ? qsTr("Nothing is chosen: the %1's actions are greyed until you select an account in the LEZ wallet. %2").arg(root.client.roleName(root.role)).arg(root.purpose)
                        : root.source === "shared" ? qsTr("This is your original account, which every role acted as. Select another to give the %1 its own. %2").arg(root.client.roleName(root.role)).arg(root.purpose)
                        : root.purpose
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
            LogosButton {
                id: select
                objectName: "selectAccount"
                compact: true
                text: root.account === "" ? qsTr("Select account in LEZ wallet") : qsTr("Change")
                variant: root.account === "" ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
                enabled: root.client.rolesRead && !root.client.roleChanging
                onClicked: root.client.selectAccount(root.role)
            }
        }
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

            LogosText {
                Layout.fillWidth: true
                text: qsTr("The account the %1 acts as: it signs and pays for what the %1 does. These are the public accounts of the wallet open in the LEZ Wallet app. Nothing is chosen for you.").arg(root.client.roleName(root.role))
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "selectAsking"
                visible: root.pick !== null && root.pick.state === "asking"
                text: qsTr("Asking the LEZ wallet…")
                color: Theme.palette.textTertiary
            }
            LogosNotice {
                objectName: "selectFailed"
                Layout.fillWidth: true
                visible: root.pick !== null && root.pick.state === "failed"
                severity: LogosNotice.Info
                title: qsTr("No account to choose from")
                message: root.pick ? (root.pick.error || "") : ""
            }
            Repeater {
                id: accounts
                model: root.pick !== null && (root.pick.state === "choosing" || root.pick.state === "ok") ? root.pick.accounts : []
                delegate: LogosButton {
                    required property var modelData
                    required property int index
                    objectName: "pick_" + index
                    Layout.fillWidth: true
                    text: modelData.label + "  ·  " + Z.short(modelData.ref.split(":").pop(), 6)
                    enabled: !root.client.roleChanging && root.client.roleChange === null
                    onClicked: root.client.pickAccount(modelData.ref)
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
                objectName: "selectOpenWallet"
                text: qsTr("Open the LEZ Wallet app")
                visible: root.pick !== null && root.pick.state === "failed"
                onClicked: root.client.openLezWallet()
            },
            LogosButton {
                objectName: "selectAgain"
                text: qsTr("Check again")
                visible: root.pick !== null && root.pick.state === "failed"
                onClicked: root.client.selectAccount(root.role)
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
