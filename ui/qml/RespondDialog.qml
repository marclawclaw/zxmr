import QtQuick
import QtQuick.Controls as QQC

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// The confirmation of a Respond: which move is sent, from which account, and what a late one loses
// (zxmr_module's headers_answers: an item of `client.answers`, by its `key`). Only "Send this move"
// calls `respond`: one LEZ transaction, then the disputes are read again. One for each page that has a
// Respond button; `ask(key)` opens it for a button's dispute.
LogosWarningDialog {
    id: root

    required property ZxmrClient client
    property string key: ""
    property string error: ""
    readonly property var item: client.answers.byKey[key]

    function ask(k) {
        root.key = k
        root.error = ""
        open()
    }

    parent: QQC.Overlay.overlay
    accentColor: Theme.palette.warning
    title: item ? item.confirmTitle : ""
    message: item ? item.confirmMessage : ""
    body: LogosText {
        visible: root.error !== ""
        text: root.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    leftActions: [
        LogosButton { text: qsTr("Cancel"); onClicked: root.close() }
    ]
    rightActions: [
        LogosButton {
            objectName: "confirmRespondButton"
            enabled: !root.client.responding && !!root.item
            text: root.client.responding ? qsTr("Sending…") : root.item ? root.item.confirmButton : ""
            onClicked: {
                root.error = ""
                root.client.respond(root.item, function (err) {
                    if (err) { root.error = Z.busyText(err); return }
                    root.close()
                })
            }
        }
    ]
}
