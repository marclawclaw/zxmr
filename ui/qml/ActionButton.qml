import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A button for an action that is always listed. `reason` is why it cannot be
// done now, and when it can: while it is not empty the button is greyed out
// and hovering it (a long press on a touch screen) shows the reason; empty,
// it is an ordinary button. With `showReason` the reason is also written beside
// it, for a button whose reason must be read, not discovered by hovering.
RowLayout {
    id: root

    property string text: ""
    property string reason: ""
    property bool compact: true
    property int variant: LogosButton.Variant.Secondary
    property bool showReason: false
    readonly property bool possible: reason === ""
    readonly property alias reasonText: reasonLabel
    readonly property alias button: button
    readonly property alias tip: tip

    signal clicked()

    spacing: Theme.spacing.small

    LogosButton {
        id: button
        text: root.text
        compact: root.compact
        variant: root.variant
        enabled: root.possible
        Accessible.description: root.reason
        onClicked: root.clicked()
    }

    LogosText {
        id: reasonLabel
        objectName: root.objectName + "Reason"
        Layout.fillWidth: true
        visible: root.showReason && !root.possible
        text: root.reason
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    HoverHandler { id: hover; enabled: !root.possible }

    LogosToolTip {
        id: tip
        parent: root
        text: root.reason
        visible: hover.hovered && !root.possible
    }
}
