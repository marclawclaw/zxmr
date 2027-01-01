import QtQuick

// One question to the curator's logic (zxmr_module's curate_view, curate_plan
// and curate_wizard), whose answer follows it: set `request` and `result`
// becomes the answer; while it is asked, `pending` is true and `result` stays
// what it was, so a page does not blink and a button that acts on it greys.
// A question is asked again when the records are read again or the context
// (names, tokens, the price feeds) changes. Several changes in one
// turn make one call, and only the last question's answer is kept. An answer
// equal to the last one leaves `result` as it was.
//
// `request` is `{ method, args, env? }`: `args` are the call's arguments but
// its last (an object is sent as JSON text), `env` what is added to the
// client's `curateEnv`. null asks nothing and clears `result`.
QtObject {
    id: query

    required property ZxmrClient client
    property var request: null
    // Ask again as the client's clock moves, for a view whose words or actions depend on the time.
    // Quietly: `pending` stays false, and an answer that fails leaves the last one.
    property bool followsClock: false

    property var result: null
    property bool pending: false
    property string error: ""
    // Answers go to the question that asked them: a later one makes an earlier unwanted.
    property int asked: 0
    property bool waiting: false

    readonly property var context: client.curateEnv
    readonly property real read: client.refreshedAt
    readonly property Connections watch: Connections {
        target: query.client
        function onCurateEnvChanged() { query.again() }
        function onRefreshedAtChanged() { query.again() }
        function onNowChanged() { if (query.followsClock && !query.waiting) Qt.callLater(query.ask) }
    }
    onRequestChanged: again()

    function again() {
        if (request === null || request === undefined) {
            asked++
            error = ""
            result = null
            pending = false
            waiting = false
            return
        }
        pending = true
        Qt.callLater(ask)
    }

    function ask() {
        if (request === null || request === undefined) return
        const mine = ++asked, quiet = !pending
        waiting = true
        const args = request.args.map(a => a !== null && typeof a === "object" ? JSON.stringify(a) : a)
        args.push(JSON.stringify(Object.assign({ now: client.now }, client.curateEnv, request.env || {})))
        client.call(request.method, args, function (err, r) {
            if (mine !== query.asked) return
            query.waiting = false
            if (err && quiet) return
            // `pending` last: whoever sees it false sees the answer.
            query.error = err || ""
            // The same answer again changes nothing: what shows it is not made anew.
            const next = err ? null : r
            if (JSON.stringify(next) !== JSON.stringify(query.result)) query.result = next
            query.pending = false
        })
    }
}
