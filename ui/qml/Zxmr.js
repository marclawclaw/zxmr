.pragma library

// What the view needs from zxmr_module's JSON, with nothing of Qt in it so
// the tests can call it directly.
//
// Records come from `records()` (or `get(kind, id)`) as serde's JSON of
// zxmr_core's types, written for JavaScript: accounts and hashes are hex,
// Monero addresses their strings, u128 amounts (collateral, stake, supply,
// prices) decimal strings; enums are externally tagged (`"Active"`,
// `{ "AwaitingPayment": { "deadline": … } }`). u64 amounts (piconero) are
// numbers, exact as doubles up to 2^53 (about 9,007 XMR). Arithmetic on
// amounts here uses doubles, for display.

var PICONERO = 1e12
var DECIMALS = 12

// ── Module replies ──────────────────────────────────────────────────────

// A reply from logos.callModuleAsync: the bridge's JSON of what the module
// returned. zxmr_module returns a JSON string, `{ ok, result | error }`, so
// that string arrives JSON-encoded once more. The bridge's own failures are
// `{ error, module?, method?, message? }`; a C++ module's LogosResult is
// `{ success, value, error }`.
function unwrap(payload) {
    var v = payload
    try {
        if (typeof v === "string") v = JSON.parse(v)
        if (typeof v === "string") v = JSON.parse(v)
    } catch (e) {
        return { error: "unreadable reply: " + String(payload).slice(0, 200), result: null }
    }
    if (v === null || typeof v !== "object") return { error: null, result: v }
    if (v.ok === true) return { error: null, result: v.result === undefined ? null : v.result }
    if (v.ok === false) return { error: errorText(v.error), result: null }
    if (v.success === true) return { error: null, result: v.value === undefined ? null : v.value }
    if (v.success === false) return { error: errorText(v.error), result: null }
    if (v.error !== undefined) {
        var e = errorText(v.error)
        if (v.message) e += ": " + v.message
        return { error: e, result: null }
    }
    return { error: null, result: v }
}

// Why a program cannot be read yet, from an error text: "not_deployed" (no
// program at the configured id), "not_initialized" (deployed, no root yet) or
// "wallet_closed" (no LEZ wallet open, so LEZ answers nothing); "" for any
// other error. These are states to set up, not failures. zxmr_module starts
// such an error with the code (`<code>: <text>`, `attestation_<code>` for the
// attestation program); older texts are matched too: monero_attestation_module's
// own ("attestation <id> is not initialized"), an older zxmr_module's, and
// lez_core's "Null wallet handle".
function setupCode(error) {
    if (typeof error !== "string" || error === "") return ""
    var m = /^(?:attestation_)?(not_deployed|not_initialized|wallet_closed)(?:: |$)/.exec(error)
    if (m) return m[1]
    if (/^attestation [0-9a-f]{64} is not initialized$/i.test(error)) return "not_initialized"
    if (/^the program is not initialized$/.test(error)) return "not_initialized"
    if (/null wallet handle/i.test(error)) return "wallet_closed"
    return ""
}

// A backend PROP's JSON ("" until set), or `fallback`.
function parseOr(json, fallback) {
    if (typeof json !== "string" || json === "") return fallback
    try { return JSON.parse(json) } catch (e) { return fallback }
}

// The pay-and-prove flow (zxmr_ui's payJson, then its proofsJson) as the deposit tracker shows
// it: a row per step, each "done", "now", "todo", "failed" or "wait" (on the
// person), and what the person can do next. `p` is the flow or null.
function payRows(p) {
    var steps = ["unlock", "prepare", "review", "txkey", "confirm", "prove"]
    var at = p ? steps.indexOf(p.step) : -1
    if (p && p.step === "done") at = steps.length
    var rows = []
    for (var i = 0; i < steps.length; ++i) {
        var st = i < at ? "done" : i > at ? "todo"
               : p.state === "waiting" ? "wait"
               : p.state === "working" ? "now"
               : p.state === "ok" ? "done" : "failed"
        rows.push({ step: steps[i], state: st })
    }
    return rows
}

// What the person may do with a flow that stopped: "pay" (again: nothing
// was sent), "check" (it may have gone out), "key" (paid; ask for the key
// again), "prove" (prove again), "manage" (open a wallet
// in the wallet app, then pay), or "" (nothing: it is running or done).
function payNext(p) {
    if (!p) return "pay"
    if (p.state === "working" || p.state === "waiting" || p.state === "ok") return ""
    if (p.state === "uncertain") return "check"
    if (p.state === "needs_wallet") return "manage"
    if (p.step === "txkey") return "key"
    if (p.step === "prove") return "prove"
    return "pay"
}

// monero.wallet.receive_address's answer `a` for a redemption on `network`
// (the bridge's: mainnet, stagenet, testnet or regtest; `addressNetwork`
// what its addresses use): `{ address, note, error }`, the address "" when
// it cannot be used.
function walletAddress(a, network, addressNetwork) {
    if (!a) return { address: "", note: "", error: false }
    if (a.state === "cancelled") return { address: "", note: "Declined in the Monero wallet app.", error: false }
    if (a.state !== "ok") return { address: "", note: "The Monero wallet app did not give an address (" + (a.error || "failed") + ").", error: true }
    if (a.network !== network)
        return { address: "", note: "That address is on " + a.network + "; this bridge is on " + network + ". Choose one in a " + network + " wallet.", error: true }
    var parsed = parseAddress(a.address || "", addressNetwork)
    if (parsed.error !== undefined) return { address: "", note: "The wallet's address cannot be used: " + parsed.error + ".", error: true }
    var where = a.wallet ? a.wallet + (a.addressIndex > 0 ? ", subaddress " + a.addressIndex : ", primary address") : ""
    return { address: a.address, note: "From " + where + (a.label ? " (\"" + a.label + "\")" : "") + ".", error: false }
}

function errorText(e) {
    if (e === undefined || e === null) return "failed"
    return typeof e === "string" ? e : JSON.stringify(e)
}

