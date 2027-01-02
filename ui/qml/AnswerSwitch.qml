import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// "Answer disputes automatically": whether your node sends each move of a dispute on its own
// (monero_attestation_module's `autoDefend`), or you respond yourself with a Respond button. No
// transaction for a dispute is sent without one or the other. Off by default; turning it on asks
// first, as it makes the account sign without asking. Its words are zxmr_module's (headers_answers:
// `client.answers.toggle`); this draws them. One switch for the pages that need it (Stakes, where it
// lives, Headers and Disputes, which mirror it): each says the same, and they change together.
ColumnLayout {
    id: root

    required property ZxmrClient client
    // The objectNames' prefix, one for each page that shows it.
    property string prefix: ""
    readonly property var toggle: client.answers.toggle
    // Turning it off is always possible; turning it on needs an account that can send.
    readonly property string why: toggle.why || (toggle.checked ? "" : client.roleReason("relayer"))
    property string error: ""
    property bool busy: false
    // For tests: the confirmation, a popup outside the item tree.
    readonly property alias dialog: confirm

    function change(on) {
        root.error = ""
        if (on) { confirm.open(); return }
        root.busy = true
        client.setAutoDefend(false, function (err) {
            root.busy = false
            if (err) root.error = Z.busyText(err)
        })
    }

    objectName: prefix + "AnswerAutomatically"
    Layout.fillWidth: true
    spacing: Theme.spacing.small

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosSwitch {
            objectName: root.prefix + "AnswerSwitch"
            Layout.alignment: Qt.AlignTop
            checked: !!root.toggle.checked
            enabled: root.why === "" && !root.busy
            onToggled: { const on = checked; checked = Qt.binding(() => !!root.toggle.checked); root.change(on) }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            LogosText { text: root.toggle.label || ""; font.weight: Theme.typography.weightBold; Layout.fillWidth: true; wrapMode: Text.Wrap }
            LogosText {
                objectName: root.prefix + "AnswerLine"
                Layout.fillWidth: true
                text: root.toggle.line || ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Reason { objectName: root.prefix + "AnswerWhy"; Layout.fillWidth: true; text: root.why }
        }
    }
    LogosText {
        objectName: root.prefix + "AnswerError"
        Layout.fillWidth: true
        visible: root.error !== ""
        text: root.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }

    LogosWarningDialog {
        id: confirm
        objectName: root.prefix + "ConfirmAnswerAutomatically"
        parent: QQC.Overlay.overlay
        accentColor: Theme.palette.error
        title: root.toggle.confirmTitle || ""
        message: root.toggle.confirmMessage || ""
        body: LogosText {
            visible: root.error !== ""
            text: root.error
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirm.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: root.prefix + "ConfirmAnswerButton"
                enabled: !root.busy
                text: root.busy ? qsTr("Turning on…") : root.toggle.confirmButton || ""
                onClicked: {
                    root.busy = true
                    root.error = ""
                    root.client.setAutoDefend(true, function (err) {
                        root.busy = false
                        if (err) { root.error = Z.busyText(err); return }
                        confirm.close()
                    })
                }
            }
        ]
    }
}
