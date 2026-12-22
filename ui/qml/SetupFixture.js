.pragma library
.import "Zxmr.js" as Z

// A fixture's answers to the backend's describeSetup (src/setup_logic.h), read once for the whole run from `url`
// (tests/fixtures/setup_states.json, whose answers backend/setup_logic_test checks against the logic itself) and
// found by the facts as canonical JSON. For tests and screenshots only: Basecamp never loads it.
var files = {}

function index(url) {
    if (files[url] === undefined) {
        var xhr = new XMLHttpRequest()
        xhr.open("GET", url, false)
        xhr.send()
        var doc = JSON.parse(xhr.responseText)
        var by = {}
        for (var i = 0; i < doc.states.length; ++i) by[Z.canonicalJson(doc.states[i].facts)] = doc.states[i].view
        files[url] = by
    }
    return files[url]
}

// The view for `facts` (an object), or undefined.
function answer(url, facts) {
    return index(url)[Z.canonicalJson(facts)]
}
