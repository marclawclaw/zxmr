import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Why something is greyed out, written where it is read: a plain sentence and,
// when there is somewhere to go to fix it, a link ("Go to Stakes ›"). Empty
// `text`, and it is not shown. ActionButton writes its own with this; a
// reason several buttons share is written once, above them (ActionRow).
ColumnLayout {
    id: root

    property string text: ""
    // The link under the sentence, and what it does.
    property string linkText: ""
    readonly property alias label: label
    readonly property alias link: link

    signal linked()

    visible: text !== ""
    spacing: Theme.spacing.tiny

    LogosText {
        id: label
        Layout.fillWidth: true
        text: root.text
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    LogosLink {
        id: link
        objectName: root.objectName + "Link"
        visible: root.linkText !== ""
        text: root.linkText
        onActivated: root.linked()
    }
}
