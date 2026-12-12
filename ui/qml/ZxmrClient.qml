import QtQuick

import "Zxmr.js" as Z

// Every call the view makes to zxmr_module goes through here, and what it
// read is kept here: the module's config, the bridge's globals, the
// configured attestation and every record the bridge holds.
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

    property var config: ({})
    property var head: null
    property var attestation: null
    property string attestationError: ""
    property var markets: []
    property var vaults: []
    property var deposits: []
    property var redemptions: []
    property var handovers: []

    property bool loading: false
    property int scanned: 0
    property int toScan: 0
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
            const kind = (calls.get || {})[args[0]] || {}
            const v = kind[String(args[1])]
            return [null, v === undefined ? null : v]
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
                    scan(Z.num(st && st.bridge ? st.bridge.next_id : 1))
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

    // There is no call that lists records: ids are shared by markets, vaults,
    // requests, handovers and changes, so read each id up to `next_id` as
    // each kind until one answers (README, "Gaps").
    readonly property var kinds: ["market", "vault", "deposit", "redemption", "handover"]

    function scan(nextId) {
        const found = { market: [], vault: [], deposit: [], redemption: [], handover: [] }
        const ids = []
        for (let id = 1; id < nextId; ++id) ids.push(id)
        client.toScan = ids.length
        client.scanned = 0
        let next = 0, running = 0, failed = ""
        const workers = 4

        function done() {
            const byId = (a, b) => Z.num(a.id) - Z.num(b.id)
            client.markets = found.market.sort(byId)
            client.vaults = found.vault.sort(byId)
            client.deposits = found.deposit.sort(byId)
            client.redemptions = found.redemption.sort(byId)
            client.handovers = found.handover.sort(byId)
            finish(failed)
        }

        function readId(id, k, after) {
            call("get", [client.kinds[k], id], function (err, rec) {
                if (err) { failed = failed || err; after(); return }
                if (rec !== null && rec !== undefined) {
                    found[client.kinds[k]].push(rec)
                    after()
                } else if (k + 1 < client.kinds.length) {
                    readId(id, k + 1, after)
                } else {
                    after()
                }
            })
        }

        function pump() {
            while (running < workers && next < ids.length) {
                const id = ids[next++]
                running++
                readId(id, 0, function () {
                    running--
                    client.scanned++
                    if (scanned === ids.length) done()
                    else pump()
                })
            }
        }

        if (ids.length === 0) done()
        else pump()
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

    // A market's zXMR token, as LEZ names it (`zXMR market N`). Its symbol
    // in a wallet, if the fixture knows one.
    function symbolOf(marketId) {
        const t = (extras.zxmrTokens || {})[String(marketId)]
        return t && t.symbol ? t.symbol : "zXMR-" + marketId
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
