import QtQuick

// What zxmr_module says of the text of an account or program id (its `address_of`): a LEZ address (base58, as
// the LEZ App shows it) or 64 hexadecimal digits, from an older config. Set `text` and the answer follows it:
// `ok`, `hex` (what the module's calls take), `address` and `shortAddress` (what is shown), `error` (a sentence). The
// answer is for the text asked: while it is on its way, `answered` is false and the rest are empty. Nothing
// here reads an address: the module does.
QtObject {
    id: query

    required property ZxmrClient client
    property string text: ""

    readonly property string typed: text.trim()
    // The module's answer for `typed`, or null while there is none (nothing typed, or not answered yet).
    property var answer: null
    readonly property bool answered: answer !== null && answer.text === typed
    readonly property bool ok: answered && answer.ok === true
    readonly property string hex: ok ? answer.hex : ""
    readonly property string address: ok ? answer.address : ""
    readonly property string shortAddress: ok ? answer.short : ""
    readonly property string defaultName: ok ? answer.name : ""
    readonly property string error: answered && !answer.ok ? answer.error : ""

    onTypedChanged: ask()
    Component.onCompleted: ask()

    function ask() {
        const t = typed
        if (t === "") { answer = null; return }
        // (not `answered`: the handler runs before the bindings that follow `typed` do)
        if (answer !== null && answer.text === t) return
        client.call("address_of", [t, "{}"], function (err, r) {
            if (!client.life.alive || err || !r || r.text !== query.typed) return
            query.answer = r
        })
    }
}