// An instruction as the JSON `submit` takes. `raw` names fields whose value
// is a decimal string to be written as a JSON number, digit for digit (a
// double would round piconero above 2^53); a field inside another is named by
// its path, `change.Unstake.amount`.
function instructionJson(ix, raw) {
    var marked = JSON.parse(JSON.stringify(ix))
    var names = raw || []
    var digits = []
    for (var i = 0; i < names.length; ++i) {
        var path = names[i].split("."), at = marked, from = ix
        for (var p = 0; p < path.length - 1; ++p) { at = at[path[p]]; from = from[path[p]] }
        var last = path[path.length - 1]
        digits.push(String(from[last]))
        at[last] = "@@raw" + i + "@@"
    }
    var s = JSON.stringify(marked)
    for (var j = 0; j < names.length; ++j) {
        if (!/^[0-9]+$/.test(digits[j])) throw new Error(names[j] + " is not a whole number")
        s = s.replace('"@@raw' + j + '@@"', digits[j])
    }
    return s
}

// `v` (JSON values) as JSON text with every object's keys in order and no
// spaces: what two askings of the same thing share, whatever order they built
// it in. The fixture's answers are found by it.
function canonicalJson(v) {
    if (v === null || typeof v !== "object") return JSON.stringify(v === undefined ? null : v)
    if (Array.isArray(v)) return "[" + v.map(canonicalJson).join(",") + "]"
    return "{" + Object.keys(v).sort().map(function (k) { return JSON.stringify(k) + ":" + canonicalJson(v[k]) }).join(",") + "}"
}

// ── Bytes, hex, accounts ────────────────────────────────────────────────

function hex(v) {
    if (v === undefined || v === null) return ""
    if (typeof v === "string") return v.replace(/^0x/, "").toLowerCase()
    var s = ""
    for (var i = 0; i < v.length; ++i) s += (v[i] < 16 ? "0" : "") + (v[i] & 255).toString(16)
    return s
}

function bytesOfHex(h) {
    h = hex(h)
    if (h.length % 2 !== 0 || /[^0-9a-f]/.test(h)) throw new Error("not hex")
    var out = []
    for (var i = 0; i < h.length; i += 2) out.push(parseInt(h.substr(i, 2), 16))
    return out
}

function bytesOfText(s) {
    var out = []
    for (var i = 0; i < s.length; ++i) {
        var c = s.charCodeAt(i)
        if (c < 0x80) out.push(c)
        else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63))
        else out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
    }
    return out
}

// `abcd…wxyz`, as the mocks write ids that are not LEZ's: a Monero transaction id or address. Hex is
// lower-cased; any other text (a Monero address) keeps its case. A LEZ account or program id is never cut
// here: zxmr_module says its address and its short form (`<field>Address`, `{ address, short, name }`).
function short(v, n) {
    var h = typeof v === "string" && !/^(0x)?[0-9a-fA-F]*$/.test(v) ? v : hex(v)
    var k = n || 4
    return h.length <= 2 * k + 1 ? h : h.slice(0, k) + "…" + h.slice(-k)
}

function sameAccount(a, b) {
    var x = hex(a), y = hex(b)
    return x !== "" && x === y
}

// ── Enums ───────────────────────────────────────────────────────────────

// The variant of an externally tagged enum: `"Active"` or `{ "Liquidated": … }`.
function tag(v) {
    if (v === undefined || v === null) return ""
    if (typeof v === "string") return v
    var keys = Object.keys(v)
    return keys.length ? keys[0] : ""
}

function body(v) {
    if (v === undefined || v === null || typeof v === "string") return ({})
    var t = tag(v)
    return t !== "" && v[t] !== null && typeof v[t] === "object" ? v[t] : ({})
}

// ── Amounts ─────────────────────────────────────────────────────────────

function num(v) {
    if (v === undefined || v === null || v === "") return 0
    return typeof v === "number" ? v : Number(v)
}

function group(intDigits) {
    return intDigits.replace(/\B(?=(\d{3})+(?!\d))/g, ",")
}

// Piconero as XMR, exact (a decimal string or a safe integer), with every
// digit: what a payer must send.
function xmrExact(p) {
    var s = typeof p === "string" ? p.replace(/^0+(?=\d)/, "") : Math.round(num(p)).toString()
    if (!/^[0-9]+$/.test(s)) return "?"
    while (s.length <= DECIMALS) s = "0" + s
    return group(s.slice(0, s.length - DECIMALS)) + "." + s.slice(s.length - DECIMALS)
}

// Piconero as XMR for reading: at most `digits` decimals, trailing zeros cut.
function xmr(p, digits) {
    var d = digits === undefined ? 4 : digits
    var x = num(p) / PICONERO
    var s = x.toFixed(d)
    if (s.indexOf(".") >= 0) s = s.replace(/0+$/, "").replace(/\.$/, "")
    var parts = s.split(".")
    return group(parts[0]) + (parts.length > 1 ? "." + parts[1] : "")
}

// A typed number without the commas that group its thousands: "1,000.5" is
// "1000.5". null if a comma stands anywhere else: "1,5" is somebody's one and a
// half, and must not be read as 15. zxmr_module's fmt::ungroup says the same.
function ungroup(text) {
    var t = String(text === undefined || text === null ? "" : text).trim()
    if (t.indexOf(",") < 0) return t
    return /^[1-9][0-9]{0,2}(,[0-9]{3})+(\.[0-9]*)?$/.test(t) ? t.replace(/,/g, "") : null
}

// Why a typed number is refused for its comma; "" if that is not why.
function decimalComma(text) {
    return ungroup(text) === null ? "Write the decimals after a point, as in 1.5: a comma only groups thousands, as in 1,000." : ""
}

// "2.5" → "2500000000000" (piconero, a decimal string); null if it isn't
// an amount of XMR.
function parseXmr(text) {
    var t = ungroup(text)
    var m = /^([0-9]*)(?:\.([0-9]*))?$/.exec(t)
    if (!m || (m[1] === "" && (m[2] === undefined || m[2] === ""))) return null
    var frac = m[2] || ""
    if (frac.length > DECIMALS) return null
    while (frac.length < DECIMALS) frac += "0"
    var s = ((m[1] || "") + frac).replace(/^0+(?=\d)/, "")
    // u64
    if (s.length > 20 || (s.length === 20 && s > "18446744073709551615")) return null
    return s
}

function bps(b) {
    var x = num(b) / 100
    return (Math.round(x * 100) / 100).toString() + "%"
}

function ratioText(r) {
    if (r === null || r === undefined || !isFinite(r)) return "—"
    return Math.round(r * 100) + "%"
}

