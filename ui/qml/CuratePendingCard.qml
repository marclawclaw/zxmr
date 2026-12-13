import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Curate.js" as C

// The market's changes on the timelock of some kinds: what each does, when it
// is due and when it expires. The curator's account may cancel one, and
// execute one that is due (anyone may; the node does when it is). `act(spec)`
// asks the page's dialog to confirm it.
Card {
    id: card

    visible: market !== null && (!hideWhenEmpty || items.length > 0)

    required property ZxmrClient client
    property var market: null
    // Why the account may not act here ("" if it may): the buttons are
    // greyed out with it.
    property string curatorReason: ""
    // The kinds of Change listed here.
    property var kinds: []
    property string emptyText: qsTr("None proposed.")
    // A card with nothing in it takes no room (a page lists what waits first).
    property bool hideWhenEmpty: false

    signal act(var spec)

    readonly property var env: ({ now: client.now, names: client.names, meta: client.tokenMeta })
    readonly property var items: market ? C.pending(market, client.now).filter(c => kinds.indexOf(c.kind) >= 0) : []

    LogosText {
        visible: card.items.length === 0
        text: card.emptyText
        color: Theme.palette.textTertiary
    }
    Repeater {
        model: card.items
        delegate: GridLayout {
            id: item
            required property var modelData
            objectName: "pending" + modelData.id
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
                    text: C.changeLine(card.market, item.modelData, card.env)
                }
                LogosText {
                    objectName: "pendingTiming"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    color: item.modelData.state === "due" ? Theme.palette.warning : Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    text: item.modelData.state === "waiting"
                          ? qsTr("Effective %1; expires %2 if nobody executes it.")
                                .arg(C.whenWithin(item.modelData.executableAt, card.client.now)).arg(C.whenText(item.modelData.expiresAt))
                        : item.modelData.state === "due"
                          ? qsTr("Due now: anyone may execute it until %1.").arg(C.whenText(item.modelData.expiresAt))
                          : qsTr("Expired %1: it can no longer be executed; cancelling clears it.")
                                .arg(Z.relative(item.modelData.expiresAt, card.client.now))
                }
            }
            ActionRow {
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: card.width < 560
                // Said once, by the page: the buttons are greyed out for it.
                reason: card.curatorReason
                showReason: false
                ActionButton {
                    objectName: "executeChange" + item.modelData.id
                    text: qsTr("Execute")
                    primary: item.modelData.state === "due"
                    reason: item.modelData.state === "waiting" ? qsTr("Not due yet: it can be executed from %1.").arg(C.whenWithin(item.modelData.executableAt, card.client.now))
                          : item.modelData.state === "expired" ? qsTr("It expired %1: it can no longer be executed.").arg(Z.relative(item.modelData.expiresAt, card.client.now)) : ""
                    onClicked: card.act({ title: qsTr("Execute this change"), fields: [],
                                          plan: (v, env) => C.planExecute(card.market, item.modelData.id, env) })
                }
                ActionButton {
                    objectName: "cancelChange" + item.modelData.id
                    text: qsTr("Cancel")
                    onClicked: card.act({ title: qsTr("Cancel this change"), fields: [],
                                          plan: (v, env) => C.planCancel(card.market, item.modelData.id, env) })
                }
            }
        }
    }
}
