import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// The buttons of a card, one pattern everywhere: compact, left-aligned, side
// by side and wrapping, the card's one primary action (`primary: true` on one
// of them, the first) and the rest secondary. Never full-width bars, never two
// primaries.
//
// `reason` is one reason that greys out every ActionButton / ConfirmButton in
// the row, written once above them instead of under each; a button's own
// `reason` still shows under it. `linkText` and `linked` give that line its
// link ("Go to Stakes ›").
//
//     ActionRow {
//         reason: staked ? "" : qsTr("Stake first: nothing can be withdrawn.")
//         linkText: qsTr("Go to Stakes ›")
//         onLinked: showStakes()
//         ActionButton { text: qsTr("Stake"); primary: true; onClicked: stake() }
//         ActionButton { text: qsTr("Unstake") }
//         ActionButton { text: qsTr("Withdraw"); reason: qsTr("Nothing is free to withdraw.") }
//     }
ColumnLayout {
    id: root

    property string reason: ""
    property string linkText: ""
    // False where the page says the reason once itself: the buttons are still
    // greyed out (and the tooltip says why), the sentence is not repeated here.
    property bool showReason: true
    default property alias buttons: flow.data
    readonly property alias reasonLine: why

    signal linked()

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    function apply() {
        for (let i = 0; i < flow.children.length; ++i) {
            const c = flow.children[i]
            if (c.sharedReason !== undefined) c.sharedReason = root.reason
            if (c.holdWidth !== undefined && flow.width > 0) c.holdWidth = flow.width
        }
    }
    onReasonChanged: apply()
    Component.onCompleted: apply()

    Reason {
        id: why
        objectName: root.objectName + "Reason"
        Layout.fillWidth: true
        visible: root.showReason && root.reason !== ""
        text: root.reason
        linkText: root.linkText
        onLinked: root.linked()
    }
    Flow {
        id: flow
        Layout.fillWidth: true
        spacing: Theme.spacing.small
        onChildrenChanged: root.apply()
        onWidthChanged: root.apply()
    }
}
