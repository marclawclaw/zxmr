import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls


// The market's changes on the timelock of some kinds: what each does, when it
// is due. The curator's account may cancel one, and execute one that is due
// (anyone may; nothing executes it by itself, and it does not expire: it stays until it is
// executed or cancelled; a replacement of the parameters made before they changed is out of
// date, and only cancelling clears it). `act(spec)` asks the page's dialog to confirm it.
Card {
    id: card

    visible: market !== null && (!hideWhenEmpty || items.length > 0)

    required property ZxmrClient client
    property var market: null
    // The page's curate_view of the market: where its pending changes are.
    property var view: null
    // Why the account may not act here ("" if it may): the buttons are
    // greyed out with it.
    property string curatorReason: ""
    // The kinds of Change listed here.
    property var kinds: []
    property string emptyText: qsTr("None proposed.")
    // A card with nothing in it takes no room (a page lists what waits first).
    property bool hideWhenEmpty: false
    // Only the approvals the operators' rows do not show (a second for the same operator).
    property bool extrasOnly: false

    signal act(var spec)

    function planRequest(action, id) { return { method: "curate_plan", args: [action, market.id, { id: id }] } }

    // (each carries the page's reason: a delegate that is being replaced does not look it up)
    readonly property var items: view ? view.pending.filter(c => kinds.indexOf(c.kind) >= 0 && (!extrasOnly || c.extra === true)).map(c => Object.assign({ curatorReason: curatorReason }, c)) : []
    readonly property string itemIds: items.map(c => c.id).join(",")

    // More than one replacement of the parameters: only one can apply.
    LogosText {
        objectName: "paramsNote"
        visible: card.kinds.indexOf("SetParams") >= 0 && card.view !== null && !!card.view.paramsNote
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Theme.palette.warning
        text: card.view && card.view.paramsNote ? card.view.paramsNote : ""
    }
    LogosText {
        visible: card.items.length === 0
        text: card.emptyText
        color: Theme.palette.textTertiary
    }
    Repeater {
        // By id: new words for a change (the time left) leave its row as it is.
        model: card.itemIds === "" ? [] : card.itemIds.split(",")
        delegate: GridLayout {
            id: item
            required property string modelData
            readonly property var change: card.items.find(c => String(c.id) === modelData) || ({ state: "", line: "", timing: "", executeReason: "", curatorReason: "" })
            objectName: "pending" + modelData
            Layout.fillWidth: true
            columns: card.width < 560 ? 1 : 2
            columnSpacing: Theme.spacing.medium
            rowSpacing: Theme.spacing.small

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                LogosText {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: item.change.line
                }
                LogosText {
                    objectName: "pendingTiming"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    color: item.change.state === "due" ? Theme.palette.warning
                         : item.change.state === "stale" ? Theme.palette.error : Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    text: item.change.timing
                }
            }
            ActionRow {
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: card.width < 560
                // Said once, by the page: the buttons are greyed out for it.
                reason: item.change.curatorReason
                showReason: false
                ActionButton {
                    objectName: "executeChange" + item.change.id
                    text: qsTr("Execute")
                    primary: item.change.state === "due"
                    reason: item.change.executeReason
                    onClicked: card.act({ title: qsTr("Execute this change"), fields: [], request: v => card.planRequest("execute", item.change.id) })
                }
                ActionButton {
                    objectName: "cancelChange" + item.change.id
                    text: qsTr("Cancel")
                    onClicked: card.act({ title: qsTr("Cancel this change"), cancels: true, fields: [], request: v => card.planRequest("cancel", item.change.id) })
                }
            }
        }
    }
}
