import QtQuick

// One question to the operator's logic (zxmr_module's operate_view), whose answer follows it: set
// `request` and `result` becomes the answer; while it is asked, `pending` is true and `result` stays
// what it was, so a page does not blink and a button that acts on it greys. A question is asked again
// when the records are read again or the context (names, tokens, the price feeds) changes.
// Several changes in one turn make one call, and only the last question's answer is kept. An answer
// equal to the last one leaves `result` as it was.
//
// `request` is `{ method, args }`: `args` are the call's arguments but its last (an object is sent as
// JSON text); the client's `curateEnv` is the context. null asks nothing and clears `result`.
// (The same shape as the curator's CurateQuery, kept apart so that the operator's pages do not need
// the curator's.)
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
    // Whether the last answer (or `error`) is to `request` as it is now: false while a changed one is asked, and
    // not for the same one asked again. A button that acts on what is typed waits for it.
    readonly property bool current: request !== null && request !== undefined && answeredFor === JSON.stringify(request)
    property string answeredFor: ""
    // Answers go to the question that asked them: a later one makes an earlier unwanted.
    property int asked: 0
    property bool waiting: false

    readonly property Connections watch: Connections {
        target: query.client
        function onCurateEnvChanged() { query.again() }
        function onRefreshedAtChanged() { query.again() }
        function onNowChanged() { if (query.followsClock && !query.waiting) Qt.callLater(query.ask) }
    }
    onRequestChanged: again()

    function again() {
        asked++
        if (request === null || request === undefined) {
            answeredFor = ""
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
        const mine = ++asked, quiet = !pending, question = JSON.stringify(request)
        waiting = true
        const args = request.args.map(a => a !== null && typeof a === "object" ? JSON.stringify(a) : a)
        args.push(JSON.stringify(Object.assign({ now: client.now }, client.curateEnv)))
        client.call(request.method, args, function (err, r) {
            if (mine !== query.asked) return
            query.waiting = false
            if (err && quiet) return
            // `pending` last: whoever sees it false sees the answer.
            query.error = err || ""
            const next = err ? null : r
            if (JSON.stringify(next) !== JSON.stringify(query.result)) query.result = next
            query.answeredFor = question
            query.pending = false
        })
    }
}
