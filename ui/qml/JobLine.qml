import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// What zxmr_module's background jobs are doing, as one plain line: "Sending request deposit to LEZ:
// sending the transaction and waiting for its block (12 s)". A call that sends to LEZ or builds a
// proof runs as a job in the module (ZxmrClient.callJob); the words are the module's, this only
// lays them out, once, for every page. Nothing shows while no job runs.
LogosText {
    id: line

    property ZxmrClient client: null
    // Off where another line says the same (the forge card).
    property bool suppressed: false

    objectName: "jobLine"
    Layout.fillWidth: true
    visible: !suppressed && client !== null && text !== ""
    wrapMode: Text.Wrap
    color: Theme.palette.textSecondary
    text: client ? client.jobText : ""
}
