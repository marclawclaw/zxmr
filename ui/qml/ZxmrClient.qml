import QtQuick

import "Zxmr.js" as Z

// Every call the view makes to zxmr_module goes through here, and what it
// read is kept here: the module's config, the bridge's globals, the
// configured attestation, every record the bridge holds and each market's
// zXMR token.
//
// The view calls the module straight from QML, with Basecamp's
// logos.callModuleAsync: zxmr_module already answers in JSON, so a C++
// backend would only pass the strings through. Basecamp marks QML's core
// access deprecated; when it goes, `call` is the one function to move into
// a backend (README, "How it calls zxmr_module").
//
// `fixture` replaces the module for tests and screenshots: its `calls` are
// the module's replies, its `extras` what no call gives yet (README, "Gaps").
// Nothing sets it in Basecamp.
QtObject {
    id: client

    property var fixture: null
    readonly property bool fixtureMode: fixture !== null && fixture !== undefined
    readonly property bool bridged: typeof logos !== "undefined" && logos !== null

    // What no zxmr_module call gives yet; empty outside fixtures.
    readonly property var extras: fixtureMode && fixture.extras ? fixture.extras : ({})
    readonly property var names: extras.names || ({})
    readonly property var tokenMeta: extras.tokens || ({})
    readonly property var symbols: extras.symbols || ({})

    property var config: ({})
    property var head: null
    property var attestation: null
    property string attestationError: ""
    property var markets: []
    property var vaults: []
    property var deposits: []
    property var redemptions: []
    property var handovers: []
    // Each market's zXMR token, by market id (`token(market, "")`).
    property var tokens: ({})
    property string tokensError: ""

    property bool loading: false
    property string error: ""
    property real refreshedAt: 0
    // The program's clock is milliseconds, as Date.now(). A fixture fixes it.
    property real now: fixtureMode && fixture.now ? fixture.now : Date.now()

    readonly property string account: Z.hex(config.account || "")
    readonly property bool configured: !!config.programId && !!config.account
    readonly property bool ready: configured && head !== null

    // Replies that come back after the view closed are dropped.
    readonly property var life: ({ alive: true })
    Component.onDestruction: life.alive = false

    signal submitted(string what, var result)
    // Each call as it goes out, for tests.
    signal calling(string method, var args)

    // ── Transport ───────────────────────────────────────────────────────

    // `done(error, result)`. `timeoutMs` 0 waits as long as the call takes:
    // a submission waits for its block, a proof for the wallet and the node.
    function call(method, args, done, timeoutMs) {
        calling(method, args)
        const life = client.life
        if (fixtureMode) {
            const r = fixtureReply(method, args)
            Qt.callLater(function () { if (life.alive) done(r[0], r[1]) })
            return
        }
        if (!bridged) {
            Qt.callLater(function () { done(qsTr("Not running in Basecamp: there is no logos bridge to call zxmr_module with."), null) })
            return
        }
        logos.callModuleAsync("zxmr_module", method, args, function (payload) {
            if (!life.alive) return
            const r = Z.unwrap(payload)
            done(r.error, r.result)
        }, timeoutMs === undefined ? 60000 : timeoutMs)
    }

    function fixtureReply(method, args) {
        const calls = fixture.calls || {}
        if (method === "get") {
            const found = ((calls.records || {})[args[0]] || []).filter(r => Z.num(r.id) === Z.num(args[1]))
            return [null, found.length ? found[0] : null]
        }
        if (method === "list") return [null, (calls.records || {})[args[0]] || []]
        if (method === "token") {
            const t = (calls.token || {})[String(args[0])]
            return t === undefined ? [qsTr("unknown market %1").arg(args[0]), null] : [null, t]
        }
        if (method === "configure") return [null, null]
        if (calls[method] !== undefined) {
            const v = calls[method]
            return v && v.error !== undefined && Object.keys(v).length === 1 ? [v.error, null] : [null, v]
        }
        return [qsTr("Fixture mode: zxmr_module.%1 is not called.").arg(method), null]
    }

    // ── Reads ───────────────────────────────────────────────────────────

    function refresh() {
        if (loading) return
        client.loading = true
        client.error = ""
        call("get_config", [], function (err, cfg) {
            if (err) { finish(err); return }
            client.config = cfg || {}
            if (!configured) { client.head = null; finish(""); return }
            call("state", [], function (err2, st) {
                if (err2) { finish(err2); return }
                client.head = st
                call("attestation", [], function (err3, att) {
                    client.attestation = err3 ? null : att
                    client.attestationError = err3 || ""
                    readRecords()
                })
            })
        })
    }

    function finish(err) {
        client.error = err || ""
        client.loading = false
        client.refreshedAt = Date.now()
        if (!fixtureMode) client.now = Date.now()
    }

    // Every record, by kind, in one call; then each market's token.
    function readRecords() {
        call("records", [], function (err, rs) {
            if (err) { finish(err); return }
            const r = rs || {}
            client.markets = r.market || []
            client.vaults = r.vault || []
            client.deposits = r.deposit || []
            client.redemptions = r.redemption || []
            client.handovers = r.handover || []
            readTokens()
        })
    }

    function readTokens() {
        const found = ({})
        const ids = markets.map(m => Z.num(m.id))
        let left = ids.length, failed = ""
        if (left === 0) { client.tokens = found; client.tokensError = ""; finish(""); return }
        for (const id of ids) {
            call("token", [id, ""], function (err, t) {
                if (err) failed = failed || err
                else found[String(id)] = t
                if (--left === 0) {
                    client.tokens = found
                    client.tokensError = failed
                    finish("")
                }
            })
        }
    }

    // ── Lookups ─────────────────────────────────────────────────────────

    function market(id) {
        for (let i = 0; i < markets.length; ++i) if (Z.num(markets[i].id) === Z.num(id)) return markets[i]
        return null
    }

    function vault(id) {
        for (let i = 0; i < vaults.length; ++i) if (Z.num(vaults[i].id) === Z.num(id)) return vaults[i]
        return null
    }

    function deposit(id) {
        for (let i = 0; i < deposits.length; ++i) if (Z.num(deposits[i].id) === Z.num(id)) return deposits[i]
        return null
    }

    function marketVaults(id) {
        return Z.vaultsOf(id, vaults)
    }

    function mine(records, field) {
        return records.filter(r => Z.sameAccount(r[field], account))
    }

    function nameOf(acct) {
        return Z.nameOf(acct, names)
    }

    function tokenOf(token) {
        return tokenMeta[Z.hex(token)] || null
    }

    // The collateral a vault or a market's stake is in, for reading.
    function collateral(market, index, amount) {
        const c = market && market.collaterals ? market.collaterals[index] : null
        return Z.units(amount, c ? tokenOf(c.spec.token) : null)
    }

    function collateralName(market, index) {
        const c = market && market.collaterals ? market.collaterals[index] : null
        return c ? Z.tokenLabel(c.spec.token, tokenMeta) : "?"
    }

    // A market's zXMR token: `{ definition, tokenProgram, holding,
    // holdingExists, balance, … }`, or null if it could not be read.
    function tokenOfMarket(marketId) {
        return tokens[String(Z.num(marketId))] || null
    }

    // Its symbol in a wallet: LEZ names the token `zXMR market N` and keeps
    // no symbol, so the fixture's, or `zXMR-N`.
    function symbolOf(marketId) {
        const s = symbols[String(marketId)]
        return s ? s : "zXMR-" + marketId
    }

    function networkOf(market) {
        return market && market.source ? market.source.network : (config.network || "")
    }

    // ── Writes ──────────────────────────────────────────────────────────

    function configure(cfg, done) {
        call("configure", [JSON.stringify(cfg)], function (err) {
            if (!err) refresh()
            done(err)
        })
    }

    // `ix` is an Instruction as JSON; `raw` names its fields that are
    // decimal strings for exact numbers (Z.instructionJson).
    function submit(what, ix, raw, done) {
        let json
        try { json = Z.instructionJson(ix, raw) } catch (e) { done(String(e.message || e), null); return }
        call("submit", [json], function (err, result) {
            if (!err) {
                submitted(what, result)
                refresh()
            }
            done(err, result)
        }, 0)
    }

    function proveDeposit(depositId, txid, reserve, txKey, password, done) {
        call("prove_deposit", [depositId, txid, reserve, txKey, password], function (err, result) {
            if (!err) {
                submitted("prove_deposit", result)
                refresh()
            }
            done(err, result)
        }, 0)
    }
}
