.pragma library
.import "Zxmr.js" as Z

// The answers of a fixture to Relay · Headers' calls (headers_view, headers_times,
// headers_push_text, headers_answers), read once for the whole run from `url` (tests/fixtures/headers_calls.json,
// written by module/rust-lib's headers_fixture test with the module's own code) and found by the
// call's arguments as canonical JSON. For tests and screenshots only: Basecamp never loads it.
var files = {}

function index(url) {
    if (files[url] === undefined) {
        var xhr = new XMLHttpRequest()
        xhr.open("GET", url, false)
        xhr.send()
        var doc = JSON.parse(xhr.responseText)
        var by = {}
        for (var method in doc) {
            if (!Array.isArray(doc[method])) continue
            by[method] = {}
            for (var i = 0; i < doc[method].length; ++i)
                by[method][Z.canonicalJson(doc[method][i].args)] = doc[method][i].answer
        }
        files[url] = by
    }
    return files[url]
}

// The answer to `method` asked with `key` (canonical JSON of the arguments), or undefined.
function answer(url, method, key) {
    var m = index(url)[method]
    return m === undefined ? undefined : m[key]
}