// LEZ's native token as collateral: the native token program's id (all
// zeros), which zxmr_module also marks `asset: { kind: "native" }`. Its
// symbol and decimals are the chain's own, as LEZ's wallet shows them:
// 1 LGO is 10^9 of the balance's units.
var NATIVE_TOKEN = "0000000000000000000000000000000000000000000000000000000000000000"
var NATIVE = { symbol: "LGO", decimals: 9, native: true }

function isNative(token) {
    return hex(token) === NATIVE_TOKEN
}

// A collateral spec's asset, as zxmr_module writes it (`{ kind: "native" }`
// or `{ kind: "token", definition }`), or read from its token.
function assetOf(spec) {
    if (!spec) return null
    if (spec.asset && spec.asset.kind) return spec.asset
    return isNative(spec.token) ? { kind: "native" } : { kind: "token", definition: hex(spec.token) }
}

// What the view knows of a collateral token, `{ symbol, decimals }`: the
// native token's, or `metas[token]` (the fixture's; no call names a token's
// symbol or decimals yet: README, "Gaps").
function tokenMeta(token, metas) {
    if (isNative(token)) return NATIVE
    return metas ? metas[hex(token)] || null : null
}

// ── Reading amounts: the app's one formatter ────────────────────────────
//
// Every amount a person reads goes through one of these, so it always has
// its symbol, its digits are the same everywhere, and groups of three are
// cut by commas ("20,000", never "20000"):
//   amount(v, meta)  a token's amount in raw units, as "5,000 USDL" (`meta`,
//                    { symbol, decimals }, from tokenMeta / client.tokenOf);
//   xmrAmount(p)     piconero as "1.25 XMR";
//   count(n)         a plain whole number: heights, counts, "3,412,090".
// `units`, `xmr` and `group` below are what they are built from.

// A whole number with its groups of three: 3412090 → "3,412,090".
function count(n) {
    if (n === undefined || n === null || n === "") return ""
    var s = typeof n === "string" ? n.trim().replace(/,/g, "") : String(Math.round(num(n)))
    return /^-?[0-9]+$/.test(s) ? (s[0] === "-" ? "-" + group(s.slice(1)) : group(s)) : String(n)
}

// A decimal string with its trailing zeros cut, down to two decimals:
// "0.500000" is "0.50", "0.000040" is "0.00004".
function keepTwo(s) {
    var m = /^(-?[0-9]+)\.([0-9]*?)0*$/.exec(s)
    if (!m) return s
    var frac = m[2]
    while (frac.length < 2 && s.split(".")[1].length >= 2) frac += "0"
    return frac === "" ? m[1] : m[1] + "." + frac
}

// Collateral (raw units of `token`) for reading, with its symbol. `meta` is
// what the view knows of the token, `{ symbol, decimals }` (tokenMeta), or
// nothing. Decimals as a person wants them: none from 1,000 up, two from 1
// (2.50, 0.00), every digit up to six below 1 (0.00004); a token the view
// knows no symbol for says "units".
function units(v, meta) {
    var n = num(v)
    var sym = meta && meta.symbol ? " " + meta.symbol : ""
    if (meta && meta.decimals !== undefined && meta.decimals > 0) {
        var x = n / Math.pow(10, meta.decimals)
        var ax = Math.abs(x)
        var text = ax >= 1000 ? x.toFixed(0) : ax >= 1 || ax === 0 ? x.toFixed(Math.min(2, meta.decimals))
                 : keepTwo(x.toFixed(Math.min(meta.decimals, 6)))
        var parts = text.split(".")
        return group(parts[0]) + (parts.length > 1 ? "." + parts[1] : "") + sym
    }
    var str = typeof v === "string" ? v : (n >= 1e21 ? n.toExponential(3) : Math.round(n).toString())
    return (/^[0-9]+$/.test(str) ? group(str) : str) + (sym || (meta && meta.decimals !== undefined ? "" : " units"))
}

// The one amount formatter: an amount of a token, as "5,000 USDL".
function amount(v, meta) {
    return units(v, meta)
}

// Piconero as "1.25 XMR": at most 4 decimals (xmr), the symbol always.
function xmrAmount(p, digits) {
    return xmr(p, digits) + " XMR"
}

// A collateral's name: the native token's symbol, marked native; a token's
// symbol, or its short address (`address`: the `{ address, short }` the module gave beside the id).
function tokenLabel(token, metas, address) {
    if (isNative(token)) return NATIVE.symbol + " (native)"
    var m = metas ? metas[hex(token)] : null
    return m && m.symbol ? m.symbol : address && address.short ? "token " + address.short : "token"
}

// ── Price feeds ─────────────────────────────────────────────────────────

// How zxmr_module's calls name a token: `native` for LEZ's native token (nobody
// types 64 zeros), else its definition account (hex, as the module keeps it).
function tokenArg(token) {
    return isNative(token) ? "native" : hex(token)
}

// A token as an id (64 hex digits): "native" and the all-zero id are LEZ's native token.
function tokenId(token) {
    var t = hex(token).trim()
    return t === "native" || t === "lgo" ? NATIVE_TOKEN : t
}

// An account or a token id as the module keeps it: 64 hexadecimal digits. (What a person types is an address, base58;
// the module reads it, `address_of`, and says the hex.)
function isAccountId(v) {
    return /^[0-9a-f]{64}$/.test(hex(v))
}

// What a token choice amounts to, as TokenField and the market wizard read it: the
// choice (`kind` 0: LEZ's native token, 1: a token of the token program), the
// address typed for the latter, and what `token_info` answered for it (`info`, or
// `infoError`). `{ id (64 hex digits, "" while there is none), fresh (the answer
// is for this address), loaded (the token is known to exist), problem (why it
// cannot be used yet, "" if it can), meta ({ symbol, decimals } as far as known,
// or null), symbol, display }`. `address` is the id as hex (TokenField makes it from what is typed); `shortAddress`
// is the module's `{ address, short }` for it, as far as it has said.
function tokenState(kind, address, info, infoError, shortAddress) {
    var native = Number(kind) === 0
    var addr = String(address === undefined || address === null ? "" : address).trim()
    var id = native ? NATIVE_TOKEN : (isAccountId(addr) ? hex(addr) : "")
    var fresh = !!info && id !== "" && hex(info.id || "") === id
    var loaded = native || (fresh && info.exists === true)
    var problem = ""
    if (!native) {
        if (addr === "") problem = "Enter the token's definition account."
        else if (!isAccountId(addr)) problem = "A token is its definition account: an address of about 44 letters and digits."
        else if (infoError) problem = String(infoError)
        else if (fresh && info.exists !== true) problem = info.error ? String(info.error) : "That account is not a token definition."
    }
    var meta = native ? NATIVE
        : loaded ? { symbol: info.name || "", decimals: info.decimals === null || info.decimals === undefined ? undefined : Number(info.decimals) } : null
    var symbol = native ? NATIVE.symbol : (loaded && info.name ? String(info.name) : "")
    var display = native ? tokenLabel(NATIVE_TOKEN, ({})) : (symbol !== "" ? symbol : (id !== "" ? tokenLabel(id, ({}), shortAddress) : ""))
    return { id: id, fresh: fresh, loaded: loaded, problem: problem, meta: meta, symbol: symbol, display: display }
}

