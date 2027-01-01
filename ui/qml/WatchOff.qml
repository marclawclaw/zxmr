import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// An attestation checked by fraud proofs is configured and the module's watcher
// (`autoWatch`) is off: said on Headers and Disputes, with the button that turns
// it on. Saving an attestation in Settings or on Deploy turns it on with it
// (ZxmrClient.configure), so this shows only where something else set it. It
// sends nothing and costs nothing, so it does not ask.
Card {
    id: root

    required property ZxmrClient client
    property string prefix: ""
    property string error: ""
    property bool busy: false

    objectName: prefix + "WatchOff"
    visible: client.fraudParams !== null && !client.autoWatch

    Tone {
        objectName: root.prefix + "WatchOffText"
        Layout.fillWidth: true
        text: qsTr("Your node is not checking new headers for forgeries.")
        tone: "wait"
        wrapMode: Text.Wrap
    }
    ActionButton {
        objectName: root.prefix + "StartChecking"
        text: qsTr("Start checking")
        reason: root.busy ? qsTr("Saving…") : ""
        showReason: false
        onClicked: {
            root.busy = true
            root.error = ""
            root.client.setAuto({ autoWatch: true }, function (err) {
                root.busy = false
                root.error = err ? Z.busyText(err) : ""
            })
        }
    }
    LogosText {
        objectName: root.prefix + "WatchOffError"
        Layout.fillWidth: true
        visible: root.error !== ""
        text: root.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
}
