import QtQuick

import Logos.Theme
import Logos.Controls

// What a confirmation says of its LEZ fees: zxmr_module's estimate at the
// current price (`spend_estimate`), read once each time the person is asked and
// never before. The line has its height from the start, so that the button
// under it does not move as the answer comes.
LogosText {
    id: root

    property ZxmrClient client: null
    // What is sent: `[{ spend, count }]`, the names being zxmr_module's (spending.rs).
    property var spend: []
    // The confirmation is open.
    property bool asked: false
    // For a line that says more than the fee: (amount, "" while it is not known) => text, or "" for
    // what the line says by itself.
    property var words: null
    property var answer: null
    property int turn: 0

    onAskedChanged: if (asked) estimate()

    function estimate() {
        const turn = ++root.turn
        root.answer = null
        if (!client || !spend || !spend.length) return
        client.call("spend_estimate", [JSON.stringify({ items: spend })], function (err, r) {
            if (turn !== root.turn) return
            root.answer = err || !r ? { text: qsTr("LEZ charges a fee for this. The current price could not be read.") } : r
        })
    }

    visible: !!spend && spend.length > 0
    text: (words && words(answer && answer.amount || "")) || (answer ? answer.text : qsTr("Estimating the LEZ fee…"))
    wrapMode: Text.Wrap
}