// The feeds `oracle_status` lists (`oracle` is its answer, or null).
function feedsOf(oracle) {
    return oracle && oracle.feeds ? oracle.feeds : []
}

// The feed at `account` (and, when given, of `program`), or null.
function feedAt(oracle, account, program) {
    var feeds = feedsOf(oracle), a = hex(account)
    for (var i = 0; i < feeds.length; ++i)
        if (hex(feeds[i].account) === a && (program === undefined || program === null || hex(program) === "" || hex(feeds[i].program) === hex(program)))
            return feeds[i]
    return null
}

// The id of the token a feed prices XMR in: its quote asset's id, compared by id
// (a symbol is display only and is not unique).
function feedQuote(feed) {
    if (!feed) return ""
    if (feed.quote !== undefined && feed.quote !== null && hex(feed.quote) !== "") return hex(feed.quote)
    if (feed.asset && feed.asset.kind === "native") return NATIVE_TOKEN
    return feed.asset && feed.asset.definition ? hex(feed.asset.definition) : ""
}

// The feeds that price XMR in `token` (an id, "native" or an account), by id.
function feedsFor(oracle, token) {
    var id = tokenId(token)
    return feedsOf(oracle).filter(function (f) { return f.baseIsXmr !== false && feedQuote(f) === id })
}

// "XMR / LGO (native)", "XMR / USDL": a feed's pair for reading. `metas` are the
// view's symbols; a token with none shows its short id.
function feedPair(feed, metas) {
    return "XMR / " + tokenLabel(feedQuote(feed), metas, feedQuoteAddress(feed))
}

// The module's `{ address, short }` of the token a feed prices XMR in.
function feedQuoteAddress(feed) {
    if (!feed) return null
    return feed.quoteAddress || (feed.asset && feed.asset.definitionAddress) || null
}

// The pair and the feed's short address: "XMR / USDL · c8bc…5413".
function feedLabel(feed, metas) {
    return feedPair(feed, metas) + " · " + (feed.accountAddress ? feed.accountAddress.short : "")
}

// `markets` with each collateral's price read from its feed in `oracle` (the
// records no longer carry one): `{ collateral_per_xmr, updated_at }`, as the
// bridge's arithmetic here reads it, or none while the feed holds no price or is
// not listed. A copy: the records are not changed.
function withFeedPrices(markets, oracle) {
    return (markets || []).map(function (m) {
        if (!m.collaterals) return m
        var copy = Object.assign({}, m)
        copy.collaterals = m.collaterals.map(function (c) {
            var f = c.spec ? feedAt(oracle, c.spec.feed, c.spec.feed_program) : null
            var out = Object.assign({}, c)
            if (f && f.price !== null && f.price !== undefined && f.timestamp !== null && f.timestamp !== undefined)
                out.price = { collateral_per_xmr: String(f.price), updated_at: f.timestamp }
            else if (c.price !== undefined && !f) out.price = c.price
            else delete out.price
            return out
        })
        return copy
    })
}

// ── Time ────────────────────────────────────────────────────────────────

// A span in milliseconds (the program's clock counts 1000 units a second).
function duration(ms) {
    var s = Math.max(0, Math.round(num(ms) / 1000))
    var d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60)
    if (d >= 2) return d + " days" + (h ? " " + h + " h" : "")
    if (d === 1) h += 24
    if (h > 0) return h + " h" + (m ? " " + m + " min" : "")
    if (m > 0) return m + " min"
    return s + " s"
}

// "in 3 h" / "3 h ago", from `now` (ms).
function relative(when, now) {
    var dt = num(when) - num(now)
    return dt >= 0 ? "in " + duration(dt) : duration(-dt) + " ago"
}

// When anyone may release an unpaid deposit (the program's cancel_deposit): the market's grace after the
// deadline, in which a payment already made can still be proven. The bond then goes to the operator.
function releasableAt(deadline, market) {
    return num(deadline) + num(market.params.payment_grace)
}

// A moment as a fixture words it, in UTC ("12 Jan 2027, 14:05 UTC"): fixtures only. The app's are the
// module's, in the time zone of Settings (ZxmrClient.momentText).
function fixtureMoment(ms) {
    var d = new Date(num(ms))
    var two = function (n) { return (n < 10 ? "0" : "") + n }
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    return d.getUTCDate() + " " + months[d.getUTCMonth()] + " " + d.getUTCFullYear()
        + ", " + two(d.getUTCHours()) + ":" + two(d.getUTCMinutes()) + " UTC"
}

// ── The bridge's arithmetic, as zxmr_core does it ───────────────────────

// A collateral's price, or null: `{ collateral_per_xmr, updated_at }`.
function priceOf(market, index) {
    var c = market && market.collaterals ? market.collaterals[index] : null
    return c && c.price ? c.price : null
}

// The value of `piconero` at `price` collateral units per XMR.
function value(piconero, price) {
    return price ? num(piconero) * num(price.collateral_per_xmr) / PICONERO : null
}

function vaultObligations(v) {
    return num(v.issued) + num(v.to_be_issued) + num(v.to_be_redeemed)
}

function vaultOwed(v) {
    return vaultObligations(v) - num(v.unpaid)
}

function vaultLiable(v) {
    return vaultOwed(v) + num(v.to_be_received)
}

function vaultCommitted(v) {
    return vaultObligations(v) + num(v.to_be_received)
}

// Collateral over what the vault is liable for, at the market's price.
function vaultRatio(v, market) {
    var price = priceOf(market, v.collateral_index)
    var owed = value(vaultLiable(v), price)
    if (owed === null) return null
    return owed > 0 ? num(v.collateral) / owed : Infinity
}

