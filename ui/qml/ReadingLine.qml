import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// What the app is reading, as one plain line: "Reading the bridge program on LEZ…", "Reading
// markets (3 of 7)…", "LEZ wallet syncing: block 19820 of 19827", "Waiting for the attestation module
// to answer (12 s)"; after a failure, what was not read and why. The words are the backend's
// (src/read_logic.cpp, through ZxmrClient `readingText`): this only lays them out, in the one
// place every "Reading…" shares. Nothing shows while nothing is read.
LogosText {
    id: line

    property ZxmrClient client: null
    // Say what is being read. Off where only failures are wanted.
    property bool reading: true
    // Say what failed too. Off where the page already says it.
    property bool failures: true
    // Off where another line says it already.
    property bool suppressed: false

    readonly property string readState: client ? client.readingState : "idle"
    // A read that got no answer is said until it gets one, whatever else is read meanwhile.
    readonly property string failed: client === null || !failures ? ""
                                   : readState === "failed" ? client.readingText : client.readingUnanswered
    readonly property string now: client !== null && reading && readState === "reading" ? client.readingText : ""

    objectName: "readingLine"
    Layout.fillWidth: true
    visible: !suppressed && text !== ""
    wrapMode: Text.Wrap
    color: now === "" ? Theme.palette.error : Theme.palette.textSecondary
    text: now !== "" ? now : failed
}
