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
    // The role it is sent as: what stops every send of the role (ZxmrClient.roleReason) then greys it out too. Needs `client`.
    property string role: ""
    // Why it cannot be done now; "" when it can.
    property string reason: ""
    // The link that fixes it, and the group's reason (see ActionButton).
    property string linkText: ""
    property string sharedReason: ""
    property bool primary: false
    // A send of the page is on: it waits for that one, and says so when nothing else stops it.
    property bool busy: false
    // "" where the button's own words or its detail say what it waits for.
    property string busyText: qsTr("Waiting for the transaction being sent.")
    // Set by an ActionRow: the width of the row, which what it will do wraps to (elsewhere a layout sets the width).
    property real holdWidth: 0
    property bool asking: false
    readonly property string roleReason: client && role !== "" ? client.roleReason(role, spend.map(s => s.spend)) : ""
    readonly property string ownReason: roleReason !== "" ? roleReason : reason !== "" ? reason
                                      : busy ? busyText : ""
    readonly property string why: ownReason !== "" ? ownReason : sharedReason
    readonly property bool possible: why === "" && !busy

    signal confirmed()
    signal linked()

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    Binding on width { when: root.holdWidth > 0; value: Math.min(root.implicitWidth, root.holdWidth) }

    onWhyChanged: if (why !== "") asking = false

    LogosButton {
        objectName: root.objectName + "Ask"
        compact: true
        visible: !root.asking
        variant: root.primary ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
        text: root.text
        enabled: root.possible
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
            enabled: root.possible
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
        // Not under a button whose row has said it already.
        visible: root.ownReason !== "" && root.ownReason !== root.sharedReason
        text: root.ownReason
        linkText: root.roleReason === "" ? root.linkText : ""
        onLinked: root.linked()
    }
}
