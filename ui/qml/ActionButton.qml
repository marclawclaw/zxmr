import QtQuick

import Logos.Theme
import Logos.Controls

// A button for an action that is always listed. `reason` is why it cannot be
// done now, and when it can: while it is not empty the button is greyed out
// and hovering it (a long press on a touch screen) shows the reason; empty,
// it is an ordinary button.
Item {
    id: root

    property string text: ""
    property string reason: ""
    property bool compact: true
    property int variant: LogosButton.Variant.Secondary
    readonly property bool possible: reason === ""
    readonly property alias button: button
    readonly property alias tip: tip

    signal clicked()

    implicitWidth: button.implicitWidth
    implicitHeight: button.implicitHeight

    LogosButton {
        id: button
        anchors.fill: parent
        text: root.text
        compact: root.compact
        variant: root.variant
        enabled: root.possible
        Accessible.description: root.reason
        onClicked: root.clicked()
    }

    HoverHandler { id: hover; enabled: !root.possible }

    LogosToolTip {
        id: tip
        parent: root
        text: root.reason
        visible: hover.hovered && !root.possible
    }
}
