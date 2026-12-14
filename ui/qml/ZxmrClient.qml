import QtQuick

import "Zxmr.js" as Z
import "HeadersFixture.js" as HF
import "Stakes.js" as S

// Every call the view makes to zxmr_module and monero_attestation_module
// goes through here, and what it read is kept here: the modules' configs, the
// bridge's globals, the attestation monero_attestation_module is configured
// with, every record the bridge holds and each market's zXMR token.
//
// Every call goes through the app's backend module, zxmr_ui (src/zxmr_ui.rep,
// `backend` here): Basecamp sandboxes a view that has a backend module, and
// its `logos` bridge then reaches that backend only. The backend relays each
// call (`callModule`, answered by `answered`) from an allow-list
// (src/relay_logic.cpp) to the module's typed client; zxmr_module already
// answers in JSON, which comes back as it is (README, "How it calls
// zxmr_module").
//
// The backend also does what QML cannot: the Monero wallet app's intents,
// which only a module may raise, and the send they hand over, which the module
// that raises review_send must have prepared itself. Its state comes back as
// `pay`, `chosenAddress` and `walletApp`.
//
// `fixture` replaces the modules for tests and screenshots: its `calls` are
// zxmr_module's replies, `modules.<name>` another module's, its `extras` what
// no call gives yet (README, "Gaps"). Nothing sets it in Basecamp.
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
    // monero_attestation_module's config (`{ network, account, attestation }`)
    // and the root of the attestation it is configured with.
    property var attestationConfig: ({})
    property var attestation: null
    property string attestationError: ""
    // The same for the attestation: its program is not deployed or not
    // initialized (`attestationError` stays empty), as `setup` for the bridge.
    property string attestationSetup: ""
    // What keeps the attestation from being read that is a state to set up:
    // its own, or no LEZ wallet open (which the bridge's read found).
    readonly property string attestationNeeds: attestationSetup !== "" ? attestationSetup : setup === "wallet_closed" ? "wallet_closed" : ""
    // On a FraudProof attestation (monero_attestation_module v0.3.0): the
    // pending claims the module finds false (`suspicious_headers("")`) and
    // the disputes its account is party to (`disputes()`). Empty otherwise.
    // What is verified: zxmr_module's verification() ({ program,
    // attestation, markets }), null until read.
    property var verification: null
    readonly property var attestationCheck: attestation && attestation.programCheck ? attestation.programCheck
                                          : (verification ? verification.attestation : null)
    property var suspicious: []
    property var disputes: []
    property string disputesError: ""
    // The disputes that await this account's move (`awaiting()`, attestation module v0.3.7), read
    // when `disputes` is, and when (the device's clock). Empty from an older module.
    property var awaiting: []
    property real awaitingAt: 0
    // What Relay says about who answers disputes: the Respond buttons' words, the line that says an
    // answer is due, the toggle and every sentence that depends on it. zxmr_module's headers_answers
    // (answers.rs) makes it from `answersEnv`; the pages draw it.
    property var answers: ({ mode: "", items: [], byKey: ({}), attention: null, blocked: "", toggle: ({}), texts: ({}) })
    property bool responding: false
    readonly property var answersEnv: ({
        autoDefend: attestationConfig.autoDefend === undefined ? null : attestationConfig.autoDefend,
        awaiting: awaiting, readAt: awaitingAt, tzOffset: fixtureMode ? 0 : new Date().getTimezoneOffset(),
        account: attestationConfig.account || "", walletClosed: setup === "wallet_closed",
        programOk: attestationCheck ? attestationCheck.ok === true : null, busy: responding || pushing,
        responseWindowMs: fraudParams ? attestationMs(fraudParams.response_window) : null,
        challengedCount: S.claimsChallenged(disputes)
    })
    onAnswersEnvChanged: Qt.callLater(askAnswers)
    property int answersAsked: 0
    function askAnswers() {
        if (!fraudProof) return
        const mine = ++answersAsked
        call("headers_answers", [JSON.stringify(answersEnv)], function (err, v) {
            if (mine === client.answersAsked && !err) client.answers = v
        })
    }
    readonly property bool fraudProof: attestation !== null && attestation.config !== undefined
                                       && Z.tag(attestation.config.pow) === "FraudProof"
    // A FraudProof attestation's parameters, or null; its clock's units as
    // milliseconds (its config's `second` units a second).
    readonly property var fraudParams: fraudProof ? Z.body(attestation.config.pow) : null
    function attestationMs(units) {
        const second = attestation && attestation.config ? Z.num(attestation.config.second || 1000) : 1000
        return Z.num(units) * 1000 / second
    }
    property var markets: []
    // The "Open a market" wizard's draft (MarketWizard's): kept until the market
    // is opened or the draft discarded.
    property var marketDraft: null
    property var vaults: []
    property var deposits: []
    property var redemptions: []
    property var handovers: []
    // Each market's zXMR token, by market id (`token(market, "")`).
    property var tokens: ({})
    property string tokensError: ""
    // Each market's listed collaterals as this account holds them, by
    // "market/index" (`collateral(market, index, "")`): `{ asset, balance,
    // escrow, escrowBalance, … }`; the native token's balances are LEZ's own.
    property var collaterals: ({})

    property bool loading: false
    property string error: ""
    // Why the bridge cannot be read yet, when that is a state to set up and
    // not a failure (`error` stays empty then): "not_deployed",
    // "not_initialized" or "wallet_closed" (Z.setupCode), with zxmr_module's
    // text in `setupDetail`. Nothing of the bridge is held meanwhile.
    property string setup: ""
    property string setupDetail: ""
    property real refreshedAt: 0
    // The program's clock is milliseconds, as Date.now(). A fixture fixes it.
    property real now: fixtureMode && fixture.now ? fixture.now : Date.now()

    readonly property string account: Z.hex(config.account || "")
    readonly property string attestationProgram: Z.hex(attestationConfig.attestation || "")
    // An account is chosen when the config's is a real one: the all-zero account
    // stands for "none yet" (the module needs one to save the rest of the
    // settings; the account picker replaces it).
    readonly property bool hasAccount: account !== "" && !/^0+$/.test(account)
    readonly property bool configured: !!config.programId && hasAccount
    readonly property bool ready: configured && head !== null

    // Replies that come back after the view closed are dropped.
    readonly property var life: ({ alive: true })
    Component.onDestruction: life.alive = false

    signal submitted(string what, var result)
    // Each call as it goes out, for tests: zxmr_module's by method,
    // another module's as `<module>.<method>`.
    signal calling(string method, var args)

    // The module Monero's chain is read through: headers relayed, attestations
    // read, evidence built (logos-monero-attestation's).
    readonly property string attestationModule: "monero_attestation_module"

    // ── zxmr_ui's backend: the Monero wallet app ────────────────────────

    // Basecamp's replica of the backend, once it is ready; the fake below in
    // fixtures, whose JSON a test or the harness sets.
    property var backend: fixtureMode ? fakeBackend : null
    property bool backendReady: fixtureMode
    // { deposit, step, state, wallet, requestId, txid, error, keyHeld }: the
    // pay-and-prove flow (zxmr_ui.rep).
    readonly property var pay: Z.parseOr(backend && backendReady ? backend.payJson : "", null)
    // monero.wallet.receive_address's answer.
    readonly property var chosenAddress: Z.parseOr(backend && backendReady ? backend.addressJson : "", null)
    // monero.accounts.manage's answer.
    readonly property var walletApp: Z.parseOr(backend && backendReady ? backend.manageJson : "", null)

    // What is being read, said by the backend (read_logic.h; zxmr_ui.rep: readingJson):
    // { state: "idle" | "reading" | "failed", text, done, total, waitedSec, syncing }. The words
    // are its; the view shows `readingText`.
    readonly property var reading: Z.parseOr(backend && backendReady ? backend.readingJson : "", null)
    readonly property string readingText: reading && reading.text ? reading.text : ""
    readonly property string readingState: reading && reading.state ? reading.state : "idle"

    // The LEZ Wallet app, where the person unlocks the wallet (open_logic.h): the request's answer
    // { state: "asking" | "ok" | "failed", error }, and whether the wallet is unlocked now, which
    // the backend reads every few seconds while the setup card watches (watchLezWallet).
    readonly property var openLez: Z.parseOr(backend && backendReady ? backend.openLezJson : "", null)
    readonly property bool lezWalletOpen: backend && backendReady ? backend.lezWalletOpen === true : false
    // The wallet was unlocked while the card said it is locked: read LEZ again.
    onLezWalletOpenChanged: if (lezWalletOpen && setup === "wallet_closed") refresh()

    // The Monero wallets a vault's reserve may come from, and the flow that opens
    // a vault with one (zxmr_ui.rep: reserveJson, vaultJson).
    readonly property var reserves: Z.parseOr(backend && backendReady ? backend.reserveJson : "", null)
    readonly property var reserveBalance: Z.parseOr(backend && backendReady ? backend.reserveBalanceJson : "", null)
    readonly property var vaultFlow: Z.parseOr(backend && backendReady ? backend.vaultJson : "", null)

    // zxmr_module's wallet_automation(): the reserve wallet's grant in
    // monero_wallet_backend, read for operators only. null until read.
    property var automation: null
    property string automationError: ""

    readonly property QtObject fakeBackend: QtObject {
        property string payJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.pay
                                 ? JSON.stringify(client.fixture.walletApp.pay) : ""
        property string addressJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.address
                                     ? JSON.stringify(client.fixture.walletApp.address) : ""
        property string manageJson: ""
        property string readingJson: client.fixtureMode && client.fixture.reading ? JSON.stringify(client.fixture.reading) : ""
        property string openLezJson: ""
        property bool lezWalletOpen: client.fixtureMode && client.fixture.lezWalletOpen === true
        function openLezWallet() { client.calling("zxmr_ui.openLezWallet", []); openLezJson = JSON.stringify({ state: "asking", error: "" }) }
        function watchLezWallet(on) { client.calling("zxmr_ui.watchLezWallet", [on]) }
        property string reserveJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.reserve
                                     ? JSON.stringify(client.fixture.walletApp.reserve) : ""
        property string reserveBalanceJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.balance
                                            ? JSON.stringify(client.fixture.walletApp.balance) : ""
        property string vaultJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.vault
                                   ? JSON.stringify(client.fixture.walletApp.vault) : ""
        function payDeposit(order) { client.calling("zxmr_ui.payDeposit", [order]) }
        function proveTxid(order, txid) { client.calling("zxmr_ui.proveTxid", [order, txid]) }
        function askTxKey() { client.calling("zxmr_ui.askTxKey", []) }
        function prove() { client.calling("zxmr_ui.prove", []) }
        function checkSend() { client.calling("zxmr_ui.checkSend", []) }
        function dismissPay() { client.calling("zxmr_ui.dismissPay", []); payJson = "" }
        function chooseAddress(label) { client.calling("zxmr_ui.chooseAddress", [label]); addressJson = JSON.stringify({ state: "asking" }) }
        function manageWallets() { client.calling("zxmr_ui.manageWallets", []); manageJson = JSON.stringify({ state: "asking" }) }
        function listReserveWallets(network) { client.calling("zxmr_ui.listReserveWallets", [network]) }
        function unlockReserve(wallet, network) { client.calling("zxmr_ui.unlockReserve", [wallet, network]) }
        function openVault(order) { client.calling("zxmr_ui.openVault", [order]) }
        function readReserveBalance(wallet) { client.calling("zxmr_ui.readReserveBalance", [wallet]) }
        function dismissVault() { client.calling("zxmr_ui.dismissVault", []); vaultJson = "" }
    }

    // In Basecamp: the backend's replica, once its module is ready. Also from
    // the first call, which may come before this object's onCompleted.
    Component.onCompleted: attachBackend()
    function attachBackend() {
        if (fixtureMode || backend || !bridged || typeof logos.module !== "function") return
        client.backend = logos.module("zxmr_ui")
        client.backendReady = client.backend !== null && logos.isViewModuleReady("zxmr_ui")
    }
    readonly property Connections backendWatch: Connections {
        target: client.bridged && !client.fixtureMode ? logos : null
        ignoreUnknownSignals: true
        function onViewModuleReadyChanged(moduleName, isReady) {
            if (moduleName === "zxmr_ui") client.backendReady = isReady && client.backend !== null
        }
    }

    // ── The relay: the backend's callModule ─────────────────────────────

    // Calls sent to the backend, by id: `{ done, timer }`. One answer each:
    // the backend's, the view's own deadline's, or the backend going away.
    property var relayed: ({})
    // Calls made before the backend was ready, sent once it is.
    property var held: []
    property int relaySeq: 0
    // How long past its deadline a call waits for the backend's own timeout.
    property int relaySlackMs: 5000

    readonly property Connections relayWatch: Connections {
        target: client.fixtureMode ? null : client.backend
        ignoreUnknownSignals: true
        function onAnswered(callId, payload) {
            const r = Z.unwrap(payload)
            client.settle(callId, r.error, r.result)
        }
    }
    onBackendReadyChanged: {
        if (fixtureMode) return
        if (backendReady) {
            const calls = held
            client.held = []
            for (const c of calls) relay(c)
        } else {
            const calls = held
            client.held = []
            for (const c of calls) c.done(qsTr("Your node stopped before this went out. Nothing was sent."), null)
            for (const id of Object.keys(relayed))
                settle(id, qsTr("Your node stopped before it answered. Check the result before trying again."), null)
        }
    }
    readonly property Component relayTimer: Component {
        Timer {
            property string callId
            property string name
            repeat: false
            onTriggered: client.settle(callId, qsTr("Your node did not answer in time. Check the result before trying again."), null)
        }
    }

    function relay(c) {
        const id = "c" + (++relaySeq)
        const entry = { done: c.done, timer: null }
        if (c.timeoutMs > 0) {
            // The backend has the same deadline; this one answers if the backend cannot.
            entry.timer = relayTimer.createObject(client, { callId: id, name: c.name, interval: c.timeoutMs + relaySlackMs })
            entry.timer.start()
        }
        relayed[id] = entry
        backend.callModule(id, c.module, c.method, JSON.stringify(c.args), c.timeoutMs)
    }

    // The one answer to call `id`; later ones are dropped.
    function settle(id, error, result) {
        const entry = relayed[id]
        if (!entry) return
        delete relayed[id]
        if (entry.timer) entry.timer.destroy()
        if (life.alive) entry.done(error, result)
    }

    // What the backend asks for: an order is `{ deposit, reserve, amount,
    // network, wallet? }` (piconero as a decimal string). Each goes out from a
    // click, so Basecamp opens the wallet app's sheet at once.
    function payOrder(depositId, reserve, amount) {
        return { deposit: Z.num(depositId), reserve: reserve, amount: String(amount),
                 network: config.network || "", wallet: pay && pay.wallet ? pay.wallet : "" }
    }
    function payDeposit(depositId, reserve, amount) {
        if (!backend || !backendReady) return false
        backend.payDeposit(JSON.stringify(payOrder(depositId, reserve, amount)))
        return true
    }
    function proveTxid(depositId, reserve, amount, txid) {
        if (!backend || !backendReady) return false
        backend.proveTxid(JSON.stringify(payOrder(depositId, reserve, amount)), txid)
        return true
    }
    function askTxKey() { if (backend && backendReady) backend.askTxKey() }
    function proveAgain() { if (backend && backendReady) backend.prove() }
    function checkSend() { if (backend && backendReady) backend.checkSend() }
    function dismissPay() { if (backend && backendReady) backend.dismissPay() }
    function chooseAddress(label) {
        if (!backend || !backendReady) return false
        backend.chooseAddress(label)
        return true
    }
    function manageWallets() {
        if (!backend || !backendReady) return false
        backend.manageWallets()
        return true
    }

    // Opening a vault (zxmr_ui's backend; src/vault_logic.h). An order is
    // `{ market, index, reserve, collateral (raw units, decimal), bondBps,
    // feeBps, network, wallet }`: the backend opens the wallet if it is not,
    // checks zxmr_module's grant on it and calls register_vault with no
    // password. Each goes out from a click, as the wallet app's sheets need.
    function listReserveWallets() {
        if (!backend || !backendReady) return false
        backend.listReserveWallets(config.network || "")
        return true
    }
    function unlockReserve(wallet) {
        if (!backend || !backendReady) return false
        backend.unlockReserve(wallet, config.network || "")
        return true
    }
    function openVault(order) {
        if (!backend || !backendReady) return false
        backend.openVault(JSON.stringify(Object.assign({ network: config.network || "" }, order)))
        return true
    }
    function dismissVault() { if (backend && backendReady) backend.dismissVault() }

    // The LEZ wallet is unlocked in the LEZ Wallet app, never here: zXMR asks Basecamp to bring
    // that app forward, and watches for the wallet to be unlocked.
    function openLezWallet() {
        if (!backend || !backendReady) return false
        backend.openLezWallet()
        return true
    }
    function watchLezWallet(on) { if (backend && backendReady) backend.watchLezWallet(on) }
    function readReserveBalance(wallet) { if (backend && backendReady) backend.readReserveBalance(wallet) }
    // The text the reserve wallet signs to open a vault in `marketId`:
    // `done(error, text)`.
    function reserveMessage(marketId, done) {
        call("reserve_message", [Z.num(marketId)], done)
    }

    function readAutomation(then) {
        call("wallet_automation", [], function (err, a) {
            client.automation = err ? null : a
            client.automationError = err || ""
            if (then) then()
        })
    }

    // ── Transport ───────────────────────────────────────────────────────

    // A zxmr_module call: `done(error, result)`. `timeoutMs` 0 waits as long
    // as the call takes: a submission waits for its block, a proof for the
    // wallet and the node.
    function call(method, args, done, timeoutMs) {
        callModule("zxmr_module", method, args, done, timeoutMs)
    }

    // A call to `module`, which answers as zxmr_module does (`{ ok, result |
    // error }`), through the backend.
    function callModule(module, method, args, done, timeoutMs) {
        calling(module === "zxmr_module" ? method : module + "." + method, args)
        const life = client.life
        if (fixtureMode) {
            const r = fixtureReply(module, method, args)
            Qt.callLater(function () { if (life.alive) done(r[0], r[1]) })
            return
        }
        const c = { module: module, method: method, args: args || [], done: done,
                    name: module + "." + method, timeoutMs: timeoutMs === undefined ? 60000 : timeoutMs }
        attachBackend()
        if (backend && backendReady) {
            relay(c)
            return
        }
        if (backend) {
            // Its module is still starting: the call goes out once it is ready.
            client.held = held.concat([c])
            return
        }
        Qt.callLater(function () {
            if (life.alive)
                done(bridged ? qsTr("The app is not connected to your node, so this cannot go out.")
                             : qsTr("This view is not running in Basecamp: there is no node to ask."), null)
        })
    }

    function fixtureReply(module, method, args) {
        if (method === "configure") return [null, null]
        if (module !== "zxmr_module") {
            let v = ((fixture.modules || {})[module] || {})[method]
            // A reply that depends on an argument: `{ byArg: i, answers: { <args[i]>: reply } }`.
            if (v && v.byArg !== undefined && v.answers) v = v.answers[String(args[v.byArg])]
            if (v === undefined) return [qsTr("Fixture mode: %1.%2 is not called.").arg(module).arg(method), null]
            return v && v.error !== undefined && Object.keys(v).length === 1 ? [v.error, null] : [null, v]
        }
        if (method.indexOf("curate_") === 0) return curateFixtureReply(method, args)
        if (method.indexOf("headers_") === 0) return headersFixtureReply(method, args)
        if (method === "forge_status" || method === "forge_header") return forgeFixtureReply(method)
        const calls = fixture.calls || {}
        if (method === "get") {
            const found = ((calls.records || {})[args[0]] || []).filter(r => Z.num(r.id) === Z.num(args[1]))
            return [null, found.length ? found[0] : null]
        }
        if (method === "list") return [null, (calls.records || {})[args[0]] || []]
        if (method === "collateral") {
            const c = ((calls.collateral || {})[String(args[0])] || {})[String(args[1])]
            return c === undefined ? [qsTr("market %1 has no collateral %2").arg(args[0]).arg(args[1]), null] : [null, c]
        }
        if (method === "token") {
            const t = (calls.token || {})[String(args[0])]
            return t === undefined ? [qsTr("unknown market %1").arg(args[0]), null] : [null, t]
        }
        // The feeds are the chain's; which one this account posts (`mine`, and what it keeps fresh) is its own.
        if (method === "oracle_status" && calls.oracle_status && calls.oracle_status.feeds) {
            const st = Object.assign({}, calls.oracle_status, { account: account })
            st.feeds = calls.oracle_status.feeds.map(f => Z.hex(f.source) === account ? Object.assign({}, f, { mine: true })
                : Object.assign({}, f, { mine: false, keepFresh: false, configuredPrice: null }))
            return [null, st]
        }
        if (calls[method] !== undefined) {
            let v = calls[method]
            // A reply that depends on arguments: `{ byArg: i | [i, j], answers: { <args[i]> | "<args[i]>|<args[j]>": reply } }`.
            if (v && v.byArg !== undefined && v.answers) {
                const key = [].concat(v.byArg).map(i => String(args[i])).join("|")
                v = v.answers[key] !== undefined ? v.answers[key] : v.answers["*"]
                if (v === undefined) return [qsTr("Fixture mode: zxmr_module.%1 is not called with that.").arg(method), null]
            }
            // A token the fixture knows nothing of: the answer names it.
            if (method === "token_info" && v && v.id === undefined) v = Object.assign({ id: Z.tokenId(args[0]) }, v)
            return v && v.error !== undefined && Object.keys(v).length === 1 ? [v.error, null] : [null, v]
        }
        return [qsTr("Fixture mode: zxmr_module.%1 is not called.").arg(method), null]
    }

    // ── The curator's logic (zxmr_module's curate_*) ─────────────────────

    // What the Curate pages and the Open a market wizard show that is not in a
    // record, and each instruction a curator may send, are zxmr_module's: it
    // answers from the records it last read (`records`), so the view asks and
    // shows (CurateQuery). `curate_meta` is read once, when a page needs it.
    property var curateMeta: null
    property bool curateMetaAsked: false
    function readCurateMeta() {
        if (curateMeta !== null || curateMetaAsked) return
        curateMetaAsked = true
        call("curate_meta", [], function (err, m) {
            if (err) { client.curateMetaAsked = false; return }
            client.curateMeta = m
        })
    }
    // The context every one of those calls takes with its question.
    readonly property var curateEnv: ({ now: now, names: names, meta: tokenMeta, oracle: oracle })

    // A fixture's answers to curate_*: `fixture.curateCalls` holds them, made by
    // the module's own code from the fixture's records (module/rust-lib's
    // `curate_fixture` test), by what was asked: the call's arguments but its
    // context, as canonical JSON (Z.canonicalJson).
    function curateFixtureReply(method, args) {
        const answers = (fixture.curateCalls || {})[method]
        if (answers === undefined) return [qsTr("Fixture mode: zxmr_module.%1 is not called.").arg(method), null]
        if (method === "curate_meta") return [null, answers]
        const key = Z.canonicalJson(args.slice(0, args.length - 1).map(a => typeof a === "string" && /^[{\[]/.test(a) ? JSON.parse(a) : a))
        const r = answers[key]
        if (r === undefined) {
            // A long question (a wizard's draft) is printed in pieces: the log cuts a line at about a thousand characters.
            for (let at = 0; at === 0 || at < key.length; at += 600)
                console.warn("curate fixture miss" + (at === 0 ? ": " : "+: ") + method + " " + key.slice(at, at + 600))
            return [qsTr("Fixture mode: zxmr_module.%1 is not called with that.").arg(method), null]
        }
        return [null, r]
    }

    // A fixture's answers to forge_status and forge_header: `fixture.forgeCalls` holds the module's
    // own (forge.rs, written by its `the_views_fixture_answers_are_the_modules` test): a status for
    // each state it draws and the result of a push. `fixture.forgeState` names the status given (else
    // "ready" on a FraudProof attestation, "unchecked" on a test one); `fixture.forgeError` makes
    // a push fail with that text.
    function forgeFixtureReply(method) {
        const f = fixture.forgeCalls
        if (!f) return [qsTr("Fixture mode: zxmr_module.%1 is not called.").arg(method), null]
        if (method === "forge_header") return fixture.forgeError ? [fixture.forgeError, null] : [null, f.result]
        const st = f[fixture.forgeState || (fraudProof ? "ready" : "unchecked")]
        return st === undefined ? [qsTr("Fixture mode: no such forge state."), null] : [null, st]
    }

    // A fixture's answers to headers_*: `fixture.headersCalls` is the url of the file that holds
    // them, made by the module's own code (module/rust-lib's `headers_fixture` test) for each
    // question listed in it; HeadersFixture.js reads it once and finds an answer by the arguments as
    // canonical JSON (Z.canonicalJson). A question that is not listed is printed as
    // `headers fixture miss: <call> <key>`, to add to headers_calls.json.
    function headersFixtureReply(method, args) {
        const key = Z.canonicalJson(args.map(a => typeof a === "string" && /^[{\[]/.test(a) ? JSON.parse(a) : a))
        const r = HF.answer(String(fixture.headersCalls || ""), method, key)
        if (r === undefined) {
            // The log cuts a line at about a thousand characters: a long question is printed in pieces.
            for (let at = 0; at === 0 || at < key.length; at += 600)
                console.warn("headers fixture miss" + (at === 0 ? ": " + method + " " : "+: ") + key.slice(at, at + 600))
            return [qsTr("Fixture mode: zxmr_module.%1 is not called with that.").arg(method), null]
        }
        return [null, r]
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
                // Not set up: the attestation is still read, for Relay.
                if (err2 && Z.setupCode(err2) !== "") { readAttestation(function () { finish(err2) }); return }
                if (err2) { finish(err2); return }
                client.head = st
                readAttestation(readRecords)
            })
        })
    }

    // monero_attestation_module's config, then the attestation it names: an
    // error there leaves the bridge readable.
    function readAttestation(then) {
        callModule(attestationModule, "get_config", [], function (err, cfg) {
            client.attestationConfig = err ? ({}) : (cfg || {})
            if (err || !attestationProgram) {
                client.attestation = null
                setAttestationError(err)
                readVerification(then)
                return
            }
            // Watching is always on; then the attestation, its disputes and the stake.
            ensureWatching(function () {
                callModule(attestationModule, "attestation", [""], function (err2, att) {
                    client.attestation = err2 ? null : att
                    setAttestationError(err2)
                    readDisputes(function () {
                        readStanding(function () {
                            // The window is read on its own: the rows stand as their reads come in.
                            if (headersWanted) readHeaders()
                            if (forgeWanted) readForge()
                            readVerification(then)
                        })
                    })
                })
            })
        })
    }

    // The configured account's stake on a FraudProof attestation
    // (`relayer("", "")`: { staked, amount, status, pending, … }); null on
    // an Unchecked one, or without an account. And the account's native
    // balance (lez_core, read only), which stakes and bonds are paid from:
    // null until read.
    property var standing: null
    property var accountBalance: null
    function readStanding(then) {
        if (!fraudProof || !attestationConfig.account) { client.standing = null; client.accountBalance = null; then(); return }
        callModule(attestationModule, "relayer", ["", ""], function (err, r) {
            client.standing = err ? null : r
            callModule("lez_core", "get_balance", [attestationConfig.account, true], function (err2, b) {
                client.accountBalance = err2 || b === null || b === undefined ? null : String(b)
                then()
            })
        })
    }

    // The stake and the readiness the Relay pages share (Stakes.js).
    readonly property var stakeState: S.stakeState(standing, fraudParams, now, attestationMs)
    readonly property var readiness: ({
        account: attestationConfig.account || "", fraud: fraudParams, standing: stakeState,
        balance: accountBalance, autoRelay: autoRelay
    })
    readonly property var pushReady: S.pushReadiness(readiness)
    readonly property var challengeReady: S.challengeReadiness(readiness)

    // ── Pushing headers (Relay) ──────────────────────────────────────────

    // Whether the module pushes headers on its own (its autoRelay), and
    // watches pending claims on its own (autoWatch).
    readonly property bool autoRelay: attestationConfig.autoRelay === true
    readonly property bool autoWatch: attestationConfig.autoWatch === true
    // A FraudProof attestation needs the configured account staked before
    // it claims headers.
    readonly property bool needsStake: fraudProof && !(standing && standing.staked && standing.status === "active")
    property bool pushing: false

    // Watching for forged claims is always on: checking a claim costs
    // nothing (the module compares it with its own Monero node and checks the
    // proof of work itself), only challenging costs a bond, and that stays a
    // person's action. So the module's `autoWatch` is switched on whenever an
    // attestation is configured, once for each program (a refused change is
    // kept in `watchError`, not tried again in a loop).
    property string watchEnsured: ""
    property string watchError: ""
    function ensureWatching(then) {
        const program = attestationProgram
        if (!program || attestationConfig.autoWatch === true || watchEnsured === program) { then(); return }
        watchEnsured = program
        const att = Object.assign({}, attestationConfig, { autoWatch: true })
        callModule(attestationModule, "configure", [JSON.stringify(att)], function (err) {
            client.watchError = err || ""
            if (!err) client.attestationConfig = att
            then()
        })
    }

    // Stake the configured account (a person's decision: the page confirms
    // the amount first): `stake()`, `{ amount }`.
    function stake(done) {
        callModule(attestationModule, "stake", [], function (err, r) {
            if (!err) submitted("stake", r)
            readStanding(function () { done(err, r) })
        }, 0)
    }

    // Start leaving (a person's decision): no new claims; the stake can be
    // withdrawn once the wait has run and no claim of the account is pending.
    function unstake(done) {
        callModule(attestationModule, "unstake", [], function (err, r) {
            if (!err) submitted("unstake", r)
            readStanding(function () { done(err, r) })
        }, 0)
    }

    // Withdraw the stake back to the account: `{ amount }`.
    function withdraw(done) {
        callModule(attestationModule, "withdraw", [], function (err, r) {
            if (!err) submitted("withdraw", r)
            readStanding(function () { done(err, r) })
        }, 0)
    }

    // Push the headers the attestation lacks up to `height`, then stop:
    // `push_headers(height)`, `{ from, to }` (claimed under FraudProof,
    // submitted under Unchecked).
    function pushHeaders(height, done) {
        client.pushing = true
        callModule(attestationModule, "push_headers", [height], function (err, r) {
            client.pushing = false
            if (!err) {
                submitted("push_headers", r)
                refresh()
            }
            done(err, r)
        }, 0)
    }

    // ── Try the protocol (Relay · Headers) ───────────────────────────────

    // Whether a false header may be pushed now and what it costs, as zxmr_module's forge_status
    // says it (forge.rs: `hidden` on mainnet, `available`, `reason`, `confirm`, the amounts): null
    // until read, and from a module without the call. Read while the Headers page shows
    // (`forgeWanted`) and with every refresh after that.
    property var forge: null
    property bool forgeWanted: false
    onForgeWantedChanged: if (forgeWanted) readForge()
    function readForge(then) {
        call("forge_status", [], function (err, st) {
            client.forge = err ? null : st
            if (then) then()
        })
    }

    // A false header is being pushed, and what the last one made (`forge_header`: `{ forger, height,
    // claim, funded, windowEndsAt, text, … }`): kept until the next push.
    property bool forging: false
    property var forged: null

    // Push a false header (a person's decision: the page confirms what it costs first). It makes a
    // throwaway relayer account, funds it from this account, stakes it and claims a false sibling
    // of Monero's next block, which takes about a minute (`forge_header`).
    function pushFalseHeader(done) {
        client.forging = true
        client.forged = null
        call("forge_header", [], function (err, r) {
            client.forging = false
            if (!err) {
                client.forged = r
                submitted("forge_header", r)
                refresh()
            }
            done(err, r)
        }, 0)
    }

    // Turn the module's own loops on or off, keeping its other settings:
    // `{ autoRelay }`.
    function setAuto(change, done) {
        const att = Object.assign({}, attestationConfig, change)
        callModule(attestationModule, "configure", [JSON.stringify(att)], function (err) {
            if (!err) client.attestationConfig = att
            refresh()
            done(err)
        })
    }

    // zxmr_module's checks: its program, the attestation module's, and each
    // market against it. A module without the call leaves it null.
    function readVerification(then) {
        call("verification", [], function (err, v) {
            client.verification = err ? null : v
            then()
        })
    }

    // The check of market `id`, if read.
    function marketCheck(id) {
        if (!verification || !verification.markets) return null
        for (const m of verification.markets) if (Z.num(m.market) === Z.num(id)) return m
        return null
    }

    // A FraudProof attestation's suspicious claims, then this account's
    // disputes; nothing on an Unchecked one.
    function readDisputes(then) {
        if (!fraudProof) {
            client.suspicious = []
            client.disputes = []
            client.awaiting = []
            client.disputesError = ""
            then()
            return
        }
        callModule(attestationModule, "suspicious_headers", [""], function (err, found) {
            client.suspicious = err ? [] : (found || [])
            callModule(attestationModule, "disputes", [], function (err2, ds) {
                client.disputes = err2 ? [] : (ds || [])
                client.disputesError = err || err2 || ""
                // What awaits an answer: a module before v0.3.7 has no such call, and answers disputes on its own.
                callModule(attestationModule, "awaiting", [], function (err3, due) {
                    client.awaiting = err3 ? [] : (due || [])
                    client.awaitingAt = fixtureMode ? now : Date.now()
                    then()
                })
            })
        })
    }

    // An error reading the attestation: a state to set up, or a failure.
    function setAttestationError(err) {
        const code = Z.setupCode(err)
        client.attestationSetup = code
        client.attestationError = code === "" ? (err || "") : ""
    }

    // What the bridge held, once it cannot be read (its program is not set
    // up): nothing stale stays on screen.
    function forgetBridge() {
        client.head = null
        client.markets = []
        client.rawMarkets = []
        client.vaults = []
        client.deposits = []
        client.redemptions = []
        client.handovers = []
        client.tokens = ({})
        client.tokensError = ""
        client.collaterals = ({})
        client.oracle = null
        client.oracleError = ""
        client.automation = null
        client.automationError = ""
    }

    function finish(err) {
        settleRead(err)
    }

    function settleRead(err) {
        const code = Z.setupCode(err)
        client.setup = code
        client.setupDetail = code !== "" ? err : ""
        if (code !== "") forgetBridge()
        client.error = code !== "" ? "" : (err || "")
        client.loading = false
        client.refreshedAt = Date.now()
        if (!fixtureMode) client.now = Date.now()
    }

    // Every record, by kind, in one call; then each market's token.
    function readRecords() {
        call("records", [], function (err, rs) {
            if (err) { finish(err); return }
            const r = rs || {}
            client.vaults = r.vault || []
            client.deposits = r.deposit || []
            client.redemptions = r.redemption || []
            client.handovers = r.handover || []
            // The records carry no prices: each collateral's is its feed's, so the
            // feeds are read before the markets are shown.
            client.rawMarkets = r.market || []
            readOracle(function () { readTokens() })
        })
    }

    // The markets as the bridge holds them (no prices: they are the feeds').
    property var rawMarkets: []

    function readTokens() {
        const found = ({})
        const ids = markets.map(m => Z.num(m.id))
        let left = ids.length, failed = ""
        if (left === 0) { client.tokens = found; client.tokensError = ""; readOperatorWallet(); return }
        for (const id of ids) {
            call("token", [id, ""], function (err, t) {
                if (err) failed = failed || err
                else found[String(id)] = t
                if (--left === 0) {
                    client.tokens = found
                    client.tokensError = failed
                    readCollaterals()
                }
            })
        }
    }

    // Each listed collateral of each market: this account's balance of it
    // and the market's escrow. A collateral that cannot be read is left out.
    function readCollaterals() {
        const found = ({})
        const wanted = []
        for (const m of markets)
            (m.collaterals || []).forEach((c, i) => { if (!c.retired) wanted.push([Z.num(m.id), i]) })
        let left = wanted.length
        if (left === 0) { client.collaterals = found; readOperatorWallet(); return }
        for (const w of wanted) {
            call("collateral", [w[0], w[1], ""], function (err, c) {
                if (!err && c) found[w[0] + "/" + w[1]] = c
                if (--left === 0) {
                    client.collaterals = found
                    readOperatorWallet()
                }
            })
        }
    }

    // This account's balance of collateral `index` of `market`, for reading
    // ("" if not read).
    function balanceOf(market, index) {
        const c = market ? collaterals[Z.num(market.id) + "/" + Z.num(index)] : null
        return c ? collateral(market, index, c.balance) : ""
    }

    // An operator's reserve wallet: is it automated (wallet_automation)? Read
    // only for an account that operates a vault; an error leaves the rest.
    function readOperatorWallet() {
        if (mine(vaults, "operator").length === 0) {
            client.automation = null
            client.automationError = ""
            finish("")
            return
        }
        readAutomation(function () { finish("") })
    }

    // ── The Monero node ─────────────────────────────────────────────────

    // monero_node_module's node for a network: where the attestation
    // module's Monero reads go (`set_node_config(network, { url })`). Its
    // config (`{ url, … }`) and `get_info`'s answer, for `nodeNetwork`.
    property string nodeNetwork: ""
    property var node: null
    property string nodeError: ""
    property var nodeInfo: null
    property string nodeInfoError: ""
    readonly property string nodeModule: "monero_node_module"

    function readNode(network, then) {
        if (network !== nodeNetwork) {
            // Nothing of the last network's shows for this one.
            client.node = null
            client.nodeError = ""
            client.nodeInfo = null
            client.nodeInfoError = ""
        }
        client.nodeNetwork = network
        callModule(nodeModule, "get_node_config", [network], function (err, cfg) {
            if (network !== client.nodeNetwork) return
            client.node = err ? null : cfg
            client.nodeError = err || ""
            callModule(nodeModule, "get_info", [network], function (err2, info) {
                if (network !== client.nodeNetwork) return
                client.nodeInfo = err2 ? null : info
                client.nodeInfoError = err2 || ""
                if (then) then()
            }, 20000)
        })
    }

    // A node you run (or a devnet's): `url` as http://host:port.
    function setNode(network, url, done) {
        callModule(nodeModule, "set_node_config", [network, JSON.stringify({ url: url })], function (err) {
            readNode(network, function () { done(err || "") })
        })
    }

    // ── Headers: Monero's chain beside the attestation's ────────────────

    // Read while the Headers page shows (`headersWanted`): a window of heights,
    // newest first, from Monero's side (monero_node_module `get_info`, then
    // `get_block_headers_range` through its `raw_json_rpc`) and from the
    // attestation's (monero_attestation_module `headers`, v0.3.4: final blocks,
    // pending claims and their relayers; from an older module, `place` of each
    // block's miner transaction below its tip's parent). Which heights, and
    // which read next, is zxmr_module's (`headers_plan`, headers.rs): this
    // makes the reads it names, one after the other, and asks again. The
    // window is anchored at Monero's newest block (`headersFollow` "monero") or
    // at the newest header the attestation has, one still in its challenge
    // window included ("lez"), and grows by a page each time the list is
    // scrolled to its end (`moreHeaders`).
    property bool headersWanted: false
    property string headersFollow: "monero"
    readonly property int headersPage: 20
    property int headersShown: headersPage
    // The words for each row are zxmr_module's too (`headers_rows`): the page asks.
    property var moneroHeaders: []
    property var placed: ({})
    // monero_attestation_module's `headers` (v0.3.4), by height; null from
    // a module without the call, which `placed` stands in for.
    property var attestedHeights: ({})
    // The attestation's side: "ok", "reading" or "failed" (`lezError`).
    property string lez: "ok"
    property string lezError: ""
    property string headersError: ""
    property bool headersReading: false
    // The window the plan chose: { from, to }, or null before the node answers; whether older
    // heights exist; the newest header on LEZ (a pending one included) the reads found.
    property var headersWindow: null
    property bool headersMore: false
    property var lezNewest: null
    property int nodeHeight: 0
    readonly property var moneroTop: moneroHeaders.length > 0 && nodeHeight > 0
        ? (moneroHeaders.find(h => Z.num(h.height) === nodeHeight - 1) || null) : null
    readonly property string headersNetwork: attestationConfig.network || config.network || ""
    // What of the reads is held: the heights read of each side, to read only what is missing.
    property var headersHave: ({ monero: null, attested: null, probedTo: null, claimsTo: null })
    property bool headersAgain: false

    onHeadersWantedChanged: if (headersWanted) readHeaders()
    onHeadersFollowChanged: { headersHave = ({ monero: null, attested: null, probedTo: null, claimsTo: null }); if (headersWanted) readHeaders() }

    // The list reached its end: a page more, read on demand.
    function moreHeaders() {
        if (!headersMore) return
        headersShown += headersPage
        readHeaders(null, true)
    }

    // Read the window again (`keep`: only what the window lacks).
    function readHeaders(then, keep) {
        const done = function (err) {
            client.headersError = err || ""
            client.headersReading = false
            if (client.lez === "reading") client.lez = "ok"
            if (then) then()
            if (client.headersAgain) { client.headersAgain = false; client.readHeaders(null, true) }
        }
        if (!headersNetwork || !attestation) { if (then) then(); return }
        if (headersReading) { client.headersAgain = true; if (then) then(); return }
        client.headersReading = true
        if (!keep) client.headersHave = ({ monero: null, attested: null, probedTo: null, claimsTo: null })
        const network = headersNetwork
        callModule(nodeModule, "get_info", [network], function (err, info) {
            if (err) { client.moneroHeaders = []; client.headersWindow = null; done(qsTr("The Monero node: %1").arg(err)); return }
            client.nodeHeight = Z.num(info ? info.height : 0)
            client.lez = "reading"
            client.lezError = ""
            headersStep({ tries: 0, failedAttested: false, noHeights: false, resets: 0, tipAsked: false }, network, done)
        }, 20000)
    }

    // The plan's environment: what is asked and what is read.
    function headersEnv(st) {
        const have = headersHave
        return { follow: headersFollow, nodeHeight: nodeHeight, shown: headersShown,
                 tip: attestation && attestation.chain ? Z.num(attestation.chain.tip.height) : null,
                 tipKnown: moneroTop !== null || st.tipAsked, monero: have.monero, attested: have.attested,
                 probedTo: have.probedTo, claimsTo: have.claimsTo,
                 noHeights: st.noHeights, attestedFailed: st.failedAttested }
    }

    function headersStep(st, network, done) {
        call("headers_plan", [JSON.stringify(headersEnv(st))], function (err, plan) {
            if (err) { done(err); return }
            client.headersWindow = plan.window
            client.headersMore = plan.more
            client.lezNewest = plan.lezTop !== null && plan.lezTop !== undefined ? plan.lezTop : client.lezNewest
            if (plan.reset && st.resets++ < 2) {
                client.headersHave = ({ monero: null, attested: null, probedTo: null, claimsTo: null })
                headersStep(st, network, done)
                return
            }
            const next = plan.read
            if (!next) {
                if (st.noHeights) { readPlaced(headersInWindow(), function () { client.lez = "ok"; done("") }); return }
                if (client.lez === "reading") client.lez = "ok"
                done("")
                return
            }
            if (next.kind === "monero") {
                // Monero's newest block is asked for once, even if the node does not give it.
                if (next.from === next.to && next.to === nodeHeight - 1) st.tipAsked = true
                readMoneroRange(st, network, next, done)
            }
            else readAttestedRange(st, next, done)
        })
    }

    function headersInWindow() {
        const w = headersWindow
        return w ? moneroHeaders.filter(h => Z.num(h.height) >= w.from && Z.num(h.height) <= w.to) : []
    }

    // Widen what is held to take in `read`'s heights.
    function headersTake(side, read) {
        const have = headersHave[side]
        const next = Object.assign({}, headersHave)
        next[side] = have ? { from: Math.min(have.from, read.from), to: Math.max(have.to, read.to) } : { from: read.from, to: read.to }
        client.headersHave = next
    }

    function readMoneroRange(st, network, read, done) {
        const range = { start_height: read.from, end_height: read.to }
        callModule(nodeModule, "raw_json_rpc", [network, "get_block_headers_range", JSON.stringify(range)], function (err, r) {
            if (err) { done(qsTr("The Monero node: %1").arg(err)); return }
            const by = ({})
            for (const h of client.moneroHeaders) by[String(Z.num(h.height))] = h
            for (const h of (r && r.headers) || [])
                by[String(Z.num(h.height))] = { height: Z.num(h.height), hash: Z.hex(h.hash), timestamp: Z.num(h.timestamp), miner_tx_hash: Z.hex(h.miner_tx_hash) }
            client.moneroHeaders = Object.keys(by).map(k => by[k])
            headersTake("monero", read)
            headersStep(st, network, done)
        }, 20000)
    }

    function readAttestedRange(st, read, done) {
        callModule(attestationModule, "headers", ["", read.from, read.to], function (err, hs) {
            // A list (through the relay, not always a JS Array).
            if (!err && hs && typeof hs.length === "number") {
                const by = Object.assign({}, client.attestedHeights || ({}))
                let claimsTo = headersHave.claimsTo
                for (const h of hs) {
                    by[String(Z.num(h.height))] = h
                    if (h.claims && h.claims.length > 0) claimsTo = Math.max(claimsTo === null ? 0 : claimsTo, Z.num(h.height))
                }
                client.attestedHeights = by
                headersTake("attested", read)
                const have = Object.assign({}, headersHave)
                have.claimsTo = claimsTo
                have.probedTo = Math.max(have.probedTo === null ? 0 : have.probedTo, read.to)
                client.headersHave = have
                st.tries = 0
                headersStep(st, client.headersNetwork, done)
                return
            }
            // What went wrong: a module that is busy is asked again; one without the call is read
            // through `place`; anything else is shown on the rows, with a way to try again.
            call("headers_plan", [JSON.stringify({ failed: { error: String(err || "no answer"), tries: st.tries } })], function (e2, again) {
                if (!e2 && again && again.retryIn) {
                    st.tries++
                    retryLater(again.retryIn, function () { readAttestedRange(st, read, done) })
                    return
                }
                if (!e2 && again && again.missing) {
                    st.noHeights = true
                    client.attestedHeights = null
                    headersStep(st, client.headersNetwork, done)
                    return
                }
                st.failedAttested = true
                client.lez = "failed"
                client.lezError = Z.busyText(err)
                headersStep(st, client.headersNetwork, done)
            })
        }, 30000)
    }

    readonly property Component retryTimer: Component {
        Timer { repeat: false }
    }
    function retryLater(ms, then) {
        if (fixtureMode) { Qt.callLater(then); return }
        const t = retryTimer.createObject(client, { interval: ms })
        t.triggered.connect(function () { t.destroy(); then() })
        t.start()
    }

    // `place` for each block below the attestation's tip's parent: the tip
    // and its parent's hashes are in its root already.
    function readPlaced(headers, then) {
        const tip = attestation && attestation.chain ? Z.num(attestation.chain.tip.height) : -1
        const below = headers.filter(h => Z.num(h.height) < tip - 1 && h.miner_tx_hash)
        const found = ({})
        let left = below.length
        if (left === 0) { client.placed = found; then(); return }
        for (const h of below) {
            callModule(attestationModule, "place", ["", Z.hex(h.miner_tx_hash)], function (err, p) {
                found[String(Z.num(h.height))] = err ? { error: err } : (p || { error: qsTr("no answer") })
                if (--left === 0) { client.placed = found; then() }
            })
        }
    }

    // ── The price feeds (OraclePage.qml) ────────────────────────────────

    // zxmr_module's `oracle_status()`: every feed of the price-feed program
    // (an RFP-019 price account, created before any market), each with its
    // pair, price, age, poster and the markets naming it. Read with every
    // refresh (the markets' prices come from it) and again while the Oracle
    // page shows. null until read; an old module without the call leaves
    // `oracleError`. The manual feed is testnet only.
    property bool oracleWanted: false
    property var oracle: null
    property string oracleError: ""
    readonly property var feeds: Z.feedsOf(oracle)

    onOracleWantedChanged: if (oracleWanted && configured) readOracle()

    function readOracle(then) {
        call("oracle_status", [], function (err, st) {
            client.oracle = err ? null : st
            // Not set up: the setup card says so, not an error here.
            client.oracleError = Z.setupCode(err) !== "" ? "" : (err || "")
            // Each collateral's price is its feed's.
            const priced = Z.withFeedPrices(client.rawMarkets, client.oracle)
            if (JSON.stringify(priced) !== JSON.stringify(client.markets)) client.markets = priced
            if (then) then()
        })
    }

    // The feed of XMR in `quote` ("native" or a token definition, hex) for this
    // account, with no price yet: `done(err, feed)`.
    function feedCreate(quote, done) {
        call("feed_create", [quote], function (err, feed) {
            if (!err) {
                submitted("feed_create", feed)
                readOracle()
            }
            done(err, feed)
        }, 0)
    }

    // Post `price` (the quote's base units per XMR, a decimal string) to `feed`
    // (hex), which this account posts.
    function feedPost(feed, price, done) {
        call("feed_post", [Z.hex(feed), String(price)], function (err, r) {
            if (!err) {
                submitted("feed_post", r)
                refresh()
            }
            done(err, r)
        }, 0)
    }

    // Keep a feed fresh by itself: the module posts `price` again before it
    // goes stale (empty: the price configured, else the one on LEZ).
    function oracleKeepFresh(feed, price, done) {
        call("oracle_keep_fresh", [Z.hex(feed), String(price || "")], function (err, st) {
            if (!err) {
                if (st) client.oracle = st
                refresh()
            }
            done(err, st)
        })
    }

    function oracleStopKeeping(feed, done) {
        call("oracle_stop_keeping", [Z.hex(feed)], function (err, st) {
            if (!err) {
                if (st) client.oracle = st
                refresh()
            }
            done(err, st)
        })
    }

    // What a token is: `token_info(token)`, `token` being "native" or a token
    // definition (hex). `done(err, { id, asset, exists, name, decimals,
    // totalSupply, authority, error })`.
    function tokenInfo(token, done) {
        call("token_info", [Z.tokenArg(token)], done)
    }

    // Whether `feed` prices XMR in `token`, compared by id: `done(err, { ok,
    // code, reason, feed })`.
    function feedCheck(feed, token, done) {
        call("feed_check", [Z.hex(feed), Z.tokenArg(token)], done)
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

    // `{ symbol, decimals }` of a collateral token: LEZ's native token's, or
    // what the fixture knows of a token.
    function tokenOf(token) {
        return Z.tokenMeta(token, tokenMeta)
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

    // `cfg` is zxmr_module's config; `attestation` (hex, or empty) the
    // attestation program monero_attestation_module relays to and reads,
    // stored in that module's config with the same network. Its relaying
    // account is kept, or is yours if it has none. `attestationImageId`, if
    // given, is the devnet build that module checks the attestation
    // against (empty: the reviewed build it ships).
    function configure(cfg, attestation, done, attestationImageId) {
        // zxmr_module's other settings (allowMutable) are kept.
        call("configure", [JSON.stringify(Object.assign({}, config, cfg))], function (err) {
            if (err) { done(err); return }
            // Its other settings (autoRelay, autoWatch, batch, allowMutable)
            // are kept.
            const att = Object.assign({}, attestationConfig, {
                network: cfg.network,
                account: attestationConfig.account || cfg.account,
                attestation: attestation
            })
            if (attestationImageId !== undefined) att.expectedImageId = attestationImageId
            callModule(attestationModule, "configure", [JSON.stringify(att)], function (err2) {
                refresh()
                done(err2 ? qsTr("Your node: %1").arg(err2) : "")
            })
        })
    }

    // The zXMR token of the market the bridge opens next (`head`'s next id,
    // read again now), created before OpenMarket names it: `done(err, id)`,
    // with the market id the token is for. A token that exists already (a
    // sent OpenMarket that did not go through, or another curator's) is the
    // one the market takes.
    function createNextToken(done) {
        call("state", [], function (err, st) {
            if (err) { done(err, null); return }
            const id = Z.num(st.bridge.next_id)
            call("create_token", [id], function (err2) {
                if (err2 && String(err2).indexOf("exists already") < 0) { done(err2, null); return }
                done("", id)
            }, 0)
        })
    }

    // Send a plan of zxmr_module's `curate_plan` (what the person confirmed): the
    // market's token first when it names one (an OpenMarket), then the instruction.
    // `done(err, note)`: the reason it did not go through, in words, or "" and what
    // to tell the person.
    function sendPlan(p, done) {
        const submitIt = function (tokenFor) {
            submitJson(p.title, p.instruction, function (err, result) {
                if (err) {
                    done(tokenFor !== null ? qsTr("The token of market %1 is made, but the market is not opened: %2").arg(tokenFor).arg(err) : err, "")
                    return
                }
                let note = p.mode === "timelock"
                    ? (result && result.id !== undefined ? qsTr("Change #%1 is on the timelock.").arg(result.id) : qsTr("The change is on the timelock."))
                    : qsTr("It is applied.")
                // The market took another id than the token was made for
                // (someone opened one in between): the token is not its.
                if (tokenFor !== null && result && result.id !== undefined && Z.num(result.id) !== tokenFor)
                    note = qsTr("The market took id %1, but its token was made for market %2: create market %1's token before anyone mints.").arg(result.id).arg(tokenFor)
                done("", note)
            })
        }
        if (!p.createToken) { submitIt(null); return }
        // A market's token first: it is named by the id the market will take.
        createNextToken(function (err, id) {
            if (err) { done(qsTr("The market's token was not created: %1").arg(err), ""); return }
            submitIt(id)
        })
    }

    // The `attestation` field of an OpenMarket for `program`, as the module
    // builds it: it reads the program's config hash from its state. `imageId`
    // is as its deployer published it; `capPiconero` ("" for no cap) the
    // exposure cap. `done(err, choice)`.
    function attestationChoice(program, imageId, capPiconero, done) {
        call("attestation_choice", [program, imageId, capPiconero === null || capPiconero === undefined ? "" : String(capPiconero)], done)
    }

    // ── The LEZ wallet's accounts, for the account picker ───────────────

    // `[{ id, balance }]`: the open wallet's public accounts and their balances of
    // LEZ's native token (lez_core, read only); empty when no wallet is open.
    property var walletAccounts: []
    property string walletAccountsError: ""
    property bool walletAccountsReading: false
    property bool walletAccountsRead: false
    readonly property string noAccount: "0".repeat(64)

    function readWalletAccounts(then) {
        if (walletAccountsReading) return
        walletAccountsReading = true
        const life = client.life
        const finish = function (accounts, err) {
            if (!life.alive) return
            walletAccounts = accounts
            // No wallet open is no failure: the picker says to open one.
            walletAccountsError = Z.setupCode(err) === "wallet_closed" ? "" : err
            walletAccountsReading = false
            walletAccountsRead = true
            if (then) then()
        }
        callModule("lez_core", "list_accounts", [], function (err, list) {
            if (err) { finish([], err); return }
            const found = (list || []).filter(a => a.is_public).map(a => ({ id: Z.hex(a.account_id), balance: "" })).slice(0, 24)
            let left = found.length
            if (left === 0) { finish([], ""); return }
            found.forEach(function (a) {
                callModule("lez_core", "get_balance", [a.id, true], function (e, b) {
                    if (!e && b !== null && b !== undefined) a.balance = String(b)
                    if (--left === 0) finish(found, "")
                })
            })
        })
    }

    // Act as `id` from now on: zxmr_module's config with the account changed
    // and everything else kept.
    function chooseAccount(id, done) {
        call("configure", [JSON.stringify(Object.assign({}, config, { account: Z.hex(id), network: config.network || "regtest" }))], function (err) {
            if (!err) refresh()
            done(err || "")
        })
    }

    // `ix` is an Instruction as JSON; `raw` names its fields that are
    // decimal strings for exact numbers (Z.instructionJson).
    function submit(what, ix, raw, done) {
        let json
        try { json = Z.instructionJson(ix, raw) } catch (e) { done(String(e.message || e), null); return }
        submitJson(what, json, done)
    }

    // The same for the exact text `submit` takes (a plan's `instruction`, which
    // zxmr_module's `curate_plan` built from the program's own types).
    function submitJson(what, json, done) {
        call("submit", [json], function (err, result) {
            if (!err) {
                submitted(what, result)
                refresh()
            }
            done(err, result)
        }, 0)
    }

    // Challenge a claim the module finds false, on the configured
    // attestation: a person's decision, never the module's. It posts the
    // challenger's bond from monero_attestation_module's account; from then
    // on the module plays every round, and a round it misses (stopped past a
    // deadline) loses the bond. `claim` is the suspicious entry's
    // `challengeClaim`.
    function challenge(claim, done) {
        callModule(attestationModule, "challenge", ["", claim], function (err, status) {
            if (!err) {
                submitted("challenge", status)
                readDisputes(function () {})
            }
            done(err, status)
        }, 0)
    }

    // Make the next move of a dispute that awaits this account's answer: a person's decision (the page
    // confirms the move first), one LEZ transaction from the attestation module's account. `item` is
    // one of `answers.items`.
    function respond(item, done) {
        client.responding = true
        callModule(attestationModule, "respond", [item.program || "", item.claim, item.challenger], function (err, r) {
            client.responding = false
            if (!err) {
                submitted("respond", r)
                refresh()
            }
            done(err, r)
        }, 0)
    }

    // Whether the attestation module answers disputes on its own (`autoDefend`, off unless a person
    // turns it on: the page confirms turning it on), keeping its other settings.
    function setAutoDefend(on, done) {
        callModule(attestationModule, "set_auto_defend", [on], function (err) {
            if (!err) client.attestationConfig = Object.assign({}, attestationConfig, { autoDefend: on })
            done(err)
        })
    }

    // A payment from another wallet, proven with its transaction key. No
    // wallet password crosses zXMR: the last argument stays empty.
    function proveDeposit(depositId, txid, reserve, txKey, done) {
        call("prove_deposit", [depositId, txid, reserve, txKey, ""], function (err, result) {
            if (!err) {
                submitted("prove_deposit", result)
                refresh()
            }
            done(err, result)
        }, 0)
    }
}