// Whether the curator approved `operator` in `market`: its approvals are a list of accounts.
function approved(market, operator) {
    var list = market && market.approvals ? market.approvals : []
    return list.indexOf(hex(operator)) >= 0
}

// A capacity in words, cut to four decimals and never rounded up: what it says can be deposited.
function capacityText(piconero) {
    return xmrAmount(Math.floor(num(piconero) / 1e8) * 1e8)
}

// How much more a vault can take, in piconero: under the market's cap per
// operator (an operator not approved takes nothing) and under what its
// collateral secures at the market's price. The market's stake and exposure
// cap bound it further; the program checks those.
function vaultCapacity(v, market) {
    var cap = market && approved(market, v.operator) ? num(market.params.max_per_operator) : 0
    var byCap = cap - vaultCommitted(v)
    var c = market && market.collaterals ? market.collaterals[v.collateral_index] : null
    var price = c ? c.price : null
    if (!price || !c) return Math.max(0, byCap)
    var secured = num(v.collateral) * PICONERO * 10000 / (num(c.spec.secure_ratio_bps) * num(price.collateral_per_xmr))
    return Math.max(0, Math.min(byCap, secured - vaultCommitted(v)))
}

function vaultOpen(v) {
    return tag(v.status) === "Active" && v.accepting_deposits === true && !v.exit
}

// ── Opening a vault ─────────────────────────────────────────────────────

// An amount of a token as its raw units, a decimal string: "1.25" with 9
// decimals is "1250000000". null if it is not an amount, has more decimals
// than the token, is nothing, or is more than a u128.
function parseUnits(text, decimals) {
    var t = ungroup(text)
    var m = /^([0-9]*)(?:\.([0-9]*))?$/.exec(t)
    if (!m || (m[1] === "" && (m[2] === undefined || m[2] === ""))) return null
    var frac = m[2] || ""
    if (frac.length > decimals) return null
    while (frac.length < decimals) frac += "0"
    var s = ((m[1] || "") + frac).replace(/^0+(?=\d)/, "")
    if (s === "0" || s.length > 39 || (s.length === 39 && s > "340282366920938463463374607431768211455")) return null
    return s
}

// A share typed as a percentage ("0.3", "5") in basis points (30, 500); null
// if it is not one, or has more than two decimals.
function percentToBps(text) {
    var m = /^([0-9]{1,3})(?:\.([0-9]{1,2}))?$/.exec(ungroup(text))
    if (!m) return null
    var bps = Number(m[1]) * 100 + (m[2] ? Number((m[2] + "0").slice(0, 2)) : 0)
    return bps <= 10000 ? bps : null
}

// Why a bond and an operator fee (basis points) are not valid terms in
// `market`, as the program's check_terms says it: the bond covers the
// operator's fee and the curator's, and is at most the market's limit. "" if
// they are.
function termsProblem(bondBps, feeBps, market) {
    if (bondBps === null || feeBps === null) return "Give the bond and the fee as percentages, with at most two decimals after a point, as in 0.25."
    var p = market.params
    if (bondBps > num(p.max_bond_bps)) return "The bond is at most " + bps(p.max_bond_bps) + " in this market."
    if (feeBps + num(p.curator_fee_bps) > num(p.max_bond_bps))
        return "The fee is at most " + bps(Math.max(0, num(p.max_bond_bps) - num(p.curator_fee_bps))) + ": with the curator's "
             + bps(p.curator_fee_bps) + " it comes out of the bond, which is at most " + bps(p.max_bond_bps) + " in this market."
    if (feeBps + num(p.curator_fee_bps) > bondBps)
        return "The bond must cover your fee and the curator's " + bps(p.curator_fee_bps) + ": at least " + bps(feeBps + num(p.curator_fee_bps)) + "."
    return ""
}

// ── An operator's vault: status, limits, fees, history ──────────────────

// A vault's state as the Dashboard names it, and a tone for its badge:
// { text, tone }. Flagged: under its liquidation ratio, waiting out the
// liquidation delay. Exiting: it left, or was removed, and winds down.
function vaultState(v) {
    var t = tag(v.status)
    if (t === "Liquidated") return { text: "Liquidated", tone: "bad" }
    if (t === "Closed") return { text: "Closed", tone: "info" }
    if (v.flagged_at !== undefined && v.flagged_at !== null) return { text: "Flagged", tone: "bad" }
    if (v.exit) return { text: v.exit.settling ? "Settling" : "Exiting", tone: "wait" }
    return { text: v.accepting_deposits ? "Active" : "Active, closed to deposits", tone: "ok" }
}

// The collateral (raw units) the vault must keep at its collateral's secure
// ratio for what it may owe (committed), at the market's price; null without a
// price. As the program's required_collateral, as a double.
function vaultRequired(v, market) {
    var price = priceOf(market, v.collateral_index)
    var c = market && market.collaterals ? market.collaterals[v.collateral_index] : null
    if (!price || !c) return null
    return Math.ceil(vaultCommitted(v) * num(c.spec.secure_ratio_bps) * num(price.collateral_per_xmr) / (PICONERO * 10000))
}

// The most collateral (raw units) the operator may withdraw: what the secure
// ratio does not need, and nothing while a spend report is open. null when
// the vault owes something and has no price to judge it by.
function maxWithdraw(v, market) {
    if (tag(v.status) !== "Active" || num(v.open_challenges) > 0) return 0
    if (vaultCommitted(v) === 0) return num(v.collateral)
    var need = vaultRequired(v, market)
    return need === null ? null : Math.max(0, num(v.collateral) - need)
}

// The operator fees (collateral units) the vault earned: the fee of each
// deposit it minted. The program pays each to the operator's account at the
// mint and keeps no total.
function feesEarned(v, deposits) {
    var total = 0
    for (var i = 0; i < deposits.length; ++i) {
        var d = deposits[i]
        if (num(d.vault) === num(v.id) && tag(d.status) === "Minted") total += num(body(d.status).fee)
    }
    return total
}

