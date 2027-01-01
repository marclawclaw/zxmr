import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// The confirmation before your node sends LEZ transactions on its own from now
// on (Automatically push headers, Keep fresh automatically). `message` says
// what it sends and how often, the SpendLines inside say the fees, and this
// says what holds for both: who signs, without asking, and until when. The
// switch moves only once the change went through: `confirmed` starts it and
// `settled` ends it, the error staying here.
LogosWarningDialog {
    id: root

    required property ZxmrClient client
    // The account that signs (hex).
    property string account: ""
    property string error: ""
    property bool busy: false
    default property alias lines: lines.data

    signal confirmed()

    function ask() {
        error = ""
        open()
    }
    function settled(err) {
        busy = false
        error = err ? Z.busyText(err) : ""
        if (!err) close()
    }

    parent: QQC.Overlay.overlay
    accentColor: Theme.palette.error
    body: ColumnLayout {
        spacing: Theme.spacing.small
        ColumnLayout {
            id: lines
            Layout.fillWidth: true
            spacing: Theme.spacing.small
        }
        LogosText {
            objectName: root.objectName + "Hot"
            Layout.fillWidth: true
            text: qsTr("Each fee comes out of %1. Your node signs with it without asking you, whenever your LEZ wallet is unlocked: it is a hot wallet. This stays on until you switch it off: after a restart your node goes on as soon as the wallet is unlocked.")
                .arg(root.client.nameOf(root.account))
            wrapMode: Text.Wrap
        }
        LogosText {
            objectName: root.objectName + "Error"
            Layout.fillWidth: true
            visible: root.error !== ""
            text: root.error
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
    }
    leftActions: [
        LogosButton { text: qsTr("Cancel"); onClicked: root.close() }
    ]
    rightActions: [
        LogosButton {
            objectName: root.objectName + "Button"
            enabled: !root.busy
            text: root.busy ? qsTr("Turning on…") : qsTr("Turn on")
            onClicked: {
                root.error = ""
                root.busy = true
                root.confirmed()
            }
        }
    ]
}
