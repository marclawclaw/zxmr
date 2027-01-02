import QtQuick

import "Zxmr.js" as Z
import "HeadersFixture.js" as HF
import "SetupFixture.js" as SF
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
// The calls that send to LEZ or build a proof are background jobs in
// zxmr_module (`callJob` below): the call answers at once with the job and
// `job_status(job)` says how far it is, so nothing else waits behind it.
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
    // Why the module's saved settings could not be read, in its words ("" when they were): it signs
    // and sends nothing until they are saved again (Settings).
    readonly property string configProblem: verification && verification.config && verification.config.ok === false
                                            ? String(verification.config.problem || "") : ""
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
    // Why no Respond button can send now, or "".
    readonly property string respondBlocked: roleReason("relayer") || answers.blocked
    readonly property var answersEnv: ({
        autoDefend: attestationConfig.autoDefend === undefined ? null : attestationConfig.autoDefend,
        awaiting: awaiting, readAt: awaitingAt,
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
    // Each market's listed collaterals as the operator holds them, by
    // "market/index" (`collateral(market, index, holder)`): `{ asset, balance,
    // escrow, escrowBalance, … }`; the native token's balances are LEZ's own.
    property var collaterals: ({})

    property bool loading: false
    // Settings were saved during a refresh, which may have read the old ones: refresh again when it ends.
    property bool refreshAgain: false
    property string error: ""
    // Why the bridge cannot be read yet, when that is a state to set up and
    // not a failure (`error` stays empty then): "not_deployed",
    // "not_initialized" or "wallet_closed" (Z.setupCode), with zxmr_module's
    // text in `setupDetail`. Nothing of the bridge is held meanwhile.
    property string setup: ""
    property string setupDetail: ""
    property real refreshedAt: 0
    // When the deposits, redemptions and vaults were last read; an error leaves it.
    property real recordsAt: 0
    // The program's clock is milliseconds, as Date.now(). A fixture fixes it, unless it sets `clockMs`.
    // It moves by itself, so that a deadline counts down and what it allows shows when it is due.
    property real now: fixtureMode && fixture.now ? fixture.now : Date.now()
    readonly property int clockMs: fixtureMode ? (fixture.clockMs || 0) : 15000
    readonly property Timer clock: Timer {
        interval: Math.max(client.clockMs, 1)
        repeat: true
        running: client.clockMs > 0
        onTriggered: client.now = Date.now()
    }

    readonly property string attestationProgram: Z.hex(attestationConfig.attestation || "")
    // The bridge is set up when its program is known. Each role acts as an account of its own,
    // chosen in the LEZ wallet on its page (zxmr_module's roles.rs); none is needed to read the bridge.
    readonly property string programId: config.programId || ""
    readonly property bool configured: programId !== ""
    onProgramIdChanged: if (backend && backendReady && configured) backend.keepProofs(programId)

    // ── The account of each role ────────────────────────────────────────

    // zxmr_module's `role_accounts()`: `{ curator, operator, oracle, user }`, each `{ account (hex,
    // "" for none), source ("chosen" | "none") }`. `none`: the person never chose one for the role and
    // its actions wait for a choice; the config's old single `account` is no role's. The relayer's
    // account is monero_attestation_module's own (`attestationConfig.account`).
    property var roles: ({})
    // Whether `role_accounts` was read and answered. Until it is, a role's account is not known, which is
    // not "none": the page says it is reading (or, when the read failed, that it cannot tell).
    property bool rolesRead: false
    property string rolesError: ""
    // The same for the relayer's: monero_attestation_module's own `get_config`.
    property bool attestationConfigRead: false
    property string attestationConfigError: ""
    readonly property string curatorAccount: roleAccount("curator")
    readonly property string operatorAccount: roleAccount("operator")
    readonly property string oracleAccount: roleAccount("oracle")
    readonly property string userAccount: roleAccount("user")
    readonly property string relayerAccount: roleAccount("relayer")

    function isRealAccount(a) { return a !== "" && !/^0+$/.test(a) }
    function roleAccount(role) {
        if (role === "relayer") {
            const a = Z.hex(attestationConfig.account || "")
            return isRealAccount(a) ? a : ""
        }
        const r = roles[role]
        return r && r.account ? Z.hex(r.account) : ""
    }
    // "chosen" or "none".
    function roleSource(role) {
        if (role === "relayer") return roleAccount(role) !== "" ? "chosen" : "none"
        const r = roles[role]
        return r && r.source ? r.source : "none"
    }
    function hasRole(role) { return roleAccount(role) !== "" }
    // ── What the top of a role's page asks next ──────────────────────────

    // The backend decides (src/setup_logic.h) from the facts a page read; this holds its answers by role.
    readonly property var setupAnswers: Z.parseOr(backend && backendReady ? backend.setupJson : "", ({}))
    // The last answer for each role stands while the backend is out of reach (nothing can be asked then), so the
    // block does not fall back to "reading" with the buttons gone; what cannot be done says why on its own.
    property var setupKept: ({})
    onSetupAnswersChanged: {
        const next = Object.assign({}, setupKept)
        for (const role in setupAnswers) next[role] = setupAnswers[role]
        setupKept = next
    }
    function setupView(role) { return setupAnswers[role] || setupKept[role] || null }
    function describeSetup(role, facts) { if (backend && backendReady) backend.describeSetup(role, JSON.stringify(facts)) }
    // What the page read, as facts: no account and no words, so that one answer fits every account.
    // `choice` is "unknown" until the role's account is read, "unreadable" when the read failed and
    // "none" only when it was read and nothing is chosen; a remembered account is "chosen" whether or
    // not the LEZ wallet is open to check it.
    function setupFacts(role, extra) {
        const relayer = role === "relayer"
        const choice = relayer ? (attestationConfigError !== "" ? "unreadable" : !attestationConfigRead ? "unknown" : hasRole(role) ? "chosen" : "none")
                               : (rolesError !== "" ? "unreadable" : !rolesRead ? "unknown" : hasRole(role) ? "chosen" : "none")
        const listed = choice === "chosen" && setup !== "wallet_closed" && walletAccountsRead && walletAccounts.length > 0
                       ? (walletAccounts.some(a => Z.sameAccount(a.id, roleAccount(role))) ? "yes" : "no") : "unknown"
        return Object.assign({
            wallet: setup === "wallet_closed" ? "locked" : refreshedAt === 0 ? "unknown" : "open",
            choice: choice,
            listed: listed,
            autoRelay: autoRelay,
            autoDefend: attestationConfig.autoDefend === true,
            oracleAuto: oracle !== null && oracle !== undefined && oracle.auto === true,
            access: expiry && expiry.state ? expiry.state : "unknown",
            renewing: false,
            online: backendReady,
            busy: roleChanging || selectingRole !== "",
            reading: loading,
            opening: openLez !== null && openLez.state === "asking"
        }, extra || {})
    }

    // Whose page it is, in words, for the reasons a greyed action carries.
    function roleName(role) {
        return role === "curator" ? qsTr("curator") : role === "operator" ? qsTr("operator") : role === "oracle" ? qsTr("oracle")
             : role === "relayer" ? qsTr("relayer") : qsTr("depositor")
    }
    // What would refuse each role's sends, by role (zxmr_module's `able_roles`, able.rs): the wallet cannot sign as
    // the account, or it holds too little for a fee; and what each fee is. Empty until read, which stops nothing.
    property var able: ({})
    function readAble() {
        if (setup === "wallet_closed") return
        call("able_roles", [], function (err, a) { if (!err && a) client.able = a })
    }
    // Why `role` can send nothing now, or "": the first of what every one of its actions needs. `spends` (names of
    // spending.rs) are what the action sends: the account has to hold their fee.
    function roleReason(role, spends) {
        // The relayer's sends are monero_attestation_module's, but for two (PushCard's finalize, ForgeCard).
        if (role !== "relayer" && configProblem !== "") return configProblem
        if (setup === "wallet_closed") return qsTr("Unlock your LEZ wallet in the LEZ App first (top of this page).")
        if (!hasRole(role)) return qsTr("Select the %1's account first: at the top of this page.").arg(roleName(role))
        const check = role === "relayer" ? attestationCheck : verification ? verification.program : null
        // A check that could not read LEZ is made again on sending: it stops nothing here.
        if (check && check.ok === false && check.code !== "unreadable")
            return role === "relayer" ? qsTr("The attestation program failed its check, so nothing is sent to it. Choose another in Settings.")
                                      : qsTr("zXMR can't send right now: the bridge program failed its check. Choose another in Settings.")
        const a = able[role]
        // An answer about the account before this one says nothing of this one.
        if (!a || !Z.sameAccount(a.account, roleAccount(role))) return ""
        return a.reason || (spends || []).map(s => a.short[s] || "").find(t => t !== "") || ""
    }
    function readRoles(then) {
        call("role_accounts", [], function (err, r) {
            client.roles = err || !r ? ({}) : r
            client.rolesError = err || (!r ? qsTr("no answer") : "")
            client.rolesRead = client.rolesError === ""
            then()
        })
    }
    // monero_attestation_module's config (the relayer's account, what it does on its own, the attestation):
    // read before anything that waits on LEZ, so a locked wallet does not leave it unread.
    function readRelayerConfig(then) {
        callModule(attestationModule, "get_config", [], function (err, cfg) {
            client.attestationConfig = err ? ({}) : (cfg || {})
            client.attestationConfigError = err || ""
            client.attestationConfigRead = !err
            then()
        })
    }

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
    // { deposit, step, state, wallet, requestId, txid, error }: paying a
    // deposit from the Monero wallet app (zxmr_ui.rep).
    readonly property var pay: Z.parseOr(backend && backendReady ? backend.payJson : "", null)
    // Its proof, once its key is shared, by deposit: waiting for confirmations, then proving (proofsJson).
    readonly property var depositProofs: Z.parseOr(backend && backendReady ? backend.proofsJson : "", ({}))
    // What `depositId`'s payment is doing: being paid, else being proven, else how paying it ended; null for none.
    function payFlow(depositId) {
        const paying = pay && Z.num(pay.deposit) === Z.num(depositId) ? pay : null
        return paying && payBusy ? paying : depositProofs[String(depositId)] || paying
    }
    // monero.wallet.receive_address's answer.
    readonly property var chosenAddress: Z.parseOr(backend && backendReady ? backend.addressJson : "", null)
    // monero.accounts.manage's answer.
    readonly property var walletApp: Z.parseOr(backend && backendReady ? backend.manageJson : "", null)
    // Asking the Monero wallet app to let zxmr_module use the reserve wallet (zxmr_ui.rep: automateJson): the
    // words and what may be done next are the backend's (src/grant_logic.h).
    readonly property var automate: Z.parseOr(backend && backendReady ? backend.automateJson : "", null)
    // What the module's own read shows as granted follows each answer.
    onAutomateChanged: if (automate && automate.state !== "asking") readAutomation()

    // What is being read, said by the backend (read_logic.h; zxmr_ui.rep: readingJson):
    // { state: "idle" | "reading" | "failed", text, unanswered, done, total, waitedSec, syncing }. The words
    // are its; the view shows `readingText`.
    readonly property var reading: Z.parseOr(backend && backendReady ? backend.readingJson : "", null)
    readonly property string readingText: reading && reading.text ? reading.text : ""
    readonly property string readingState: reading && reading.state ? reading.state : "idle"
    // The read that got no answer, until it gets one, or "": the backend says when to read again.
    readonly property string readingUnanswered: reading && reading.unanswered ? reading.unanswered : ""
    // Read again what got no answer (`reads`: "<module>.<method>"): everything a refresh reads (and the
    // queries that follow it), then what only one page asked for. A page with such a read of its own listens
    // too. Balances alone are read as their periodic read does, which clears nothing.
    signal readAgain(var reads)
    readonly property var balanceReads: ["monero_attestation_module.relayer", "lez_core.get_balance", "lez_core.list_accounts",
                                         "zxmr_module.token", "zxmr_module.collateral"]
    readonly property Connections againWatch: Connections {
        target: client.backend
        ignoreUnknownSignals: true
        function onReadAgain(reads) { client.readAgain(reads) }
    }
    onReadAgain: reads => {
        if (Array.from(reads).every(r => balanceReads.includes(r))) readBalances()
        else refresh()
        if (curateMetaMissed) readCurateMeta()
        if (nodeNetwork !== "" && (nodeError !== "" || nodeInfoError !== "")) readNode(nodeNetwork)
        if (walletAccountsError !== "") readWalletAccounts()
        wordMoments(Object.keys(momentWanted).filter(k => momentTexts[k] === undefined))
    }

    // The LEZ App, where the person unlocks the wallet (open_logic.h): the request's answer
    // { state: "asking" | "ok" | "failed", error }, and whether the wallet is unlocked now, which
    // the backend reads every few seconds while a page that says it is locked watches (watchLezWallet).
    readonly property var openLez: Z.parseOr(backend && backendReady ? backend.openLezJson : "", null)
    readonly property bool lezWalletOpen: backend && backendReady ? backend.lezWalletOpen === true : false
    // The wallet was unlocked while the card said it is locked: read LEZ again.
    onLezWalletOpenChanged: if (lezWalletOpen && setup === "wallet_closed") refresh()

    // The Monero wallets a vault's reserve may come from, and the flow that opens
    // a vault with one (zxmr_ui.rep: reserveJson, vaultJson).
    readonly property var reserves: Z.parseOr(backend && backendReady ? backend.reserveJson : "", null)
    // The reserve account the person picked in the Monero wallet app: `{ state: "asking" | "ok" |
    // "cancelled" | "failed", wallet, address, network, error }`, null until asked. Nothing is preselected.
    readonly property var reservePick: Z.parseOr(backend && backendReady ? backend.reservePickJson : "", null)
    readonly property var reserveBalance: Z.parseOr(backend && backendReady ? backend.reserveBalanceJson : "", null)
    readonly property var vaultFlow: Z.parseOr(backend && backendReady ? backend.vaultJson : "", null)

    // zxmr_module's wallet_automation(): the reserve wallet's grant in
    // phi_monero_wallet_backend. null until read.
    property var automation: null
    property string automationError: ""
    // The Monero wallet app answered that it lets no module use a wallet, or not at all: nothing to ask it for. "" if it does.
    readonly property string cannotAutomate: automation !== null && automation.available === false
        ? qsTr("The Monero wallet app here can't automate a wallet. Check that it is running and up to date.") : ""
    // Why it is not known whether the node may use the reserve wallet, or cannot be: "" when it is.
    readonly property string accessProblem: cannotAutomate !== "" ? cannotAutomate : automation === null && automationError !== ""
        ? qsTr("Your node could not read the wallet's access. Check that the Monero wallet app is running.") : ""
    // What the banner says of when this node's access to the reserve wallet ends (wallet_automation's
    // `expiry`, worded in Rust): `{ state, wallet, expiresAt, when, title, text, kicker, canRenew, reason }`.
    // The last one read: a read that is under way, one that fails and the bridge being forgotten leave it
    // as it was, so the banner neither flickers nor moves; it is set only when it differs. null until read.
    property var expiry: null
    // Read again from time to time, so "in 3 days" does not go stale in an app left open; sooner while it could not
    // be read, as what waits for it is greyed out.
    readonly property Timer expiryClock: Timer {
        interval: client.accessProblem !== "" ? 20000 : 5 * 60 * 1000
        repeat: true
        running: !client.fixtureMode && client.configured
        onTriggered: client.readAutomation()
    }

    // Paying a redemption from the reserve wallet (zxmr_ui.rep, payoutJson), and the payments the
    // backend has a record of for this bridge (payoutsJson); null until read.
    readonly property var payout: Z.parseOr(backend && backendReady ? backend.payoutJson : "", null)
    readonly property var payouts: Z.parseOr(backend && backendReady ? backend.payoutsJson : "", null)
    readonly property bool payoutBusy: payout !== null && (payout.state === "working" || payout.state === "waiting")
    readonly property bool payBusy: pay !== null && (pay.state === "working" || pay.state === "waiting")

    readonly property QtObject fakeBackend: QtObject {
        property string payoutJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.payout
                                    ? JSON.stringify(client.fixture.walletApp.payout) : ""
        property string payoutsJson: ""
        function payRedemption(order) { client.calling("zxmr_ui.payRedemption", [order]) }
        function notePayout(order, txid) { client.calling("zxmr_ui.notePayout", [order, txid]) }
        function forgetPayout(order) { client.calling("zxmr_ui.forgetPayout", [order]) }
        function checkPayout() { client.calling("zxmr_ui.checkPayout", []) }
        // `walletApp.payouts`: the records, by redemption.
        function readPayouts(program) {
            client.calling("zxmr_ui.readPayouts", [program])
            const wa = (client.fixtureMode && client.fixture.walletApp) || {}
            payoutsJson = JSON.stringify({ state: "ok", error: "", program: program, payouts: wa.payouts || {} })
        }
        property string payJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.pay
                                 ? JSON.stringify(client.fixture.walletApp.pay) : ""
        property string proofsJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.proofs
                                    ? JSON.stringify(client.fixture.walletApp.proofs) : ""
        property string addressJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.address
                                     ? JSON.stringify(client.fixture.walletApp.address) : ""
        property string manageJson: ""
        property string reservePickJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.reservePick
                                         ? JSON.stringify(client.fixture.walletApp.reservePick) : ""
        property string readingJson: client.fixtureMode && client.fixture.reading ? JSON.stringify(client.fixture.reading) : ""
        signal readAgain(var reads)
        property string openLezJson: ""
        property string accountSelectJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.accountSelect
                                           ? JSON.stringify(client.fixture.walletApp.accountSelect) : ""
        // As the real backend does: it raises `lez.accounts.select`, and what answers decides. A fixture with a provider
        // (`walletApp.accountSelectProvider`: `{ state }`, the selection the backend publishes once the wallet's receipt is
        // read and its account is held) is picked at once, by the person in the wallet; with none, zXMR's own list opens
        // (`walletApp.accountSelectOwn`), as it does when intents_module answers `unavailable`.
        function selectAccount(role, network) {
            client.calling("zxmr_ui.selectAccount", [role, network])
            const wa = (client.fixtureMode && client.fixture.walletApp) || {}
            accountSelectJson = JSON.stringify({ role: role, state: "asking", via: "wallet" })
            const answer = wa.accountSelectProvider ? wa.accountSelectProvider : wa.accountSelectOwn
            if (answer) Qt.callLater(() => { if (accountSelectJson !== "") accountSelectJson = JSON.stringify(Object.assign({ role: role }, answer)) })
        }
        function pickAccount(ref) { client.calling("zxmr_ui.pickAccount", [ref]) }
        function cancelAccountSelect() { client.calling("zxmr_ui.cancelAccountSelect", []); accountSelectJson = "" }
        // Only the read that failed is made again: its failure stays, marked `retrying`, until the answer
        // (`walletApp.accountSelectRetry`, as selectAccount's); with none the test sets accountSelectJson itself.
        function retryAccountSelect() {
            client.calling("zxmr_ui.retryAccountSelect", [])
            if (accountSelectJson === "") return
            const wa = (client.fixtureMode && client.fixture.walletApp) || {}
            const again = Object.assign(JSON.parse(accountSelectJson), { retrying: true })
            accountSelectJson = JSON.stringify(again)
            if (wa.accountSelectRetry) Qt.callLater(() => { if (accountSelectJson !== "") accountSelectJson = JSON.stringify(Object.assign({ role: again.role }, wa.accountSelectRetry)) })
        }
        // What the backend answers to describeSetup: tests/fixtures/setup_states.json, found by the facts.
        property string setupJson: ""
        function describeSetup(role, factsJson) {
            client.calling("zxmr_ui.describeSetup", [role, factsJson])
            const facts = Object.assign(JSON.parse(factsJson), { role: role })
            const view = SF.answer(String(client.fixture.setupStates || ""), facts)
            if (view === undefined) { console.warn("setup fixture miss: " + Z.canonicalJson(facts)); return }
            const all = Z.parseOr(setupJson, ({}))
            all[role] = view
            setupJson = JSON.stringify(all)
        }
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
        function prove(deposit) { client.calling("zxmr_ui.prove", [deposit]) }
        function forgetProof(deposit) { client.calling("zxmr_ui.forgetProof", [deposit]); proofsJson = "" }
        function keepProofs(program) { client.calling("zxmr_ui.keepProofs", [program]) }
        function proveWithKey(order, txid, key) { client.calling("zxmr_ui.proveWithKey", [order, txid, key]) }
        function checkSend() { client.calling("zxmr_ui.checkSend", []) }
        function dismissPay() { client.calling("zxmr_ui.dismissPay", []); payJson = "" }
        function chooseAddress(label) { client.calling("zxmr_ui.chooseAddress", [label]); addressJson = JSON.stringify({ state: "asking" }) }
        function chooseReserve(network) { client.calling("zxmr_ui.chooseReserve", [network]); reservePickJson = JSON.stringify({ state: "asking" }) }
        function manageWallets() { client.calling("zxmr_ui.manageWallets", []); manageJson = JSON.stringify({ state: "asking" }) }
        property string automateJson: client.fixtureMode && client.fixture.walletApp && client.fixture.walletApp.automate
                                      ? JSON.stringify(client.fixture.walletApp.automate) : ""
        function automateWallet(wallet) { client.calling("zxmr_ui.automateWallet", [wallet]); automateJson = JSON.stringify({ state: "asking", wallet: wallet, canAsk: false, text: "" }) }
        function automateReserve(address, network) { client.calling("zxmr_ui.automateReserve", [address, network]); automateJson = JSON.stringify({ state: "asking", wallet: "", canAsk: false, text: "" }) }
        function checkAutomation(wallet) { client.calling("zxmr_ui.checkAutomation", [wallet]) }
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
            if (lezWatchers.length > 0) backend.watchLezWallet(true)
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
    // network, confirmations, wallet? }` (piconero as a decimal string). Each
    // goes out from a click, so Basecamp opens the wallet app's sheet at once.
    function payOrder(depositId, reserve, amount) {
        const v = vault(deposit(depositId).vault)
        // The wallet paid from last, if it has to be unlocked again.
        const last = [pay].concat(Object.values(depositProofs)).find(p => p && p.wallet)
        return { deposit: Z.num(depositId), reserve: reserve, amount: String(amount), network: config.network || "", program: programId,
                 confirmations: Z.num(market(v.market).params.min_confirmations), wallet: last ? last.wallet : "" }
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
    function proveAgain(depositId) { if (backend && backendReady) backend.prove(Z.num(depositId)) }
    function forgetProof(depositId) { if (backend && backendReady) backend.forgetProof(Z.num(depositId)) }
    // A payment from another wallet, proven with its transaction key once the attestation has it deep enough.
    function proveWithKey(depositId, reserve, amount, txid, key) {
        if (backend && backendReady) backend.proveWithKey(JSON.stringify(payOrder(depositId, reserve, amount)), txid, key)
    }
    function checkSend() { if (backend && backendReady) backend.checkSend() }
    function dismissPay() { if (backend && backendReady) backend.dismissPay() }
    // Paying a redemption of the operator's: an order is `{ redemption, reserve, address, amount }`
    // (piconero, decimal); the bridge's program and network are added here.
    function payoutOrder(order) {
        return JSON.stringify(Object.assign({ program: config.programId || "", network: config.network || "" }, order))
    }
    function payRedemption(order) { if (backend && backendReady) backend.payRedemption(payoutOrder(order)) }
    function notePayout(order, txid) { if (backend && backendReady) backend.notePayout(payoutOrder(order), txid) }
    function forgetPayout(order) { if (backend && backendReady) backend.forgetPayout(payoutOrder(order)) }
    function checkPayout() { if (backend && backendReady) backend.checkPayout() }
    function readPayouts() { if (backend && backendReady && config.programId) backend.readPayouts(config.programId) }
    // How deep the attestation has transaction `txid`: `done(error, { attested: { confirmations } | null })`.
    function evidence(txid, done) { callModule("monero_attestation_module", "evidence", [txid], done) }
    // Proofs of payments, by transaction: `{ "<txid>": { working, note, error } }`. Kept here, as a page's rows
    // come and go with what is due.
    property var proofs: ({})
    function setProof(txid, proof) { client.proofs = Object.assign({}, proofs, { [txid]: proof }) }
    // Prove what `txid` paid from the reserve of `vault`: a job. A transaction is accounted for once, so every
    // redemption noted as paid by it goes in the one proof. No key and no password: the reserve wallet's
    // grant gives them.
    function proveRedemption(vault, txid) {
        if (proofs[txid] && proofs[txid].working) return
        const noted = payouts && payouts.payouts ? payouts.payouts : {}
        const paid = redemptions.filter(r => Z.num(r.vault) === vault && ["Pending", "Defaulted"].indexOf(Z.tag(r.status)) >= 0
                                             && noted[String(r.id)] && noted[String(r.id)].txid === txid)
                                .map(r => ({ redemption: Z.num(r.id) }))
        setProof(txid, { working: true, note: "", error: "" })
        callJob("justify_spend", [vault, txid, JSON.stringify(paid), "", ""], function (err) {
            setProof(txid, { working: false, note: "", error: err || "" })
            if (!err) refresh()
        }, function (text) { setProof(txid, { working: true, note: text, error: "" }) })
    }
    function chooseAddress(label) {
        if (!backend || !backendReady) return false
        backend.chooseAddress(label)
        return true
    }
    // The person picks the reserve account in the Monero wallet app (reservePick answers).
    function chooseReserve() {
        if (!backend || !backendReady) return false
        backend.chooseReserve(config.network || "")
        return true
    }
    function manageWallets() {
        if (!backend || !backendReady) return false
        backend.manageWallets()
        return true
    }
    // The person lets zxmr_module use the reserve wallet `wallet` (one review in the Monero wallet app, which
    // opens the wallet itself if it is closed): `automate` answers. The scope and the words are the backend's.
    function automateWallet(wallet) {
        if (!backend || !backendReady) return false
        backend.automateWallet(wallet)
        return true
    }
    // The same for the wallet that holds the reserve address `address` (the backend finds it).
    function automateReserve(address) {
        if (!backend || !backendReady) return false
        backend.automateReserve(address, config.network || "")
        return true
    }
    // Read what the wallet app's automation status shows, after a failed or unconfirmed request.
    function checkAutomation(wallet) {
        if (!backend || !backendReady) return false
        backend.checkAutomation(wallet)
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
    // The wallet of the Monero wallet app whose primary address is the reserve `address`, as `reserves` lists them
    // (`{ name, open }`), or null.
    function walletOfReserve(address) {
        const list = reserves && reserves.wallets ? reserves.wallets : []
        return list.find(w => address !== "" && w.address === address) || null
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

    // The LEZ wallet is unlocked in the LEZ App, never here: zXMR asks Basecamp to bring
    // that app forward, and watches for the wallet to be unlocked.
    function openLezWallet() {
        if (!backend || !backendReady) return false
        backend.openLezWallet()
        return true
    }
    // `who` (an item that says the wallet is locked) wants the wallet watched, or no longer does. The backend
    // has one watch, on while anyone wants it: a page that closes does not stop the one that opens.
    property var lezWatchers: []
    function watchLezWallet(who, on) {
        lezWatchers = lezWatchers.filter(w => w !== who).concat(on ? [who] : [])
        if (backend && backendReady) backend.watchLezWallet(lezWatchers.length > 0)
    }
    function readReserveBalance(wallet) { if (backend && backendReady) backend.readReserveBalance(wallet) }
    // The estimated LEZ fee of one `spend` (a name of spending.rs): `done(fee)` in raw units of LGO, only once it is
    // read. For a form whose amount comes out of the same balance.
    function feeOf(spend, done) {
        call("spend_estimate", [JSON.stringify({ items: [{ spend: spend }] })], function (err, r) {
            if (!err && r && r.fee) done(String(r.fee))
        })
    }
    // The text the reserve wallet signs to open a vault in `marketId`:
    // `done(error, text)`.
    function reserveMessage(marketId, done) {
        call("reserve_message", [Z.num(marketId)], done)
    }

    function readAutomation(then) {
        call("wallet_automation", [], function (err, a) {
            client.automation = err ? null : a
            client.automationError = err || ""
            // A failed read says nothing new about the end of the access: it stays as it was.
            if (!err) {
                const e = a && a.expiry ? a.expiry : null
                if (JSON.stringify(e) !== JSON.stringify(client.expiry)) client.expiry = e
            }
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

    // ── Jobs: the calls that send ───────────────────────────────────────

    // zxmr_module runs its calls that send to LEZ or build a proof (submit,
    // register_vault, prove_deposit, register_deposit_key_image,
    // register_handover_key_image, justify_spend, report_spend, initialize,
    // create_token, feed_create, feed_post, forge_header) as background jobs,
    // one after the other, so a long one holds nothing else back. Each answers
    // at once `{ ok: true, result: job }`, job being `{ job (a number), kind,
    // label, state ("queued" | "running" | "done" | "failed"), text (a sentence
    // for the person: "Sending request deposit to LEZ: waiting for its block
    // (12 s)"), step, ahead, queuedAt, startedAt, finishedAt, elapsedMs,
    // result, error }`. `job_status(job)` reads the same shape: once the state
    // is "done", `result` is what the call used to return; once "failed",
    // `error` is why. Arguments that do not parse still fail at once as
    // `{ ok: false, error }`. A reply that is no job (an older module that
    // blocked) is taken as the call's final answer.
    //
    // callJob(method, args, done, progress) makes such a call and follows its
    // job: it asks job_status every `jobPollMs`, says the job's `text` to
    // `progress(text)` (optional) and to `jobText`, and ends with
    // `done(error, result, job)` exactly as `call` did when the call blocked:
    // `error` null and the result, or the job's error; `job` (a third argument
    // a caller may ignore) is the job's last status, whose `sent` says the
    // blocks its transactions are in ("Included in LEZ block 1234"). The polls are reads like
    // any, so nothing else is held back meanwhile. A poll that gets no answer is
    // asked again, up to `jobPollFailuresTolerated` in a row; one more and the
    // job is given up on, in words that say it may have gone through. Nothing
    // is called back once the view has closed.
    property int jobPollMs: 1000
    property int jobPollFailuresTolerated: 5
    readonly property int jobStartTimeoutMs: 30000
    readonly property int jobPollTimeoutMs: 20000

    // The text of each job being followed, by the order they were started:
    // `{ "<n>": text }`. Several can be live at once (the pages' calls and the
    // oracle's); `jobText` is the newest one's, "" while none is.
    property var jobTexts: ({})
    property int jobSeq: 0
    readonly property string jobText: {
        let newest = 0, text = ""
        for (const k of Object.keys(jobTexts))
            if (Number(k) > newest && jobTexts[k] !== "") { newest = Number(k); text = jobTexts[k] }
        return text
    }
    function setJobText(n, text) {
        const t = Object.assign({}, jobTexts)
        if (text === null) delete t[n]
        else t[n] = text
        client.jobTexts = t
    }

    readonly property Component jobTimer: Component {
        Timer {
            property var action
            running: true
            repeat: false
            onTriggered: { const a = action; destroy(); a() }
        }
    }

    function isJob(v) {
        return v !== null && typeof v === "object" && typeof v.job === "number" && typeof v.state === "string"
    }

    function callJob(method, args, done, progress) {
        const life = client.life
        const n = ++jobSeq
        let failedPolls = 0
        const end = function (err, result, job) {
            if (!life.alive) return
            setJobText(n, null)
            done(err, result, job)
        }
        const say = function (job) {
            if (!life.alive) return
            const text = job.text ? String(job.text) : ""
            setJobText(n, text)
            if (progress && text !== "") progress(text)
        }
        // A job read: over (done, failed) or to be asked again.
        const settle = function (job) {
            if (job.state === "done") end(null, job.result === undefined ? null : job.result, job)
            else if (job.state === "failed") end(job.error ? String(job.error) : qsTr("It failed."), null)
            else { say(job); poll(job.job) }
        }
        const poll = function (id) {
            if (!life.alive) return
            jobTimer.createObject(client, { interval: jobPollMs, action: function () {
                if (!life.alive) return
                call("job_status", [id], function (err, job) {
                    if (!life.alive) return
                    if (err || !isJob(job)) {
                        if (++failedPolls > jobPollFailuresTolerated) {
                            end(qsTr("Your node stopped answering while this ran. It may still have gone through: check its result before trying again.")
                                + (err ? " (" + qsTr("last answer: %1").arg(err) + ")" : ""), null)
                        } else {
                            poll(id)
                        }
                        return
                    }
                    failedPolls = 0
                    settle(job)
                }, jobPollTimeoutMs)
            } })
        }
        call(method, args, function (err, started) {
            if (err || !isJob(started)) { end(err, started); return }
            settle(started)
        }, jobStartTimeoutMs)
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
        if (method === "role_accounts" || method === "account_change" || method === "choose_account") return roleFixtureReply(method, args)
        if (method.indexOf("curate_") === 0 || method === "operate_view" || method === "use_view" || method === "overview" || method === "address_of") return curateFixtureReply(method, args)
        if (method.indexOf("headers_") === 0) return headersFixtureReply(method, args)
        const calls = fixture.calls || {}
        // A job a fixture scripts (`calls.jobs[method]`, the replies job_status gives in turn).
        if (method === "job_status") return fixtureJobStatus(args[0])
        if ((calls.jobs || {})[method] !== undefined) return fixtureJobStart(method, calls.jobs[method])
        if (method === "forge_status" || method === "forge_header") return forgeFixtureReply(method)
        if (method === "get") {
            const found = ((calls.records || {})[args[0]] || []).filter(r => Z.num(r.id) === Z.num(args[1]))
            return [null, found.length ? found[0] : null]
        }
        if (method === "list") return [null, (calls.records || {})[args[0]] || []]
        if (method === "collateral") {
            const c = ((calls.collateral || {})[String(args[0])] || {})[String(args[1])]
            if (c === undefined) return [qsTr("market %1 has no collateral %2").arg(args[0]).arg(args[1]), null]
            // `balances`: what each holder has of it, by account, for those that differ.
            const held = (c.balances || {})[Z.hex(args[2])]
            return [null, held === undefined ? c : Object.assign({}, c, { holder: Z.hex(args[2]), balance: held })]
        }
        if (method === "token") {
            const t = (calls.token || {})[String(args[0])]
            if (t === undefined) return [qsTr("unknown market %1").arg(args[0]), null]
            // As the module: with no holder named and no depositor's account, the token alone.
            const held = args[1] || ((roleFixtureReply("role_accounts", [])[1] || {}).user || {}).account
            return [null, held ? t : Object.assign({}, t, { holder: null, holding: null, holdingAddress: null, holdingExists: false, balance: null })]
        }
        // The feeds are the chain's; which one this account posts (`mine`, and what it keeps fresh) is its own.
        if (method === "oracle_status" && calls.oracle_status && calls.oracle_status.feeds) {
            const poster = Z.hex(((roleFixtureReply("role_accounts", [])[1] || {}).oracle || {}).account || "")
            const st = Object.assign({}, calls.oracle_status, { account: poster })
            st.feeds = calls.oracle_status.feeds.map(f => Z.hex(f.source) === poster ? Object.assign({}, f, { mine: true })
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

    // The roles' accounts in a fixture: `calls.role_accounts` if it has them, else the ones `get_config`'s
    // `accounts` holds (a role it does not name has none: the old single `account` is no role's, as the
    // module reads a config). A change is allowed unless `calls.account_change` says otherwise (by role), and `choose_account` keeps it.
    property var fixtureRoles: ({})
    function roleFixtureReply(method, args) {
        const calls = fixture.calls || {}
        const base = calls.get_config || {}
        const real = a => a && !/^0*$/.test(a)
        const rolesNow = function () {
            if (calls.role_accounts && calls.role_accounts.error === undefined) return Object.assign({}, calls.role_accounts, fixtureRoles)
            const out = ({})
            for (const r of ["curator", "operator", "oracle", "user"]) {
                const own = (base.accounts || {})[r]
                out[r] = fixtureRoles[r] ? fixtureRoles[r]
                       : real(own) ? { account: own, source: "chosen" } : { account: "", source: "none" }
            }
            return out
        }
        // A module that cannot answer: `calls.role_accounts` is `{ error }`.
        if (method === "role_accounts" && calls.role_accounts && calls.role_accounts.error !== undefined && Object.keys(calls.role_accounts).length === 1)
            return [calls.role_accounts.error, null]
        if (method === "role_accounts") return [null, rolesNow()]
        // The wallet's `{ ref, kind, label }` is for the account that was picked.
        const given = String(args[1]).trim().charAt(0) === "{" ? accountSelect.account : args[1]
        const change = Object.assign({ role: args[0], from: (rolesNow()[args[0]] || {}).account || "", to: given, ok: true, refusal: "", warnings: [] },
                                     (calls.account_change || {})[args[0]] || {})
        if (method === "account_change") return [null, change]
        if (!change.ok) return [change.refusal, null]
        if (args[0] !== "relayer") fixtureRoles[args[0]] = { account: given, source: "chosen" }
        return [null, { change: change, roles: rolesNow() }]
    }

    // A fixture's jobs. A call listed in `fixture.calls.jobs` (by method) answers with a job
    // `{ job: n, state: "queued", text }` and `job_status` then gives the listed replies in turn,
    // each poll the next and the last again from then on: a job `{ state, text, result | error }`
    // (what the module gives under `result`), or `{ error }` alone for a poll that fails. A call
    // that is not listed answers as it did when it blocked: the fixture's reply is the final one.
    property var fixtureJobs: ({})
    property int fixtureJobSeq: 0
    function fixtureJobStart(method, script) {
        const id = ++fixtureJobSeq
        fixtureJobs[id] = { method: method, polls: script, next: 0 }
        return [null, { job: id, kind: method, state: "queued", text: qsTr("Waiting to start") }]
    }
    function fixtureJobStatus(id) {
        const j = fixtureJobs[id]
        if (j === undefined) return [qsTr("no job %1: the fixture did not start it").arg(id), null]
        const v = j.polls[Math.min(j.next++, j.polls.length - 1)]
        if (v && v.error !== undefined && v.state === undefined) return [v.error, null]
        return [null, Object.assign({ job: id, kind: j.method }, v)]
    }

    // ── The curator's logic (zxmr_module's curate_*) ─────────────────────

    // What the Curate pages and the Open a market wizard show that is not in a
    // record, and each instruction a curator may send, are zxmr_module's: it
    // answers from the records it last read (`records`), so the view asks and
    // shows (CurateQuery). `curate_meta` is read once, when a page needs it.
    property var curateMeta: null
    property bool curateMetaAsked: false
    property bool curateMetaMissed: false
    function readCurateMeta() {
        if (curateMeta !== null || curateMetaAsked) return
        curateMetaAsked = true
        call("curate_meta", [], function (err, m) {
            client.curateMetaMissed = !!err
            if (err) { client.curateMetaAsked = false; return }
            client.curateMeta = m
        })
    }
    // The module answers `curate_meta` for the network it is set to (a test network's timelock starts
    // at 10 minutes, typed in minutes): read again, if it was read, when the network changes.
    readonly property string metaNetwork: config.network || ""
    onMetaNetworkChanged: {
        const had = curateMetaAsked
        curateMeta = null
        curateMetaAsked = false
        if (had) readCurateMeta()
    }
    // The context every one of those calls takes with its question, and the time it is asked at (`now`).
    readonly property var curateEnv: ({ names: names, meta: tokenMeta, oracle: oracle, account: curatorAccount, network: config.network || "",
                                       attestation: attestationFresh ? Z.attestationClock(attestation) : null })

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

    // ── Moments, in the time zone of Settings ───────────────────────────

    // The zone is zxmr_module's config `timeZone` ("" the machine's own, "UTC", or an IANA name), and the
    // module words every moment in it (timefmt.rs): `momentText(ms)` is what it said of `ms`, "12 Jan 2027,
    // 15:05 CET", or "" until it has said it (the binding that asked is evaluated again then). A change of
    // the zone asks again for every moment held, and each text is replaced as its answer comes, so what
    // is on screen is never blanked meanwhile. A fixture words them in UTC.
    readonly property string timeZone: config.timeZone || ""
    property var momentTexts: ({})
    property var momentWanted: ({})
    property var momentQueue: []
    function momentText(ms) {
        const n = Z.num(ms)
        if (!(n > 0)) return ""
        const key = String(n)
        const held = momentTexts[key]
        if (held === undefined && momentWanted[key] === undefined) {
            momentWanted[key] = true
            momentQueue.push(key)
            Qt.callLater(askMoments)
        }
        return held === undefined ? "" : held
    }
    function askMoments() {
        const keys = momentQueue
        momentQueue = []
        wordMoments(keys)
    }
    // Ask for the texts of `keys` (ms as strings), and keep them.
    function wordMoments(keys) {
        if (keys.length === 0) return
        const keep = function (texts) {
            const held = Object.assign({}, client.momentTexts)
            for (let i = 0; i < keys.length; ++i) held[keys[i]] = texts[i]
            client.momentTexts = held
        }
        if (fixtureMode) {
            keep(keys.map(k => Z.fixtureMoment(k)))
            return
        }
        const zone = timeZone
        call("headers_times", [Date.now(), JSON.stringify(keys.map(k => ({ at: Number(k), tense: "moment" })))], function (err, texts) {
            // What the answer was for is the zone now, and it came whole.
            if (!err && Array.isArray(texts) && texts.length === keys.length && zone === client.timeZone) keep(texts)
        })
    }
    onTimeZoneChanged: wordMoments(Object.keys(momentTexts))

    // ── Reads ───────────────────────────────────────────────────────────

    function refresh() {
        if (loading) return
        client.loading = true
        client.error = ""
        call("get_config", [], function (err, cfg) {
            if (err) { finish(err); return }
            client.config = cfg || {}
            // Nothing is kept of a bridge that was set before: its markets would be read on.
            if (!configured) forgetBridge()
            // The roles' accounts are the module's config, and the relayer's the attestation module's: read
            // first, whether or not the bridge is set up and whether or not the LEZ wallet is open.
            readRoles(function () {
                readRelayerConfig(function () {
                    // Not set up: Settings writes the attestation's settings too, so a failure to read them shows.
                    if (!configured) {
                        finish(attestationConfigError === "" ? "" : qsTr("Could not read the attestation's settings: %1").arg(attestationConfigError))
                        return
                    }
                    call("state", [], function (err2, st) {
                        // Not set up: the attestation is still read, for Relay.
                        if (err2 && Z.setupCode(err2) !== "") { readAttestation(function () { finish(err2) }); return }
                        if (err2) { finish(err2); return }
                        client.head = st
                        readAttestation(readRecords)
                    })
                })
            })
        })
    }

    // The attestation monero_attestation_module's config (readRelayerConfig) names: an
    // error there leaves the bridge readable.
    function readAttestation(then) {
        {
            const err = attestationConfigError
            if (err || !attestationProgram) {
                client.attestation = null
                setAttestationError(err)
                readVerification(then)
                return
            }
            callModule(attestationModule, "attestation", [""], function (err2, att) {
                client.attestation = err2 ? null : att
                client.attestationAt = client.now
                setAttestationError(err2)
                readDisputes(function () {
                    readStanding(function () {
                        // The window is read on its own: the rows stand as their reads come in.
                        askHeaders()
                        if (forgeWanted) readForge()
                        readVerification(then)
                    })
                })
            })
        }
    }

    // The configured account's stake on a FraudProof attestation
    // (`relayer("", "")`: { staked, amount, status, pending, … }); null on
    // an Unchecked one, or without an account. And the account's native
    // balance (lez_core, read only), which stakes and bonds are paid from:
    // null until read.
    property var standing: null
    property var accountBalance: null
    // `quiet` (the periodic read, readBalances): a read that fails leaves what was read last, and an
    // account changed meanwhile drops the answer, so nothing flips to "not read" or shows another account's.
    // When the attestation was read: how far behind it is goes by it, so an old answer says nothing of that.
    property real attestationAt: 0
    readonly property bool attestationFresh: fixtureMode || now - attestationAt < 120000
    function readHead() {
        const program = attestationProgram
        if (program === "" || attestationConfigError !== "") return
        callModule(attestationModule, "attestation", [""], function (err, att) {
            if (err || !att || client.attestationProgram !== program) return
            client.attestationAt = client.now
            if (JSON.stringify(att) !== JSON.stringify(client.attestation)) client.attestation = att
        })
    }
    function readStanding(then, quiet) {
        if (!fraudProof || !attestationConfig.account) { client.standing = null; client.accountBalance = null; then(); return }
        const account = attestationConfig.account
        callModule(attestationModule, "relayer", ["", ""], function (err, r) {
            const stale = quiet && attestationConfig.account !== account
            if (!stale && !(quiet && err)) client.standing = err ? null : r
            callModule("lez_core", "get_balance", [account, true], function (err2, b) {
                const bad = err2 || b === null || b === undefined
                if (!stale && !(quiet && bad)) client.accountBalance = bad ? null : String(b)
                then()
            })
        })
    }

    // ── The balances, read again by themselves ──────────────────────────

    // What changes on chain without this app acting (a transfer into the account, a stake that settles)
    // is read again every `autoReadMs`, and when a page is switched to: the relayer's stake and balance,
    // every market's zXMR balance, the roles' collateral balances, the wallet's accounts' balances and the
    // price feeds (a price's age follows the clock, so a price posted since has to be read too).
    // A quiet read: no loading state, nothing cleared, a failed read keeps the last value. Only one is
    // under way at a time (lez_core answers one call at a time and can stall), none while the full
    // `refresh()` runs or the LEZ wallet is locked. A fixture is read only if it sets `autoReadMs`.
    readonly property int autoReadMs: fixtureMode ? (fixture.autoReadMs || 0) : 15000
    property bool balancesReading: false
    property real balancesStartedAt: 0
    function readBalances(minGapMs) {
        if (autoReadMs <= 0 || balancesReading || loading || refreshedAt === 0 || setup === "wallet_closed") return
        const started = Date.now()
        if (minGapMs && started - balancesStartedAt < minGapMs) return
        balancesReading = true
        balancesStartedAt = started
        readAble()
        readHead()
        const life = client.life
        const end = function () { if (life.alive) client.balancesReading = false }
        readStanding(function () {
            readTokens(function () {
                readCollaterals(function () { readOracle(function () { readWalletAccounts(end, true) }, true) }, true)
            }, true)
        }, true)
    }
    readonly property Timer balancesPoll: Timer {
        interval: Math.max(client.autoReadMs, 1)
        repeat: true
        running: client.autoReadMs > 0 && client.refreshedAt > 0 && client.setup !== "wallet_closed"
        onTriggered: client.readBalances()
    }

    // The stake and the readiness the Relay pages share (Stakes.js).
    readonly property var stakeState: S.stakeState(standing, fraudParams, now, attestationMs)
    readonly property var readiness: ({
        account: attestationConfig.account || "", fraud: fraudParams, standing: stakeState,
        balance: accountBalance, autoRelay: autoRelay, fees: able.relayer ? able.relayer.fees : null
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

    // Push the headers the attestation lacks up to `height`, then stop. The module runs the push as a
    // job of its own (`push_headers`, v0.3.8, answers at once), so this starts it and then reads its
    // progress (`push_status`) every 2 s until it ends: `pushStatus` is the last answer; `done(err, r)`
    // comes when it ends, `r` the heights pushed `{ from, to }` (claimed under FraudProof, submitted
    // under Unchecked), `err` its `lastError`. `pushCancel` stops it after the transaction in flight.
    property var pushStatus: null
    // What the module says automatic pushing is doing (push_status's `autoRelay`, v0.3.11), null before it is
    // read and from a module that does not say; and whether the push that runs is autoRelay's own catch-up.
    readonly property var autoStatus: pushStatus && pushStatus.autoRelay ? pushStatus.autoRelay : null
    readonly property bool pushAuto: pushing && pushStatus !== null && pushStatus.auto === true
    property var pushEnded: null
    property bool pushReading: false
    // The job this client started: a status of an older one (a read begun before the push did) is not its end.
    property real pushJob: 0
    // Reads of `push_status` in a row that got no answer, while a push shows as running. The view never
    // takes its last answer for the push's state for good: from `pushSilentAfter` reads on it says that the
    // attestation module isn't answering (the words are zxmr_module's: headers_push_text, stage "silent"),
    // and asks again, more slowly, until it does.
    property int pushUnanswered: 0
    readonly property int pushSilentAfter: 3
    readonly property bool pushSilent: pushing && pushUnanswered >= pushSilentAfter
    // When the read in flight began (ms): one whose answer never comes does not stop the next for good.
    property real pushReadAt: 0
    readonly property int pushReadStaleMs: 30000
    property int pushRetryMs: 2000
    function pushHeaders(height, done) {
        client.pushing = true
        client.pushStatus = null
        client.pushJob = 0
        client.pushUnanswered = 0
        client.pushEnded = done
        callModule(attestationModule, "push_headers", [height], function (err, r) {
            if (err && String(err).indexOf("catching up on its own") >= 0) {
                // autoRelay's catch-up runs: that is the push, and this view follows it (no second push was started).
                client.pushEnded = null
                client.pushing = true
                readPush()
                done("auto: " + err, null)
                return
            }
            if (err) {
                client.pushing = false
                client.pushEnded = null
                done(err, null)
                return
            }
            client.pushJob = r && r.job !== undefined ? Z.num(r.job) : 0
            readPush()
        })
    }

    // Do `action` once, in `ms`, unless the client is gone.
    function retryLater(ms, action) {
        const life = client.life
        jobTimer.createObject(client, { interval: ms, action: function () { if (life.alive) action() } })
    }

    // One read of the push job's status; reads again while it runs. A push already under way when the
    // app opens (it outlives the view) is taken up here: `pushing` is true until it ends. A read that gets
    // no answer is made again (every 2 s, every 4 s once `pushSilent`) for as long as the push shows as
    // running: the view does not keep a push going, or stop asking, on the strength of an old answer.
    function readPush() {
        if (pushReading && Date.now() - pushReadAt < pushReadStaleMs) return
        pushReading = true
        const mine = Date.now()
        pushReadAt = mine
        callModule(attestationModule, "push_status", [], function (err, s) {
            // The answer of a read that was given up on (a newer one began) is not this client's now.
            if (mine !== client.pushReadAt) return
            client.pushReading = false
            if (err || !s) {
                if (client.pushing) {
                    client.pushUnanswered = client.pushUnanswered + 1
                    retryLater(client.pushSilent ? 2 * client.pushRetryMs : client.pushRetryMs, readPush)
                }
                return
            }
            client.pushUnanswered = 0
            if (s.running !== true && client.pushEnded && Z.num(s.job) < client.pushJob) { retryLater(500, readPush); return }
            client.pushStatus = s
            if (s.running === true) {
                client.pushing = true
                retryLater(client.pushRetryMs, readPush)
                return
            }
            const ended = client.pushEnded
            const wasPushing = client.pushing
            client.pushEnded = null
            client.pushing = false
            if (!wasPushing) return
            const heights = s.heightsDone ? { from: Z.num(s.heightsDone.from), to: Z.num(s.heightsDone.to) } : { from: 0, to: 0 }
            if (s.state !== "failed") submitted("push_headers", heights)
            refresh()
            if (ended) ended(s.state === "failed" ? (s.lastError || qsTr("The push failed.")) : null,
                             Object.assign({ cancelled: s.state === "cancelled" }, heights))
        }, 15000)
    }

    // Finalize the account's own headers whose challenge windows have passed, which automatic pushing
    // does by itself (zxmr_module's `finalize_headers`, a job): `{ headers, text }`.
    function finalizeHeaders(done) {
        callJob("finalize_headers", [], function (err, r, job) {
            if (!err) submitted("finalize_headers", r)
            refresh()
            done(err, r, job)
        })
    }

    // Stop the push after the transaction in flight (`push_cancel`); what was sent stays sent.
    function pushCancel(done) {
        callModule(attestationModule, "push_cancel", [], function (err) { if (done) done(err) })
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
    // What forge_header's job says it is doing while it runs ("" otherwise).
    property string forgeText: ""

    // Push a false header (a person's decision: the page confirms what it costs first). It makes a
    // throwaway relayer account, funds it from this account, stakes it and claims a false sibling
    // of Monero's next block, which takes about a minute (`forge_header`, a job).
    function pushFalseHeader(done) {
        client.forging = true
        client.forged = null
        client.forgeText = ""
        callJob("forge_header", [], function (err, r) {
            client.forging = false
            client.forgeText = ""
            if (!err) {
                client.forged = r
                submitted("forge_header", r)
                refresh()
            }
            done(err, r)
        }, function (text) { client.forgeText = text })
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

    // What the bridge held, once it cannot be read (no program is set, or it
    // is not set up): nothing stale stays on screen.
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
        client.curatorCollaterals = ({})
        client.userCollaterals = ({})
        client.oracle = null
        client.oracleError = ""
        client.automation = null
        client.automationError = ""
        // Not `expiry`: the wallet's grant is the Monero wallet app's, not the bridge's.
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
        readAccountLabels()
        if (configured) readAble()
        if (refreshAgain) {
            client.refreshAgain = false
            refresh()
        }
    }

    // Every record, by kind, in one call; then each market's token.
    function readRecords() {
        call("records", [], function (err, rs) {
            if (err) { finish(err); return }
            const r = rs || {}
            client.vaults = r.vault || []
            client.deposits = r.deposit || []
            client.redemptions = r.redemption || []
            client.recordsAt = Date.now()
            client.handovers = r.handover || []
            // The records carry no prices: each collateral's is its feed's, so the
            // feeds are read before the markets are shown.
            client.rawMarkets = r.market || []
            readOracle(function () { readTokens() })
        })
    }

    // The markets as the bridge holds them (no prices: they are the feeds').
    property var rawMarkets: []

    // `quiet` (readBalances): `then` follows in place of the next step of the refresh; what could not be
    // read keeps the value it had.
    function readTokens(then, quiet) {
        const found = ({})
        const ids = markets.map(m => Z.num(m.id))
        let left = ids.length, failed = ""
        const done = then || function () { readCollaterals() }
        if (left === 0) {
            if (!quiet) {
                client.tokens = found
                client.tokensError = ""
            }
            done()
            return
        }
        for (const id of ids) {
            call("token", [id, ""], function (err, t) {
                if (err) failed = failed || err
                else found[String(id)] = t
                if (--left === 0) {
                    client.tokens = quiet ? Object.assign({}, client.tokens, found) : found
                    if (!quiet || failed === "") client.tokensError = failed
                    done()
                }
            })
        }
    }

    // Each listed collateral of each market: the operator's balance of it (`collaterals`, for the
    // Operate pages), the curator's (`curatorCollaterals`, for the wizard's stake), the depositor's
    // (`userCollaterals`, for the mint's bond) and the market's escrow. A collateral that cannot be
    // read is left out; a role with no account reads none, and roles that share one read it once.
    property var curatorCollaterals: ({})
    property var userCollaterals: ({})
    function readCollaterals(then, quiet) {
        const wanted = []
        for (const m of markets)
            (m.collaterals || []).forEach((c, i) => { if (!c.retired) wanted.push([Z.num(m.id), i]) })
        const op = operatorAccount, cur = curatorAccount, user = userAccount
        const found = ({ "": ({}) })
        for (const a of [op, cur, user]) found[a] = ({})
        const holders = Object.keys(found).filter(a => a !== "")
        let left = wanted.length * holders.length
        const done = function () {
            // A quiet read keeps the balance of a collateral it could not read.
            const kept = (held, a) => quiet ? Object.assign({}, held, found[a]) : found[a]
            client.collaterals = kept(client.collaterals, op)
            client.curatorCollaterals = kept(client.curatorCollaterals, cur)
            client.userCollaterals = kept(client.userCollaterals, user)
            if (then) then(); else readOperatorWallet()
        }
        if (left === 0) { done(); return }
        for (const w of wanted) for (const a of holders) {
            call("collateral", [w[0], w[1], a], function (err, c) {
                if (!err && c) found[a][w[0] + "/" + w[1]] = c
                if (--left === 0) done()
            })
        }
    }

    // The depositor's balance of collateral `index` of `market`, for reading
    // ("" if not read).
    function balanceOf(market, index) {
        const c = market ? userCollaterals[Z.num(market.id) + "/" + Z.num(index)] : null
        return c ? collateral(market, index, c.balance) : ""
    }

    // The reserve wallet: is it automated, and until when (wallet_automation)? An account that operates a
    // vault waits for it (its Dashboard says it); for any other the read goes on after the read is done, so
    // no screen waits on it (Relay and Curate show only its banner). An error leaves the rest, and what
    // was known stays until a read replaces it.
    function readOperatorWallet() {
        if (mine(vaults, "operator").length === 0) {
            finish("")
            readAutomation()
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

    // The list of heights is zxmr_module's (`headers_view`, headers_store.rs): it reads Monero's
    // blocks (monero_node_module) and what the attestation holds at each height
    // (monero_attestation_module `headers`) in the background, from the moment this client first
    // asks, and keeps every height read, so following Monero or LEZ re-draws from what it holds.
    // This asks for the window (`headersFollow`, `headersShown`) and keeps the answer: the rows with
    // every word of them, the window, the newest header on LEZ and what is being read. It asks again
    // every few seconds while the page shows, and when what it passes changes. The window grows by
    // a page each time the list is scrolled to its end (`moreHeaders`).
    property bool headersWanted: false
    property string headersFollow: "monero"
    readonly property int headersPage: 20
    property int headersShown: headersPage
    property var headersView: null
    // The window the module chose: { from, to }, or null before the node answers; whether older
    // heights exist; the newest header on LEZ (a pending one included); Monero's newest block.
    readonly property var headersWindow: headersView ? headersView.window : null
    readonly property bool headersMore: headersView ? headersView.more === true : false
    readonly property var lezNewest: headersView ? headersView.lezTop : null
    readonly property var moneroTop: headersView ? headersView.moneroTop : null
    readonly property int nodeHeight: headersView && headersView.nodeHeight ? headersView.nodeHeight : 0
    // The attestation's side: "ok" or "failed" (`lezError`, the module's words); `headersBusy` says
    // in words that it is busy and the rows wait for it.
    readonly property string lez: headersView ? headersView.lez : "ok"
    readonly property string lezError: headersView && headersView.lezError ? headersView.lezError : ""
    readonly property string headersBusy: headersView && headersView.busy ? headersView.busy : ""
    readonly property string headersError: headersView && headersView.error ? headersView.error : ""
    readonly property bool headersReading: headersView === null || headersView.reading === true
    readonly property string headersNetwork: attestationConfig.network || config.network || ""

    property int headersAsked: 0
    property bool headersRetry: false

    onHeadersWantedChanged: askHeaders()
    onHeadersFollowChanged: askHeaders()
    onHeadersShownChanged: askHeaders()
    onAttestationChanged: askHeaders()
    onSuspiciousChanged: { askHeaders(); resolveAddresses(suspicious.map(c => c.relayer)) }
    onPushingChanged: askHeaders()

    // The list reached its end: a page more, read on demand.
    function moreHeaders() {
        if (!headersMore) return
        headersShown += headersPage
    }

    // Read what failed again (`retry`), now.
    function readHeaders() {
        headersRetry = true
        askHeaders()
    }

    // What the module is asked: the window, and what only this side knows (the clock, the attestation's
    // tip, the disputes that await a move). A fixture's `headersScenario` names which of its chains it reads.
    function headersEnv() {
        const att = attestation
        const env = { follow: headersFollow, shown: headersShown, visible: headersWanted, retry: headersRetry,
                      pushing: pushing, now: fixtureMode && fixture.now ? fixture.now : Date.now(),
                      tip: att && att.chain ? att.chain.tip : null,
                      advancedAt: att ? attestationMs(att.stalls.advanced_at) : 0,
                      suspicious: suspicious, fraud: fraudParams !== null,
                      answers: answers.items.length > 0 ? answers.items : undefined }
        if (fixtureMode) env.scenario = fixture.headersScenario || ""
        return env
    }

    function askHeaders() {
        // A fixture answers for a page that shows, not for the one in the background.
        if (!headersNetwork || attestation === null || (fixtureMode && !headersWanted)) return
        Qt.callLater(function () {
            if (!life.alive || (client.fixtureMode && !client.headersWanted)) return
            const mine = ++client.headersAsked
            const env = client.headersEnv()
            client.headersRetry = false
            call("headers_view", [JSON.stringify(env)], function (err, v) {
                if (mine !== client.headersAsked || err) return
                client.headersView = v
            })
        })
    }

    // While the page shows: the same question every few seconds, for what the worker has read since.
    readonly property Timer headersPoll: Timer {
        interval: 3000
        repeat: true
        running: !client.fixtureMode && client.headersWanted
        onTriggered: client.askHeaders()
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

    // The same but for what only the time moves (a price's age, the wait before the next try): every
    // reader of `oracle` is made anew when it is set, so a quiet read leaves it then.
    function sameOracle(a, b) {
        const still = (k, v) => ["now", "ageMs", "retryInMs"].indexOf(k) >= 0 ? undefined
            : k === "error" && v ? { message: v.message, failures: v.failures } : v
        return JSON.stringify(a, still) === JSON.stringify(b, still)
    }

    function readOracle(then, quiet) {
        if (quiet && !configured) { then(); return }
        call("oracle_status", [], function (err, st) {
            if (quiet && (err || sameOracle(st, client.oracle))) { then(); return }
            // The error before the feeds go, so that there is always one or the other.
            if (!err) client.oracle = st
            // Not set up: the setup card says so, not an error here.
            client.oracleError = Z.setupCode(err) !== "" ? "" : (err || "")
            if (err) client.oracle = null
            // Each collateral's price is its feed's.
            const priced = Z.withFeedPrices(client.rawMarkets, client.oracle)
            if (JSON.stringify(priced) !== JSON.stringify(client.markets)) client.markets = priced
            if (then) then()
        })
    }

    // The feed of XMR in `quote` ("native" or a token definition, hex) for this
    // account, with no price yet: `done(err, feed)`.
    function feedCreate(quote, done) {
        callJob("feed_create", [quote], function (err, feed, job) {
            if (!err) {
                submitted("feed_create", feed)
                readOracle()
            }
            done(err, feed, job)
        })
    }

    // Post `price` (the quote's base units per XMR, a decimal string) to `feed`
    // (hex), which this account posts.
    function feedPost(feed, price, done) {
        callJob("feed_post", [Z.hex(feed), String(price)], function (err, r, job) {
            if (!err) {
                submitted("feed_post", r)
                refresh()
            }
            done(err, r, job)
        })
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

    // The records `field` names the account of the role that field belongs to (curator, operator or
    // the depositor, `user`): the ones that are this app's, as the role it is acting as.
    function mine(records, field) {
        const me = field === "curator" ? curatorAccount : field === "operator" ? operatorAccount : userAccount
        return records.filter(r => Z.sameAccount(r[field], me))
    }

    // An account as the LEZ App shows it: its name (the label the person gave it there, else "Account 7VDm")
    // and its base58 address shortened, "Relayer · 7VDm7Y…oain". Hex is never shown. `address` is the
    // `{ address, short, name }` zxmr_module gave beside the id in the record the account is from
    // (`curatorAddress` next to `curator`); an id the client holds alone (a role's account, a relayer
    // of another module's list) is asked of the module (`addressBook`), and has only its name until it answers.
    function nameOf(acct, address) {
        return Z.nameOf(acct, accountNames, addressInfo(acct, address))
    }
    // Just its name, and just its short address.
    function accountName(acct, address) { return Z.accountName(acct, accountNames, addressInfo(acct, address)) }
    function addressOf(acct, address) { const a = addressInfo(acct, address); return a ? a.short : "" }
    // The whole address, as copied.
    function fullAddressOf(acct, address) { const a = addressInfo(acct, address); return a ? a.address : "" }
    function addressInfo(acct, address) { return address || addressBook[Z.hex(acct)] || null }

    // zxmr_module's `address_of` for each account this client holds without its address: by account (hex),
    // `{ address, short, name }`. The accounts of the roles and the relayer's are asked as they are read, the
    // relayers another module names as they come (`resolveAddresses`).
    property var addressBook: ({})
    property var addressAsked: ({})
    function resolveAddresses(accounts) {
        for (const a of accounts) {
            const h = Z.hex(a)
            if (h === "" || /^0*$/.test(h) || addressBook[h] !== undefined || addressAsked[h] === true) continue
            addressAsked[h] = true
            const life = client.life
            call("address_of", [h, "{}"], function (err, r) {
                if (!life.alive) return
                if (err || !r || r.ok !== true) { delete client.addressAsked[h]; return }
                const next = Object.assign({}, client.addressBook)
                next[h] = { address: r.address, short: r.short, name: r.name }
                client.addressBook = next
            })
        }
    }
    readonly property var heldAccounts: [curatorAccount, operatorAccount, oracleAccount, userAccount, relayerAccount, attestationProgram]
    onHeldAccountsChanged: resolveAddresses(heldAccounts)
    // The labels of the accounts this app acts as, read from the open wallet (lez_core's labels): by account (hex).
    // Kept while the wallet is locked, so a name that was read does not turn into the default.
    property var accountLabels: ({})
    readonly property var accountNames: Object.assign({}, names, accountLabels)
    function readAccountLabels() {
        if (setup === "wallet_closed") return
        const seen = ({})
        const ids = ["curator", "operator", "oracle", "user", "relayer"].map(roleAccount).filter(a => a !== "" && !seen[a] && (seen[a] = true))
        const life = client.life
        for (const id of ids) {
            callModule("lez_core", "get_all_labels_for_account", [id, false], function (err, labels) {
                if (!life.alive || err || !labels || typeof labels === "string" || typeof labels.length !== "number") return
                const text = Array.from(labels).filter(l => typeof l === "string" && l !== "").join(", ")
                if (text === (accountLabels[id] || "")) return
                const next = Object.assign({}, accountLabels)
                if (text === "") delete next[id]; else next[id] = text
                client.accountLabels = next
            })
        }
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
        return c ? Z.tokenLabel(c.spec.token, tokenMeta, c.spec.tokenAddress) : "?"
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
    // account is kept, or none (the all-zero account) if it has none: the relayer
    // selects it on Relay. `attestationImageId`, if
    // given, is the devnet build that module checks the attestation
    // against (empty: the reviewed build it ships).
    function configure(cfg, attestation, done, attestationImageId) {
        // zxmr_module's other settings (allowMutable) are kept.
        call("configure", [JSON.stringify(Object.assign({}, config, cfg))], function (err) {
            if (err) { done(err); return }
            // Its other settings (autoRelay, batch, allowMutable) are kept. Its watcher goes on with an
            // attestation: checking claims costs nothing, and only a person challenges one.
            const att = Object.assign({}, attestationConfig, {
                network: cfg.network,
                account: attestationConfig.account || noAccount,
                attestation: attestation
            })
            if (attestation) att.autoWatch = true
            if (attestationImageId !== undefined) att.expectedImageId = attestationImageId
            callModule(attestationModule, "configure", [JSON.stringify(att)], function (err2) {
                if (loading) client.refreshAgain = true
                else refresh()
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
            callJob("create_token", [id], function (err2) {
                if (err2 && String(err2).indexOf("exists already") < 0) { done(err2, null); return }
                done("", id)
            })
        })
    }

    // Send a plan of zxmr_module's `curate_plan` (what the person confirmed): the
    // market's token first when it names one (an OpenMarket), then the instruction.
    // `done(err, note)`: the reason it did not go through, in words, or "" and what
    // to tell the person: the state of its transaction and what it did ("Included in
    // LEZ block 1234: market 1 is open."; Z.sentNote).
    function sendPlan(p, done) {
        const submitIt = function (tokenFor) {
            submitJson(p.title, p.instruction, function (err, result, job) {
                if (err) {
                    done(tokenFor !== null ? qsTr("The token of market %1 is made, but the market is not opened: %2").arg(tokenFor).arg(err) : err, "")
                    return
                }
                let note = Z.sentNote(p, result, job)
                // The market took another id than the token was made for
                // (someone opened one in between): the token is not its.
                if (tokenFor !== null && result && result.id !== undefined && Z.num(result.id) !== tokenFor)
                    note = Z.sentNote({ outcome: "" }, null, job)
                        + " " + qsTr("The market took id %1, but its token was made for market %2: create market %1's token before anyone mints.").arg(result.id).arg(tokenFor)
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

    // `quiet` (readBalances): only once the list has been read, a failed read keeps it, and an account
    // whose balance could not be read keeps the balance it had.
    function readWalletAccounts(then, quiet) {
        if (walletAccountsReading) { if (quiet && then) then(); return }
        if (quiet && !walletAccountsRead) { if (then) then(); return }
        if (!quiet) walletAccountsReading = true
        const life = client.life
        const finish = function (accounts, err) {
            if (!life.alive) return
            if (quiet && err) { if (then) then(); return }
            walletAccounts = accounts
            // No wallet open is no failure: the picker says to open one.
            walletAccountsError = Z.setupCode(err) === "wallet_closed" ? "" : err
            if (!quiet) walletAccountsReading = false
            walletAccountsRead = true
            if (then) then()
        }
        callModule("lez_core", "list_accounts", [], function (err, list) {
            if (err) { finish([], err); return }
            const had = ({})
            if (quiet) for (const w of walletAccounts) had[w.id] = w.balance
            const found = (list || []).filter(a => a.is_public).map(a => ({ id: Z.hex(a.account_id), balance: had[Z.hex(a.account_id)] || "" })).slice(0, 24)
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

    // ── Selecting an account for a role ─────────────────────────────────

    // The backend's selection (zxmr_ui.rep: accountSelectJson), in the shape of the draft LIP's
    // `lez.accounts.select`: `{ role, state: "asking" | "choosing" | "ok" | "cancelled" | "failed",
    // via: "wallet" | "zxmr", request, accounts: [{ ref, kind, label }], account (hex, once picked), ref, kind, label,
    // entry: { ref, kind, label }, note, error }`. `via`: the LEZ wallet offered the accounts (it provides the intent)
    // or zXMR listed them (none does).
    readonly property var accountSelect: Z.parseOr(backend && backendReady ? backend.accountSelectJson : "", null)
    // The role being chosen for ("" when none): its page's dialog is open meanwhile.
    property string selectingRole: ""
    // What choosing the account picked would do (zxmr_module's account_change): `{ role, from, to,
    // ok, refusal, warnings }`. `ok` with warnings waits for the person's "Change anyway"; without
    // them the change is made at once. A refusal says why not and nothing is changed.
    property var roleChange: null
    property string roleChangeError: ""
    property bool roleChanging: false

    // Start choosing the account `role` (curator, operator, oracle, user or relayer) acts as: the
    // LEZ wallet's public accounts are listed, nothing preselected.
    function selectAccount(role) {
        selectingRole = role
        roleChange = null
        roleChangeError = ""
        roleChanging = false
        calling("select_account", [role])
        if (backend && backendReady) backend.selectAccount(role, config.network || "")
        else roleChangeError = bridged ? qsTr("The app is not connected to your node yet: try again in a moment.")
                                       : qsTr("This view is not running in Basecamp: there is no wallet to ask.")
    }
    // "Check again" in the dialog: a read that failed (`retry`) is read again in place, the dialog as it is; any other
    // failure asks again from the start.
    function retrySelect() {
        if (selectingRole === "") return
        if (accountSelect && accountSelect.retry === true && backend && backendReady) backend.retryAccountSelect()
        else selectAccount(selectingRole)
    }
    // The person picked one of the accounts listed (`ref`); what it would do is asked next.
    function pickAccount(ref) {
        roleChange = null
        roleChangeError = ""
        if (backend && backendReady) backend.pickAccount(ref)
    }
    function cancelSelect() {
        selectingRole = ""
        roleChange = null
        roleChangeError = ""
        roleChanging = false
        if (backend && backendReady) backend.cancelAccountSelect()
    }
    onAccountSelectChanged: {
        const s = accountSelect
        if (selectingRole === "" || !s || s.role !== selectingRole || s.state !== "ok" || !s.account || roleChanging || roleChange !== null) return
        previewChange(s.account)
    }
    // The account picked, as the module is given it: what the wallet gave (`{ ref, kind, label }`) when it is for this
    // account, so the module names it by its label and keeps the ref and the label with the role's choice; else its hex.
    function pickedAccount(role, account) {
        const s = accountSelect
        return s && s.role === role && s.account === account && s.entry ? JSON.stringify(s.entry) : account
    }
    function previewChange(account) {
        const role = selectingRole
        roleChanging = true
        const life = client.life
        call("account_change", [role, pickedAccount(role, account)], function (err, c) {
            if (!life.alive || selectingRole !== role) return
            roleChanging = false
            if (err) { roleChangeError = err; return }
            roleChange = c
            if (c && c.ok && (c.warnings || []).length === 0) applyChange()
        })
    }
    // Make the change `roleChange` describes (it was allowed; its warnings were seen).
    function applyChange() {
        if (!roleChange || !roleChange.ok || roleChanging && roleChangeError !== "") return
        const role = roleChange.role, to = roleChange.to
        // The person saw these warnings and clicked "Change anyway": zxmr_module is given them back, reads the change
        // again, and refuses if what it leaves behind is no longer what was shown.
        const shown = JSON.stringify(roleChange.warnings || [])
        roleChanging = true
        const life = client.life
        call("choose_account", [role, pickedAccount(role, to), shown], function (err) {
            if (!life.alive) return
            roleChanging = false
            if (err) { roleChangeError = err; return }
            selectingRole = ""
            roleChange = null
            if (backend && backendReady) backend.cancelAccountSelect()
            // The account shows at once: a refresh already under way may be waiting for LEZ, and read the role before it changed.
            const readChosen = role === "relayer" ? readRelayerConfig : readRoles
            readChosen(function () {
                if (loading) client.refreshAgain = true
                else refresh()
            })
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
        callJob("submit", [json], function (err, result, job) {
            if (!err) {
                submitted(what, result)
                refresh()
            }
            done(err, result, job)
        })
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
}