// What happened to the vault, newest first within each kind: { kind, id,
// text, tone } for each deposit that ended, redemption paid or defaulted, and
// handover, then its liquidation. The program stores no time for them.
// `units(amount)` says an amount of the vault's collateral, which fees are paid in.
function vaultHistory(v, deposits, redemptions, handovers, units) {
    var out = []
    var id = num(v.id)
    var t = tag(v.status)
    if (t === "Liquidated") out.push({ kind: "Liquidation", id: v.id, tone: "bad", text: "Liquidated: " + tag(body(v.status).reason) })
    var byId = function (a, b) { return num(b.id) - num(a.id) }
    deposits.filter(function (d) { return num(d.vault) === id }).sort(byId).forEach(function (d) {
        var s = tag(d.status), b = body(d.status)
        if (s === "Minted") out.push({ kind: "Deposit", id: d.id, tone: "ok", text: "Minted " + xmr(b.credit, 4) + " XMR; fee " + units(b.fee) })
        else if (s === "Defaulted") out.push({ kind: "Deposit", id: d.id, tone: "bad", text: "Missed the key image deadline: the depositor was paid collateral" })
        else if (s === "Cancelled") out.push({ kind: "Deposit", id: d.id, tone: "info", text: "Expired unpaid" })
    })
    redemptions.filter(function (r) { return num(r.vault) === id }).sort(byId).forEach(function (r) {
        var s = tag(r.status)
        if (s === "Paid") out.push({ kind: "Redemption", id: r.id, tone: "ok", text: "Paid " + xmr(r.amount, 4) + " XMR" })
        else if (s === "Defaulted") out.push({ kind: "Redemption", id: r.id, tone: "bad", text: "Not paid in time: the redeemer was paid collateral" })
        else if (s === "LateSettled") out.push({ kind: "Redemption", id: r.id, tone: "bad", text: "Not paid in time: the redeemer was paid collateral, and the late payment is accounted for" })
    })
    handovers.filter(function (h) { return num(h.from) === id || (body(h.status).to !== undefined && num(body(h.status).to) === id) })
             .sort(byId).forEach(function (h) {
        var s = tag(h.status)
        if (["Done", "Cancelled", "Slashed"].indexOf(s) >= 0)
            out.push({ kind: "Handover", id: h.id, tone: s === "Done" ? "ok" : "info", text: s + ": " + xmr(h.amount, 4) + " XMR" })
    })
    return out
}

// What a deposit of `piconero` into `v` locks and charges, in its
// collateral's units: as RequestDeposit computes it.
function depositQuote(piconero, v, market) {
    var price = priceOf(market, v.collateral_index)
    var worth = value(piconero, price)
    if (worth === null) return null
    return {
        worth: worth,
        bond: Math.ceil(worth * num(v.terms.bond_bps) / 10000),
        fee: Math.floor(worth * num(v.terms.operator_fee_bps) / 10000),
        curatorFee: Math.floor(worth * num(market.params.curator_fee_bps) / 10000)
    }
}

// The zXMR that exists, over `vaults`. The record's own `supply` also counts deposits that nobody has paid yet,
// as the stake and the exposure cap must.
function mintedSupply(vaults) {
    return vaults.reduce(function (sum, v) { return sum + num(v.issued) }, 0)
}

// Collateral and stake over supply, each at its own price; null without one.
function marketBacking(market, vaults) {
    var supply = num(market.supply)
    var total = 0
    for (var i = 0; i < vaults.length; ++i) {
        var v = vaults[i]
        if (tag(v.status) !== "Active") continue
        var p = priceOf(market, v.collateral_index)
        if (!p) return null
        total += num(v.collateral) * PICONERO / num(p.collateral_per_xmr)
    }
    var sp = priceOf(market, market.stake_index)
    if (!sp) return null
    total += num(market.stake) * PICONERO / num(sp.collateral_per_xmr)
    return supply > 0 ? total / supply : Infinity
}

// ── Keccak-256 (Monero's cn_fast_hash: the original Keccak padding) ─────

var RC = [
    [0x00000001, 0x00000000], [0x00008082, 0x00000000], [0x0000808a, 0x80000000], [0x80008000, 0x80000000],
    [0x0000808b, 0x00000000], [0x80000001, 0x00000000], [0x80008081, 0x80000000], [0x00008009, 0x80000000],
    [0x0000008a, 0x00000000], [0x00000088, 0x00000000], [0x80008009, 0x00000000], [0x8000000a, 0x00000000],
    [0x8000808b, 0x00000000], [0x0000008b, 0x80000000], [0x00008089, 0x80000000], [0x00008003, 0x80000000],
    [0x00008002, 0x80000000], [0x00000080, 0x80000000], [0x0000800a, 0x00000000], [0x8000000a, 0x80000000],
    [0x80008081, 0x80000000], [0x00008080, 0x80000000], [0x80000001, 0x00000000], [0x80008008, 0x80000000]
]
// Rotation of lane x + 5y.
var ROT = [0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14]

function rotl(lo, hi, n) {
    if (n === 0) return [lo, hi]
    if (n >= 32) { var t = lo; lo = hi; hi = t; n -= 32 }
    if (n === 0) return [lo, hi]
    return [((lo << n) | (hi >>> (32 - n))) >>> 0, ((hi << n) | (lo >>> (32 - n))) >>> 0]
}

function keccakF(s) {
    var c = new Array(10), b = new Array(50)
    for (var round = 0; round < 24; ++round) {
        var x, y, i
        for (x = 0; x < 5; ++x) {
            c[2 * x] = s[2 * x] ^ s[2 * x + 10] ^ s[2 * x + 20] ^ s[2 * x + 30] ^ s[2 * x + 40]
            c[2 * x + 1] = s[2 * x + 1] ^ s[2 * x + 11] ^ s[2 * x + 21] ^ s[2 * x + 31] ^ s[2 * x + 41]
        }
        for (x = 0; x < 5; ++x) {
            var n1 = (x + 1) % 5, p1 = (x + 4) % 5
            var r = rotl(c[2 * n1] >>> 0, c[2 * n1 + 1] >>> 0, 1)
            var dlo = c[2 * p1] ^ r[0], dhi = c[2 * p1 + 1] ^ r[1]
            for (y = 0; y < 5; ++y) {
                s[2 * (x + 5 * y)] ^= dlo
                s[2 * (x + 5 * y) + 1] ^= dhi
            }
        }
        for (x = 0; x < 5; ++x) {
            for (y = 0; y < 5; ++y) {
                i = x + 5 * y
                var rr = rotl(s[2 * i] >>> 0, s[2 * i + 1] >>> 0, ROT[i])
                var j = y + 5 * ((2 * x + 3 * y) % 5)
                b[2 * j] = rr[0]
                b[2 * j + 1] = rr[1]
            }
        }
        for (y = 0; y < 5; ++y) {
            for (x = 0; x < 5; ++x) {
                i = x + 5 * y
                var i1 = (x + 1) % 5 + 5 * y, i2 = (x + 2) % 5 + 5 * y
                s[2 * i] = b[2 * i] ^ (~b[2 * i1] & b[2 * i2])
                s[2 * i + 1] = b[2 * i + 1] ^ (~b[2 * i1 + 1] & b[2 * i2 + 1])
            }
        }
        s[0] ^= RC[round][0]
        s[1] ^= RC[round][1]
    }
}

