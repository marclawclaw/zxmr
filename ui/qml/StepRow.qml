import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// One step of a flow that runs in order (a deposit's payment, a vault's
// opening): its sentence, marked by where it stands, in words only where the
// person must act or it stopped. `stepState`: "done" (a tick), "now" (bold),
// "todo" (muted), "wait" (the person's turn: said in the warning colour) or
// "failed" (stopped: in the error colour). No Done / Now / Next badges.
RowLayout {
    id: row

    property string stepState: "todo"
    property string text: ""
    // What is said before the sentence when it is the person's turn or the step stopped.
    readonly property string flag: stepState === "wait" ? qsTr("Your turn") : stepState === "failed" ? qsTr("Stopped") : ""

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    LogosText {
        Layout.alignment: Qt.AlignTop
        Layout.preferredWidth: 16
        text: row.stepState === "done" ? "✓" : "·"
        color: row.stepState === "done" ? Theme.palette.success : Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
    }
    LogosText {
        objectName: "stepText"
        Layout.fillWidth: true
        text: row.flag !== "" ? row.flag + ": " + row.text : row.text
        color: row.stepState === "wait" ? Theme.palette.warning
             : row.stepState === "failed" ? Theme.palette.error
             : row.stepState === "todo" || row.stepState === "done" ? Theme.palette.textSecondary : Theme.palette.text
        font.pixelSize: Theme.typography.secondaryText
        font.weight: row.stepState === "now" ? Theme.typography.weightMedium : Theme.typography.weightRegular
        wrapMode: Text.Wrap
    }
}
