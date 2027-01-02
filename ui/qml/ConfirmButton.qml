import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// An action that needs a second click: the button, then what it will do and
// Confirm or Cancel. Greyed out, with the reason under it (as ActionButton
// does), while `reason` is not empty. Shared by the roles' edit forms
// (Operate's, Curate's). The buttons are the app's one pattern (compact, left,
// one primary): `primary` makes the first one the card's main action.
ColumnLayout {
    id: root

    // The button; `confirmText` the button that does it.
    property string text: ""
    property string confirmText: qsTr("Confirm")
    // What it will do, said before the second click.
    property string detail: ""
    // The LEZ transactions it sends (`[{ spend, count }]`, see SpendLine): their
    // estimated fee is said under `detail`. Needs `client`.
    property var spend: []
    property ZxmrClient client: null
    // Why it cannot be done now; "" when it can.
    property string reason: ""
    // The link that fixes it, and the group's reason (see ActionButton).
    property string linkText: ""
    property string sharedReason: ""
    property bool primary: false
    property bool busy: false
    // Set by an ActionRow: the width of the row, which what it will do wraps to (elsewhere a layout sets the width).
    property real holdWidth: 0
    property bool asking: false
    readonly property string why: reason !== "" ? reason : sharedReason
    readonly property bool possible: why === ""

    signal confirmed()
    signal linked()

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    Binding on width { when: root.holdWidth > 0; value: Math.min(root.implicitWidth, root.holdWidth) }

    onWhyChanged: if (why !== "") asking = false
    // Confirm must not open under the edge of the page, where nothing says it is there.
    onAskingChanged: {
        if (!asking) return
        let p = root.parent
        while (p && typeof p.reveal !== "function") p = p.parent
        if (p) p.reveal(root)
    }

    LogosButton {
        objectName: root.objectName + "Ask"
        compact: true
        visible: !root.asking
        variant: root.primary ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
        text: root.text
        enabled: root.why === "" && !root.busy
        onClicked: root.asking = true
    }
    LogosText {
        objectName: root.objectName + "Detail"
        Layout.fillWidth: true
        visible: root.asking && root.detail !== ""
        text: root.detail
        wrapMode: Text.Wrap
    }
    SpendLine {
        objectName: root.objectName + "Fee"
        Layout.fillWidth: true
        visible: root.asking && root.spend.length > 0
        client: root.client
        spend: root.spend
        asked: root.asking
    }
    RowLayout {
        visible: root.asking
        spacing: Theme.spacing.small
        LogosButton {
            objectName: root.objectName + "Confirm"
            compact: true
            variant: LogosButton.Variant.Primary
            text: root.confirmText
            enabled: root.why === "" && !root.busy
            onClicked: { root.asking = false; root.confirmed() }
        }
        LogosButton {
            objectName: root.objectName + "Cancel"
            compact: true
            text: qsTr("Cancel")
            onClicked: root.asking = false
        }
    }
    Reason {
        objectName: root.objectName + "Reason"
        Layout.fillWidth: true
        Layout.maximumWidth: 360
        visible: root.reason !== ""
        text: root.reason
        linkText: root.linkText
        onLinked: root.linked()
    }
}