function keccak256(bytes) {
    var rate = 136
    var msg = bytes.slice()
    msg.push(0x01)
    while (msg.length % rate !== 0) msg.push(0)
    msg[msg.length - 1] |= 0x80
    var s = new Array(50)
    for (var k = 0; k < 50; ++k) s[k] = 0
    for (var off = 0; off < msg.length; off += rate) {
        for (var w = 0; w < rate / 4; ++w) {
            var o = off + 4 * w
            s[w] ^= msg[o] | (msg[o + 1] << 8) | (msg[o + 2] << 16) | (msg[o + 3] << 24)
        }
        keccakF(s)
    }
    var out = []
    for (var q = 0; q < 8; ++q) {
        var word = s[q] >>> 0
        out.push(word & 255, (word >>> 8) & 255, (word >>> 16) & 255, (word >>> 24) & 255)
    }
    return out
}

// ── Monero addresses ────────────────────────────────────────────────────

var B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
var BLOCK_CHARS = [0, 2, 3, 5, 6, 7, 9, 10, 11]

// Network bytes: standard address, subaddress. Regtest uses mainnet's.
var PREFIXES = {
    mainnet: [18, 42],
    testnet: [53, 63],
    stagenet: [24, 36]
}

function networkKey(n) {
    var k = String(n || "").toLowerCase()
    return k === "regtest" ? "mainnet" : k
}

// Whether two Monero networks are not the same one. A market's attestation
// names its network as Mainnet, Stagenet or Testnet: it has no regtest (a
// regtest chain is read as Mainnet), so an app set to regtest and a market
// that says Mainnet agree; showing the market's word beside the app's
// "regtest" looked like a disagreement. The app shows its network once, in
// the sidebar, and only says so where a market is really on another one.
function networksDiffer(a, b) {
    return networkKey(a) !== networkKey(b)
}

function encodeBlock(block) {
    var digits = block.slice() // big-endian, divided down by 58
    var out = ""
    var size = BLOCK_CHARS[block.length]
    for (var k = 0; k < size; ++k) {
        var rem = 0
        for (var i = 0; i < digits.length; ++i) {
            var cur = rem * 256 + digits[i]
            digits[i] = Math.floor(cur / 58)
            rem = cur % 58
        }
        out = B58[rem] + out
    }
    return out
}

function decodeBlock(chars, size) {
    var bytes = []
    for (var k = 0; k < size; ++k) bytes.push(0)
    for (var i = 0; i < chars.length; ++i) {
        var d = B58.indexOf(chars[i])
        if (d < 0) throw new Error("not base58")
        var carry = d
        for (var j = size - 1; j >= 0; --j) {
            var cur = bytes[j] * 58 + carry
            bytes[j] = cur & 255
            carry = Math.floor(cur / 256)
        }
        if (carry !== 0) throw new Error("base58 block overflows")
    }
    return bytes
}

function base58(bytes) {
    var out = ""
    for (var i = 0; i < bytes.length; i += 8) out += encodeBlock(bytes.slice(i, Math.min(i + 8, bytes.length)))
    return out
}

function unbase58(s) {
    var out = []
    for (var i = 0; i < s.length; i += 11) {
        var chunk = s.slice(i, i + 11)
        var size = BLOCK_CHARS.indexOf(chunk.length)
        if (size < 0) throw new Error("bad length")
        var block = decodeBlock(chunk, size)
        // A block must be the canonical encoding of its bytes.
        if (encodeBlock(block) !== chunk) throw new Error("not canonical")
        out = out.concat(block)
    }
    return out
}

// monero_lightclient's Address, `{ spend, view, subaddress }`, as the string a
// wallet pays to, on `network` (`Mainnet`, `stagenet`, …). zxmr_module
// already writes addresses as strings: those pass through.
function addressString(addr, network) {
    if (typeof addr === "string") return addr
    var p = PREFIXES[networkKey(network)]
    if (!p || !addr || !addr.spend || !addr.view) return ""
    var data = [addr.subaddress ? p[1] : p[0]].concat(bytesOfHex(hex(addr.spend)), bytesOfHex(hex(addr.view)))
    return base58(data.concat(keccak256(data).slice(0, 4)))
}

// A standard address or subaddress on `network` as monero_lightclient's Address,
// or `{ error }`: the view checks what a redeemer types before sending it. Integrated addresses are
// refused, as the bridge refuses them.
function parseAddress(s, network) {
    var p = PREFIXES[networkKey(network)]
    if (!p) return { error: "unknown network " + network }
    var t = String(s || "").trim()
    if (t.length !== 95) return { error: t.length === 106 ? "integrated addresses are not supported" : "not a Monero address" }
    var bytes
    try { bytes = unbase58(t) } catch (e) { return { error: "not a Monero address" } }
    if (bytes.length !== 69) return { error: "not a Monero address" }
    var data = bytes.slice(0, 65)
    var sum = keccak256(data).slice(0, 4)
    for (var i = 0; i < 4; ++i) if (sum[i] !== bytes[65 + i]) return { error: "the address's checksum is wrong" }
    var sub
    if (bytes[0] === p[0]) sub = false
    else if (bytes[0] === p[1]) sub = true
    else return { error: "not a " + networkKey(network) + " address" }
    return { spend: bytes.slice(1, 33), view: bytes.slice(33, 65), subaddress: sub }
}

// ── Records the view shows ──────────────────────────────────────────────

