import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A labelled text field of a form, with what it is under it and, once there is
// something wrong with the value, a red outline and a short message
// (`message`, shown by the form when the field was left or the step was tried).
// The text is the form's (`text`, in), what is typed goes out as `edited(text)`.
ColumnLayout {
    id: root

    property string label: ""
    property string suffix: ""
    property string help: ""
    // Where this field is explained (a page of the docs): a small "How this works" link under the help.
    property string doc: ""
    property string text: ""
    property string placeholder: ""
    property string message: ""
    property bool readOnly: false
    readonly property alias field: input
    readonly property alias messageItem: note
    readonly property alias docLink: docLink
    readonly property alias copyLink: copyLink

    signal edited(string text)
    signal blurred()

    Layout.fillWidth: true
    spacing: Theme.spacing.tiny

    LogosText {
        visible: root.label !== ""
        text: root.suffix !== "" ? root.label + " (" + root.suffix + ")" : root.label
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
    LogosTextField {
        id: input
        objectName: root.objectName + "Input"
        Layout.fillWidth: true
        readOnly: root.readOnly
        placeholderText: root.placeholder
        onTextChanged: if (text !== root.text) root.edited(text)
        onActiveFocusChanged: if (!activeFocus) root.blurred()
        ErrorFrame { active: root.message !== "" }
    }
    // (a Binding, so a text set from outside is taken as well as one typed)
    Binding { target: input; property: "text"; value: root.text }
    LogosText {
        id: note
        objectName: root.objectName + "Message"
        Layout.fillWidth: true
        visible: root.message !== ""
        text: root.message
        color: Theme.palette.error
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    LogosText {
        Layout.fillWidth: true
        visible: root.help !== ""
        text: root.help
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    RowLayout {
        visible: root.doc !== ""
        spacing: Theme.spacing.medium
        LogosLink {
            id: docLink
            objectName: root.objectName + "Doc"
            text: qsTr("How this works ›")
            onActivated: Qt.openUrlExternally(root.doc)
        }
        // For where the browser can't be opened: the link's address on the clipboard, for two seconds "Copied".
        LogosCopyButton { id: urlCopy; visible: false; value: root.doc; feedbackDuration: 2000 }
        // The link is as wide as the wider of its two texts, so that nothing moves when it changes.
        TextMetrics { id: copyIdle; font: copyLink.labelItem.font; text: qsTr("Copy link") }
        TextMetrics { id: copyDone; font: copyLink.labelItem.font; text: qsTr("Copied") }
        LogosLink {
            id: copyLink
            objectName: root.objectName + "CopyDoc"
            text: urlCopy.recentlyCopied ? qsTr("Copied") : qsTr("Copy link")
            underline: false
            linkColor: Theme.palette.textTertiary
            // (LogosLink's own width and touch padding follow the text of the moment: both are set here)
            readonly property real widest: Math.max(copyIdle.advanceWidth, copyDone.advanceWidth)
            leftPadding: Theme.touch ? Math.max(0, (Theme.size.touchTarget - widest) / 2) : 0
            implicitWidth: widest + leftPadding + rightPadding
            onActivated: urlCopy.copy()
        }
    }
}
