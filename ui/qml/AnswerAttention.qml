import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// While your node does not answer disputes for you and one awaits your move: one prominent line, with
// the deadline and what a missed one loses (zxmr_module's headers_answers: `client.answers.attention`),
// and why Respond is greyed out, if it is. Not shown when nothing awaits, or when your node answers.
// `linkText`/`linked`: where to go to respond (Disputes), on the pages that do not list the disputes.
Card {
    id: root

    required property ZxmrClient client
    property string prefix: ""
    property string linkText: ""
    readonly property var attention: client.answers.attention
    signal linked()

    objectName: prefix + "AttentionCard"
    visible: attention !== null && attention !== undefined

    Tone {
        objectName: root.prefix + "AttentionText"
        Layout.fillWidth: true
        text: root.attention ? root.attention.text : ""
        tone: root.attention ? root.attention.tone : "info"
        font.pixelSize: Theme.typography.subtitleText
        wrapMode: Text.Wrap
    }
    Reason {
        objectName: root.prefix + "AttentionBlocked"
        Layout.fillWidth: true
        text: root.client.answers.blocked !== "" ? qsTr("Respond is greyed out: %1").arg(root.client.answers.blocked) : ""
    }
    LogosLink {
        objectName: root.prefix + "AttentionLink"
        visible: root.linkText !== ""
        text: root.linkText
        onActivated: root.linked()
    }
}