// A payment that wallet2 refused for want of XMR, in words; "" for any other refusal. What it has just received,
// the change of its own payments included, is locked for 10 blocks and not in what is "available".
function shortOfXmr(err, amount, wallet) {
    var m = /not enough money to transfer, (overall balance|available) only ([0-9.]+)/.exec(String(err || ""))
    if (!m) return ""
    var held = trimZeros(m[2]) + " XMR"
    // Enough for the amount, not for the fee as well: waiting may bring nothing.
    if (/transaction amount/.test(err)) return wallet + " can spend " + held + " now, not enough for " + amount + " and the network fee. Send it a little more XMR"
    return m[1] === "available"
        ? wallet + " can spend " + held + " now, less than " + amount + " and the network fee. What it just received, its change included, waits for 10 Monero blocks (about 20 min)"
        : wallet + " holds " + held + ", less than " + amount + " and the network fee. Send it the missing XMR first"
}

// "0.398189200000" as "0.3981892": a wallet's own twelve decimals.
function trimZeros(text) {
    var t = String(text)
    return t.indexOf(".") < 0 ? t : t.replace(/0+$/, "").replace(/\.$/, "")
}

function outputsText(n) { return n === 1 ? "1 output" : count(n) + " outputs" }
function vaultsText(n) { return n === 1 ? "1 vault" : count(n) + " vaults" }

function vaultsOf(marketId, vaults) {
    return vaults.filter(function (v) { return num(v.market) === num(marketId) })
}

// Operator fee range and count of vaults open to deposits.
function operatorFees(vs) {
    var open = vs.filter(vaultOpen)
    if (open.length === 0) return { text: "—", count: 0 }
    var fees = open.map(function (v) { return num(v.terms.operator_fee_bps) })
    var lo = Math.min.apply(null, fees), hi = Math.max.apply(null, fees)
    return { text: lo === hi ? bps(lo) : bps(lo).replace("%", "") + "–" + bps(hi), count: open.length }
}

// A change on the timelock, in words. `market` and `metas` (the view's token
// metadata) are optional: with them a token is named and an amount has its
// symbol.
function changeText(change, names, market, metas) {
    var t = tag(change), b = body(change)
    var stake = market && market.collaterals ? market.collaterals[market.stake_index] : null
    var stakeMeta = stake ? tokenMeta(stake.spec.token, metas) : null
    switch (t) {
    case "ApproveOperator": return "Approve operator " + nameOf(b.operator, names, b.operatorAddress)
    case "SetParams": return "New market parameters: curator fee " + bps(b.curator_fee_bps) + ", bond at most " + bps(b.max_bond_bps)
    case "ListCollateral": return "List " + (metas ? tokenLabel(b.token, metas, b.tokenAddress) : "collateral token " + (b.tokenAddress ? b.tokenAddress.short : "")) + " as collateral, secure ratio " + bps(b.secure_ratio_bps)
    case "SetFeed": {
        var col = market && market.collaterals ? market.collaterals[b.index] : null
        return "New price feed " + (b.feedAddress ? b.feedAddress.short : "") + " for " + (col && metas ? tokenLabel(col.spec.token, metas, col.spec.tokenAddress) : "collateral " + b.index)
    }
    case "Unstake": return "Withdraw " + amount(b.amount, stakeMeta) + " of the curator's stake"
    default: return t
    }
}

// ── Accounts, as the LEZ App shows them ────────────────────────────────
//
// An account is its name and its base58 address shortened to its first 6 and last 4 characters ("7VDm7Y…oain"):
// the name is the label the person gave it in the LEZ App, else the LEZ App's own default, "Account 7VDm". The
// address and its short form are made by zxmr_module (`address.rs`), never here: every record has them beside the
// id (`curator` and `curatorAddress`), and what the client holds an id of alone it asks the module for
// (ZxmrClient `addressOf`). `info` is that `{ address, short, name }`, or null while it is not known. The hex of an
// account id is internal and never shown. `names` maps an account (hex) to its label.

// The account's name: its label, else the LEZ App's default, "Account 7VDm".
function accountName(account, names, info) {
    var label = names ? names[hex(account)] : ""
    if (label) return label
    return info && info.name ? info.name : "Account"
}

// An account with its name and address, as the LEZ App's list: "Relayer · 7VDm7Y…oain".
function nameOf(account, names, info) {
    var h = hex(account)
    if (h === "") return ""
    var name = accountName(h, names, info)
    return info && info.short ? name + " · " + info.short : name
}

// A program check (monero_attestation_module's program_check, zxmr_module's
// verification().program) as one line and a tone: ok or bad, or wait while
// it is not made yet.
function programCheckLine(c) {
    if (!c) return { text: "Not checked yet", tone: "wait" }
    if (!c.ok) return { text: "Not verified: " + (c.reason || c.code), tone: c.code === "unreadable" ? "wait" : "bad" }
    const build = c.expectedFrom === "override" ? "this network's own build" : "reviewed build"
    const fixed = c.immutable ? "immutable" : "mutable, accepted for a devnet"
    return { text: "Verified: " + build + ", " + fixed, tone: c.immutable && c.expectedFrom !== "override" ? "ok" : "wait" }
}

// A market's check (zxmr_module's verification().markets) as one line and a
// tone.
function marketCheckLine(m, attestationCheck) {
    if (!m) return { text: "Not checked yet", tone: "wait" }
    if (!m.ok) return { text: "Unverified: " + (m.reason || m.code), tone: "bad" }
    return programCheckLine(attestationCheck)
}

// monero_attestation_module answers "busy: …" while its duties worker holds
// what a call needs (v0.3.5): nothing was sent, and the call can be made
// again in a few seconds.
function busyText(err) {
    const e = String(err || "")
    return e.indexOf("busy:") === 0 ? "Your node is busy with its duties right now; nothing was sent. Try again in a few seconds." : e
}

// What a send came to, in the words every send uses for its transaction's state: the state
// first, then what it did. `plan` is a curate_plan's (`outcome`, and `outcomeWithId` where the
// instruction returned an id), `result` what the instruction returned, `job` the job's last
// status (`sent`: "Included in LEZ block 1234", from zxmr_module; a module that does not say
// gives "Included in a LEZ block"). "Included in LEZ block 1234: market 1 is open."
function sentNote(plan, result, job) {
    var sent = job && job.sent ? job.sent : "Included in a LEZ block"
    var id = result !== null && result !== undefined && result.id !== undefined ? result.id : null
    var outcome = id !== null && plan.outcomeWithId ? plan.outcomeWithId.replace("{id}", id) : (plan.outcome || "")
    return outcome !== "" ? sent + ": " + outcome + "." : sent + "."
}
