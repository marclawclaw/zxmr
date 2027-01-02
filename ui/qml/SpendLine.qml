import QtQuick

import Logos.Theme
import Logos.Controls

// What a confirmation says of its LEZ fees: zxmr_module's estimate at the
// current price (`spend_estimate`), read once as the person is asked, and again
// only if what is sent changes meanwhile. The line has its height from the
// start, so that the button under it does not move as the answer comes.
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
    // A private depositor pays for the proof of each of its own sends too.
    readonly property var own: ["request_deposit", "prove_deposit", "request_redemption", "claim_deposit_default", "claim_redemption_default", "redeem_liquidated"]
    readonly property var items: client && client.userPrivate ? spend.map(s => own.indexOf(s.spend) >= 0 ? Object.assign({ private: true }, s) : s) : spend
    readonly property string request: spend && spend.length > 0 ? JSON.stringify({ items: items }) : ""

    onAskedChanged: if (asked) estimate()
    onRequestChanged: if (asked) estimate()

    function estimate() {
        const turn = ++root.turn
        root.answer = null
        if (!client || request === "") return
        client.call("spend_estimate", [request], function (err, r) {
            if (turn !== root.turn) return
            root.answer = err || !r ? { text: qsTr("LEZ charges a fee for this. The current price could not be read.") } : r
        })
    }

    visible: request !== ""
    text: (words && words(answer && answer.amount || "")) || (answer ? answer.text : qsTr("Estimating the LEZ fee…"))
    wrapMode: Text.Wrap
}
