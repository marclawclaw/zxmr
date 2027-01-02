import QtQuick
import QtQuick.Window

import Logos.Theme

import "../qml"

// Renders every screen from a fixture and saves each as a PNG, offscreen:
//
//   QT_QPA_PLATFORM=offscreen QML_XHR_ALLOW_FILE_READ=1 \
//     qml -I <logos-design-system>/src/qml tests/Shots.qml -- <fixture.json> <out dir>
//
// Each screen twice: <out>/<screen>.png with the fixture's extras (what the
// screens look like once the gaps are filled), and <out>/gaps/<screen>.png
// without them (what the real build shows today). Exits 0 when all are
// written, 1 on any QML warning or failure.
Window {
    id: win
    width: 1280
    height: 1000
    visible: true
    color: "black"

    readonly property var args: {
        const a = Qt.application.arguments
        const i = a.indexOf("--")
        return i >= 0 ? a.slice(i + 1) : a.slice(-2)
    }
    readonly property string fixturePath: args[0]
    readonly property string outDir: args[1]
    // Optional: only the screens whose name matches this pattern.
    readonly property var only: args.length > 2 ? new RegExp(args[2]) : null

    // Paying deposit 17 from the Monero wallet app, as zxmr_ui's backend
    // reports it (payJson): waiting on the person's review, a payment that
    // may have gone out, paid with its key declined, paid with the proof
    // refused.
    readonly property string paidTx: "4a1f0c6f6b2d8e3a9c5b7d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1a"
    readonly property var pays: ({
        review: { deposit: 17, step: "review", state: "waiting", wallet: "main", requestId: "s4", txid: "", error: "" },
        uncertain: { deposit: 17, step: "review", state: "uncertain", wallet: "main", requestId: "s4", txid: "", error: "the send is committing" },
        key: { deposit: 17, step: "txkey", state: "cancelled", wallet: "main", requestId: "s4", txid: paidTx, error: "cancelled" },
        confirm: { deposit: 17, step: "confirm", state: "working", wallet: "main", requestId: "s4", txid: paidTx, error: "", confirmations: 1, needed: 3 },
        prove: { deposit: 17, step: "prove", state: "failed", wallet: "main", requestId: "s4", txid: paidTx,
                 error: "monero_attestation_module: the transaction has 3 confirmations, 10 needed" }
    })

    // Every screen at a desktop width beside the sidebar, and at a phone's
    // (390, the switcher over the content); a few at a tablet's (700). `setup`
    // renders with no config stored, `noAttestation` with none configured,
    // `fraud` with a FraudProof attestation (forged claims flagged on
    // Headers, and the Disputes page; `stake`: the account's stake active,
    // leaving or slashed, for Stakes),
    // `pay` with that step of paying from the Monero wallet app, `manual`
    // with the reserve wallet not automated.
    readonly property var screens: [
        { name: "overview", screen: "overview", height: 2250 },
        { name: "overview-phone", screen: "overview", height: 4000, width: 390 },
        { name: "use-markets", screen: "markets", height: 900 },
        { name: "use-market", screen: "market/1", height: 1000 },
        { name: "use-deposit", screen: "deposit/17", height: 1100 },
        { name: "use-deposit-review", screen: "deposit/17", pay: "review", height: 1200 },
        { name: "use-deposit-uncertain", screen: "deposit/17", pay: "uncertain", height: 1300 },
        { name: "use-deposit-key", screen: "deposit/17", pay: "key", height: 1300 },
        { name: "use-deposit-confirm", screen: "deposit/17", pay: "confirm", height: 1300 },
        { name: "use-deposit-prove", screen: "deposit/17", pay: "prove", height: 1300 },
        { name: "use-deposits", screen: "deposits", height: 700 },
        { name: "use-redeem", screen: "redeem", height: 1000 },
        { name: "use-tokens", screen: "tokens", height: 900 },
        { name: "use-tokens-send", screen: "tokens", send: true, height: 1300 },
        { name: "operate", screen: "operate", persona: "operate", height: 1500 },
        { name: "operate-activities", screen: "operate/activities", persona: "keyimage", height: 1300 },
        { name: "operate-parameters", screen: "operate/parameters", persona: "operate", height: 1500 },
        { name: "operate-balances", screen: "operate/balances", persona: "operate", height: 1300 },
        { name: "operate-open", screen: "operate/open", persona: "approved", height: 1900 },
        { name: "operate-pending", screen: "operate", persona: "applicant", height: 800 },
        { name: "operate-manual", screen: "operate", persona: "operate", manual: true, height: 1500 },
        { name: "operate-open-reserve-before", screen: "operate/open", persona: "approved", reserve: "before", height: 1900 },
        { name: "operate-open-reserve-after", screen: "operate/open", persona: "approved", reserve: "after", height: 1900 },
        { name: "operate-open-reserve-declined", screen: "operate/open", persona: "approved", reserve: "declined", height: 1900 },
        { name: "curate", screen: "curate", persona: "curate", height: 1500 },
        { name: "curate-parameters", screen: "curate/parameters", persona: "curate", height: 3600 },
        { name: "curate-balances", screen: "curate/balances", persona: "curate", height: 1500 },
        { name: "curate-operators", screen: "curate/operators", persona: "curate", height: 1700 },
        // A row opened: a waiting operator (Approve), an approval ready to execute (Execute, Cancel), one on the timelock (Cancel).
        { name: "curate-operators-open-waiting", screen: "curate/operators", persona: "curate", open: "42ba71c77bea2bee92a84110f60fd4b5dd8a7b804c668b8587b92ace831252f4", height: 1900 },
        { name: "curate-operators-open-ready", screen: "curate/operators", persona: "curate", open: "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c", height: 1900 },
        { name: "curate-operators-open-proposed", screen: "curate/operators", persona: "curate", open: "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc", height: 1900 },
        { name: "curate-none", screen: "curate", height: 900 },
        { name: "curate-not-curator", screen: "curate/operators", browse: true, height: 1700 },
        { name: "curate-wizard-1", screen: "curate", persona: "curate", wizard: 0, height: 1300 },
        { name: "curate-wizard-2-fees", screen: "curate", persona: "curate", wizard: 1, height: 1000 },
        { name: "curate-wizard-3-ratios", screen: "curate", persona: "curate", wizard: 2, height: 1000 },
        { name: "curate-wizard-4-bonds", screen: "curate", persona: "curate", wizard: 3, height: 1100 },
        { name: "curate-wizard-5-penalties", screen: "curate", persona: "curate", wizard: 4, height: 1000 },
        { name: "curate-wizard-6-amounts", screen: "curate", persona: "curate", wizard: 5, height: 1000 },
        { name: "curate-wizard-7-periods", screen: "curate", persona: "curate", wizard: 6, height: 1900 },
        { name: "curate-wizard-8-confirmations", screen: "curate", persona: "curate", wizard: 7, height: 1000 },
        { name: "relay", screen: "headers", height: 2400 },
        { name: "relay-unset", screen: "headers", noAttestation: true, height: 700 },
        { name: "relay-headers-fraud", screen: "headers", fraud: true, height: 2400 },
        { name: "relay-headers-waiting-stake", screen: "headers", fraud: true, auto: "waiting_stake", height: 2400 },
        { name: "relay-headers-catching-up", screen: "headers", fraud: true, stake: "active", auto: "catching_up", height: 2400 },
        { name: "relay-disputes", screen: "disputes", fraud: true, height: 2100 },
        { name: "relay-disputes-devnet", screen: "disputes", height: 700 },
        { name: "relay-stakes", screen: "stakes", fraud: true, height: 1500 },
        { name: "relay-stakes-active", screen: "stakes", fraud: true, stake: "active", height: 1700 },
        { name: "relay-stakes-leaving", screen: "stakes", fraud: true, stake: "leaving", height: 1700 },
        { name: "relay-stakes-devnet", screen: "stakes", height: 700 },
        { name: "relay-oracle", screen: "oracle", persona: "feed", height: 1500 },
        { name: "relay-oracle-none", screen: "oracle", height: 800 },
        { name: "settings", screen: "settings", height: 900 },
        { name: "setup", screen: "markets", setup: true, height: 900 },
        { name: "use-markets-tablet", screen: "markets", height: 1300, width: 700 },
        { name: "operate-tablet", screen: "operate", persona: "operate", height: 2400, width: 700 },
        { name: "use-markets-phone", screen: "markets", height: 1700, width: 390 },
        { name: "use-market-phone", screen: "market/1", height: 2300, width: 390 },
        { name: "use-deposit-phone", screen: "deposit/17", height: 2400, width: 390 },
        { name: "use-deposit-review-phone", screen: "deposit/17", pay: "review", height: 2700, width: 390 },
        { name: "use-deposit-uncertain-phone", screen: "deposit/17", pay: "uncertain", height: 2700, width: 390 },
        { name: "use-deposit-key-phone", screen: "deposit/17", pay: "key", height: 2700, width: 390 },
        { name: "use-deposits-phone", screen: "deposits", height: 1000, width: 390 },
        { name: "use-redeem-phone", screen: "redeem", height: 2000, width: 390 },
        { name: "use-tokens-phone", screen: "tokens", height: 1800, width: 390 },
        { name: "use-tokens-send-phone", screen: "tokens", send: true, height: 2600, width: 390 },
        { name: "operate-phone", screen: "operate", persona: "operate", height: 3200, width: 390 },
        { name: "operate-open-phone", screen: "operate/open", persona: "approved", height: 3800, width: 390 },
        { name: "operate-manual-phone", screen: "operate", persona: "operate", manual: true, height: 3300, width: 390 },
        { name: "curate-phone", screen: "curate", persona: "curate", height: 4200, width: 390 },
        { name: "curate-parameters-phone", screen: "curate/parameters", persona: "curate", height: 6200, width: 390 },
        { name: "curate-balances-phone", screen: "curate/balances", persona: "curate", height: 2600, width: 390 },
        { name: "curate-operators-phone", screen: "curate/operators", persona: "curate", height: 3600, width: 390 },
        { name: "curate-operators-open-phone", screen: "curate/operators", persona: "curate", open: "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c", height: 4200, width: 390 },
        { name: "relay-phone", screen: "headers", height: 3900, width: 390 },
        { name: "relay-headers-fraud-phone", screen: "headers", fraud: true, height: 3900, width: 390 },
        { name: "relay-disputes-phone", screen: "disputes", fraud: true, height: 3300, width: 390 },
        { name: "relay-stakes-phone", screen: "stakes", fraud: true, stake: "active", height: 3000, width: 390 },
        { name: "relay-oracle-phone", screen: "oracle", persona: "feed", height: 3200, width: 390 },
        { name: "settings-phone", screen: "settings", height: 1300, width: 390 },
        { name: "setup-phone", screen: "markets", setup: true, height: 1300, width: 390 },
        // The setup block at the top of a role's page, state by state: the LEZ wallet locked (the account kept), no account
        // chosen, the node's access to the reserve ending, and on a phone.
        { name: "operate-locked", screen: "operate", persona: "operate", locked: true, height: 700 },
        { name: "operate-none", screen: "operate", none: true, height: 700 },
        { name: "operate-access-soon", screen: "operate", persona: "operate", access: "soon", height: 900 },
        { name: "operate-access-expired", screen: "operate", persona: "operate", access: "expired", height: 900 },
        { name: "relay-locked", screen: "headers", locked: true, height: 700 },
        { name: "relay-none", screen: "headers", none: true, height: 700 },
        { name: "curate-locked", screen: "curate", persona: "curate", locked: true, height: 700 },
        { name: "operate-locked-phone", screen: "operate", persona: "operate", locked: true, height: 900, width: 390 },
        { name: "operate-access-soon-phone", screen: "operate", persona: "operate", access: "soon", height: 1300, width: 390 }
    ]
    property var fixture: null
    property int index: -1
    property bool gaps: false
    property int failures: 0
    property var view: null

    // Every role acts as `account` ("" for none), as a config whose `accounts` names them all.
    function asAll(f, account) {
        f.calls.get_config.account = account
        f.calls.get_config.accounts = { curator: account, operator: account, oracle: account, user: account }
    }

    function load() {
        const xhr = new XMLHttpRequest()
        xhr.open("GET", Qt.resolvedUrl("file://" + fixturePath), false)
        xhr.send()
        fixture = JSON.parse(xhr.responseText)
        // What the module answers to the curator's calls, made from these records.
        const calls = new XMLHttpRequest()
        calls.open("GET", Qt.resolvedUrl("file://" + fixturePath.replace(/[^/]*$/, "curate_calls.json")), false)
        calls.send()
        fixture.curateCalls = JSON.parse(calls.responseText)
        // Relay · Headers' answers, made by zxmr_module's own code (headers_calls.json, beside the fixture).
        fixture.headersCalls = String(Qt.resolvedUrl("file://" + fixturePath.replace(/[^/]*$/, "headers_calls.json")))
        fixture.setupStates = String(Qt.resolvedUrl("file://" + fixturePath.replace(/[^/]*$/, "setup_states.json")))
        // Relay · Headers' "Try the protocol": what zxmr_module's forge_status and forge_header say (forge_calls.json).
        const forge = new XMLHttpRequest()
        forge.open("GET", Qt.resolvedUrl("file://" + fixturePath.replace(/[^/]*$/, "forge_calls.json")), false)
        forge.send()
        fixture.forgeCalls = JSON.parse(forge.responseText)
    }

    // The fixture's attestation as a FraudProof one, with the claims the
    // module finds false and this account's disputes.
    function fraudProof(f) {
        const att = f.modules.monero_attestation_module
        att.attestation.config.pow = f.fraudProof.pow
        att.suspicious_headers = f.fraudProof.suspicious_headers
        att.disputes = f.fraudProof.disputes
        att.headers = f.fraudProof.headers
        att.relayer = f.fraudProof.relayer
        att.stake = f.fraudProof.stake
        // The account holds 20 LGO: enough to stake and to post bonds.
        f.modules.lez_core.get_balance.answers[att.get_config.account] = "20000000000"
    }

    // The relayer's stake as `status` says (active, leaving, slashed): what Stakes shows.
    function staked(f, status) {
        f.modules.monero_attestation_module.relayer = { relayer: f.modules.monero_attestation_module.get_config.account, staked: true,
            amount: "3200000000", status: status, pending: status === "active" ? 2 : 0, claimed: 7, finalized: 5, actsFor: null,
            since: f.now - 20 * 3600 * 1000 }
    }

    // Automatic pushing as push_status (monero_attestation_module v0.3.11) says it: waiting for the stake, or a
    // catch-up of its own under way.
    function autoRelay(f, how) {
        const att = f.modules.monero_attestation_module
        att.get_config.autoRelay = true
        const idle = { job: 0, state: "idle", running: false, cancelling: false, total: null, sent: 0, remaining: 0, auto: false }
        const say = (state, why, extra) => Object.assign({ enabled: true, state: state, why: why || null, reason: null, error: null,
                                                           behind: null, failures: 0, nextInMs: null, held: false, at: 1 }, extra || {})
        if (how === "waiting_stake")
            att.push_status = Object.assign(idle, { autoRelay: say("waiting", "not_staked") })
        else
            att.push_status = { job: 4, state: "running", running: true, cancelling: false, total: 1836, sent: 312, remaining: 1524, transactions: 312,
                                failed: 0, auto: true, autoRelay: say("catching_up", null, { behind: 1524 }) }
    }

    // The reserve account's card: the wallet picked and not yet allowed, allowed (the status shows it), or declined.
    function reserve(f, how) {
        const w = f.walletApp.reserve.wallets.find(x => x.name === "reserve-north")
        f.walletApp.reservePick = { state: "ok", wallet: w.name, address: w.address, network: "regtest", error: "" }
        const asked = { wallet: w.name, module: "zxmr_module", scope: "duties", purpose: "p", error: "", checked: true, canAsk: true, fallback: false, shown: null }
        if (how !== "after") f.calls.wallet_automation = { available: true, module: "zxmr_module", grants: [], wallet: null, error: "zxmr_module has no automation grant in phi_monero_wallet_backend" }
        if (how === "after")
            f.walletApp.automate = Object.assign(asked, { state: "granted", shown: { scope: "duties", open: true },
                text: "Your node may use reserve-north to do the reserve's duties (it sends no Monero), without your password. reserve-north is a hot wallet while this stands." })
        if (how === "declined")
            f.walletApp.automate = Object.assign(asked, { state: "declined", text: "You declined. The wallet app's status shows no access for your node to reserve-north, so it cannot sign for the reserve. Ask again whenever you want it." })
    }

    // The node's access to the reserve wallet in `state` (soon, urgent, expired), in zxmr_module's words (expiry.json).
    function accessEnding(f, state) {
        const xhr = new XMLHttpRequest()
        xhr.open("GET", Qt.resolvedUrl("file://" + fixturePath.replace(/[^/]*$/, "expiry.json")), false)
        xhr.send()
        f.calls.wallet_automation.expiry = JSON.parse(xhr.responseText)[state]
    }

    function fixtureFor(s) {
        const f = JSON.parse(JSON.stringify(fixture))
        if (s.persona) win.asAll(f, f.personas[s.persona])
        if (s.none) {
            win.asAll(f, "")
            f.modules.monero_attestation_module.get_config.account = ""
        }
        if (s.locked) f.calls.state = { error: "wallet_closed: LEZ gave no account at ab: is the LEZ wallet unlocked and synced?" }
        if (s.access) accessEnding(f, s.access)
        if (s.setup) f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
        if (s.noAttestation) {
            const att = f.modules.monero_attestation_module
            att.get_config.attestation = ""
            att.attestation = { error: "no attestation program configured" }
        }
        if (s.fraud) fraudProof(f)
        if (s.stake) staked(f, s.stake)
        if (s.auto) autoRelay(f, s.auto)
        if (s.reserve) reserve(f, s.reserve)
        if (s.pay) f.walletApp = ["confirm", "prove"].includes(s.pay) ? { proofs: { 17: pays[s.pay] } } : { pay: pays[s.pay] }
        if (s.manual) f.calls.wallet_automation = { available: true, module: "zxmr_module", grants: [], wallet: null,
                                                    error: "zxmr_module has no automation grant in phi_monero_wallet_backend" }
        if (s.send) {
            f.walletApp.accountSelectProvider = { state: "ok", via: "wallet", account: "73e29454bd930074942b1784b43dc4a57a669751871b38c92f2c7293e06a9720", label: "Oracle" }
            f.calls.sends = [{ id: 2, market: 1, outcome: "sending", title: "Sending 0.2 zXMR-1 to Oracle · 8pFqcm…B9aK", detail: "Waiting for LEZ.", when: "2026-12-15 11:04 UTC" },
                             { id: 1, market: 1, outcome: "sent", title: "Sent 0.1 zXMR-1 to Oracle · 8pFqcm…B9aK", detail: "Included in LEZ block 1234, fee 0.000362 LGO", when: "2026-12-15 11:00 UTC" }]
        }
        if (gaps) delete f.extras
        return f
    }

    Component { id: mainComponent; Main {} }

    function child(item, name) {
        if (item.objectName === name) return item
        for (let i = 0; i < item.children.length; ++i) {
            const r = child(item.children[i], name)
            if (r) return r
        }
        return null
    }

    function next() {
        if (view) { view.destroy(); view = null }
        index++
        if (index >= screens.length) {
            if (gaps) { console.log("shots: done, " + failures + " failures"); Qt.exit(failures ? 1 : 0); return }
            gaps = true
            index = 0
        }
        const s = screens[index]
        if (only && !only.test(s.name)) { next(); return }
        win.width = s.width || 1280
        win.height = s.height
        // As Basecamp does (ThemeManager::followViewWidth): type and touch
        // sizes follow the view's width class.
        Theme.viewWidth = win.width
        view = mainComponent.createObject(win.contentItem, { fixture: fixtureFor(s), width: win.width, height: win.height })
        settle.restart()
    }

    Timer {
        id: settle
        interval: 600
        onTriggered: {
            const s = win.screens[win.index]
            if (win.view.client.loading) { restart(); return }
            win.view.show(s.screen)
            if (s.browse) win.child(win.view, "curateView").browse = true
            // (an account, in hex: a row is keyed by it, and none shows it)
            if (s.open !== undefined) win.child(win.view, "curateOperatorsPage").list.openKey = s.open
            if (s.send) {
                win.child(win.view, "sendFrom0").clicked()
                win.child(win.view, "chooseRecipient").clicked()
                win.child(win.view, "sendAmount").text = "0.05"
                sendReview.restart()
            } else if (s.wizard !== undefined) wizardPoll.begin()
            else grab.restart()
        }
    }

    // The Send form once the module has answered what is typed: its review, open.
    Timer {
        id: sendReview
        interval: 100
        onTriggered: {
            const review = win.child(win.view, "sendZxmr")
            if (!review.possible && !win.gaps) { restart(); return }
            win.child(review, "sendZxmrAsk").clicked()
            grab.restart()
        }
    }

    // Curate's Open a market wizard at step `s.wizard`, the native token with its feed picked: it
    // opens when the module's constants are read, its feed list when the module has answered the
    // draft, and the next screen waits for each, so this polls.
    Timer {
        id: wizardPoll
        interval: 100
        repeat: true
        property int stage: 0
        property int ticks: 0
        function begin() { stage = 0; ticks = 0; start() }
        onTriggered: {
            const s = win.screens[win.index]
            const page = win.child(win.view, "curateDashboardPage"), w = page.wizard
            if (++ticks > 100) { console.error("shots: the wizard did not get there: " + s.name); win.failures++; stop(); grab.restart(); return }
            if (stage === 0) {
                if (!w.visible) { page.openButton.clicked(); return }
                const box = w.draft !== null ? win.child(w.body, "wizFeed0") : null
                if (box === null || box.options.length < 2) return
                const at = box.options.findIndex(o => o.value === win.view.client.feeds[1].account)
                box.currentIndex = at
                box.activated(at)
                stage = 1
            } else if (stage === 1) {
                // The feed is checked and the answer is in.
                if (!w.canGoOn) return
                for (let i = 0; i < s.wizard; ++i) w.go(i + 1)
                stage = 2
            } else if (stage === 2) {
                // One more tick, for the answer to the step shown.
                stage = 3
            } else {
                stop()
                grab.restart()
            }
        }
    }

    Timer {
        id: grab
        interval: 500
        onTriggered: {
            const s = win.screens[win.index]
            const path = win.outDir + (win.gaps ? "/gaps/" : "/") + s.name + ".png"
            // (an open dialog lives in the window's overlay, outside the view)
            const from = s.wizard !== undefined ? win.contentItem : win.view
            from.grabToImage(function (result) {
                if (!result.saveToFile(path)) { console.error("shots: could not write " + path); win.failures++ }
                else console.log("shots: " + path)
                win.next()
            })
        }
    }

    Component.onCompleted: {
        load()
        next()
    }
}
