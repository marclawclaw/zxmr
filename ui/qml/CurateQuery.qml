import QtQuick

// One question to the curator's logic (zxmr_module's curate_view, curate_plan
// and curate_wizard), whose answer follows it: set `request` and `result`
// becomes the answer; while it is asked, `pending` is true and `result` stays
// what it was, so a page does not blink and a button that acts on it greys.
// A question is asked again when the records are read again or the context
// (the clock, names, tokens, the price feeds) changes. Several changes in one
// turn make one call, and only the last question's answer is kept.
//
// `request` is `{ method, args, env? }`: `args` are the call's arguments but
// its last (an object is sent as JSON text), `env` what is added to the
// client's `curateEnv`. null asks nothing and clears `result`.
QtObject {
    id: query

    required property ZxmrClient client
    property var request: null

    property var result: null
    property bool pending: false
    property string error: ""
    // Answers go to the question that asked them: a later one makes an earlier unwanted.
    property int asked: 0

    readonly property var context: client.curateEnv
    readonly property real read: client.refreshedAt
    readonly property Connections watch: Connections {
        target: query.client
        function onCurateEnvChanged() { query.again() }
        function onRefreshedAtChanged() { query.again() }
    }
    onRequestChanged: again()

    function again() {
        if (request === null || request === undefined) {
            asked++
            pending = false
            error = ""
            result = null
            return
        }
        pending = true
        Qt.callLater(ask)
    }

    function ask() {
        if (request === null || request === undefined) return
        const mine = ++asked
        const args = request.args.map(a => a !== null && typeof a === "object" ? JSON.stringify(a) : a)
        args.push(JSON.stringify(Object.assign({}, client.curateEnv, request.env || {})))
        client.call(request.method, args, function (err, r) {
            if (mine !== query.asked) return
            query.pending = false
            query.error = err || ""
            query.result = err ? null : r
        })
    }
}
