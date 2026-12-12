import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// An action that needs a second click: the button, then what it will do and
// Confirm or Cancel. Greyed out, with the reason under it, while `reason` is
// not empty. Shared by the roles' edit forms (Operate's, Curate's).
ColumnLayout {
    id: root

    // The button; `confirmText` the button that does it.
    property string text: ""
    property string confirmText: qsTr("Confirm")
    // What it will do, said before the second click.
    property string detail: ""
    // Why it cannot be done now; "" when it can.
    property string reason: ""
    property bool primary: false
    property bool busy: false
    property bool asking: false

    signal confirmed()

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    onReasonChanged: if (reason !== "") asking = false

    LogosButton {
        objectName: root.objectName + "Ask"
        Layout.fillWidth: true
        visible: !root.asking
        variant: root.primary ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
        text: root.text
        enabled: root.reason === "" && !root.busy
        onClicked: root.asking = true
    }
    LogosText {
        objectName: root.objectName + "Detail"
        Layout.fillWidth: true
        visible: root.asking && root.detail !== ""
        text: root.detail
        wrapMode: Text.Wrap
    }
    RowLayout {
        Layout.fillWidth: true
        visible: root.asking
        spacing: Theme.spacing.small
        LogosButton {
            objectName: root.objectName + "Confirm"
            Layout.fillWidth: true
            variant: LogosButton.Variant.Primary
            text: root.confirmText
            enabled: root.reason === "" && !root.busy
            onClicked: { root.asking = false; root.confirmed() }
        }
        LogosButton {
            objectName: root.objectName + "Cancel"
            Layout.fillWidth: true
            text: qsTr("Cancel")
            onClicked: root.asking = false
        }
    }
    LogosText {
        objectName: root.objectName + "Reason"
        Layout.fillWidth: true
        visible: root.reason !== ""
        text: root.reason
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
}
