import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// What a relayer's stake covers, in plain words, where the stake is shown (Headers'
// push card, Stakes): one stake for any number of headers, what loses it, and when
// it can be taken back. `wait` is the unstaking wait, already in words ("1 day").
// The attestation is optimistic by design: a header stands unless someone proves
// it false, and the stake is what answers for that.
ColumnLayout {
    id: root

    property string wait: ""

    objectName: "stakeExplainer"
    Layout.fillWidth: true
    spacing: Theme.spacing.tiny

    component Line: LogosText {
        Layout.fillWidth: true
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    Line {
        objectName: "stakeCovers"
        text: qsTr("One stake covers every header you push, however many: each one that is still in its challenge window stands on the same stake.")
    }
    Line {
        objectName: "stakeLost"
        text: qsTr("If anyone proves one of them false, the whole stake is lost and the headers still waiting are rejected.")
    }
    Line {
        objectName: "stakeWithdraw"
        text: root.wait !== ""
            ? qsTr("You can withdraw the stake once none of your headers is waiting, after the unstaking wait (%1).").arg(root.wait)
            : qsTr("You can withdraw the stake once none of your headers is waiting, after the unstaking wait.")
    }
}
