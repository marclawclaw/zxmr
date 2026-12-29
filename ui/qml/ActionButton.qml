import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// A button for an action that is always listed, never hidden. `reason` is why
// it cannot be done now, and when it can: while it is not empty the button is
// greyed out and the reason is written under it (and in the tooltip, a long
// press on a touch screen). Empty, it is an ordinary button.
//
// The reason is shown by default. Where several buttons are greyed out for
// the same reason, say it once above them: put them in an ActionRow with
// `reason`, which sets `sharedReason` on each (greyed out, tooltip, no
// repeated line). `showReason: false` keeps only the tooltip, for a button
// whose reason is written next to it already (EditRow lists them all).
// `linkText` adds the link that fixes it ("Go to Stakes ›"); `linked` is its
// signal.
//
// One primary button per card (`primary`), the rest secondary: ActionRow.
ColumnLayout {
    id: root

    property string text: ""
    // Another text the button shows for a while ("Copied"), or its usual one while it
    // does: the button is never narrower than with it, so that nothing moves.
    property string holdText: ""
    property string reason: ""
    property string linkText: ""
    // Set by an ActionRow: the reason of the whole group.
    property string sharedReason: ""
    property bool compact: true
    property bool primary: false
    property int variant: primary ? LogosButton.Variant.Primary : LogosButton.Variant.Secondary
    property bool showReason: true
    // The widest the written reason gets before it wraps.
    property real reasonWidth: 360
    // Set by an ActionRow: the width of the row, which the reason never exceeds (a phone's card).
    property real holdWidth: Infinity
    readonly property string why: reason !== "" ? reason : sharedReason
    readonly property bool possible: why === ""
    readonly property alias reasonText: reasonLine
    readonly property alias button: button
    readonly property alias tip: tip

    signal clicked()
    signal linked()

    spacing: Theme.spacing.tiny

    TextMetrics { id: held; font: button.labelItem.font; text: root.holdText }
    LogosButton {
        id: button
        // LogosButton's own width, with holdText's as a floor.
        implicitWidth: Math.max(compact ? Theme.controls.button.compactMinWidth : Theme.controls.button.minWidth,
                                Math.max(implicitContentWidth, held.advanceWidth) + leftPadding + rightPadding)
        text: root.text
        compact: root.compact
        variant: root.variant
        enabled: root.possible
        Accessible.description: root.why
        onClicked: root.clicked()
    }

    Reason {
        id: reasonLine
        objectName: root.objectName + "Reason"
        Layout.fillWidth: true
        Layout.maximumWidth: Math.min(root.reasonWidth, root.holdWidth)
        visible: root.showReason && root.reason !== ""
        text: root.reason
        linkText: root.linkText
        onLinked: root.linked()
    }

    HoverHandler { id: hover; enabled: !root.possible }

    LogosToolTip {
        id: tip
        parent: root
        text: root.why
        visible: hover.hovered && !root.possible
    }
}
