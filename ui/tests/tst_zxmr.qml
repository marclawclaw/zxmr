import QtQuick
import QtTest
import Logos.Theme

import "../qml"
import "../qml/Zxmr.js" as Z
import "../qml/Stakes.js" as S

// The view against a fixture in place of zxmr_module, and the arithmetic and
// encodings it does itself. Run with qmltestrunner (tests/run.sh).
Item {
    id: top
    width: 1280
    height: 1000

    // The fixture's markets as the client reads them: each collateral's price is its feed's.
    function pricedMarkets(f) {
        return Z.withFeedPrices(f.calls.records.market, f.calls.oracle_status)
    }

    // A file's text, read once: every read is an XMLHttpRequest and a string of
    // the file's size, and a test run makes hundreds of them. They are what
    // QML's garbage collector sweeps in the crashes of Qt 6.9.2's incremental
    // collector (see flake.nix, QV4_GC_TIMELIMIT), so there are as few as the
    // tests allow.
    property var texts: ({})
    function readFile(url) {
        if (top.texts[url] === undefined) {
            const xhr = new XMLHttpRequest()
            xhr.open("GET", url, false)
            xhr.send()
            top.texts[url] = xhr.responseText
        }
        return top.texts[url]
    }

    // The demo fixture: each test gets its own copy, which it may change.
    // `headersCalls`: where zxmr_module's own answers to Relay · Headers' calls are (fixtures/headers_calls.json).
    // Every role acts as `account` ("" for none), as a config whose `accounts` names them all.
    function asAll(f, account) {
        f.calls.get_config.account = account
        f.calls.get_config.accounts = { curator: account, operator: account, oracle: account, user: account }
    }

    // A ConfirmButton's two clicks: the button, then the one that does it.
    function confirmClick(view, name) {
        findIn(view, name + "Ask").clicked()
        findIn(view, name + "Confirm").clicked()
    }
    function findIn(item, name) {
        if (item.objectName === name) return item
        for (let i = 0; i < item.children.length; ++i) {
            const r = findIn(item.children[i], name)
            if (r) return r
        }
        return null
    }

    // A standard address that no vault of the fixture has for its reserve.
    readonly property string freeReserve: "44AFFq5kSiGBoZ4NMDwYtN18obc8AemS33DBLWs3H7otXft3XjrpDtQGv7SqSsaBYBb98uNbr2VBBEt7f2wfn3RVGQBEP3A"

    // The fixture's open and granted wallet, reserve-north (vault 4's), is the one of vault `id` instead.
    function holdsReserveOf(f, id) {
        f.walletApp.reserve.wallets[0].address = f.calls.records.vault.find(v => v.id === id).reserve_address
    }

    function loadFixture() {
        const f = JSON.parse(top.readFile(Qt.resolvedUrl("fixtures/demo.json")))
        // What the module answers to the curator's calls, made from these records (fixtures/curate_calls.json).
        f.curateCalls = JSON.parse(top.readFile(Qt.resolvedUrl("fixtures/curate_calls.json")))
        f.headersCalls = String(Qt.resolvedUrl("fixtures/headers_calls.json"))
        // What the backend answers to the top of a role's page (fixtures/setup_states.json, setup_logic_test's).
        f.setupStates = String(Qt.resolvedUrl("fixtures/setup_states.json"))
        // What it answers to Relay · Headers' "Try the protocol" (fixtures/forge_calls.json, forge.rs's test).
        f.forgeCalls = JSON.parse(top.readFile(Qt.resolvedUrl("fixtures/forge_calls.json")))
        return f
    }

    // The same on a FraudProof attestation, with disputes and an account not staked yet.
    function fraudFixture() {
        const f = loadFixture()
        const att = f.modules.monero_attestation_module
        att.attestation.config.pow = f.fraudProof.pow
        att.suspicious_headers = f.fraudProof.suspicious_headers
        att.disputes = f.fraudProof.disputes
        att.headers = f.fraudProof.headers
        att.relayer = f.fraudProof.relayer
        att.stake = f.fraudProof.stake
        att.challenge = f.fraudProof.disputes[0]
        att.unstake = null
        att.withdraw = { amount: "3200000000" }
        // The account holds 20 LGO: enough to stake and to post bonds.
        f.modules.lez_core.get_balance.answers[f.modules.monero_attestation_module.get_config.account] = "20000000000"
        return f
    }

    TestCase {
        name: "Zxmr"

        function test_keccak() {
            compare(Z.hex(Z.keccak256([])), "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470")
            compare(Z.hex(Z.keccak256(Z.bytesOfText("abc"))), "4e03657aea45a94fc7d47ba826c8d667c0d1e6e33a64a036ec44f58fa12d6c45")
            // More than one block (136 bytes).
            const bytes = []
            for (let i = 0; i < 300; ++i) bytes.push(i & 255)
            compare(Z.keccak256(bytes).length, 32)
        }

        // A program that is not there yet is told from a failure by the code
        // zxmr_module starts the error with.
        function test_setup_code() {
            compare(Z.setupCode("not_deployed: no program is deployed at ab"), "not_deployed")
            compare(Z.setupCode("not_initialized: the zXMR program ab is deployed but not initialized"), "not_initialized")
            compare(Z.setupCode("wallet_closed: LEZ gave no account at ab: is the LEZ wallet unlocked and synced?"), "wallet_closed")
            compare(Z.setupCode("attestation_not_deployed: no program is deployed at ab"), "not_deployed")
            compare(Z.setupCode("attestation_not_initialized: the attestation ab is deployed but not initialized"), "not_initialized")
            // The texts of modules that predate the codes, and lez_core's own.
            compare(Z.setupCode("attestation " + "ab".repeat(32) + " is not initialized"), "not_initialized")
            compare(Z.setupCode("the program is not initialized"), "not_initialized")
            compare(Z.setupCode("Null wallet handle"), "wallet_closed")
            // Failures are not states to set up.
            for (const e of ["lez_core: connection refused", "program root: bad", "refused: Unauthorized", "", null, undefined,
                             "the deploy is not initialized", "not_deployed_at_all: x"])
                compare(Z.setupCode(e), "", String(e))
        }

        // Addresses from the repository's own tests: their checksums are
        // Monero's, so a wrong Keccak or base58 cannot pass.
        function test_addresses_data() {
            return [
                { tag: "mainnet standard (logos-monero-attestation: crates/monero-evidence/tests/payment.rs)", network: "Mainnet", sub: false,
                  s: "44AFFq5kSiGBoZ4NMDwYtN18obc8AemS33DBLWs3H7otXft3XjrpDtQGv7SqSsaBYBb98uNbr2VBBEt7f2wfn3RVGQBEP3A" },
                { tag: "regtest standard (module/rust-lib/tests/data)", network: "regtest", sub: false,
                  s: "41jZTxZwkdXPMNcvBEMFTwBupMzLKzoMxBxsNzdKvu4wfDRffcAF6GU2vzWDqLa4gxgeMkdqkRNFj85fc3Ts6dJZPuoydKm" },
                { tag: "regtest subaddress (module/rust-lib/tests/data)", network: "regtest", sub: true,
                  s: "8Bh2T3wQjo9NZKt2WsEQKMKgN1PJLcvPqb5a6UN7akpkXsxrF3Y34ed4ENvGDqquVxDsD9RrRRoKu1gziXCR5aHeHQFD4UT" }
            ]
        }

        function test_addresses(row) {
            const a = Z.parseAddress(row.s, row.network)
            compare(a.error, undefined)
            compare(a.subaddress, row.sub)
            compare(a.spend.length, 32)
            compare(Z.addressString(a, row.network), row.s)
        }

        function test_address_refusals() {
            const s = "44AFFq5kSiGBoZ4NMDwYtN18obc8AemS33DBLWs3H7otXft3XjrpDtQGv7SqSsaBYBb98uNbr2VBBEt7f2wfn3RVGQBEP3A"
            compare(Z.parseAddress(s, "Mainnet").spend.map(b => (b < 16 ? "0" : "") + b.toString(16)).join(""),
                    "42f18fc61586554095b0799b5c4b6f00cdeb26a93b20540d366932c6001617b7")
            compare(Z.parseAddress(s, "Stagenet").error, "not a stagenet address")
            compare(Z.parseAddress(s.slice(0, 94) + "B", "Mainnet").error, "the address's checksum is wrong")
            compare(Z.parseAddress("4" + s.slice(2), "Mainnet").error, "not a Monero address")
            compare(Z.parseAddress(s + "abcdefghijk", "Mainnet").error, "integrated addresses are not supported")
        }

        function test_amounts() {
            compare(Z.parseXmr("2.5"), "2500000000000")
            compare(Z.parseXmr("0.000000000001"), "1")
            compare(Z.parseXmr(".5"), "500000000000")
            compare(Z.parseXmr("18446744.073709551615"), "18446744073709551615")
            compare(Z.parseXmr("18446744.073709551616"), null)
            compare(Z.parseXmr("1.0000000000001"), null)
            compare(Z.parseXmr("1e3"), null)
            compare(Z.parseXmr(""), null)
            compare(Z.xmrExact(2500000000000), "2.500000000000")
            compare(Z.xmrExact("18446744073709551615"), "18,446,744.073709551615")
            compare(Z.xmr(1204600000000000, 1), "1,204.6")
            compare(Z.bps(25), "0.25%")
        }

        function test_instruction_keeps_every_digit() {
            const json = Z.instructionJson({ op: "request_deposit", vault: 4, amount: "18446744073709551615",
                                             terms: { bond_bps: 500, operator_fee_bps: 30 }, curator_fee_bps: 10 }, ["amount"])
            compare(json, '{"op":"request_deposit","vault":4,"amount":18446744073709551615,"terms":{"bond_bps":500,"operator_fee_bps":30},"curator_fee_bps":10}')
        }

        function test_unwrap() {
            // A Rust module's JSON string, as the bridge serialises it.
            compare(Z.unwrap(JSON.stringify(JSON.stringify({ ok: true, result: { id: 3 } }))).result.id, 3)
            compare(Z.unwrap(JSON.stringify(JSON.stringify({ ok: false, error: "over cap" }))).error, "over cap")
            compare(Z.unwrap('{"error":"timeout","module":"zxmr_module","method":"get"}').error, "timeout")
            compare(Z.unwrap('{"error":"Method not found","message":"no such method"}').error, "Method not found: no such method")
            compare(Z.unwrap(JSON.stringify(JSON.stringify({ ok: true, result: null }))).result, null)
        }

        // Amounts and shares as the Open a vault form reads them.
        function test_open_vault_inputs() {
            compare(Z.parseUnits("100", 9), "100000000000")
            compare(Z.parseUnits("1.25", 6), "1250000")
            compare(Z.parseUnits("0.000000001", 9), "1")
            compare(Z.parseUnits("1,000.5", 2), "100050")
            compare(Z.parseUnits("1.234", 2), null)
            compare(Z.parseUnits("0", 9), null)
            compare(Z.parseUnits("", 9), null)
            compare(Z.parseUnits("-1", 9), null)
            compare(Z.parseUnits("1e3", 9), null)
            compare(Z.parseUnits("340282366920938463463374607431768211455", 0), "340282366920938463463374607431768211455")
            compare(Z.parseUnits("340282366920938463463374607431768211456", 0), null)
            compare(Z.percentToBps("0.3"), 30)
            compare(Z.percentToBps("5"), 500)
            compare(Z.percentToBps("0.05"), 5)
            compare(Z.percentToBps("100"), 10000)
            compare(Z.percentToBps("100.01"), null)
            compare(Z.percentToBps("0.001"), null)
            compare(Z.percentToBps("-1"), null)
            compare(Z.percentToBps(""), null)
        }

        // check_terms: the bond covers the operator's fee and the curator's, within the market's limit.
        function test_terms_problem() {
            const m = top.loadFixture().calls.records.market.find(r => r.id === 6)   // curator fee 0.2%, bond at most 10%
            compare(Z.termsProblem(500, 30, m), "")
            compare(Z.termsProblem(50, 30, m), "")
            compare(Z.termsProblem(40, 30, m), "The bond must cover your fee and the curator's 0.2%: at least 0.5%.")
            compare(Z.termsProblem(1001, 30, m), "The bond is at most 10% in this market.")
            verify(Z.termsProblem(null, 30, m) !== "")
        }

        // What the vault must keep, and what it earned and did.
        function test_vault_limits_and_history() {
            const f = top.loadFixture()
            const recs = f.calls.records
            const v4 = recs.vault.find(r => r.id === 4), m1 = top.pricedMarkets(f).find(r => r.id === 1)
            const need = Z.vaultRequired(v4, m1)
            verify(need > 0 && need < Z.num(v4.collateral))
            compare(Z.vaultState(v4), { text: "Active", tone: "ok" })
            compare(Z.vaultState(Object.assign({}, v4, { accepting_deposits: false })).text, "Active, closed to deposits")
            compare(Z.vaultState(Object.assign({}, v4, { flagged_at: 5 })), { text: "Flagged", tone: "bad" })
            compare(Z.vaultState(Object.assign({}, v4, { exit: { kind: "Leaving", deadline: 9 } })), { text: "Exiting", tone: "wait" })
            compare(Z.vaultState(Object.assign({}, v4, { exit: { kind: "Leaving", deadline: 9, settling: 5 } })), { text: "Settling", tone: "wait" })
            compare(Z.vaultState(Object.assign({}, v4, { status: "Closed" })).text, "Closed")
            compare(Z.vaultState(Object.assign({}, v4, { status: { Liquidated: { reason: "Undercollateralized" } } })).text, "Liquidated")
            const v7 = recs.vault.find(r => r.id === 7)
            const minted = recs.deposit.find(r => r.id === 14)
            compare(Z.feesEarned(v7, recs.deposit), Z.num(Z.body(minted.status).fee))
            compare(Z.feesEarned(v4, recs.deposit), 0)
            const h = Z.vaultHistory(v7, recs.deposit, recs.redemption, recs.handover, String)
            compare(h.map(e => e.kind + " " + e.id), ["Deposit 14", "Redemption 16"])
            // A default that a late payment justified later is still a default for the redeemer, and says the payment is accounted for.
            const late = [{ id: 30, vault: 7, status: { LateSettled: { paid: "5" } } }]
            const lh = Z.vaultHistory(v7, [], late, [], String)
            compare(lh.length, 1)
            compare(lh[0].tone, "bad")
            compare(lh[0].text, "Not paid in time: the redeemer was paid collateral, and the late payment is accounted for")
        }

        // The mock's numbers: 2.5 XMR at 165.80 USDL, bond 5%, fees 0.3% and 0.1%.
        function test_deposit_quote() {
            const f = top.loadFixture()
            const m = top.pricedMarkets(f).find(r => r.id === 1), v = f.calls.records.vault.find(r => r.id === 4)
            const q = Z.depositQuote("2500000000000", v, m)
            compare(q.bond, 20725000)          // 20.725 USDL, rounded up
            compare(q.fee, 1243500)
            compare(q.curatorFee, 414500)
            verify(Math.abs(Z.vaultRatio(v, m) - 1.762) < 0.001)
        }
    }


    Component { id: clientComponent; ZxmrClient {} }
    Component { id: mainComponent; Main {} }
    Component { id: tokensPageComponent; TokensPage {} }
    Component { id: confirmButtonComponent; ConfirmButton { objectName: "send"; text: "Send" } }
    Component { id: curateQueryComponent; CurateQuery {} }
    Component { id: operateQueryComponent; OperateQuery {} }
    Component { id: tokenFieldComponent; TokenField { width: 600 } }

    TestCase {
        name: "ZxmrClient"
        when: windowShown

        // What stops every send of a role greys its buttons out, before what the button's own page says.
        function test_a_roles_button_says_what_stops_its_sends_data() {
            const cannot = "Your LEZ wallet can't sign as this account. Select another (top of this page)."
            const fund = "Your account has no LGO; this needs about 0.0029 LGO for fees. Fund it first."
            return [
                { tag: "nothing", why: "" },
                { tag: "its own reason", own: "Enter an amount.", why: "Enter an amount." },
                { tag: "locked", own: "Enter an amount.", locked: true, why: "Unlock your LEZ wallet in the LEZ App first (top of this page)." },
                { tag: "no account", none: true, why: "Select the depositor's account first: at the top of this page." },
                { tag: "cannot sign", able: { reason: cannot, short: {} }, why: cannot },
                { tag: "no LGO for this fee", able: { reason: "", short: { request_deposit: fund } }, why: fund },
                { tag: "no LGO for another fee", able: { reason: "", short: { prove_deposit: fund } }, why: "" },
                { tag: "said of the account before", able: { account: "ab".repeat(32), reason: cannot, short: {} }, why: "" },
                { tag: "the program failed", program: { ok: false, reason: "wrong_image_id" },
                  why: "zXMR can't send right now: the bridge program failed its check. Choose another in Settings." },
                { tag: "the program could not be read yet", program: { ok: false, code: "unreadable", reason: "no answer" }, why: "" },
                { tag: "the settings", problem: "The settings could not be read.", why: "The settings could not be read." }
            ]
        }
        function test_a_roles_button_says_what_stops_its_sends(d) {
            const f = top.loadFixture()
            if (d.none) top.asAll(f, "")
            if (d.able) f.calls.able_roles = { user: Object.assign({ account: f.calls.get_config.account }, d.able) }
            if (d.program) f.calls.verification.program = d.program
            if (d.problem) f.calls.verification.config = { ok: false, problem: d.problem }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            if (d.able) tryVerify(() => c.able.user !== undefined, 2000)
            if (d.locked) c.setup = "wallet_closed"
            const b = createTemporaryObject(confirmButtonComponent, top, { client: c, role: "user", reason: d.own || "", spend: [{ spend: "request_deposit" }] })
            compare(b.why, d.why)
            compare(top.findIn(b, "sendAsk").enabled, d.why === "")
            compare(top.findIn(b, "sendReason").visible, d.why !== "")
        }

        // The relayer's sends are another module's: these settings do not stop them.
        function test_this_modules_settings_do_not_stop_the_relayer() {
            const f = top.loadFixture()
            f.calls.verification.config = { ok: false, problem: "The settings could not be read." }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.roleReason("user"), "The settings could not be read.")
            compare(c.roleReason("relayer"), "")
        }

        // What waits for the attestation goes by where it is now, not by where it was when the page opened.
        function test_the_attestation_is_read_again_with_the_balances() {
            const f = top.loadFixture()
            f.autoReadMs = 100000
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const tip = c.attestation.chain.tip.height
            const g = JSON.parse(JSON.stringify(c.fixture))
            g.modules.monero_attestation_module.attestation.chain.tip.height = tip + 1
            c.fixture = g
            c.readBalances()
            tryVerify(() => c.attestation.chain.tip.height === tip + 1, 3000)
        }

        function test_collateral_of_another_account_says_so() {
            const answer = { error: "", current: true, pending: false, result: { claims: { deposits: { "15": { reason: "" } } } } }
            compare(Z.claimReason(answer, "deposits", 15), "")
            compare(Z.claimReason(answer, "deposits", 16), "This is another account's: select the one that asked for it (top of this page).")
            compare(Z.claimReason(Object.assign({}, answer, { pending: true }), "deposits", 16), "Checking whether it can be taken yet…")
        }

        function test_refresh_reads_every_record() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            const calls = []
            // (The addresses of the accounts it holds alone are asked of the module, apart from what is read: address_of.)
            c.calling.connect((m, a) => { if (m !== "address_of") calls.push(m + (a.length ? " " + a.join(" ") : "")) })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "")
            compare(c.markets.map(m => m.id), [1, 5, 6, 8])
            compare(c.vaults.length, 11)
            compare(c.deposits.map(d => d.id), [14, 15, 17, 18])
            compare(c.redemptions.length, 4)
            compare(c.mine(c.deposits, "user").length, 3)
            // One call lists every record; then each market's token.
            // The attestation from monero_attestation_module, as it is
            // configured, then what zxmr_module verified.
            // The roles' accounts and the relayer's are read before the wait on LEZ (a locked wallet leaves them read).
            tryVerify(() => calls.some(m => m.indexOf("lez_core.get_all_labels_for_account") === 0), 2000)
            // The names the wallet gave the accounts are read once the load is done, apart from it.
            const labelCalls = calls.filter(m => m.indexOf("lez_core.get_all_labels_for_account") === 0)
            compare(labelCalls, ["lez_core.get_all_labels_for_account 2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0 false"])
            calls.splice(0, calls.length, ...calls.filter(m => m.indexOf("lez_core.get_all_labels_for_account") !== 0))
            compare(calls.slice(0, 7), ["get_config", "role_accounts", "monero_attestation_module.get_config", "state",
                                        "monero_attestation_module.attestation ", "verification", "records"])
            // The feeds (each collateral's price), then each market's token.
            compare(calls.slice(7, 12).sort(), ["oracle_status", "token 1 ", "token 5 ", "token 6 ", "token 8 "])
            // Then each listed collateral as the operator's account holds it (named, not left to the default), and
            // the reserve wallet's access, which an account without a vault reads after its load.
            compare(calls.slice(12).sort(), ["able_roles", "collateral 1 0 %1", "collateral 1 1 %1", "collateral 5 0 %1",
                                             "collateral 6 0 %1", "collateral 8 0 %1", "wallet_automation"].map(s => s.replace("%1", "%2")).map(s => s.replace("%2", "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0")))
            compare(c.attestationProgram, "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2")
            compare(c.attestation.chain.tip.height, 3412086)
            compare(c.tokenOfMarket(1).definition, "5f238b312814571bd90648320265180153341962aeea2fec41ac4148c2e4767a")
            verify(c.tokenOfMarket(1).holdingExists)
            compare(Z.xmr(c.tokenOfMarket(1).balance, 2), "4.75")
            // Records as the module writes them: hex accounts, amounts above
            // 2^53 exact as strings.
            compare(typeof c.vaults[0].operator, "string")
            compare(typeof c.vaults[0].collateral, "string")
        }

        // Settings stores the bridge in zxmr_module and the attestation in
        // monero_attestation_module, keeping that module's relaying account;
        // a devnet's own builds go to each module as its expectedImageId.
        function test_configure_sets_both_modules() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const calls = []
            c.calling.connect((m, a) => calls.push([m, a]))
            let done = null
            const cfg = { network: "stagenet", programId: "ab".repeat(32), stateAccount: "", account: "cd".repeat(32),
                          expectedImageId: "12".repeat(32) }
            c.configure(cfg, "ef".repeat(32), e => done = e, "34".repeat(32))
            tryVerify(() => done !== null, 5000)
            compare(done, "")
            compare(calls[0][0], "configure")
            // zxmr_module's other settings (the feed program among them) are kept.
            compare(JSON.parse(calls[0][1][0]), Object.assign({}, c.config, cfg))
            compare(calls[1][0], "monero_attestation_module.configure")
            compare(JSON.parse(calls[1][1][0]), {
                network: "stagenet",
                account: "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0",
                attestation: "ef".repeat(32),
                autoWatch: true,
                expectedImageId: "34".repeat(32)
            })
        }

        // LEZ's native token as collateral: the native token program's id,
        // shown as LGO with 9 decimals beside a token's symbol.
        function test_native_collateral() {
            const f = top.loadFixture()
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const m1 = c.markets.find(m => m.id === 1), m6 = c.markets.find(m => m.id === 6)
            compare(Z.assetOf(m1.collaterals[1].spec), { kind: "native" })
            compare(Z.assetOf(m1.collaterals[0].spec).kind, "token")
            compare(Z.assetOf({ token: "00".repeat(32) }), { kind: "native" })
            compare(Z.assetOf({ token: "ab".repeat(32) }), { kind: "token", definition: "ab".repeat(32) })
            verify(Z.isNative(new Array(32).fill(0)))
            verify(!Z.isNative("01" + "00".repeat(31)))
            compare(c.collateralName(m1, 0), "USDL")
            compare(c.collateralName(m1, 1), "LGO (native)")
            compare(c.collateralName(m6, 0), "LGO (native)")
            compare(c.collateral(m6, 0, "5000000000000"), "5,000 LGO")
            compare(c.collateral(m1, 1, "2500000000"), "2.50 LGO")
            // This account's balances: LEZ's own for the native token.
            compare(c.balanceOf(m1, 1), "2,400 LGO")
            compare(c.balanceOf(m1, 0), "1,250 USDL")
            compare(c.collaterals["6/0"].holding, null)
            // A collateral that could not be read shows nothing.
            delete f.calls.collateral["6"]
            const d = createTemporaryObject(clientComponent, top, { fixture: f })
            d.refresh()
            tryVerify(() => !d.loading && d.refreshedAt > 0, 5000)
            compare(d.error, "")
            compare(d.balanceOf(d.markets.find(m => m.id === 6), 0), "")
        }

        // A mint is paid by the depositor: the balance beside it is theirs, not the operator's.
        function test_each_role_has_its_own_collateral_balance() {
            const f = top.loadFixture()
            const a = f.calls.get_config.accounts
            a.operator = f.personas.operate
            a.curator = f.personas.curate
            f.calls.collateral["1"]["1"].balances = { [a.user]: "892500000000", [a.operator]: "99980000000", [a.curator]: "7000000000" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.balanceOf(c.markets.find(m => m.id === 1), 1), "892.50 LGO")
            compare(c.collaterals["1/1"].balance, "99980000000")
            compare(c.curatorCollaterals["1/1"].balance, "7000000000")
        }

        // With no Use account each market's token is read all the same, without a balance, and nothing fails.
        function test_no_user_account_reads_the_tokens_without_a_balance() {
            const f = top.loadFixture()
            f.calls.get_config.accounts.user = ""
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const t = c.tokenOfMarket(1)
            verify(t.definition && t.supply)
            compare([t.holder, t.holding, t.balance], [null, null, null])
            compare(c.tokensError, "")
            compare(c.error, "")
            verify(c.collaterals["1/0"] !== undefined, "the operator's balances are read all the same")
        }

        function test_no_user_account_says_so_on_use() {
            const f = top.loadFixture()
            f.calls.get_config.accounts.user = ""
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const tokens = createTemporaryObject(tokensPageComponent, top, { client: c, width: 1280, height: 1000 })
            const ids = findChild(tokens, "tokenIds")
            compare(tokens.token.holding, null)
            compare(findChild(ids, "holdingField").value, "no account selected")
            compare(findChild(tokens, "marketBalance0").value, "—")
            tokens.destroy()
            wait(0)
        }

        // Time passes without a refresh.
        function test_the_clock_moves_by_itself() {
            const f = top.loadFixture()
            f.now = 1000
            f.clockMs = 50
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            compare(c.now, 1000)
            tryVerify(() => Math.abs(c.now - Date.now()) < 5000, 2000)
        }

        // A view that follows the clock asks again as time passes, without greying what acts on its answer;
        // one that fails leaves the answer that stands.
        function test_a_query_follows_the_clock_quietly() {
            const f = top.loadFixture()
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            for (const component of [curateQueryComponent, operateQueryComponent]) {
                const q = createTemporaryObject(component, top, { client: c, followsClock: true, request: { method: "use_view", args: [{}] } })
                tryVerify(() => q.result !== null && !q.pending, 2000)
                const pendings = []
                q.pendingChanged.connect(() => pendings.push(q.pending))
                c.fixture.curateCalls.use_view["[{}]"] = { liquidations: {}, at: 2 }
                c.now += 60000
                tryVerify(() => q.result.at === 2, 2000)
                delete c.fixture.curateCalls.use_view["[{}]"]
                ignoreWarning(/curate fixture miss/)
                c.now += 60000
                wait(50)
                compare(q.result.at, 2)
                compare(q.error, "")
                compare(pendings, [])
                c.fixture.curateCalls.use_view["[{}]"] = { liquidations: {} }
            }
        }

        function test_token_error_is_kept_apart() {
            const f = top.loadFixture()
            delete f.calls.token["6"]
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "")
            compare(c.tokensError, "unknown market 6")
            compare(c.tokenOfMarket(6), null)
            verify(c.tokenOfMarket(5) !== null)
        }

        // A moment is worded by the module, in the time zone of Settings: the client has "" until it has been
        // said (and asks once for what is asked together), and a fixture words it in UTC.
        function test_a_moment_is_worded_once_and_kept() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            const calls = []
            c.calling.connect(m => calls.push(m))
            compare(c.momentText(0), "")
            compare(c.momentText(1799762700000), "")
            compare(c.momentText(1799762700000 + 60000), "")
            tryVerify(() => c.momentTexts["1799762700000"] !== undefined, 2000)
            compare(c.momentText(1799762700000), "12 Jan 2027, 14:05 UTC")
            compare(c.momentText(1799762760000), "12 Jan 2027, 14:06 UTC")
            // Asked again, it is kept: nothing is asked of the module for it.
            c.momentText(1799762700000)
            wait(50)
            verify(!calls.includes("headers_times"), "a fixture words its moments itself")
            compare(c.timeZone, "")
            c.config = { timeZone: "Europe/Paris" }
            compare(c.timeZone, "Europe/Paris")
        }

        function test_unconfigured_reads_only_the_accounts() {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", account: "" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            const calls = []
            c.calling.connect(m => { if (m !== "address_of") calls.push(m) })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            verify(!c.configured)
            // Only what the setup block needs (which account each role has, and the names the wallet gave them): no state, no records.
            compare(calls.filter(m => m.indexOf("lez_core.") !== 0), ["get_config", "role_accounts", "monero_attestation_module.get_config"])
        }

        // The bridge not deployed or not initialized, or no wallet open, is a
        // state to set up: no error, nothing of the bridge held, and the
        // attestation still read.
        function test_a_program_not_set_up_is_no_error_data() {
            return [
                { tag: "not deployed", text: "not_deployed: no program is deployed at ab", code: "not_deployed" },
                { tag: "not initialized", text: "not_initialized: the zXMR program ab is deployed but not initialized", code: "not_initialized" },
                { tag: "no wallet", text: "wallet_closed: LEZ gave no account at ab: is the LEZ wallet unlocked and synced?", code: "wallet_closed" }
            ]
        }

        function test_a_program_not_set_up_is_no_error(data) {
            const f = top.loadFixture()
            f.calls.state = { error: data.text }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "")
            compare(c.setup, data.code)
            compare(c.setupDetail, data.text)
            compare(c.head, null)
            compare(c.markets, [])
            compare(c.vaults, [])
            compare(c.deposits, [])
            compare(c.tokens, {})
            // The attestation is read all the same.
            verify(c.attestation !== null)
            compare(c.attestationSetup, "")
            compare(c.attestationNeeds, data.code === "wallet_closed" ? "wallet_closed" : "")
            // Set up since: the next read says nothing of it.
            c.fixture.calls.state = top.loadFixture().calls.state
            c.refresh()
            tryVerify(() => !c.loading && c.head !== null, 5000)
            compare(c.setup, "")
            compare(c.setupDetail, "")
            compare(c.error, "")
            compare(c.markets.length, 4)
        }

        function test_an_attestation_not_set_up_is_no_error() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.attestation = { error: "attestation_not_initialized: the attestation " + "ab".repeat(32) + " is deployed but not initialized" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.attestation, null)
            compare(c.attestationSetup, "not_initialized")
            compare(c.attestationNeeds, "not_initialized")
            compare(c.attestationError, "")
            // The bridge reads on.
            compare(c.error, "")
            compare(c.setup, "")
            compare(c.markets.length, 4)
            // monero_attestation_module's own words for it, from its own module.
            c.fixture.modules.monero_attestation_module.attestation = top.loadFixture().modules.monero_attestation_module.attestation
            c.refresh()
            tryVerify(() => !c.loading && c.attestation !== null, 5000)
            compare(c.attestationSetup, "")
            c.fixture.modules.monero_attestation_module.attestation = { error: "attestation " + "ab".repeat(32) + " is not initialized" }
            c.refresh()
            tryVerify(() => !c.loading && c.attestationSetup === "not_initialized", 5000)
            compare(c.attestationError, "")
            // Another failure stays one.
            c.fixture.modules.monero_attestation_module.attestation = { error: "lez_core: connection refused" }
            c.refresh()
            tryVerify(() => !c.loading && c.attestationError !== "", 5000)
            compare(c.attestationSetup, "")
            compare(c.attestationError, "lez_core: connection refused")
        }

        function test_no_wallet_is_no_error_in_the_account_list() {
            const f = top.loadFixture()
            f.modules.lez_core.list_accounts = { error: "Null wallet handle" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.readWalletAccounts()
            tryVerify(() => c.walletAccountsRead && !c.walletAccountsReading, 2000)
            compare(c.walletAccountsError, "")
            compare(c.walletAccounts, [])
            c.fixture.modules.lez_core.list_accounts = { error: "lez_core: connection refused" }
            c.readWalletAccounts()
            tryVerify(() => c.walletAccountsError !== "", 2000)
        }

        function test_module_error_is_shown() {
            const f = top.loadFixture()
            f.calls.state = { error: "lez_core: connection refused" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "lez_core: connection refused")
        }
    }

    // The backend's replica as the view sees it in Basecamp: callModule(id,
    // module, method, argsJson, timeoutMs) goes out, `answered(id, payload)`
    // comes back with the module's own JSON. It answers from the fixture, and
    // refuses what is not in `allowed`, as the backend's allow-list does
    // (tests/backend/relay_logic_test.cpp tests that list).
    Component {
        id: relayComponent
        QtObject {
            id: relay
            signal answered(string callId, string payload)
            property string payJson: ""
            property string addressJson: ""
            property string manageJson: ""
            property string readingJson: ""
            property string openLezJson: ""
            property bool lezWalletOpen: false
            property var fixture: null
            property var sent: []
            // Answer at once, or keep the calls for the test to answer.
            property bool answering: true
            readonly property var allowed: [
                "zxmr_module.get_config", "zxmr_module.role_accounts", "zxmr_module.state", "zxmr_module.records", "zxmr_module.token", "zxmr_module.collateral",
                "zxmr_module.wallet_automation", "zxmr_module.verification", "zxmr_module.configure", "zxmr_module.submit", "zxmr_module.job_status", "zxmr_module.prove_deposit",
                "zxmr_module.attestation_choice", "lez_core.list_accounts", "lez_core.get_balance", "lez_core.get_all_labels_for_account",
                "monero_attestation_module.get_config", "monero_attestation_module.attestation",
                "monero_attestation_module.suspicious_headers", "monero_attestation_module.disputes",
                "monero_attestation_module.configure", "monero_attestation_module.challenge", "monero_attestation_module.place",
                "monero_attestation_module.headers", "monero_attestation_module.push_headers",
                "monero_attestation_module.push_status", "monero_attestation_module.push_cancel",
                "monero_attestation_module.relayer", "monero_attestation_module.stake",
                "monero_node_module.get_node_config", "monero_node_module.set_node_config", "monero_node_module.get_info",
                "monero_node_module.raw_json_rpc",
                // The price feeds' group.
                "zxmr_module.oracle_status", "zxmr_module.feed_create", "zxmr_module.feed_post", "zxmr_module.oracle_keep_fresh",
                "zxmr_module.oracle_stop_keeping", "zxmr_module.token_info", "zxmr_module.feed_check"
            ]
            function callModule(callId, module, method, argsJson, timeoutMs) {
                sent = sent.concat([{ id: callId, module: module, method: method, args: JSON.parse(argsJson), timeoutMs: timeoutMs }])
                if (answering) Qt.callLater(() => answered(callId, reply(module, method, JSON.parse(argsJson))))
            }
            function reply(module, method, args) {
                if (allowed.indexOf(module + "." + method) < 0)
                    return JSON.stringify({ ok: false, error: module + "." + method + " is not a call zXMR's view makes" })
                let v
                if (module === "zxmr_module")
                    v = method === "token" ? fixture.calls.token[String(args[0])]
                      : method === "collateral" ? (fixture.calls.collateral[String(args[0])] || {})[String(args[1])]
                      : fixture.calls[method]
                else
                    v = (fixture.modules[module] || {})[method]
                if (v && v.byArg !== undefined && v.answers) v = v.answers[[].concat(v.byArg).map(i => String(args[i])).join("|")]
                if (method === "configure") v = null
                // The roles, as the module reads a config: the accounts it names, and none for a role it does not
                // (the old single `account` is no role's).
                if (method === "role_accounts" && v === undefined) {
                    const named = (fixture.calls.get_config || {}).accounts || {}
                    v = {}
                    for (const r of ["curator", "operator", "oracle", "user"]) v[r] = { account: named[r] || "", source: named[r] ? "chosen" : "none" }
                }
                if (v === undefined) return JSON.stringify({ ok: false, error: "not in the fixture" })
                // A refusal, as the module answers one.
                if (v && v.error !== undefined && Object.keys(v).length === 1) return JSON.stringify({ ok: false, error: v.error })
                return JSON.stringify({ ok: true, result: v })
            }
        }
    }

    TestCase {
        name: "Relay"
        when: windowShown

        // A client in Basecamp: no fixture, the backend's replica.
        function bridged(relay, ready) {
            return createTemporaryObject(clientComponent, top, { backend: relay, backendReady: ready === undefined ? true : ready, relaySlackMs: 0 })
        }

        // Every read goes to the backend, as JSON, and comes back unwrapped.
        function test_refresh_goes_through_the_backend() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture() })
            const c = bridged(relay)
            verify(!c.fixtureMode)
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "")
            compare(c.markets.map(m => m.id), [1, 5, 6, 8])
            compare(c.tokenOfMarket(1).definition, "5f238b312814571bd90648320265180153341962aeea2fec41ac4148c2e4767a")
            compare(c.attestation.chain.tip.height, 3412086)
            const sent = relay.sent.map(s => s.module + "." + s.method).filter(m => m !== "zxmr_module.address_of")
            compare(sent.slice(0, 5), ["zxmr_module.get_config", "zxmr_module.role_accounts", "monero_attestation_module.get_config",
                                       "zxmr_module.state", "monero_attestation_module.attestation"])
            verify(sent.indexOf("zxmr_module.records") > 0)
            const token = relay.sent.find(s => s.method === "token" && s.args[0] === 1)
            compare(token.args, [1, ""])
            compare(token.timeoutMs, 60000)
            const collateral = relay.sent.find(s => s.method === "collateral" && s.args[0] === 1 && s.args[1] === 1)
            compare(collateral.args, [1, 1, "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0"])
            compare(c.collaterals["1/1"].asset.kind, "native")
            // Ids are unique, one answer each.
            compare(new Set(relay.sent.map(s => s.id)).size, relay.sent.length)
            // The account labels are read once `loading` ends, so their answers land after it.
            tryVerify(() => Object.keys(c.relayed).length === 0, 5000)
        }

        // A submission is a job: the start call has a short deadline (it answers at once), the job is
        // asked after with job_status, and the caller is answered when the job ends, not before.
        function test_submit_is_a_job_followed_to_its_end() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture(), answering: false })
            const c = bridged(relay)
            c.jobPollMs = 5
            let done = null
            c.submit("deposit", { op: "request_deposit", vault: 4, amount: "1" }, ["amount"], (e, r) => done = { e: e, r: r })
            compare(relay.sent.length, 1)
            compare(relay.sent[0].method, "submit")
            compare(relay.sent[0].timeoutMs, 30000)
            compare(relay.sent[0].args, ['{"op":"request_deposit","vault":4,"amount":1}'])
            relay.answered(relay.sent[0].id, JSON.stringify({ ok: true, result: { job: 7, kind: "submit", state: "queued", text: "Sending request deposit to LEZ: waiting for 1 other job" } }))
            tryVerify(() => relay.sent.length === 2, 1000)
            compare(relay.sent[1].method, "job_status")
            compare(relay.sent[1].args, [7])
            compare(relay.sent[1].timeoutMs, 20000)
            compare(c.jobText, "Sending request deposit to LEZ: waiting for 1 other job")
            wait(50)
            compare(done, null)
            relay.answered(relay.sent[1].id, JSON.stringify({ ok: true, result: { job: 7, state: "running", text: "Sending request deposit to LEZ: waiting for its block (4 s)" } }))
            tryVerify(() => relay.sent.length === 3, 1000)
            compare(c.jobText, "Sending request deposit to LEZ: waiting for its block (4 s)")
            compare(done, null)
            relay.answered(relay.sent[2].id, JSON.stringify({ ok: true, result: { job: 7, state: "done", text: "", result: { id: 19 } } }))
            tryVerify(() => done !== null, 1000)
            compare(done.e, null)
            compare(done.r.id, 19)
            compare(c.jobText, "")
            // Two polls were asked, and the job's end read the bridge again (the page's refresh).
            compare(relay.sent.filter(x => x.method === "job_status").length, 2)
            tryVerify(() => relay.sent.some(x => x.method === "get_config"), 1000)
        }

        // What the backend refuses reaches the caller as an error.
        function test_a_refusal_is_an_error() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture() })
            const c = bridged(relay)
            let done = null
            c.callModule("lez_core", "open", ["c", "s", "", true], (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 1000)
            compare(done.e, "lez_core.open is not a call zXMR's view makes")
            compare(done.r, null)
            compare(relay.sent[0].args, ["c", "s", "", true])
        }

        // A deadline the backend misses is the view's to answer; a late
        // answer is dropped.
        function test_timeout_and_late_answer() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture(), answering: false })
            const c = bridged(relay)
            const answers = []
            c.callModule("zxmr_module", "state", [], (e, r) => answers.push(e), 50)
            tryVerify(() => answers.length === 1, 2000)
            compare(answers[0], "Your node did not answer in time. Check the result before trying again.")
            relay.answered(relay.sent[0].id, JSON.stringify({ ok: true, result: {} }))
            wait(50)
            compare(answers.length, 1)
        }

        // Calls made while the backend starts go out once it is ready.
        function test_calls_wait_for_the_backend() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture() })
            const c = bridged(relay, false)
            let done = null
            c.call("get_config", [], (e, r) => done = { e: e, r: r })
            wait(50)
            compare(relay.sent.length, 0)
            compare(done, null)
            c.backendReady = true
            tryVerify(() => done !== null, 1000)
            compare(done.e, null)
            compare(done.r.network, "regtest")
            compare(relay.sent.length, 1)
        }

        // A backend that stops answers every call it held.
        function test_backend_stopping_fails_its_calls() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture(), answering: false })
            const c = bridged(relay)
            const answers = []
            c.call("records", [], e => answers.push(e))
            c.backendReady = false
            c.call("state", [], e => answers.push(e))
            compare(answers, ["Your node stopped before it answered. Check the result before trying again."])
            c.backendReady = true
            compare(relay.sent.map(s => s.method), ["records", "state"])
        }

        // Without Basecamp and without a fixture, nothing goes out.
        function test_no_backend() {
            const c = createTemporaryObject(clientComponent, top, {})
            let done = null
            c.call("state", [], e => done = e)
            tryVerify(() => done !== null, 1000)
            verify(/^This view is not running in Basecamp/.test(done))
        }

        // The fixture still answers in place of the modules: the backend is
        // the fake one, which relays nothing.
        function test_fixture_mode_does_not_relay() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            verify(c.fixtureMode)
            verify(c.backend.callModule === undefined)
            let done = null
            c.call("state", [], (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 1000)
            compare(done.e, null)
            compare(Object.keys(c.relayed).length, 0)
        }

        // Settings' Monero node: read, then set for the chosen network.
        function test_monero_node() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture() })
            const c = bridged(relay)
            let read = false
            c.readNode("regtest", () => read = true)
            tryVerify(() => read, 1000)
            compare(c.node.url, "http://127.0.0.1:18081")
            compare(c.nodeInfo.height, 3412091)
            let done = null
            c.setNode("regtest", "http://127.0.0.1:28081", e => done = e)
            tryVerify(() => done !== null, 1000)
            compare(done, "")
            const set = relay.sent.find(s => s.method === "set_node_config")
            compare(set.module, "monero_node_module")
            compare(set.args[0], "regtest")
            compare(JSON.parse(set.args[1]), { url: "http://127.0.0.1:28081" })
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    // The calls that send are background jobs in zxmr_module: the call answers with the job and the client
    // follows it with job_status (ZxmrClient.callJob). A fixture scripts one with `calls.jobs[method]`: the
    // replies job_status gives in turn, the last one again and again; a test ends such a job by replacing
    // `fixtureJobs[n].polls`, so what it looks at while the job runs does not depend on a timer.
    TestCase {
        name: "Jobs"
        when: windowShown

        function clientWith(jobs) {
            const f = top.loadFixture()
            f.calls.jobs = jobs
            return createTemporaryObject(clientComponent, top, { fixture: f, jobPollMs: 5 })
        }

        function record(c) {
            const calls = []
            c.calling.connect((m, a) => calls.push({ m: m, a: a }))
            return calls
        }

        function finish(c, n, reply) {
            c.fixtureJobs[n].polls = [reply]
        }

        function test_a_job_runs_then_ends_done() {
            const c = clientWith({ submit: [
                { state: "running", text: "Sending request deposit to LEZ: sending the transaction (2 s)" },
                { state: "running", text: "Sending request deposit to LEZ: waiting for its block (5 s)" } ] })
            const calls = record(c)
            const said = []
            const submitted = []
            c.submitted.connect((what, r) => submitted.push([what, r.id]))
            let done = null
            c.callJob("submit", ["{}"], (e, r) => done = { e: e, r: r }, t => said.push(t))
            tryVerify(() => c.jobText === "Sending request deposit to LEZ: waiting for its block (5 s)", 2000)
            // The caller is told of progress, in order, and nothing else yet.
            compare(said.slice(0, 3), ["Waiting to start", "Sending request deposit to LEZ: sending the transaction (2 s)",
                                       "Sending request deposit to LEZ: waiting for its block (5 s)"])
            compare(done, null)
            compare(calls[0].m, "submit")
            finish(c, 1, { state: "done", text: "", result: { id: 19 } })
            tryVerify(() => done !== null, 2000)
            compare(done.e, null)
            compare(done.r.id, 19)
            compare(c.jobText, "")
            // A job asks job_status about its own number only, and stops asking once it is over.
            const asked = calls.filter(x => x.m === "job_status")
            verify(asked.length >= 3)
            for (const x of asked) compare(x.a, [1])
            wait(30)
            compare(calls.filter(x => x.m === "job_status").length, asked.length)
        }

        // What the page does when its call returned still happens, once the job is done: the submitted
        // signal and the refresh.
        function test_a_submission_refreshes_once_its_job_is_done() {
            const c = clientWith({ submit: [{ state: "running", text: "Sending to LEZ" }] })
            const calls = record(c)
            const submitted = []
            c.submitted.connect((what, r) => submitted.push([what, r.id]))
            let done = null
            c.submitJson("deposit", '{"op":"request_deposit"}', (e, r) => done = { e: e, r: r })
            tryVerify(() => c.jobText === "Sending to LEZ", 2000)
            wait(30)
            compare(calls.filter(x => x.m === "get_config").length, 0)
            compare(submitted, [])
            finish(c, 1, { state: "done", result: { id: 19 } })
            tryVerify(() => done !== null, 2000)
            compare(done.r.id, 19)
            compare(submitted, [["deposit", 19]])
            tryVerify(() => calls.some(x => x.m === "get_config"), 2000)
        }

        // The job's own error reaches the caller, and none of what follows a success happens.
        function test_a_failed_job_gives_its_error() {
            const c = clientWith({ submit: [{ state: "running", text: "Sending to LEZ" },
                                            { state: "failed", text: "Sending to LEZ: failed: the program refused it: over cap", error: "the program refused it: over cap" }] })
            const calls = record(c)
            const submitted = []
            c.submitted.connect(() => submitted.push(1))
            let done = null
            c.submitJson("deposit", "{}", (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 2000)
            compare(done.e, "the program refused it: over cap")
            compare(done.r, null)
            wait(30)
            compare(submitted, [])
            compare(calls.filter(x => x.m === "get_config").length, 0)
            compare(c.jobText, "")
        }

        // A market's token that exists already is not a failure: the job's error is read as the call's was.
        function test_create_token_tolerates_a_token_that_exists() {
            const c = clientWith({ create_token: [{ state: "failed", error: "the token of market 9 exists already" }] })
            let done = null
            c.createNextToken((e, id) => done = { e: e, id: id })
            tryVerify(() => done !== null, 2000)
            compare(done.e, "")
            compare(done.id, 24)
            const d = clientWith({ create_token: [{ state: "failed", error: "lez_core: not sent" }] })
            let bad = null
            d.createNextToken((e, id) => bad = { e: e, id: id })
            tryVerify(() => bad !== null, 2000)
            compare(bad.e, "lez_core: not sent")
            compare(bad.id, null)
        }

        // A call that is not a job (a refusal at once, or an answer with no job in it) ends at once,
        // with no job_status.
        function test_a_call_that_is_no_job_ends_at_once() {
            const f = top.loadFixture()
            f.calls.submit = { error: "the instruction is not valid JSON" }
            f.calls.feed_post = { price: "5" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f, jobPollMs: 5 })
            const calls = record(c)
            let refused = null, plain = null
            c.callJob("submit", ["x"], (e, r) => refused = { e: e, r: r })
            c.callJob("feed_post", ["x", "5"], (e, r) => plain = { e: e, r: r })
            tryVerify(() => refused !== null && plain !== null, 2000)
            compare(refused.e, "the instruction is not valid JSON")
            compare(plain.e, null)
            compare(plain.r, { price: "5" })
            wait(30)
            compare(calls.filter(x => x.m === "job_status").length, 0)
        }

        // The polls are reads like the rest: one that is waiting for its answer holds nothing back, and
        // the next poll waits for it rather than piling up behind a slow node.
        function test_a_read_is_answered_while_a_job_is_polled() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture(), answering: false })
            const c = createTemporaryObject(clientComponent, top, { backend: relay, backendReady: true, relaySlackMs: 0, jobPollMs: 5 })
            let job = null, read = null
            c.callJob("submit", ["{}"], (e, r) => job = { e: e, r: r })
            relay.answered(relay.sent[0].id, JSON.stringify({ ok: true, result: { job: 7, state: "queued", text: "Sending to LEZ" } }))
            tryVerify(() => relay.sent.length === 2, 1000)
            compare(relay.sent[1].method, "job_status")
            // The status is not answered. A read goes out and comes back meanwhile.
            c.call("state", [], (e, r) => read = { e: e, r: r })
            tryVerify(() => relay.sent.length === 3, 1000)
            compare(relay.sent[2].method, "state")
            relay.answered(relay.sent[2].id, JSON.stringify({ ok: true, result: { bridge: { next_id: 9 } } }))
            tryVerify(() => read !== null, 1000)
            compare(read.r.bridge.next_id, 9)
            compare(job, null)
            wait(50)
            compare(relay.sent.filter(x => x.method === "job_status").length, 1)
            relay.answered(relay.sent[1].id, JSON.stringify({ ok: true, result: { job: 7, state: "done", result: { id: 3 } } }))
            tryVerify(() => job !== null, 1000)
            compare(job.r.id, 3)
        }

        // Several jobs can be live at once: each caller hears its own job's words, and the line shows the
        // newest job's, then the older one's once the newer ends.
        function test_two_jobs_keep_their_own_texts() {
            const c = clientWith({ submit: [{ state: "running", text: "A: sending the deposit request" }],
                                   feed_post: [{ state: "running", text: "B: posting the price" }] })
            const sayA = [], sayB = []
            let doneA = null, doneB = null
            c.callJob("submit", ["{}"], (e, r) => doneA = { e: e, r: r }, t => sayA.push(t))
            tryVerify(() => c.jobText === "A: sending the deposit request", 2000)
            c.callJob("feed_post", ["ab", "5"], (e, r) => doneB = { e: e, r: r }, t => sayB.push(t))
            tryVerify(() => c.jobText === "B: posting the price", 2000)
            compare(Object.keys(c.jobTexts).length, 2)
            // Let both be polled a few times: the texts do not cross.
            wait(40)
            verify(sayA.length > 1 && sayB.length > 1)
            verify(sayA.every(t => t === "Waiting to start" || t === "A: sending the deposit request"), sayA.join(" | "))
            verify(sayB.every(t => t === "Waiting to start" || t === "B: posting the price"), sayB.join(" | "))
            compare(c.jobText, "B: posting the price")
            // The newer ends: the older one's words show again, and its caller is still waiting.
            finish(c, 2, { state: "done", result: { price: "5" } })
            tryVerify(() => doneB !== null, 2000)
            compare(doneB.r.price, "5")
            compare(c.jobText, "A: sending the deposit request")
            compare(doneA, null)
            finish(c, 1, { state: "done", result: { id: 4 } })
            tryVerify(() => doneA !== null, 2000)
            compare(doneA.r.id, 4)
            compare(c.jobText, "")
        }

        // A poll with no answer is asked again, up to five in a row.
        function test_five_failed_polls_in_a_row_are_borne() {
            const err = { error: "zxmr_module did not answer" }
            const c = clientWith({ submit: [err, err, err, err, err, { state: "done", result: { id: 1 } }] })
            const calls = record(c)
            let done = null
            c.callJob("submit", ["{}"], (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 2000)
            compare(done.e, null)
            compare(done.r.id, 1)
            compare(calls.filter(x => x.m === "job_status").length, 6)
        }

        // The sixth in a row ends the job in words that tell the person to check before trying again.
        function test_six_failed_polls_in_a_row_are_reported() {
            const c = clientWith({ submit: [{ error: "timed out" }] })
            const calls = record(c)
            let done = null
            c.callJob("submit", ["{}"], (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 2000)
            verify(done.e.indexOf("stopped answering") >= 0, done.e)
            verify(done.e.indexOf("check its result before trying again") >= 0, done.e)
            verify(done.e.indexOf("timed out") >= 0, done.e)
            compare(done.r, null)
            compare(c.jobText, "")
            wait(40)
            compare(calls.filter(x => x.m === "job_status").length, 6)
        }

        // An answer in between starts the count again: six failures, but never six in a row.
        function test_a_good_poll_starts_the_count_again() {
            const err = { error: "no answer" }
            const c = clientWith({ submit: [err, err, err, { state: "running", text: "Still going" }, err, err, err,
                                            { state: "done", result: { id: 2 } }] })
            let done = null
            c.callJob("submit", ["{}"], (e, r) => done = { e: e, r: r })
            tryVerify(() => done !== null, 2000)
            compare(done.e, null)
            compare(done.r.id, 2)
        }

        // A view that closed hears nothing more, and asks nothing more.
        function test_nothing_is_called_back_after_the_view_closed() {
            const c = clientWith({ submit: [{ state: "running", text: "Sending to LEZ" }] })
            const calls = record(c)
            let done = null
            c.callJob("submit", ["{}"], (e, r) => done = { e: e, r: r })
            tryVerify(() => calls.filter(x => x.m === "job_status").length >= 2, 2000)
            c.destroy()
            wait(30)
            const asked = calls.filter(x => x.m === "job_status").length
            wait(40)
            compare(calls.filter(x => x.m === "job_status").length, asked)
            compare(done, null)
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    TestCase {
        name: "Main"
        when: windowShown

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        function findAll(item, name, found) {
            found = found || []
            if (item.objectName === name) found.push(item)
            for (let i = 0; i < item.children.length; ++i) findAll(item.children[i], name, found)
            return found
        }

        // The bridge not deployed or initialized: a neutral setup card in place
        // of the red error, pages in their empty states, and the card's
        // buttons go to Settings and to Deploy.
        function test_a_program_not_set_up_shows_a_setup_card_not_an_error_data() {
            return [
                { tag: "not deployed", text: "not_deployed: no program is deployed at ab", title: /isn't deployed yet/, body: /isn't deployed on this network/ },
                { tag: "not initialized", text: "not_initialized: the zXMR program ab is deployed but not initialized", title: /isn't started yet/, body: /deployed on this network, but not started/ }
            ]
        }

        function test_a_program_not_set_up_shows_a_setup_card_not_an_error(data) {
            const f = top.loadFixture()
            f.calls.state = { error: data.text }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const card = findChild(view, "setupNotice")
            verify(card)
            tryVerify(() => card.visible, 2000)
            verify(!findChild(view, "errorNotice").visible)
            verify(data.title.test(card.title), card.title)
            verify(data.body.test(findChild(card, "setupMessage").text), findChild(card, "setupMessage").text)
            // The configured program, short.
            compare(findChild(findChild(card, "setupProgram"), "fieldValue").text, f.calls.get_config.programIdAddress.short)
            compare(findChild(findChild(card, "setupProgram"), "fieldValue").text, "2cUwSd…hWsA")
            verify(findChild(card, "setupSettings").visible)
            verify(findChild(card, "setupDeploy").visible)
            verify(findChild(card, "setupRetry") === null)
            // The pages that need the bridge are empty, not failing.
            view.show("markets")
            const empty = findChild(view, "marketsEmpty")
            verify(empty)
            tryVerify(() => empty.visible, 2000)
            compare(empty.title, "No markets yet")
            // Open Settings (once the buttons are laid out side by side).
            tryVerify(() => findChild(card, "setupSettings").mapToItem(card, 0, 0).x > findChild(card, "setupDeploy").mapToItem(card, 0, 0).x, 2000)
            mouseClick(findChild(card, "setupSettings"))
            verify(view.settingsShown)
            verify(!view.deployShown)
            tryVerify(() => !card.visible, 2000)
            view.place = ""
            tryVerify(() => card.visible, 2000)
            // Open Deploy.
            compare(findChild(card, "setupDeploy").text, "Open Deploy")
            mouseClick(findChild(card, "setupDeploy"))
            verify(view.deployShown)
            tryVerify(() => !card.visible, 2000)
        }

        // The wallet is locked: the page's setup block points to the LEZ App, where the person unlocks it, as its
        // first step, before any account is chosen. zXMR never asks for the wallet's password.
        readonly property string lockedError: "wallet_closed: LEZ gave no account at ab: is the LEZ wallet unlocked and synced?"

        function locked(fixtureChanges, tweak) {
            const f = top.loadFixture()
            f.calls.state = { error: lockedError }
            Object.assign(f, fixtureChanges || {})
            if (tweak) tweak(f)
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const bar = barShown(view, "user")
            tryVerify(() => bar.step === "unlock", 2000)
            return { view: view, bar: bar, card: bar, calls: calls }
        }

        function test_no_wallet_open_asks_to_open_it_not_an_error() {
            const { view, bar } = locked()
            verify(!findChild(view, "errorNotice").visible)
            // Not the program card: nothing of LEZ can be read, so whether a program is there is not known.
            verify(!findChild(view, "setupNotice").visible)
            compare(findChild(bar, "setupTitle").text, "Unlock your LEZ wallet")
            compare(findChild(bar, "setupMessage").text, "Unlock it in the LEZ App.")
            verify(findChild(bar, "roleLocked").visible)
            // Check again reads once more, with the wallet open now.
            const retry = findChild(bar, "setupSecondary")
            verify(retry.visible)
            compare(retry.text, "Check again")
            view.client.fixture.calls.state = top.loadFixture().calls.state
            retry.clicked()
            tryVerify(() => view.client.head !== null, 5000)
            tryVerify(() => bar.step === "ready", 2000)
            verify(!findChild(bar, "setupStep").visible)
            verify(!findChild(bar, "roleLocked").visible)
        }

        function test_locked_block_has_no_password_and_opens_the_lez_wallet_app() {
            const { view, bar, calls } = locked()
            // No password field, no Unlock: the wallet is unlocked in its own app.
            verify(findChild(bar, "setupPassword") === null)
            verify(findChild(bar, "setupUnlock") === null)
            const open = findChild(bar, "setupPrimary")
            verify(open.visible)
            compare(open.text, "Open LEZ App")
            verify(open.possible)
            verify(findChild(bar, "setupOpenError") !== null && !findChild(bar, "setupOpenError").visible)
            open.clicked()
            compare(calls.filter(c => c.m === "zxmr_ui.openLezWallet").length, 1)
            // The request is out: the button says so until Basecamp answers.
            tryVerify(() => open.text === "Opening…" && !open.possible, 2000)
            compare(open.reason, "Opening the LEZ App…")
            view.client.backend.openLezJson = JSON.stringify({ state: "ok", error: "" })
            tryVerify(() => open.text === "Open LEZ App" && open.possible, 2000)
            verify(!findChild(bar, "setupOpenError").visible)
        }

        function test_locked_block_says_when_basecamp_did_not_open_the_app() {
            const { view, bar } = locked()
            view.client.backend.openLezJson = JSON.stringify({ state: "failed", error: "Basecamp did not answer in time. Open LEZ App in the sidebar." })
            const why = findChild(bar, "setupOpenError")
            verify(why.visible)
            compare(why.text, "Basecamp did not answer in time. Open LEZ App in the sidebar.")
            // Try again is possible.
            verify(findChild(bar, "setupPrimary").possible)
        }

        function test_locked_block_notices_the_wallet_was_unlocked() {
            const { view, bar, calls } = locked()
            // The block has the backend watch the wallet while it asks to unlock.
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.watchLezWallet" && c.a[0] === true), 1000)
            // The state's answer now: the wallet is open. The backend says so; the client reads LEZ again.
            view.client.fixture.calls.state = top.loadFixture().calls.state
            view.client.backend.lezWalletOpen = true
            tryVerify(() => view.client.head !== null, 5000)
            tryVerify(() => bar.step === "ready", 2000)
            // And the watch stops with the step.
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.watchLezWallet" && c.a[0] === false), 1000)
        }

        function test_locked_block_says_what_is_read() {
            const { view, bar } = locked()
            const line = findChild(bar, "setupReading")
            verify(!line.visible)
            const states = [
                { text: "Reading the bridge program on LEZ…", state: "reading" },
                { text: "Reading markets (3 of 7)…", state: "reading" },
                { text: "LEZ wallet syncing: block 19820 of 19827", state: "reading" },
                { text: "Waiting for the zXMR module to answer (12 s)", state: "reading" }
            ]
            for (const st of states) {
                view.client.backend.readingJson = JSON.stringify(st)
                verify(line.visible)
                compare(line.text, st.text)
                // One line, in the block: the page's strip gives way to it.
                verify(!findChild(view, "readingLine").visible)
            }
            // A failure is the banner's to say: the block shows only what is being read.
            view.client.backend.readingJson = JSON.stringify({ state: "failed", text: "Could not read the bridge program on LEZ: the zXMR module did not answer in 60 s (it may be waiting on LEZ). Trying again." })
            verify(!line.visible)
            view.client.backend.readingJson = JSON.stringify({ state: "idle", text: "" })
            verify(!line.visible)
        }

        // Every page: the strip says only what failed, when no banner says it. What is being read
        // is on hover of "Reading…" by the title, so the page does not flicker with each read.
        function test_reading_strip_says_only_what_failed() {
            const f = top.loadFixture()
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const line = findChild(view, "readingLine")
            verify(!line.visible)
            view.client.backend.readingJson = JSON.stringify({ state: "reading", text: "Reading your account…" })
            verify(!line.visible)
            compare(view.client.readingText, "Reading your account…")
            view.client.backend.readingJson = JSON.stringify({ state: "failed", text: "Could not read your account: the LEZ wallet did not answer in 60 s (it may be syncing). Trying again." })
            verify(line.visible)
            compare(line.text, "Could not read your account: the LEZ wallet did not answer in 60 s (it may be syncing). Trying again.")
            compare(line.color.toString(), Theme.palette.error.toString())
            // With the red banner up, it does not say the same twice.
            view.client.error = "zxmr_module.state did not answer (timeout)"
            verify(!line.visible)
            view.client.error = ""
            view.client.backend.readingJson = JSON.stringify({ state: "idle", text: "" })
            verify(!line.visible)
        }

        // The attestation module did not answer: when the backend says to read again, all is.
        function test_what_got_no_answer_is_read_again() {
            const f = top.loadFixture()
            const good = f.modules.monero_attestation_module.get_config
            f.modules.monero_attestation_module.get_config = { error: "monero_attestation_module.get_config did not answer (timeout)" }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            verify(view.client.attestationConfigError !== "")
            view.client.fixture.modules.monero_attestation_module.get_config = good
            view.client.backend.readAgain(["monero_attestation_module.get_config"])
            tryVerify(() => view.client.attestationConfigError === "" && view.client.attestation !== null, 5000)
        }

        // A balance that got no answer is read again as the periodic read does: what was read before stays.
        function test_a_balance_that_got_no_answer_is_read_again_quietly() {
            const f = fraudFixture()
            const account = f.modules.monero_attestation_module.get_config.account
            f.autoReadMs = 600000
            const view = stakesView(f)
            const field = findChild(view, "bondBalanceField")
            compare(field.value, "20 LGO")
            const reads = []
            view.client.calling.connect(m => reads.push(m))
            const answers = view.client.fixture.modules.lez_core.get_balance.answers
            answers[account] = { error: "lez_core.get_balance did not answer (timeout)" }
            view.client.backend.readAgain(["lez_core.get_balance"])
            tryVerify(() => reads.includes("lez_core.get_balance") && !view.client.balancesReading && !view.client.loading, 5000)
            compare(field.value, "20 LGO")
            answers[account] = "7000000000"
            view.client.backend.readAgain(["lez_core.get_balance"])
            tryVerify(() => field.value === "7 LGO", 3000)
            view.destroy()
        }

        // What a refresh does not read is read again by the page that asked for it, and only if it failed.
        function test_a_pages_own_read_that_got_no_answer_is_read_again() {
            const f = top.loadFixture()
            const good = f.calls.deploy_status
            f.calls.deploy_status = { error: "zxmr_module.deploy_status did not answer (timeout)" }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("deploy")
            const page = findChild(view, "deployPage")
            tryVerify(() => page.statusError !== "", 5000)
            view.client.fixture.calls.deploy_status = good
            view.client.backend.readAgain(["zxmr_module.deploy_status"])
            tryVerify(() => page.statusError === "" && page.status !== null, 5000)
        }

        // What was not read is said for as long as it is asked again, also while other reads come and go.
        function test_an_unanswered_read_stays_said_while_others_are_read() {
            const f = top.loadFixture()
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const line = findChild(view, "readingLine")
            const said = "Could not read the attestation's settings: the attestation module did not answer in 14 s (it may be waiting on LEZ). Trying again."
            view.client.backend.readingJson = JSON.stringify({ state: "failed", text: said, unanswered: said })
            verify(line.visible)
            view.client.backend.readingJson = JSON.stringify({ state: "reading", text: "Reading your account…", unanswered: said })
            verify(line.visible)
            compare(line.text, said)
            compare(line.color.toString(), Theme.palette.error.toString())
        }

        function test_a_real_error_is_still_an_error() {
            const f = top.loadFixture()
            f.calls.state = { error: "lez_core: connection refused" }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const notice = findChild(view, "errorNotice")
            tryVerify(() => notice.visible, 2000)
            compare(notice.message, "lez_core: connection refused")
            verify(!findChild(view, "setupNotice").visible)
        }

        // The attestation not initialized: a neutral card on Relay's pages,
        // pointing to Settings and Deploy, in place of the error state.
        function test_an_attestation_not_set_up_shows_a_setup_card_on_relay() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.attestation = { error: "attestation_not_initialized: the attestation " + "ef".repeat(32) + " is deployed but not initialized" }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            verify(!findChild(view, "errorNotice").visible)
            verify(!findChild(view, "setupNotice").visible)
            const relay = findChild(view, "relayView")
            const cards = findAll(relay, "attestationSetup")
            compare(cards.length, 3)
            compare(view.client.attestationSetup, "not_initialized")
            ;["stakes", "headers", "disputes"].forEach(function (screen, i) {
                view.show(screen)
                const card = cards[i]
                tryVerify(() => card.visible, 2000)
                verify(/attestation program isn't started yet/.test(card.title), card.title)
                verify(findChild(card, "setupSettings").visible)
                verify(findChild(card, "setupDeploy").visible)
                verify(!findChild(relay, screen === "headers" ? "relayState" : screen === "stakes" ? "stakesState" : "disputesState").visible, screen)
            })
            // Deploy / initialize goes to the Deploy page.
            mouseClick(findChild(cards[1], "setupDeploy"))
            verify(view.deployShown)
        }

        function test_mint_submits_request_deposit() {
            const view = createTemporaryObject(mainComponent, top, { fixture: top.loadFixture(), width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const sent = []
            view.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            view.show("market/1")
            const button = findChild(view, "reserveButton")
            verify(button)
            tryVerify(() => button.visible && button.possible, 2000)
            mouseClick(findChild(view, "reserveButtonAsk"))
            compare(sent.length, 0)
            tryVerify(() => findChild(view, "reserveButtonConfirm").width > 0, 2000)
            mouseClick(findChild(view, "reserveButtonConfirm"))
            tryVerify(() => sent.length === 1, 2000)
            compare(JSON.parse(sent[0].replace(/"amount":(\d+)/, '"amount":"$1"')),
                    { op: "request_deposit", vault: 4, amount: "2500000000000",
                      terms: { bond_bps: 500, operator_fee_bps: 30 }, curator_fee_bps: 10 })
        }

        function test_deposit_shows_the_reserve_address() {
            const view = createTemporaryObject(mainComponent, top, { fixture: top.loadFixture(), width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("deposit/17")
            const field = findChild(view, "reserveAddress")
            verify(field)
            tryVerify(() => field.visible, 2000)
            const v = view.client.vault(4)
            const shown = findChild(field, "fieldValue").text
            compare(shown.length, 95)
            compare(shown, v.reserve_address)
            compare(Z.parseAddress(shown, "Mainnet").error, undefined)
        }

        function test_redeem_sends_the_address_string() {
            const f = top.loadFixture()
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const sent = []
            view.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            view.show("redeem")
            // Burning asks again first: nothing goes out until Confirm.
            const ask = findChild(view, "burnButtonAsk")
            verify(ask)
            tryVerify(() => ask.visible && ask.enabled, 2000)
            ask.clicked()
            wait(50)
            compare(sent.length, 0)
            const confirm = findChild(view, "burnButtonConfirm")
            tryVerify(() => confirm.visible, 1000)
            verify(findChild(view, "burnButtonDetail").text.indexOf("burns 1.2 zXMR-EMB for good") >= 0, findChild(view, "burnButtonDetail").text)
            confirm.clicked()
            tryVerify(() => sent.length === 1, 2000)
            const ix = JSON.parse(sent[0].replace(/"amount":(\d+)/, '"amount":"$1"'))
            compare(ix.op, "request_redemption")
            compare(ix.amount, "1200000000000")
            compare(ix.address, f.extras.redeemAddress)
        }

        // Every screen, as each persona, beside the sidebar (1280) and under
        // the switcher (700, 390), without a QML warning (init).
        function test_every_screen_loads() {
            const f = top.loadFixture()
            for (const width of [1280, 700, 390]) {
                for (const persona of [null, "operate", "curate", "feed"]) {
                    const fx = JSON.parse(JSON.stringify(f))
                    if (persona) top.asAll(fx, fx.personas[persona])
                    const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width, height: 1000 })
                    tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
                    compare(view.sideShown, width === 1280)
                    compare(findChild(view, "sidebar").visible, width === 1280)
                    compare(findChild(view, "switcher").visible, width !== 1280)
                    for (const s of ["markets", "market/1", "market/8", "deposits", "deposit/14", "deposit/15", "redeem", "tokens", "operate", "curate", "relay", "disputes", "stakes", "oracle", "overview", "settings"]) {
                        view.show(s)
                        wait(20)
                    }
                }
            }
        }

        // Click a page of the sidebar or the switcher once its row has been
        // laid out: a role's pages are made anew when the role changes.
        function clickPage(view, name) {
            const item = findChild(view, name)
            verify(item)
            waitForItemPolished(item.parent)
            mouseClick(item)
        }

        function loaded(fx, width) {
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width || 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            return view
        }

        // The overlay holds the dialogs: find an item in it.
        function inOverlay(name) {
            return findChild(top.Window.window.contentItem, name)
        }

        // Each role has its own account, selected at the top of its pages, not in the sidebar.
        function barOf(view, role) {
            return findAll(view, "roleAccountBar").find(b => b.role === role) || null
        }

        // The accounts the LEZ wallet offers, in the shape of the draft LIP's `lez.accounts.select`.
        function offered(role, accounts) {
            return JSON.stringify({ role: role, state: "choosing",
                                    request: { schema: "lez.accounts.v1", chain: "lez:regtest", kinds: ["public"], count: "one" },
                                    accounts: accounts || [
                                        { ref: "lez:regtest:" + b58a, kind: "public", label: "Account 3eHk", short: short0 },
                                        { ref: "lez:regtest:" + b58b, kind: "public", label: "Curator", short: short1 } ] })
        }

        function picked(role, account) {
            return JSON.stringify({ role: role, state: "ok", account: account, ref: "lez:regtest:" + b58b, error: "" })
        }

        readonly property string acct0: "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0"
        readonly property string acct1: "97dfd460abff6c41dd15d920eec9aba883d3756c6c1a165c0a72f2f90d4fa77f"
        // The same accounts as the LEZ App shows them: base58.
        readonly property string b58a: "3eHkM3mWjutxbc3EQwnVQHyymDgbZfK4EhZRectK11jV"
        readonly property string b58b: "BDrX4t5P8ugz6x3e47B67hhVhMYpqucsqZKJdMtuHKUz"
        // Their short forms, as the LEZ App cuts them (the first 6, the last 4), which the module makes.
        readonly property string short0: "3eHkM3…11jV"
        readonly property string short1: "BDrX4t…HKUz"
        readonly property string b58relayer: "7gyGAp71YXQRoxmFBaHxofQXAipvgHyBKPyxmdSJxyvz"
        readonly property string short63: "7gyGAp…xyvz"

        // Every role shows the account it acts as, and the sidebar and the switcher choose none.
        function test_every_role_shows_its_own_account_bar() {
            const view = loaded(top.loadFixture())
            verify(!findChild(view, "accountPicker"))
            verify(!findChild(view, "topAccountChoose"))
            verify(findChild(view, "accountsHint").visible)
            compare(findChild(view, "accountNetwork").text, "Monero regtest")
            for (const role of ["user", "operator", "curator", "relayer"]) {
                const bar = barOf(view, role)
                verify(bar, role)
                // A config that names one account for every role: each acts as it, and says so.
                compare(bar.account, acct0, role)
                compare(bar.source, "chosen", role)
                compare(findChild(bar, "selectAccount").text, "Change")
            }
            // The oracle is under Relay, with an account of its own.
            view.show("oracle")
            const oracle = barOf(view, "oracle")
            verify(oracle)
            verify(oracle.visible)
            compare(oracle.account, acct0)
        }

        // Selecting: the backend lists the wallet's public accounts, nothing is chosen for the person,
        // and a pick changes that role only, through zxmr_module.
        function test_select_an_account_for_a_role() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            compare(calls.find(c => c.m === "zxmr_ui.selectAccount").a, ["curator", "regtest"])
            compare(view.client.selectingRole, "curator")
            tryVerify(() => bar.dialog.opened, 2000)
            verify(inOverlay("selectAsking").visible)
            view.client.backend.accountSelectJson = offered("curator")
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            // By the name the wallet gave it, else the LEZ App's default, and the address shortened as the LEZ App does.
            compare(bar.dialog.list.itemAt(0).button.text, "Account 3eHk  ·  3eHkM3…11jV")
            compare(bar.dialog.list.itemAt(1).button.text, "Curator  ·  BDrX4t…HKUz")
            // Nothing is preselected: no change has been asked or made.
            verify(!calls.some(c => c.m === "account_change" || c.m === "choose_account"))
            bar.dialog.list.itemAt(1).button.clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.pickAccount"), 2000)
            compare(calls.find(c => c.m === "zxmr_ui.pickAccount").a, ["lez:regtest:" + b58b])
            view.client.backend.accountSelectJson = picked("curator", acct1)
            tryVerify(() => calls.some(c => c.m === "choose_account"), 2000)
            compare(calls.find(c => c.m === "account_change").a, ["curator", acct1])
            compare(calls.find(c => c.m === "choose_account").a, ["curator", acct1, "[]"])
            tryVerify(() => bar.account === acct1 && bar.source === "chosen", 2000)
            tryVerify(() => !bar.dialog.visible, 2000)
            compare(view.client.selectingRole, "")
            // Only the curator's: the other roles still act as the old account.
            compare(view.client.curatorAccount, acct1)
            for (const role of ["operator", "oracle", "user"]) compare(view.client.roleAccount(role), acct0, role)
            compare(view.client.roleSource("operator"), "chosen")
        }

        // A LEZ wallet app provides `lez.accounts.select`: Select account raises it, the person chooses in the wallet, and the
        // account the receipt names is the choice at once. zXMR lists nothing, and the module is given the wallet's entry (the
        // CAIP-10 ref and label) with the account.
        function test_with_a_wallet_that_provides_the_intent_the_wallet_chooses() {
            const f = top.loadFixture()
            const entry = { ref: "lez:regtest:" + b58b, kind: "public", label: "Curator" }
            f.walletApp.accountSelectProvider = { state: "ok", via: "wallet", account: acct1, ref: entry.ref, kind: "public", label: "Curator",
                                                  entry: entry, accounts: [Object.assign({ short: short1 }, entry)], note: "", error: "" }
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            compare(calls.find(c => c.m === "zxmr_ui.selectAccount").a, ["curator", "regtest"])
            tryVerify(() => bar.dialog.opened, 2000)
            // Straight to the account the wallet named; no list to pick from was read, and nothing was asked of the module before.
            tryVerify(() => calls.some(c => c.m === "account_change"), 2000)
            // The module is given the wallet's entry to check too, so what it says names the account by its label.
            const checked = calls.find(c => c.m === "account_change").a
            compare(checked[0], "curator")
            compare(JSON.parse(checked[1]), entry)
            tryVerify(() => calls.some(c => c.m === "choose_account"), 2000)
            const chosen = calls.find(c => c.m === "choose_account").a
            compare(chosen[0], "curator")
            compare(JSON.parse(chosen[1]), entry)
            compare(chosen[2], "[]")
            tryVerify(() => bar.account === acct1 && bar.source === "chosen", 2000)
            tryVerify(() => !bar.dialog.visible, 2000)
            compare(view.client.curatorAccount, acct1)
            for (const role of ["operator", "oracle", "user"]) compare(view.client.roleAccount(role), acct0, role)
        }

        // While the wallet is asked the dialog says so, and says what the wallet named that zXMR does not use.
        function test_the_wallets_own_choice_is_said_and_its_notes_shown() {
            const f = top.loadFixture()
            const entry = { ref: "lez:regtest:" + b58b, kind: "public", label: "Curator" }
            f.walletApp.accountSelectProvider = { state: "ok", via: "wallet", account: acct1, ref: entry.ref, kind: "public", label: "Curator",
                                                  entry: entry, accounts: [Object.assign({ short: short1 }, entry)], error: "",
                                                  note: "zXMR signs as public accounts only: 1 private account(s) the wallet named were ignored." }
            f.calls.account_change = { curator: { warnings: ["Something stays behind."] } }
            const view = loaded(f)
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            tryVerify(() => inOverlay("selectNote").visible, 2000)
            verify(inOverlay("selectNote").text.indexOf("public accounts only") >= 0)
            // The intro is the wallet's, not the list's.
            verify(inOverlay("selectIntro").text.indexOf("Choose it in your LEZ wallet") >= 0)
            verify(!inOverlay("selectAsking").visible)
            // The account is shown as it was named; the change waits for the person.
            tryVerify(() => bar.dialog.list.count === 1, 2000)
            compare(bar.dialog.list.itemAt(0).button.text, "Curator  ·  BDrX4t…HKUz")
            tryVerify(() => inOverlay("changeAnyway").visible, 2000)
        }

        // The wallet is being asked: say so, in the wallet's words, before anything is listed.
        function test_while_the_wallet_is_asked_the_dialog_waits_on_it() {
            const f = top.loadFixture()
            const view = loaded(f)
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            tryVerify(() => inOverlay("selectAsking").visible, 2000)
            verify(inOverlay("selectAsking").text.indexOf("Waiting for your LEZ wallet") >= 0)
            compare(bar.dialog.list.count, 0)
        }

        // The node is pushing headers, which keeps the wallet busy: the dialog says so, with how far it is, and offers to
        // turn automatic pushing off.
        function test_a_push_that_keeps_the_wallet_busy_is_said_and_can_be_turned_off() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            tryVerify(() => inOverlay("selectAsking").visible, 2000)
            view.client.pushing = false
            verify(!inOverlay("selectBusy").visible)
            verify(!inOverlay("selectStopAuto").visible)

            view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { autoRelay: true })
            view.client.pushStatus = { running: true, auto: true, total: 1836, sent: 312 }
            view.client.pushing = true
            tryVerify(() => inOverlay("selectBusy").visible, 2000)
            verify(inOverlay("selectBusy").text.indexOf("312 of 1,836 sent") >= 0, inOverlay("selectBusy").text)
            // Also while lez_core does not answer and the read is made again.
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "failed", kind: "timeout", retry: true, error: "x" })
            verify(inOverlay("selectBusy").visible)
            // Every button is inside the dialog.
            for (const name of ["selectClose", "selectStopAuto", "selectOpenWallet", "selectAgain"]) {
                const b = inOverlay(name)
                verify(b.visible, name)
                tryVerify(() => b.mapToItem(bar.dialog.contentItem, 0, 0).x + b.width <= bar.dialog.contentItem.width + 1, 2000, name)
            }
            inOverlay("selectStopAuto").clicked()
            tryVerify(() => calls.some(c => c.m === "monero_attestation_module.configure" && JSON.parse(c.a[0]).autoRelay === false), 2000)
            tryVerify(() => inOverlay("selectAutoStopped").visible, 2000)
            verify(!inOverlay("selectStopAuto").visible)
            // With the accounts there, nothing is waited for.
            view.client.backend.accountSelectJson = offered("curator")
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            verify(!inOverlay("selectBusy").visible)
        }

        // A refresh waits on LEZ while headers are pushed: the account chosen shows without it.
        function test_an_account_chosen_during_a_refresh_shows_at_once() {
            const view = loaded(top.loadFixture())
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.loading = true
            view.client.backend.accountSelectJson = picked("curator", acct1)
            tryVerify(() => bar.source === "chosen" && bar.account === acct1, 2000)
            verify(view.client.refreshAgain)
        }

        // The wallet's chooser did not open: the person can ask again instead of waiting with no end.
        function test_a_wallet_asked_for_long_can_be_asked_again() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            tryVerify(() => inOverlay("selectAsking").visible, 2000)
            verify(!inOverlay("selectAskAgain").visible)
            bar.waitedLong = true
            verify(inOverlay("selectWaitedLong").visible)
            verify(inOverlay("selectOpenWallet").visible)
            calls.length = 0
            inOverlay("selectAskAgain").clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            verify(!inOverlay("selectAskAgain").visible)
        }

        // An account that cannot sign is listed greyed out, with why under it; the others can still be picked.
        function test_an_account_that_cannot_sign_is_greyed_out_with_why() {
            const f = top.loadFixture()
            const own = Object.assign(JSON.parse(offered("curator")), { via: "zxmr" })
            own.accounts[0].unusable = "This is the bridge program's address, not an account to sign with."
            f.walletApp.accountSelectOwn = own
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened && bar.dialog.list.count === 2, 2000)
            const program = bar.dialog.list.itemAt(0), account = bar.dialog.list.itemAt(1)
            verify(!program.button.enabled)
            verify(program.why.visible)
            compare(program.why.text, "This is the bridge program's address, not an account to sign with.")
            mouseClick(program.button)
            verify(!calls.some(c => c.m === "zxmr_ui.pickAccount"))
            verify(!account.why.visible)
            mouseClick(account.button)
            compare(calls.find(c => c.m === "zxmr_ui.pickAccount").a, ["lez:regtest:" + b58b])
        }

        // No wallet app provides the intent: zXMR's own list opens, in the same shape, and a pick is the same choice.
        function test_without_a_provider_the_own_list_opens() {
            const f = top.loadFixture()
            f.walletApp.accountSelectOwn = Object.assign(JSON.parse(offered("curator")), { via: "zxmr" })
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            // Nothing was asked of the module, nothing preselected.
            verify(!calls.some(c => c.m === "account_change" || c.m === "choose_account"))
            compare(bar.dialog.list.itemAt(0).button.text, "Account 3eHk  ·  3eHkM3…11jV")
            compare(bar.dialog.list.itemAt(1).button.text, "Curator  ·  BDrX4t…HKUz")
            // The own list's intro is the one that says the list is read from the wallet.
            verify(inOverlay("selectIntro").text.indexOf("public accounts") >= 0)
            bar.dialog.list.itemAt(1).button.clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.pickAccount"), 2000)
            compare(calls.find(c => c.m === "zxmr_ui.pickAccount").a, ["lez:regtest:" + b58b])
            // What the backend answers to the pick (its `picked`): the entry goes to the module with the account.
            const entry = { ref: "lez:regtest:" + b58b, kind: "public", label: "Curator" }
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "ok", via: "zxmr", account: acct1, ref: entry.ref,
                                                                     kind: "public", label: "Curator", entry: entry, accounts: [Object.assign({ short: short1 }, entry)], note: "", error: "" })
            tryVerify(() => calls.some(c => c.m === "choose_account"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "choose_account").a[1]), entry)
            tryVerify(() => bar.account === acct1, 2000)
        }

        // The wallet was asked and could not serve (a chain it does not serve): zXMR's own list opens, with a quiet note
        // that says why, and not an error.
        function test_a_wallet_that_could_not_serve_leaves_the_own_list_with_a_quiet_note() {
            const f = top.loadFixture()
            const note = "Your LEZ wallet could not offer an account for lez:local (failed), so these are its public accounts, listed here."
            f.walletApp.accountSelectOwn = Object.assign(JSON.parse(offered("curator")), { via: "zxmr", note: note })
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            tryVerify(() => inOverlay("selectNote").visible, 2000)
            compare(inOverlay("selectNote").text, note)
            verify(!inOverlay("selectFailed").visible)
            // Nothing is chosen for the person.
            verify(!calls.some(c => c.m === "account_change" || c.m === "choose_account"))
        }

        // Each role's choice reaches what that role reads: its own records, and the request the module is asked with.
        function test_each_role_reads_with_its_own_account() {
            const f = top.loadFixture()
            f.calls.role_accounts = {
                curator: { account: f.personas.curate, source: "chosen" },
                operator: { account: f.personas.operate, source: "chosen" },
                oracle: { account: f.personas.feed, source: "chosen" },
                user: { account: acct0, source: "chosen" } }
            const view = loaded(f)
            const c = view.client
            compare(c.curatorAccount, f.personas.curate)
            compare(c.operatorAccount, f.personas.operate)
            compare(c.oracleAccount, f.personas.feed)
            compare(c.userAccount, acct0)
            verify(c.mine(c.markets, "curator").length > 0)
            verify(c.mine(c.vaults, "operator").length > 0)
            verify(c.mine(c.vaults, "operator").every(v => Z.sameAccount(v.operator, f.personas.operate)))
            verify(c.mine(c.markets, "curator").every(m => Z.sameAccount(m.curator, f.personas.curate)))
            verify(c.mine(c.deposits, "user").every(d => Z.sameAccount(d.user, acct0)))
            compare(c.curateEnv.account, f.personas.curate)
            // Operate acts as the operator's account: it has vaults, and the way to open one is open.
            view.show("operate")
            tryVerify(() => findChild(view, "openVaultButton") !== null && findChild(view, "openVaultButton").visible, 3000)
            compare(findChild(view, "openVaultButton").enabled, true)
            // The oracle's feeds are its own.
            compare(c.oracle.account, f.personas.feed)
            verify(c.feeds.some(x => x.mine))
        }

        // A role that never chose, with no old account either, has none selected: its actions are greyed
        // with the reason, and the bar offers the choice.
        function test_a_role_never_chosen_has_no_account_and_its_actions_wait() {
            const f = top.loadFixture()
            top.asAll(f, "0".repeat(64))
            const view = loaded(f)
            const c = view.client
            compare(c.configured, true)
            for (const role of ["curator", "operator", "oracle", "user"]) {
                compare(c.roleSource(role), "none", role)
                compare(c.hasRole(role), false, role)
                if (role !== "oracle") compare(barOf(view, role).account, "", role)
            }
            compare(findChild(barOf(view, "operator"), "selectAccount").text, "Select account")
            // The roles' accounts are read after the page loads: wait for the answer, not "reading…".
            tryCompare(findChild(barOf(view, "operator"), "roleAccount"), "text", "Operator account: none selected")
            // The title says what to do; no paragraph under it.
            tryVerify(() => !findChild(barOf(view, "operator"), "setupMessage").visible)
            // Curate: opening a market is greyed with the reason; nothing is curated.
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            const open = findChild(page, "openFirstMarket")
            compare(open.possible, false)
            verify(open.reason.indexOf("Select the curator's account first") === 0, open.reason)
            // Operate: no vault, and the way to open one is greyed.
            view.show("operate")
            const link = findChild(view, "openVaultLink")
            compare(link.enabled, false)
            const state = findChild(view, "noVaultState")
            verify(state.message.indexOf("Select the operator's account first") === 0, state.message)
            // Oracle: making a feed is greyed with the reason.
            view.show("oracle")
            compare(barOf(view, "oracle").account, "")
            compare(findChild(barOf(view, "oracle"), "selectAccount").text, "Select account")
            const oracle = findChild(view, "oraclePage")
            verify(oracle.postReason({}).indexOf("Select the oracle's account first") === 0, oracle.postReason({}))
        }

        // ── The setup block, state by state (the backend's decision: tests/backend/setup_logic_test.cpp) ──

        // A role's page is made when it is first shown: show it, then find its block.
        function barShown(view, role) {
            view.show({ curator: "curate", operator: "operate", oracle: "oracle", user: "use", relayer: "relay" }[role])
            return barOf(view, role)
        }
        // The fixture's own name for the first account ("you"): taken away, the LEZ App's default shows.
        function unnamed(f) { delete f.extras.names[acct0]; return f }
        function lineOf(bar) { return findChild(bar, "roleAccount").text }
        function stepOf(bar) { return findChild(bar, "setupStep") }

        // The LEZ wallet locked, the account remembered: it is shown, not "none selected", and the block says it is
        // used once the wallet is unlocked. Unlocking is the one step; selecting waits.
        function test_locked_with_a_remembered_account_shows_it() {
            const { view, bar } = locked(null, unnamed)
            for (const role of ["curator", "operator", "oracle", "user", "relayer"]) {
                const b = barShown(view, role)
                tryVerify(() => b.step === "unlock", 2000, role)
                const line = lineOf(b)
                verify(line.indexOf("none selected") < 0 && line.indexOf("can't tell") < 0, role + ": " + line)
                verify(line.indexOf("3eHkM3…11jV") > 0, line)
                compare(findChild(b, "roleLocked").text, "LEZ wallet locked")
                compare(findChild(b, "selectAccount").text, "Change")
            }
            compare(lineOf(bar), "Depositor account: Account 3eHk · 3eHkM3…11jV")
            compare(findChild(bar, "setupMessage").text, "Unlock it in the LEZ App.")
            // Nothing says "not chosen", and Change is greyed with the reason: the wallet is what lists accounts.
            verify(findChild(bar, "selectAccount").reason.indexOf("Unlock your LEZ wallet") === 0)
            // Never the hex.
            verify(!/[0-9a-f]{12}/.test(lineOf(bar)))
        }

        // Locked and nothing chosen: said as it is, and still the unlock first.
        function test_locked_with_no_account_says_none_selected_and_unlocks_first() {
            const { view, bar } = locked(null, f => top.asAll(unnamed(f), ""))
            compare(bar.step, "unlock")
            compare(lineOf(bar), "Depositor account: none selected")
            compare(findChild(bar, "setupMessage").text, "Unlock it in the LEZ App.")
            compare(findChild(bar, "setupPrimary").text, "Open LEZ App")
            verify(!findChild(bar, "roleHot").visible)
            // Unlocked: the next step is the account.
            view.client.fixture.calls.state = top.loadFixture().calls.state
            findChild(bar, "setupSecondary").clicked()
            tryVerify(() => bar.step === "select", 5000)
            compare(findChild(bar, "setupTitle").text, "Select the depositor's account")
            compare(findChild(bar, "selectAccount").text, "Select account")
            verify(findChild(bar, "selectAccount").primary)
            verify(!findChild(bar, "roleLocked").visible)
        }

        // The roles' accounts could not be read: said so, never "none selected" nor an account.
        function test_unreadable_roles_say_they_cannot_tell() {
            const f = top.loadFixture()
            f.calls.role_accounts = { error: "zxmr_module did not answer (timeout)" }
            unnamed(f)
            const view = loaded(f)
            const bar = barOf(view, "user")
            tryVerify(() => bar.step === "unreadable", 2000)
            compare(lineOf(bar), "Depositor account: can't tell")
            compare(findChild(bar, "setupTitle").text, "Can't tell which account the depositor uses")
            compare(findChild(bar, "setupPrimary").text, "Check again")
            tryVerify(() => findChild(bar, "setupPrimary").possible, 2000)
            compare(view.client.roleAccount("user"), "")
            // Check again reads once more, and the account is there.
            delete view.client.fixture.calls.role_accounts
            findChild(bar, "setupPrimary").clicked()
            tryVerify(() => bar.step === "ready", 5000)
            compare(lineOf(bar), "Depositor account: Account 3eHk · 3eHkM3…11jV")
        }

        // The relayer's account is the attestation module's: when it cannot be read, Relay says so.
        function test_the_relayers_account_unread_says_it_cannot_tell() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.get_config = { error: "monero_attestation_module did not answer" }
            const view = loaded(f)
            const bar = barShown(view, "relayer")
            tryVerify(() => bar.step === "unreadable", 2000)
            compare(lineOf(bar), "Relayer account: can't tell")
            // The other roles are the bridge's own and stay known, each once its own answer is in.
            const user = barShown(view, "user")
            tryVerify(() => user.step === "ready", 5000)
        }

        // Reading, before anything is known: neither "none" nor an account.
        function test_before_the_first_read_the_block_says_reading() {
            const f = top.loadFixture()
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            const bar = barOf(view, "user")
            verify(bar.step === "reading" || bar.step === "ready")
            if (bar.step === "reading") {
                compare(lineOf(bar), "Reading which account the depositor uses…")
                verify(findChild(bar, "selectAccount").reason !== "")
            }
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            tryVerify(() => bar.step === "ready", 2000)
        }

        // Another read is still out (the wallet's state is not known) but the account was read: none is chosen.
        function test_no_account_is_said_while_the_rest_is_read() {
            const f = top.loadFixture()
            top.asAll(f, "")
            const view = loaded(f)
            view.client.refreshedAt = 0
            const bar = barShown(view, "oracle")
            tryVerify(() => bar.step === "reading", 2000)
            compare(lineOf(bar), "Oracle account: none selected")
        }

        // What each state asks of the backend, and what the block draws from the answer: one step, one primary button.
        function test_the_block_shows_the_first_step_that_is_not_done() {
            const f = top.loadFixture()
            top.asAll(f, "")
            const view = loaded(f)
            const bar = barShown(view, "curator")
            tryVerify(() => bar.step === "select", 2000)
            verify(stepOf(bar).visible)
            compare(findChild(bar, "setupTitle").text, "Select the curator's account")
            verify(!findChild(bar, "setupPrimary").visible)
            verify(!findChild(bar, "setupSecondary").visible)
            verify(findChild(bar, "selectAccount").primary)
            // Choosing for one role asks nothing of the others, and a role with an account has no step.
            const facts = view.client.setupFacts("curator", {})
            compare(facts.choice, "none")
            compare(facts.wallet, "open")
            compare(view.client.setupFacts("relayer", {}).choice, "chosen")
            const relayer = barShown(view, "relayer")
            tryVerify(() => relayer.step === "ready", 5000)
            verify(!stepOf(relayer).visible)
        }

        // Selecting is greyed, with why, while another account is being chosen.
        function test_selecting_waits_while_another_account_is_chosen() {
            const view = loaded(top.loadFixture())
            const bar = barShown(view, "curator")
            const other = barShown(view, "operator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            // A re-read can grey it first, with its own reason.
            tryVerify(() => !other.selectButton.possible && other.selectButton.reason === "An account is being chosen.", 2000)
            inOverlay("selectClose").clicked()
            tryVerify(() => other.selectButton.possible, 2000)
        }

        // The block is the same size whatever it says: the quiet line, and a step only when there is one (no jump on a re-read).
        function test_the_block_does_not_move_on_a_re_read() {
            const view = loaded(top.loadFixture())
            const bar = barOf(view, "user")
            const before = [bar.width, bar.height]
            for (let n = 0; n < 3; ++n) {
                view.client.refresh()
                for (let i = 0; i < 20; ++i) { compare([bar.width, bar.height], before); wait(5) }
            }
            tryVerify(() => !view.client.loading, 3000)
            compare([bar.width, bar.height], before)
        }

        // A config with only the old `account` gives every role none: nothing is preselected, nothing acts as it.
        function test_a_config_with_only_account_gives_every_role_none() {
            const f = top.loadFixture()
            delete f.calls.get_config.accounts
            f.calls.get_config.account = acct0
            f.modules.monero_attestation_module.get_config.account = ""
            const view = loaded(f)
            for (const role of ["curator", "operator", "oracle", "user", "relayer"]) {
                const b = barShown(view, role)
                compare(b.account, "", role)
                tryVerify(() => b.step === "select", 2000, role)
                compare(lineOf(b), (role === "user" ? "Depositor" : role.charAt(0).toUpperCase() + role.slice(1)) + " account: none selected", role)
            }
            for (const role of ["curator", "operator", "oracle", "user"]) compare(view.client.roleSource(role), "none", role)
        }

        // "Used as a hot wallet" only where the node signs by itself, whatever the page: the operator's duties
        // (access to the reserve wallet in force), the oracle's feeds kept fresh, the relayer's pushes and defence.
        // The curator and the depositor sign only when asked, and never carry it.
        function test_the_hot_wallet_is_said_only_where_the_node_signs_alone() {
            const f = top.loadFixture()
            const view = loaded(f)
            // A page's block exists while the page is shown.
            const hot = role => barShown(view, role).hot
            tryVerify(() => hot("operator") === true, 2000)
            tryVerify(() => hot("oracle") === true, 2000)
            tryVerify(() => hot("curator") === false, 2000)
            tryVerify(() => hot("user") === false, 2000)
            // The relayer: its automatic pushes, or its defence.
            tryVerify(() => hot("relayer") === false, 2000)
            const settings = (v, extra) => { view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, extra) }
            settings(view, { autoRelay: true })
            tryVerify(() => hot("relayer") === true, 2000)
            settings(view, { autoRelay: false, autoDefend: true })
            tryVerify(() => hot("relayer") === true, 2000)
            settings(view, { autoDefend: false })
            tryVerify(() => hot("relayer") === false, 2000)
            // Said on the page, next to the account, in the same words for every role.
            const word = findChild(barShown(view, "operator"), "roleHot")
            tryVerify(() => word.visible, 2000)
            compare(word.text, "used as a hot wallet")
            verify(!findChild(barShown(view, "user"), "roleHot").visible)
        }

        // Accounts are said as the LEZ App says them: the name it was given there, else "Account <first 4 of base58>",
        // the address in base58 cut first 6 … last 4; the hex is never on screen.
        function test_accounts_are_said_as_the_lez_app_says_them() {
            // The address, its short form and the default name are zxmr_module's (address.rs): the view puts a name and an address together.
            const info0 = { address: b58a, short: short0, name: "Account 3eHk" }
            compare(Z.accountName(acct0, {}, info0), "Account 3eHk")
            compare(Z.accountName(acct0, {}, null), "Account")
            compare(Z.accountName(acct0, { [acct0]: "Relayer" }, info0), "Relayer")
            compare(Z.nameOf(acct0, {}, info0), "Account 3eHk · 3eHkM3…11jV")
            compare(Z.nameOf(acct0, { [acct0]: "Relayer" }, info0), "Relayer · 3eHkM3…11jV")
            compare(Z.nameOf(acct0, { [acct0]: "Relayer" }, null), "Relayer")
            compare(Z.nameOf("", {}, info0), "")
        }

        // An account the client holds alone (a role's) is asked of the module, which says its address; the records carry
        // theirs beside each id, and the hex of neither is on screen.
        function test_the_module_says_every_address() {
            const f = top.loadFixture()
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            tryVerify(() => view.client.addressBook[acct0] !== undefined, 3000)
            compare(view.client.addressBook[acct0], { address: b58a, short: short0, name: "Account 3eHk" })
            // (the fixture names this account "you")
            compare(view.client.nameOf(acct0), "you · 3eHkM3…11jV")
            compare(view.client.fullAddressOf(acct0), b58a)
            // A market's curator comes with its address, so nothing is asked for it.
            const m = view.client.markets[0]
            compare(m.curatorAddress.address, Z.hex(m.curator) === acct0 ? b58a : m.curatorAddress.address)
            verify(m.curatorAddress.short.indexOf("…") === 6, m.curatorAddress.short)
            compare(view.client.nameOf(m.curator, m.curatorAddress).indexOf(Z.hex(m.curator).slice(0, 8)), -1)
        }

        // The name the person gave the account in the LEZ App is read from LEZ (lez_core), once the wallet is open,
        // and shown by the role's line and every list; before it is read, and while the wallet is locked, the default.
        function test_the_name_from_the_lez_wallet_is_shown() {
            const f = top.loadFixture()
            f.modules.lez_core.get_all_labels_for_account = { byArg: 0, answers: { [acct0]: ["Relayer", "hot"], [acct1]: [] } }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            const seen = []
            view.client.calling.connect((m, a) => seen.push(m + " " + a.join(" ")))
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.client.refresh()
            wait(300)
            const bar = barOf(view, "user")
            tryVerify(() => view.client.accountLabels[acct0] !== undefined, 3000, JSON.stringify(view.client.accountLabels) + seen.filter(m => m.indexOf("lez_core") >= 0 || m.indexOf("role_acc") >= 0).join("|"))
            tryVerify(() => lineOf(bar) === "Depositor account: Relayer, hot · 3eHkM3…11jV", 3000, lineOf(bar))
            compare(view.client.nameOf(acct0), "Relayer, hot · 3eHkM3…11jV")
            // An account the client holds alone is asked of the module, and has its name only until it answers.
            compare(view.client.nameOf(acct1), "ember.lez")
            view.client.resolveAddresses([acct1])
            tryVerify(() => view.client.nameOf(acct1) === "ember.lez · BDrX4t…HKUz", 2000, view.client.nameOf(acct1))
        }

        // A name that was read stays while the wallet is locked: the line does not fall back to the default.
        function test_a_name_read_before_the_wallet_locked_is_kept() {
            const f = top.loadFixture()
            f.modules.lez_core.get_all_labels_for_account = { byArg: 0, answers: { [acct0]: ["Relayer"] } }
            const view = loaded(f)
            const bar = barOf(view, "user")
            tryVerify(() => lineOf(bar) === "Depositor account: Relayer · 3eHkM3…11jV", 3000)
            view.client.fixture.calls.state = { error: lockedError }
            view.client.refresh()
            tryVerify(() => bar.step === "unlock", 5000)
            compare(lineOf(bar), "Depositor account: Relayer · 3eHkM3…11jV")
        }

        // A change the module refuses (a relayer with a stake, say) says why and changes nothing.
        function test_a_refused_change_says_why() {
            const f = top.loadFixture()
            const why = "3eHkM3…11jV has a stake on the attestation: withdraw it first (Relay · Stakes: Unstake, wait, Withdraw). A stake belongs to the account that made it."
            f.calls.account_change = { relayer: { ok: false, refusal: why } }
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            const bar = barOf(view, "relayer")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.backend.accountSelectJson = offered("relayer")
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            bar.dialog.list.itemAt(1).button.clicked()
            view.client.backend.accountSelectJson = picked("relayer", acct1)
            const refused = inOverlay("changeRefused")
            tryVerify(() => refused.visible, 2000)
            compare(refused.message, why)
            verify(!calls.some(c => c.m === "choose_account"))
            verify(!inOverlay("changeAnyway").visible)
            compare(bar.account, acct0)
            // Closing forgets it.
            inOverlay("selectClose").clicked()
            tryVerify(() => !bar.dialog.visible, 2000)
            compare(view.client.selectingRole, "")
            verify(calls.some(c => c.m === "zxmr_ui.cancelAccountSelect"))
        }

        // A change that leaves something behind says what, and waits for the person.
        function test_a_change_that_leaves_something_behind_waits_for_the_person() {
            const f = top.loadFixture()
            const warn = "You curate zXMR-1 and zXMR-2 as Main (3eHkM3…11jV). If you switch to Curator (BDrX4t…HKUz), you can't manage them from here until you switch back. Nothing moves: the markets stay with Main."
            f.calls.account_change = { curator: { warnings: [warn] } }
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.backend.accountSelectJson = offered("curator")
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            bar.dialog.list.itemAt(1).button.clicked()
            view.client.backend.accountSelectJson = picked("curator", acct1)
            const warnings = inOverlay("changeWarnings")
            tryVerify(() => warnings.visible, 2000)
            verify(warnings.children.some(ch => ch.text === warn), "the warning is shown")
            const go = inOverlay("changeAnyway")
            verify(go.visible)
            wait(100)
            verify(!calls.some(c => c.m === "choose_account"), "nothing changes before Change anyway")
            compare(bar.account, acct0)
            go.clicked()
            tryVerify(() => calls.some(c => c.m === "choose_account"), 2000)
            // "Change anyway" gives back the warnings that were shown, so that zxmr_module refuses if they changed.
            compare(JSON.parse(calls.find(c => c.m === "choose_account").a[2]), [warn])
            tryVerify(() => bar.account === acct1, 2000)
        }

        // The wallet locked or without a public account: the dialog says what to do, and nothing is offered.
        function test_selecting_without_an_unlocked_wallet() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("operate")
            const bar = barOf(view, "operator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.backend.accountSelectJson = JSON.stringify({ role: "operator", state: "failed", accounts: [],
                error: "The LEZ wallet is locked or has no account: unlock it in the LEZ App, then select again." })
            const notice = inOverlay("selectFailed")
            tryVerify(() => notice.visible, 2000)
            verify(notice.message.indexOf("unlock it in the LEZ App") >= 0)
            compare(bar.dialog.list.count, 0)
            inOverlay("selectOpenWallet").clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.openLezWallet"), 2000)
            calls.length = 0
            inOverlay("selectAgain").clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            inOverlay("selectClose").clicked()
            tryVerify(() => !bar.dialog.visible, 2000)
        }

        // The LEZ wallet did not answer in time: the dialog says that (the backend's kind and title), and never "No account to
        // choose from", which is only for a wallet with none.
        function test_selecting_a_wallet_that_did_not_answer_is_titled_by_the_timeout() {
            const view = loaded(top.loadFixture())
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "failed", via: "zxmr", kind: "timeout", retry: true,
                title: "The LEZ wallet didn't answer", error: "It may be busy with a transaction. Check again in a moment.", accounts: [] })
            const notice = inOverlay("selectFailed")
            tryVerify(() => notice.visible, 2000)
            compare(notice.title, "The LEZ wallet didn't answer")
            compare(notice.message, "It may be busy with a transaction. Check again in a moment.")
            verify(notice.title !== "No account to choose from")
            // A wallet that was read and has no account is the one that says it.
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "failed", via: "zxmr", kind: "empty", retry: true,
                title: "No account to choose from", error: "The LEZ wallet has no public account: make one in the LEZ App, then select again.", accounts: [] })
            tryCompare(notice, "title", "No account to choose from")
            // A failure with no title of its own is not taken for that either.
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "failed", via: "wallet", error: "The wallet named no account." })
            tryVerify(() => notice.title !== "No account to choose from")
        }

        // "Check again" reads only what failed, in place: the dialog stays open on the same step, keeps its size and its
        // words while it reads, and the accounts appear right there. The flow is not started again.
        function test_check_again_reads_the_failed_read_in_place() {
            const f = top.loadFixture()
            f.walletApp.accountSelectOwn = { state: "failed", via: "zxmr", kind: "timeout", retry: true, title: "The LEZ wallet didn't answer",
                error: "It may be busy with a transaction. Check again in a moment.", accounts: [] }
            const view = loaded(f)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            const notice = inOverlay("selectFailed")
            tryVerify(() => notice.visible && notice.title === "The LEZ wallet didn't answer", 2000)
            const again = inOverlay("selectAgain")
            compare(again.text, "Check again")
            compare(again.enabled, true)
            const height = bar.dialog.height, width = bar.dialog.width, buttonWidth = again.width
            calls.length = 0
            again.clicked()
            // Only the read is made again: no new selection, the dialog is as it was, and says that it reads.
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.retryAccountSelect"), 2000)
            verify(!calls.some(c => c.m === "zxmr_ui.selectAccount"))
            tryCompare(again, "text", "Checking…")
            compare(again.enabled, false)
            verify(notice.visible)
            compare(notice.title, "The LEZ wallet didn't answer")
            verify(!inOverlay("selectAsking").visible)
            compare(bar.dialog.opened, true)
            compare(view.client.selectingRole, "curator")
            compare(bar.dialog.height, height)
            compare(bar.dialog.width, width)
            compare(again.width, buttonWidth)
            // The read answers: the accounts are listed in the same dialog.
            view.client.backend.accountSelectJson = JSON.stringify(Object.assign(JSON.parse(offered("curator")), { via: "zxmr" }))
            tryVerify(() => bar.dialog.list.count === 2, 2000)
            verify(!notice.visible)
            compare(bar.dialog.opened, true)
            compare(view.client.selectingRole, "curator")
            verify(!calls.some(c => c.m === "zxmr_ui.selectAccount"))
            verify(!calls.some(c => c.m === "account_change" || c.m === "choose_account"))
            // Nothing is preselected.
            compare(view.client.roleChange, null)
        }

        // A failure that is not a read to make again (the wallet's own answer) asks again from the start, as before.
        function test_check_again_after_the_wallets_own_refusal_asks_again() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show("curate")
            const bar = barOf(view, "curator")
            bar.selectButton.clicked()
            tryVerify(() => bar.dialog.opened, 2000)
            view.client.backend.accountSelectJson = JSON.stringify({ role: "curator", state: "failed", via: "wallet", kind: "timeout", retry: false,
                title: "The LEZ wallet didn't answer", error: "It may be busy with a transaction. Select the account again in a moment." })
            tryVerify(() => inOverlay("selectFailed").visible, 2000)
            calls.length = 0
            inOverlay("selectAgain").clicked()
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.selectAccount"), 2000)
            verify(!calls.some(c => c.m === "zxmr_ui.retryAccountSelect"))
        }

        // Settings holds what every role shares: no account, and saving keeps the one chosen.
        function test_settings_has_no_account_and_keeps_it() {
            const view = loaded(top.loadFixture(), 1280)
            view.show("settings")
            const page = findChild(view, "settingsPage")
            verify(page)
            verify(findChild(page, "programIdField"))
            verify(!findChild(page, "accountField"))
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            const save = findChild(page, "saveSettingsButton")
            // Nothing changed: Save says so and waits.
            verify(!save.possible)
            compare(save.reason, "Nothing has changed.")
            findChild(page, "network_stagenet").clicked()
            tryVerify(() => save.possible, 2000)
            save.clicked()
            tryVerify(() => calls.some(c => c.m === "configure"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "configure").a[0]).network, "stagenet")
            compare(JSON.parse(calls.find(c => c.m === "configure").a[0]).account, "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0")
        }

        // Before setup the Bridge program field is empty and looks it: its hint is words, never an address.
        function test_settings_the_empty_bridge_program_looks_empty() {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
            const field = findChild(loaded(f, 1280), "programIdField")
            compare(field.text, "")
            compare(field.placeholderText, "The bridge's address on LEZ")
        }

        // Settings: the attestation this node relays for, shown as a LEZ address (base58) and taken as an address
        // or, from an older config, as hex; it is saved as hex, and what is not an address cannot be saved.
        function test_settings_attestation_is_an_address() {
            const view = loaded(top.loadFixture(), 1280)
            view.show("settings")
            const page = findChild(view, "settingsPage")
            const field = findChild(page, "attestationField")
            tryCompare(field, "text", "9hTN7UeRj3DhynPdjuHxGtMSDigZyakEQvkFG6xrDwXo")
            const save = findChild(page, "saveSettingsButton")
            compare(save.reason, "Nothing has changed.")
            verify(/not what every market uses/.test(page.attestationHelp))
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            field.text = "nope"
            tryVerify(() => page.attParsed !== null && !page.attParsed.ok, 2000)
            verify(!save.possible)
            field.text = "H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x"
            tryVerify(() => save.possible, 2000)
            save.clicked()
            tryVerify(() => calls.some(c => c.m === "monero_attestation_module.configure"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "monero_attestation_module.configure").a[0]).attestation, "ef".repeat(32))
            // Hex is taken too.
            field.text = "ef".repeat(32)
            tryVerify(() => page.attHex === "ef".repeat(32), 2000)
        }

        // Settings: a price-feed program that is already deployed is named here, as an address or as hex.
        function test_settings_takes_a_deployed_feed_program() {
            const view = loaded(top.loadFixture(), 1280)
            view.show("settings")
            const page = findChild(view, "settingsPage")
            const field = findChild(page, "feedProgramField")
            compare(field.text, "4ResB9rDbqQNhhVtrFtU3UYFR1h1bqh4ZB3XxTgsbfyS")
            const save = findChild(page, "saveSettingsButton")
            compare(save.reason, "Nothing has changed.")
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            field.text = "nope"
            wait(50)
            verify(!save.possible)
            field.text = "H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x"
            tryVerify(() => save.possible, 2000)
            save.clicked()
            tryVerify(() => calls.some(c => c.m === "configure"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "configure").a[0]).feedProgram, "ef".repeat(32))
        }

        // Settings: the bridge program is shown as its LEZ address, taken as an address or as hex (an older config), and
        // saved as hex; what is not an address cannot be saved.
        function test_settings_the_bridge_program_is_an_address() {
            const f = top.loadFixture()
            const view = loaded(f, 1280)
            view.show("settings")
            const page = findChild(view, "settingsPage")
            const field = findChild(page, "programIdField")
            compare(f.calls.get_config.programIdAddress.address, "2cUwSdGWqHMJH7pr5y8fLEoegVTsgFNJ5Efbuci2hWsA")
            tryCompare(field, "text", "2cUwSdGWqHMJH7pr5y8fLEoegVTsgFNJ5Efbuci2hWsA")
            const save = findChild(page, "saveSettingsButton")
            compare(save.reason, "Nothing has changed.")
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            field.text = "nope"
            tryVerify(() => page.programParsed.answered && !page.programParsed.ok, 2000)
            verify(!save.possible)
            field.text = "H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x"
            tryVerify(() => save.possible, 2000)
            compare(page.programHex, "ef".repeat(32))
            save.clicked()
            tryVerify(() => calls.some(c => c.m === "configure"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "configure").a[0]).programId, "ef".repeat(32))
            // Hex is taken too.
            field.text = "ef".repeat(32)
            tryVerify(() => page.programHex === "ef".repeat(32), 2000)
        }

        // First run: no bridge program and no account yet; the settings save with no account (the all-zero one),
        // and each role selects its own afterwards.
        function test_settings_save_before_an_account() {
            const f = top.loadFixture()
            top.asAll(f, "")
            f.calls.get_config.programId = ""
            const view = loaded(f, 1280)
            compare(view.client.configured, false)
            compare(view.client.hasRole("curator"), false)
            verify(!findChild(view, "accountPicker"))
            view.show("settings")
            const page = findChild(view, "settingsPage")
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            const save = findChild(page, "saveSettingsButton")
            // First run: Save is there to be pressed, even before anything changed.
            tryVerify(() => save.possible, 2000)
            compare(save.text, "Save and continue")
            verify(findChild(page, "firstRunCard").visible)
            save.clicked()
            tryVerify(() => calls.some(c => c.m === "configure"), 2000)
            compare(JSON.parse(calls.find(c => c.m === "configure").a[0]).account, "0".repeat(64))
        }

        // Settings: the time zone times are shown in. Local (naming the machine's zone) is the default; UTC or an IANA
        // name is saved as `timeZone`, with the module's refusal of a name that is none shown beside the field.
        function test_settings_time_zone() {
            const view = loaded(top.loadFixture(), 1280)
            view.show("settings")
            const page = findChild(view, "settingsPage")
            const local = findChild(page, "timeZone_local")
            const utc = findChild(page, "timeZone_utc")
            const named = findChild(page, "timeZone_named")
            const field = findChild(page, "timeZoneField")
            verify(local && utc && named && field)
            // The default, named after the machine's zone the module reports.
            compare(local.text, "Local (Europe/Paris)")
            verify(local.checked && !utc.checked && !named.checked)
            verify(!field.visible)
            const save = findChild(page, "saveSettingsButton")
            compare(save.reason, "Nothing has changed.")
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            const saved = () => JSON.parse(calls.filter(c => c.m === "configure").pop().a[0])
            const saveNow = () => {
                calls.length = 0
                save.clicked()
                tryVerify(() => calls.some(c => c.m === "configure"), 2000)
                tryVerify(() => !page.saving, 2000)
                // A save closes Settings; open it again (it reads what is stored: the fixture keeps no change).
                view.show("settings")
                tryVerify(() => page.visible, 2000)
            }
            // UTC.
            utc.clicked()
            tryVerify(() => save.possible, 2000)
            saveNow()
            compare(saved().timeZone, "UTC")
            // Another zone: its name is typed, and none typed cannot be saved.
            named.clicked()
            tryVerify(() => field.visible, 2000)
            verify(!save.possible)
            verify(/Type the name of a time zone/.test(save.reason), save.reason)
            field.text = " Europe/Paris "
            tryVerify(() => save.possible, 2000)
            saveNow()
            compare(saved().timeZone, "Europe/Paris")
            // The module refuses a name that is none: its words are shown beside the field.
            page.saveError = "Unknown time zone \"Mars/Olympus\": type an IANA name such as Europe/Paris or America/New_York, or UTC, or leave it as Local."
            compare(findChild(page, "timeZoneFormField").error, page.saveError)
            page.saveError = ""
            // A zone that is stored shows as chosen; back to the machine's own is saved as the empty setting.
            view.client.config = Object.assign({}, view.client.config, { timeZone: "Asia/Kolkata" })
            page.load()
            verify(named.checked && field.visible)
            compare(field.text, "Asia/Kolkata")
            verify(!save.possible)
            local.clicked()
            tryVerify(() => save.possible, 2000)
            saveNow()
            compare(saved().timeZone, "")
        }

        // The sidebar's roles and pages open what they name; Settings is a
        // page of its own, and a page takes the app back from it.
        function test_sidebar_opens_pages() {
            const view = loaded(top.loadFixture())
            const screens = findChild(view, "screens")
            compare(screens.currentIndex, 0)
            clickPage(view, "sidePage1")
            compare(view.page, 1)
            verify(findChild(view, "sidePage1").current)
            mouseClick(findChild(view, "sideRole3"))
            compare(view.role, 3)
            compare(screens.currentIndex, 3)
            compare(view.pages.map(p => p.title), ["Stakes", "Headers", "Disputes", "Oracle"])
            tryVerify(() => findChild(view, "sidePage4") === null, 1000)
            // Without stakes to open on, Relay opens on Headers; a test attestation asks for no stake
            // and has nothing to dispute: those two are greyed out, with the reason written.
            compare(view.page, 1)
            verify(!findChild(view, "sidePage0").enabled)
            verify(!findChild(view, "sidePage2").enabled)
            verify(findChild(view, "sidePage1").enabled && findChild(view, "sidePage3").enabled)
            verify(findChild(view, "sidePagesNote").visible)
            compare(findChild(view, "sidePagesNote").text, "Stakes and Disputes are for an attestation that checks headers with fraud proofs. This one is a test attestation.")
            clickPage(view, "sidePage2")
            compare(view.page, 1, "a greyed-out page does not open")
            view.show("disputes")
            compare(view.page, 2)
            verify(findChild(view, "disputesState").visible)
            clickPage(view, "sidePage3")
            compare(view.page, 3)
            clickPage(view, "sidePage1")
            compare(view.page, 1)
            mouseClick(findChild(view, "sideSettings"))
            compare(screens.currentIndex, 4)
            verify(!findChild(view, "sidePage1").current)
            clickPage(view, "sidePage1")
            compare(screens.currentIndex, 3)
            // Markets from an open market goes back to the list.
            view.show("market/1")
            mouseClick(findChild(view, "sideRole0"))
            clickPage(view, "sidePage0")
            compare(view.page, 0)
            verify(findChild(view, "marketsTable").visible)
        }

        // On a phone the same choices are over the content.
        function test_phone_switcher() {
            const view = loaded(top.loadFixture(), 390)
            verify(!view.sideShown)
            const screens = findChild(view, "screens")
            clickPage(view, "topPage3")
            compare(view.page, 3)
            mouseClick(findChild(view, "topRole2"))
            compare(screens.currentIndex, 2)
            // Curate has two pages (Market, Operators): a row of them.
            verify(findChild(view, "topPage0").parent.visible)
            compare(findChild(view, "topPage1").text, "Operators")
            mouseClick(findChild(view, "topSettings"))
            compare(screens.currentIndex, 4)
            mouseClick(findChild(view, "topSettings"))
            compare(screens.currentIndex, 2)
        }

        // Overview opens in place of the role's page, as Settings does: no role and no page stays lit, and a
        // role opens its own page again. The start page is still the role's.
        function test_overview_opens_data() {
            return [{ tag: "sidebar", width: 1280, prefix: "side" }, { tag: "phone", width: 390, prefix: "top" }]
        }

        function test_overview_opens(row) {
            const view = loaded(top.loadFixture(), row.width)
            const screens = findChild(view, "screens")
            const lit = () => ["Role0", "Role1", "Role2", "Role3", "Page0", "Page1", "Page2", "Page3"]
                                  .filter(name => { const item = findChild(view, row.prefix + name); return item && item.current })
            compare(screens.currentIndex, 0)
            compare(lit(), ["Role0", "Page0"])
            clickPage(view, row.prefix + "Overview")
            compare(screens.currentIndex, 6)
            verify(findChild(view, "overviewPage").visible)
            compare(lit(), [])
            tryVerify(() => findChild(view, "supplyChart").visible, 2000)
            clickPage(view, row.prefix + "Settings")
            compare(screens.currentIndex, 4)
            clickPage(view, row.prefix + "Overview")
            compare(screens.currentIndex, 6)
            clickPage(view, row.prefix + "Role1")
            compare(screens.currentIndex, 1)
            verify(!view.overviewShown)
            compare(lit()[0], "Role1")
        }

        // The whole bridge in numbers (fixtures/overview_records.json, through the module), for a reader with
        // no account as for anyone.
        function test_overview_numbers_data() {
            return [{ tag: "desktop", width: 1280 }, { tag: "phone", width: 390 }, { tag: "no account", width: 1280, account: "" }]
        }

        function test_overview_numbers(row) {
            const f = top.loadFixture()
            if (row.account !== undefined) top.asAll(f, row.account)
            const view = loaded(f, row.width)
            view.show("overview")
            tryVerify(() => findChild(view, "tile_minted") !== null, 2000)
            const tiles = { minted: "1,462 zXMR", burned: "254.45 zXMR", circulating: "1,207.55 zXMR",
                            collateral: "2,034.33 XMR", reserves: "1,185.5 XMR", operators: "8 active" }
            for (const key in tiles)
                compare(findChild(view, "tile_" + key).value, tiles[key], key)
            verify(!findChild(view, "overviewEmpty").visible)
            compare(findChild(view, "supplyNote").text, "In the order they were requested, oldest first: LEZ keeps no date for a mint or a burn. So only the latest totals are exact.")
            compare(findChild(view, "chartEnd_minted").text, "1,462 zXMR")
            // The vault under its liquidation ratio says so in words, not only in red.
            compare(findChild(findChild(view, "vaultBar19"), "vaultRatio").text, "112% · below its 120% liquidation ratio")
            const count = (bar, part) => findChild(findChild(findChild(view, bar), "part_" + part), "partCount").text
            compare(["active", "waiting", "leaving", "out"].map(part => count("operatorStates", part)), ["8", "2", "1", "2"])
            compare(count("depositOutcomes", "minted"), "24")
            compare(count("redemptionOutcomes", "defaulted"), "2")
            compare(findChild(findChild(view, "wentRows"), "event11").text,
                    "cinder had vault 11 liquidated on 2026-12-06 05:00 UTC, for falling below its liquidation ratio")
            const table = findChild(view, "overviewMarkets")
            verify(table.visible)
            compare(table.model.count, 4)
            compare(table.model.get(0).name, "zXMR-EMB (market 1)")
            compare(table.model.get(0).circulating, "649.3 zXMR")
        }

        // The last values stand beside their lines, none over another, and the lists open.
        function test_overview_chart() {
            const view = loaded(top.loadFixture(), 390)
            view.show("overview")
            const chart = findChild(view, "supplyChart")
            tryVerify(() => chart.visible && chart.plot.width > 0, 2000)
            // It has a width before the page is laid out, and would move under the pointer.
            verify(waitForPolish(top.Window.window, 2000))
            const ends = chart.ends.map(e => e.y)
            verify(ends[1] - ends[0] >= Theme.typography.secondaryText && ends[2] - ends[1] >= Theme.typography.secondaryText, ends)
            // The point under the pointer says what it was, and every total after it.
            const tip = findChild(chart, "chartTip")
            verify(!tip.visible)
            const plot = findChild(chart, "chartPlot")
            mouseMove(plot, plot.width - 2, 20)
            tryVerify(() => tip.visible, 1000)
            compare(findChild(tip, "chartTipText").text, "55 zXMR burned against liquidated or settled vaults, at times LEZ keeps no record of")
            mouseMove(plot, plot.xOf(14) + 1, 20)
            compare(findChild(tip, "chartTipText").text, "Deposit 30 minted 58 zXMR")
            verify(tip.x >= 0 && tip.x + tip.width <= chart.width)
            // The arrows do the same from the keyboard.
            plot.forceActiveFocus()
            keyClick(Qt.Key_Left)
            compare(chart.shown, 13)
            mouseMove(plot, 20, -40)
            tryVerify(() => !findChild(chart, "chartHover").containsMouse, 1000)
            compare(chart.shown, 13)
            keyClick(Qt.Key_Escape)
            verify(!tip.visible)
            const rows = findChild(view, "vaultRows")
            compare(rows.rows.length, 12)
            verify(!findChild(rows, "vaultBar48"))
            findChild(view, "vaultRowsAll").activated("")
            tryVerify(() => findChild(rows, "vaultBar48") !== null, 1000)
        }

        // The page moves under a resting pointer: the arrows' point stays, until the pointer itself moves.
        function test_overview_chart_keeps_the_arrows_point() {
            const view = loaded(top.loadFixture(), 390)
            view.show("overview")
            const chart = findChild(view, "supplyChart")
            tryVerify(() => chart.visible && chart.plot.width > 0, 2000)
            verify(waitForPolish(top.Window.window, 2000))
            const plot = findChild(chart, "chartPlot"), hover = findChild(chart, "chartHover")
            const flick = findChild(view, "overviewPage").flickable.contentItem
            mouseMove(plot, plot.xOf(14) + 1, 20)
            compare(chart.shown, 14)
            plot.forceActiveFocus()
            keyClick(Qt.Key_Left)
            compare(chart.shown, 13)
            // A little, the pointer still over the chart; then away from it, and back under it.
            const y = hover.mouseY
            flick.contentY += 5
            tryVerify(() => hover.mouseY !== y, 1000)
            compare(chart.shown, 13)
            flick.contentY += 300
            tryVerify(() => !hover.containsMouse, 1000)
            compare(chart.shown, 13)
            flick.contentY -= 300
            tryVerify(() => hover.containsMouse, 1000)
            wait(50)
            compare(chart.shown, 13)
            mouseMove(plot, plot.xOf(20) + 1, 20)
            compare(chart.shown, 20)
        }

        // LEZ is read through its wallet: locked, the page says so, on opening and in place of what it showed.
        function test_overview_wallet_locked() {
            const { view, calls } = locked()
            const watched = () => calls.filter(c => c.m === "zxmr_ui.watchLezWallet").pop().a[0]
            view.show("overview")
            const state = findChild(view, "overviewEmpty")
            tryCompare(state, "title", "Unlock your LEZ wallet", 2000)
            verify(state.visible)
            verify(!findChild(view, "overviewTiles").visible)
            findChild(view, "overviewOpenLez").clicked()
            view.client.backend.openLezJson = JSON.stringify({ state: "ok", error: "" })
            verify(calls.some(c => c.m === "zxmr_ui.openLezWallet"))
            // The wallet is watched on this page, and still on the role's after it and back.
            for (const s of ["overview", "markets", "overview"]) {
                view.show(s)
                wait(50)
                compare(watched(), true, s)
            }
            // Unlocked in the LEZ App: the page reads LEZ by itself, and the watch ends.
            view.client.fixture.calls.state = top.loadFixture().calls.state
            view.client.backend.lezWalletOpen = true
            tryVerify(() => findChild(view, "overviewTiles").visible, 5000)
            verify(!state.visible)
            verify(!findChild(view, "overviewOpenLez").visible)
            compare(watched(), false)
            compare(findChild(view, "tile_collateral").value, "2,034.33 XMR")
            view.client.fixture.calls.state = { error: lockedError }
            view.client.refresh()
            tryVerify(() => state.visible && state.title === "Unlock your LEZ wallet", 5000)
            verify(!findChild(view, "overviewTiles").visible)
            verify(!findChild(view, "supplyCard").visible)
        }

        // Basecamp did not open the LEZ App: the page says so. Closed while it watches, it stops the watch.
        function test_overview_locked_says_a_refusal_and_stops_its_watch() {
            const { view, calls } = locked()
            view.show("overview")
            const state = findChild(view, "overviewEmpty")
            tryVerify(() => state.visible, 2000)
            view.client.backend.openLezJson = JSON.stringify({ state: "failed", error: "Basecamp did not answer in time." })
            tryVerify(() => state.message.indexOf("Basecamp did not answer in time.") > 0, 1000)
            const watch = () => calls.filter(c => c.m === "zxmr_ui.watchLezWallet").pop().a[0]
            compare(watch(), true)
            view.destroy()
            tryVerify(() => watch() === false, 1000)
        }

        // Overview needs no account: that a role's read wants one is said on the role's pages, not here.
        function test_overview_asks_for_no_account() {
            const f = top.loadFixture()
            top.asAll(f, "")
            const view = loaded(f)
            view.client.backend.readingJson = JSON.stringify({ state: "failed", text: "Could not read markets: no_account" })
            const line = findChild(view, "readingLine")
            tryVerify(() => line.visible, 1000)
            view.show("overview")
            tryVerify(() => findChild(view, "overviewTiles").visible, 2000)
            verify(!line.visible)
        }

        // Feeds that could not be read are not feeds with no price: the page says which it is.
        function test_overview_feeds_unread() {
            const f = top.loadFixture()
            f.calls.oracle_status = { error: "the feeds did not answer" }
            const view = loaded(f)
            view.show("overview")
            const notice = findChild(view, "overviewPrices")
            tryVerify(() => notice.visible, 2000)
            verify(notice.message.indexOf("the feeds did not answer") >= 0)
            compare(findChild(view, "tile_minted").value, "1,462 zXMR")
        }

        // Records that could not be read are an error too, though the feeds after them are then never asked.
        function test_overview_records_unread() {
            const f = top.loadFixture()
            f.calls.records = { error: "LEZ did not answer" }
            delete f.curateCalls.overview
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            view.show("overview")
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const state = findChild(view, "overviewEmpty")
            tryCompare(state, "title", "The overview could not be read", 2000)
            verify(state.visible)
        }

        // The module may still answer then, from its own read: its numbers show, and why there is no price.
        function test_overview_records_unread_by_the_app() {
            const f = top.loadFixture()
            f.calls.records = { error: "LEZ did not answer" }
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            view.show("overview")
            tryVerify(() => findChild(view, "overviewPrices").visible, 5000)
            verify(findChild(view, "overviewTiles").visible)
        }

        // Opened before the feeds are read, it asks once they are: it never says there is no price meanwhile.
        function test_overview_waits_for_the_feeds() {
            const view = createTemporaryObject(mainComponent, top, { fixture: top.loadFixture(), width: 1280, height: 1000 })
            const asked = []
            view.client.calling.connect((m, a) => { if (m === "overview") asked.push(view.client.oracle !== null) })
            view.show("overview")
            tryVerify(() => findChild(view, "overviewTiles").visible, 5000)
            verify(asked.length > 0 && asked.every(read => read), asked)
        }

        // The module's own error is shown, and is no empty bridge.
        function test_overview_unreadable() {
            const f = top.loadFixture()
            delete f.curateCalls.overview
            const view = loaded(f)
            view.show("overview")
            const state = findChild(view, "overviewEmpty")
            tryCompare(state, "title", "The overview could not be read", 2000)
            compare(state.message, "Fixture mode: zxmr_module.overview is not called.")
        }

        // A bridge with nothing in it says so, and draws no card.
        function test_overview_empty() {
            const f = top.loadFixture()
            const said = "No market has been opened yet: nothing is minted, held or owed."
            f.curateCalls.overview["[]"].empty = said
            const view = loaded(f)
            view.show("overview")
            const state = findChild(view, "overviewEmpty")
            tryCompare(state, "message", said, 2000)
            verify(state.visible)
            for (const name of ["overviewTiles", "supplyCard", "backingCard", "operatorsCard", "overviewMarkets"])
                verify(!findChild(view, name).visible, name)
        }

        // Before setup the roles and pages are disabled and say why; a click
        // on one leaves Settings open (it used to move the highlight alone).
        function test_setup_disables_navigation_data() {
            return [{ tag: "sidebar", width: 1280, prefix: "side" }, { tag: "phone", width: 390, prefix: "top" }]
        }

        function test_setup_disables_navigation(row) {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
            const view = loaded(f, row.width)
            const screens = findChild(view, "screens")
            compare(screens.currentIndex, 4)
            const operate = findChild(view, row.prefix + "Role1")
            verify(!operate.enabled)
            verify(!operate.current)
            mouseClick(operate)
            compare(view.role, 0)
            compare(screens.currentIndex, 4)
            const overview = findChild(view, row.prefix + "Overview")
            verify(!overview.enabled)
            mouseClick(overview)
            compare(screens.currentIndex, 4)
            verify(findChild(view, row.prefix + "SetupNote").visible)
            if (row.prefix === "side") {
                verify(!findChild(view, "sidePage1").enabled)
                verify(findChild(view, "sideSettings").current)
            }
        }

        // Before setup the liquidated vaults are not asked for: the question could only fail, in red on
        // Settings. With a program set they are.
        function test_setup_does_not_ask_for_the_liquidated_vaults() {
            function asks(f) {
                const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
                const calls = []
                view.client.calling.connect(m => { if (m === "use_view") calls.push(m) })
                tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
                return calls
            }
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
            const before = asks(f)
            const after = asks(top.loadFixture())
            tryVerify(() => after.length > 0, 5000)
            compare(before.length, 0)
        }

        // Before setup a read that failed (the default Monero node, which nobody runs yet) is not a red
        // line above Settings: the node's own card says it. An error of the settings themselves still shows.
        function test_setup_shows_no_failed_read() {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
            const failed = JSON.stringify({ state: "failed", text: "Could not read your Monero node: http: error sending request" })
            const view = loaded(f)
            view.client.backend.readingJson = failed
            compare(view.client.readingState, "failed")
            verify(!findChild(view, "readingLine").visible)
            verify(!findChild(view, "errorNotice").visible)
            view.client.error = "zxmr_module.get_config did not answer (timeout)"
            verify(findChild(view, "errorNotice").visible)
        }

        // Settings writes the attestation's settings: before setup too, it says when they were not read.
        function test_setup_says_when_the_attestations_settings_are_not_read() {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
            f.modules.monero_attestation_module.get_config = { error: "monero_attestation_module did not answer" }
            const view = loaded(f)
            const notice = findChild(view, "errorNotice")
            tryVerify(() => notice.visible, 2000)
            compare(notice.message, "Could not read the attestation's settings: monero_attestation_module did not answer")
        }

        // A bridge that was set and is taken out again is as one never set: what was read of it is gone, and no
        // read that needs the program is sent, by the pages that were open or by the balances' own clock.
        function test_a_bridge_taken_out_is_read_no_more() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.operate)
            f.autoReadMs = 100
            const view = loaded(f)
            const calls = []
            view.client.calling.connect(m => calls.push(m))
            view.show("overview")
            tryVerify(() => calls.includes("overview") && calls.includes("token") && calls.includes("collateral"), 5000)
            // Counted from the moment the settings are read without a program.
            view.client.configuredChanged.connect(() => calls.length = 0)
            view.client.fixture.calls.get_config.programId = ""
            tryVerify(() => { view.client.refresh(); return !view.client.configured }, 5000)
            // Long enough for the balances' clock to come round.
            wait(400)
            verify(!view.client.loading)
            verify(calls.includes("role_accounts"))
            const needProgram = ["state", "records", "token", "collateral", "oracle_status", "overview", "use_view", "operate_view", "curate_view"]
            compare(calls.filter(m => needProgram.includes(m)), [])
            compare(view.client.markets.length, 0)
            verify(!findChild(view, "errorNotice").visible)
            verify(!findChild(view, "readingLine").visible)
        }

        // Settings saved while the bridge is being read: what was saved is read once that read ends.
        function test_settings_saved_during_a_read_are_read_after_it() {
            const view = loaded(top.loadFixture())
            const c = view.client
            let saved = false
            c.calling.connect(m => {
                if (m !== "state" || saved) return
                saved = true
                c.fixture.calls.get_config.programId = ""
                c.configure({ network: "regtest", programId: "" }, "", () => {})
            })
            c.refresh()
            tryVerify(() => saved && !c.loading, 5000)
            tryVerify(() => !c.configured, 2000)
            compare(c.markets.length, 0)
            verify(!findChild(view, "errorNotice").visible)
        }

        // No attestation configured: a plain empty state, never the spinner,
        // even while the rest of the bridge is being read.
        function test_relay_without_attestation() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.get_config.attestation = ""
            const view = loaded(f)
            view.show("relay")
            const state = findChild(view, "relayState")
            verify(state.visible)
            compare(state.title, "No attestation configured")
            verify(!state.spinnerItem.visible)
            view.client.loading = true
            compare(state.title, "No attestation configured")
            verify(!state.spinnerItem.visible)
            view.client.loading = false
            mouseClick(findChild(view, "relaySettingsButton"))
            compare(findChild(view, "screens").currentIndex, 4)
        }

        // The checks the modules make: the attestation program on Relay, the
        // market's attestation in its header; verified, or why not.
        function test_program_checks() {
            let view = loaded(top.loadFixture())
            view.show("relay")
            compare(findChild(view, "programCheckText").text, "Verified: reviewed build, immutable")
            compare(findChild(view, "immutableField").value, "yes: its code can never be replaced")
            compare(findChild(view, "imageIdField").value, "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72")
            view.show("market/1")
            compare(findChild(view, "marketCheck").text, "Verified: reviewed build, immutable")

            const f = top.loadFixture()
            const c = f.modules.monero_attestation_module.attestation.programCheck
            c.ok = false
            c.code = "mutable"
            c.immutable = false
            c.reason = "the program at 813a is mutable: its deployer can replace its code"
            f.calls.verification.markets[0].ok = false
            f.calls.verification.markets[0].code = "other_attestation"
            f.calls.verification.markets[0].reason = "market 1 reads attestation b0b0, not 813a, the one monero_attestation_module verified"
            // One view at a time: each one's reads would go on under the next.
            view.destroy()
            wait(0)
            view = loaded(f)
            view.show("relay")
            compare(findChild(view, "programCheckText").text, "Not verified: " + c.reason)
            compare(findChild(view, "immutableField").value, "no: its deployer can replace its code")
            view.show("market/1")
            compare(findChild(view, "marketCheck").text, "Unverified: " + f.calls.verification.markets[0].reason)

            // A module without the call: not checked, never "verified".
            const old = top.loadFixture()
            delete old.calls.verification
            delete old.modules.monero_attestation_module.attestation.programCheck
            view.destroy()
            wait(0)
            view = loaded(old)
            view.show("market/1")
            compare(findChild(view, "marketCheck").text, "Not checked yet")
        }

        // The fixture's attestation as a FraudProof one: the module's
        // suspicious headers and this account's disputes.
        function fraudFixture() { return top.fraudFixture() }

        // A devnet's Unchecked attestation: no Disputes section, and the
        // module is not asked for any.
        function test_relay_unchecked_has_no_disputes() {
            const f = top.loadFixture()
            const calls = []
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            view.client.calling.connect((m, a) => calls.push(m))
            view.client.refresh()
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("relay")
            verify(!findChild(view, "disputesCard").visible)
            verify(calls.indexOf("monero_attestation_module.suspicious_headers") < 0)
            verify(calls.indexOf("monero_attestation_module.disputes") < 0)
            // Said as a test mode, neutrally, on both pages.
            tryVerify(() => findChild(view, "verificationText").visible, 1000)
            compare(findChild(view, "verificationText").text,
                    "This is a test attestation: it takes the headers pushed to it without checking their proof of work. A production attestation checks them with fraud proofs.")
            view.show("disputes")
            const state = findChild(view, "disputesState")
            tryVerify(() => state.visible, 1000)
            compare(state.title, "Nothing to dispute")
            verify(state.message.indexOf("On a production attestation") >= 0, state.message)
        }

        // Headers: Monero's tip from the node, the attested tip and when it
        // moved on LEZ, and the heights side by side, every row's words zxmr_module's.
        function test_headers_page() {
            const calls = []
            const view = loaded(top.loadFixture())
            view.client.calling.connect((m, a) => calls.push([m, a]))
            view.show("relay")
            tryVerify(() => view.client.headersView !== null && view.client.headersView.rows.length === 10, 2000)
            // The page asks zxmr_module for the list, a page of twenty; it reads nothing itself: the module
            // reads Monero's node and the attestation, in the background.
            const ask = JSON.parse(calls.find(c => c[0] === "headers_view")[1][0])
            compare(ask.follow, "monero")
            compare(ask.shown, 20)
            compare(calls.filter(c => c[0].indexOf("monero_node_module.") === 0 || c[0] === "monero_attestation_module.headers"
                                     || c[0] === "monero_attestation_module.place").length, 0)

            const line = text => findChild(findChild(view, text), "lineText").text
            compare(line("moneroTipLine"), "Monero chain tip: 3,412,090, mined ")
            tryVerify(() => findChild(view, "moneroTipLine").when === "33 s ago", 2000)
            compare(line("attestedTipLine"), "Attested tip: 3,412,086, moved ")
            tryVerify(() => findChild(view, "attestedTipLine").when === "4 min ago", 2000)
            verify(findChild(view, "attestedTipLine").caption.indexOf("4 blocks behind Monero.") === 0)

            const rows = findChild(view, "headersTable").model
            tryVerify(() => rows.count === 10, 2000)
            compare(rows.get(0).height, "3,412,090")
            // Each row stands with its Monero side first, "Checking…" until LEZ's answer comes.
            tryVerify(() => rows.get(0).state === "absent" && rows.get(9).state === "final", 2000)
            const states = []
            for (let i = 0; i < rows.count; ++i) states.push(rows.get(i).state)
            compare(states, ["absent", "absent", "absent", "absent", "final", "final", "final", "final", "final", "final"])
            compare(rows.get(0).stateText, "Not on LEZ")
            compare(rows.get(4).stateText, "Final")
            compare(rows.get(4).attested, "became final 4 min ago")
            compare(rows.get(5).attested, "")
            // No row says "Match", "Differs" or the old waiting words.
            for (let i = 0; i < rows.count; ++i)
                verify(["Match", "Differs", "Not pushed to LEZ yet", "Not final yet", "Not read"].indexOf(rows.get(i).stateText) < 0, rows.get(i).stateText)
            // An Unchecked attestation records no relayer.
            compare(rows.get(5).relayer, "")
            // Removed: the checkpoint, and the address network (Mainnet on regtest).
            verify(!findChild(view, "programCard").visible === false)

            compare(line("forkDepthLine"), "Deepest reorg supported: 60 blocks")
            verify(findChild(view, "forkDepthLine").caption.indexOf("more than 60 blocks below the attested tip is never followed") > 0)
            verify(findChild(view, "relayGapsCard").visible)
        }

        // Rows the attestation, or a pending claim, disagrees with: red, and
        // a link to the claim's entry on Disputes.
        // The attestation holds another final block at a height: red, "Different block on LEZ".
        function test_headers_flag_what_differs() {
            const f = fraudFixture()
            f.headersScenario = "different"
            f.modules.monero_attestation_module.attestation.stalls.stalls = []
            const view = loaded(f)
            view.show("headers")
            const rows = findChild(view, "headersTable").model
            tryVerify(() => rows.count === 10, 2000)
            const at = height => { for (let i = 0; i < rows.count; ++i) if (rows.get(i).height === Z.group(String(height))) return rows.get(i) }
            tryVerify(() => at(3412082).state === "different", 2000)
            compare(at(3412082).stateText, "Different block on LEZ")
            compare(at(3412082).attestedHash, "abab\u2026abab")
            compare(at(3412088).state, "false")
            compare(at(3412088).stateText, "False header: challenge it")
            compare(at(3412088).reasonText, "Its proof of work does not hold.")
            compare(at(3412088).claim, "d0975590938948772dec85018bcf2ba21a9615bc0bcbad3bf8d2aa51f8c538b6")
            compare(at(3412089).stateText, "False header: challenge it")
            compare(at(3412089).reasonText, "It is not on Monero's chain.")
            compare(at(3412090).state, "window")
            verify(findChild(view, "verificationText").text.indexOf("A header is final once its challenge window (1 h) has passed") === 0)
            // No gaps recorded: the section is not shown.
            verify(!findChild(view, "relayGapsCard").visible)
            compare(view.pages[2].title, "Disputes · 3")

            // A flagged row opens its header on Disputes.
            findChild(view, "headersTable").rowClicked(0, at(3412088))
            compare(view.role, 3)
            compare(view.page, 2)
            const entry = findChild(view, "suspicious0")
            tryVerify(() => entry.visible && entry.focused, 1000)
            verify(!findChild(view, "suspicious1").focused)
        }

        // FraudProof through `headers`: claims in their window, ours marked,
        // forged ones flagged with their relayer.
        function test_headers_claims_and_relayers() {
            const view = loaded(fraudFixture())
            view.show("headers")
            const rows = findChild(view, "headersTable").model
            tryVerify(() => rows.count === 10 && rows.get(0).state === "window", 2000)
            const at = height => { for (let i = 0; i < rows.count; ++i) if (rows.get(i).height === Z.group(String(height))) return rows.get(i) }
            compare(at(3412090).stateText, "Pushed, final in 59 min")
            verify(at(3412090).ours)
            compare(at(3412090).relayer, "pushed by you")
            compare(at(3412090).relayerShort, "you")
            compare(at(3412090).relayerFull, view.client.attestationConfig.account)
            verify(at(3412090).attestedAt.indexOf("Pushed 20 s ago") === 0, at(3412090).attestedAt)
            // A forged claim beside ours: the forged one shows, and its relayer.
            compare(at(3412088).state, "false")
            compare(at(3412088).stateText, "False header: challenge it")
            compare(at(3412088).relayer, "pushed by " + short63)
            verify(!at(3412088).ours)
            compare(at(3412088).claim, "d0975590938948772dec85018bcf2ba21a9615bc0bcbad3bf8d2aa51f8c538b6")
            compare(at(3412087).attested, "in dispute")
            compare(at(3412086).state, "final")
            compare(at(3412086).relayer, "")
            verify(!findChild(view, "headersGap") || !findChild(view, "headersGap").visible)
        }

        // A header whose challenge window has ended is not final until the attestation holds it as final:
        // until then it says its window is over and it is being finalized (amber), never "final in…" or "final now".
        function test_headers_past_their_window_are_finalizing_not_final() {
            const f = fraudFixture()
            f.headersScenario = "finalizing"
            const view = loaded(f)
            view.show("headers")
            const rows = findChild(view, "headersTable").model
            tryVerify(() => rows.count === 10 && rows.get(0).state === "finalizing", 2000)
            const at = height => { for (let i = 0; i < rows.count; ++i) if (rows.get(i).height === Z.group(String(height))) return rows.get(i) }
            compare(at(3412090).state, "finalizing")
            compare(at(3412090).stateText, "Window over, finalizing")
            compare(at(3412090).tone, "wait")
            verify(at(3412090).ours)
            verify(at(3412090).attestedAt.indexOf("window over, not finalized yet") > 0, at(3412090).attestedAt)
            // What the attestation holds as final still says so, and nothing past its window says "final in" or "final now".
            compare(at(3412086).stateText, "Final")
            for (let i = 0; i < rows.count; ++i) verify(!/final (in|now)/i.test(rows.get(i).stateText), rows.get(i).stateText)
        }

        // The module says headers are not being finalized (push_status.autoRelay.finalize, v0.3.14): one line in
        // the warning colour beside automatic pushing's state, with the module's own facts under Details. It takes
        // a slot of its own: the table below does not move when it comes or goes.
        function test_finalize_failure_line_comes_and_goes_without_moving_the_table() {
            const finalize = { error: "wallet FFI error 26", failures: 41, since: 1797062400000, waiting: 182, batch: 1 }
            const view = autoView(fraudFixture(), autoStatus("level"))
            const table = findChild(view, "headersTable")
            tryVerify(() => table.visible && table.model.count === 10, 2000)
            tryVerify(() => findChild(view, "autoRelayState").visible, 2000)
            const line = findChild(view, "finalizeLine")
            const slot = findChild(view, "finalizeSlot")
            const details = findChild(view, "finalizeDetails")
            const toggle = findChild(view, "finalizeDetailsToggle")
            verify(slot.visible, "the slot is kept while automatic pushing is on")
            verify(!line.visible)
            verify(!toggle.visible)
            const slotHeight = slot.height
            const y = table.mapToItem(null, 0, 0).y
            verify(slotHeight > 0)
            view.client.pushStatus = autoStatus("level", null, { autoRelay: { finalize: finalize } })
            tryVerify(() => line.visible, 2000)
            compare(line.text, "Headers are not being finalized (the LEZ wallet refused it: the transaction would fail). Retrying.")
            compare(line.color.toString(), Theme.palette.warning.toString())
            // The state's own line is not touched: the page is level, and still not finalizing.
            compare(findChild(view, "autoRelayState").text, "Level with Monero: your node pushes each new header as it is mined.")
            compare(slot.height, slotHeight)
            compare(table.mapToItem(null, 0, 0).y, y)
            // The module's own words, folded.
            verify(toggle.visible)
            verify(!details.visible)
            toggle.activated("")
            verify(details.visible)
            const values = []
            const walk = item => { if (item.objectName === "fieldValue") values.push(item.text); for (const c of item.children) walk(c) }
            walk(details)
            compare(values, ["wallet FFI error 26", "41", "12 Dec 2026, 08:00 UTC", "182", "1"])
            toggle.activated("")
            verify(!details.visible)
            // It is not failing now: the line goes, and the table stays where it was.
            toggle.activated("")
            view.client.pushStatus = autoStatus("level")
            tryVerify(() => !line.visible, 2000)
            verify(!toggle.visible)
            verify(!details.visible, "Details close with the line")
            verify(slot.visible)
            compare(slot.height, slotHeight)
            compare(table.mapToItem(null, 0, 0).y, y)
            // Automatic pushing off: nothing to say, whatever the module last said.
            view.client.pushStatus = autoStatus("level", null, { autoRelay: { finalize: finalize } })
            tryVerify(() => line.visible, 2000)
            view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { autoRelay: false })
            tryVerify(() => !line.visible, 2000)
            verify(!slot.visible)
        }

        // What a push said of when its headers are final promises no time while the module fails to finalize.
        function test_push_summary_promises_no_time_to_final_while_finalizing_fails() {
            const f = fraudFixture()
            f.modules.monero_attestation_module.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active", pending: 0, claimed: 5, finalized: 3, actsFor: null }
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090" && view.client.standing !== null, 2000)
            top.confirmClick(view, "pushButton")
            tryVerify(() => findChild(view, "pushDone").visible, 2000)
            // A push that ends reads everything again, the module's config too: set over that read, the config
            // below would be replaced by it.
            tryVerify(() => !view.client.loading, 5000)
            const done = findChild(view, "pushDone")
            compare(done.text, "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091; final in about 1 h.")
            view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { autoRelay: true })
            view.client.pushStatus = autoStatus("level", null, { autoRelay: { finalize: { error: "wallet FFI error 26", failures: 3, since: 1797062400000, waiting: 5, batch: 1 } } })
            tryVerify(() => done.text === "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091. Not final yet: finalizing is failing.", 2000)
            verify(done.visible)
            // Working again: the time to final is promised again.
            view.client.pushStatus = autoStatus("level")
            tryVerify(() => done.text === "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091; final in about 1 h.", 2000)
        }

        // While your push is sending, the attestation module answers "busy" or times out: that is not a
        // failure of the rows. The page says LEZ is busy with the push, and the rows wait.
        function test_headers_busy_with_your_push_is_not_a_failure() {
            const f = fraudFixture()
            f.headersScenario = "busy"
            const view = loaded(f)
            view.client.pushing = true
            view.show("headers")
            const busy = findChild(view, "headersBusy")
            tryVerify(() => busy.visible, 2000)
            compare(busy.text, "LEZ is busy with your push: rows will be read again when it's done.")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            for (let i = 0; i < table.model.count; ++i) verify(table.model.get(i).state !== "unreadable", table.model.get(i).state)
            compare(view.client.lez, "ok")
            // Not pushing, a busy node is said as that.
            view.client.pushing = false
            tryVerify(() => busy.text === "Your node is busy: rows will be read again in a moment.", 2000)
            // When it is free again the note goes.
            view.client.fixture.headersScenario = ""
            view.client.readHeaders()
            tryVerify(() => !busy.visible, 2000)
        }

        // No animation runs while nothing shows it: a spinner left running keeps a window redrawing
        // (several cores of software rendering), and the page says "Reading…" in words instead.
        function test_nothing_animates_while_idle() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const spinners = []
            const walk = item => {
                // Anything that animates has `running`; the Reading spinners are LogosSpinner.
                if (typeof item.running === "boolean") spinners.push(item)
                for (const c of item.children) walk(c)
                if (item.contentItem) walk(item.contentItem)
            }
            walk(view)
            for (const sp of spinners) verify(!sp.running || sp.visible, "an animation runs while hidden: " + sp)
            // And nothing in the page is a running animation.
            tryVerify(() => !view.client.loading, 2000)
            verify(!findChild(view, "loadingText").visible)
        }

        // Every item below `item` that has the object name `name`.
        function allNamed(item, name, found) {
            found = found || []
            if (item.objectName === name) found.push(item)
            for (const c of item.children) allNamed(c, name, found)
            if (item.contentItem) allNamed(item.contentItem, name, found)
            return found
        }

        // The Relayer column: "you" for your own header, the other relayer's short address (copyable)
        // for another's, a dash where nobody is known.
        function test_headers_relayer_column() {
            const view = loaded(fraudFixture())
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10 && table.model.get(0).state === "window", 2000)
            tryVerify(() => allNamed(table, "relayerText").length >= 3, 2000)
            const texts = allNamed(table, "relayerText").map(t => t.text)
            verify(texts.indexOf("you") >= 0, texts.join(","))
            verify(texts.indexOf(short63) >= 0, texts.join(","))
            // A copy button beside each address that is somebody's; none beside a dash.
            compare(allNamed(table, "relayerCopy").length, allNamed(table, "relayerText").length)
        }

        // At the usual window width no text cell is cut short with "…": the Mined time, the hashes
        // (which are short forms already), the status.
        function test_headers_cells_are_not_truncated() {
            const view = loaded(fraudFixture(), 1280)
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10 && table.model.get(0).state === "window", 2000)
            wait(100)
            const cut = []
            const walk = item => {
                if (item.visible && item.truncated === true) cut.push((item.objectName || "?") + ": " + item.text)
                for (const c of item.children) walk(c)
                if (item.contentItem) walk(item.contentItem)
            }
            walk(table)
            compare(cut, [])
        }

        // Disputes: open ones, then past outcomes apart.
        function test_disputes_ongoing_and_past() {
            const view = loaded(fraudFixture())
            view.show("disputes")
            const ongoing = view.client.disputes.filter(d => d.outcome === "open").length
            tryVerify(() => findChild(view, "ongoingCard").visible, 1000)
            compare(findChild(view, "disputeList").count, ongoing)
            compare(findChild(view, "pastList").count, view.client.disputes.length - ongoing)
        }

        // Each dispute says whose move it is and by when, with a captioned bar; the
        // rounds and the module's last note are under Technical details, not up front.
        function test_disputes_say_whose_move() {
            const view = loaded(fraudFixture())
            view.show("disputes")
            tryVerify(() => findChild(view, "ongoingCard").visible, 1000)
            compare(findChild(view, "disputeStatus").text, "Their move")
            compare(findChild(view, "disputeProgress").text, "3 of about 6 rounds played")
            const past = findChild(view, "pastList")
            verify(past.count === 1)
            // The suspicious header names its relayer and keeps the hashes folded.
            const details = findChild(view, "suspiciousDetails0")
            verify(details)
            verify(!details.expanded)
        }

        // Relay opens on Stakes while the account is not staked, on Headers once it is, and
        // never moves a page that was chosen.
        function test_relay_opens_on_stakes_until_staked() {
            const view = loaded(fraudFixture())
            const relay = findChild(view, "relayView")
            tryVerify(() => view.client.standing !== null, 2000)
            compare(relay.section, 0)
            // A person's choice stays.
            clickPage(view, "sideRole3")
            clickPage(view, "sidePage1")
            compare(relay.section, 1)
            view.client.refresh()
            tryVerify(() => !view.client.loading, 2000)
            compare(relay.section, 1)
            const f = fraudFixture()
            f.modules.monero_attestation_module.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active", pending: 0, claimed: 5, finalized: 5, actsFor: null }
            const staked = loaded(f)
            tryVerify(() => staked.client.standing !== null, 2000)
            compare(findChild(staked, "relayView").section, 1)
            // A test attestation has no stake to ask for.
            const test = loaded(top.loadFixture())
            compare(findChild(test, "relayView").section, 1)
        }

        // With nothing behind Monero there is nothing to push: Push is greyed, and says why.
        function test_push_is_greyed_when_level_with_monero() {
            const f = top.loadFixture()
            const att = f.modules.monero_attestation_module.attestation
            att.chain.tip.height = f.modules.monero_node_module.raw_json_rpc.headers[9].height
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => view.client.moneroTop !== null, 2000)
            tryVerify(() => findChild(view, "missingField").value.indexOf("nothing") === 0, 2000)
            verify(!findChild(view, "pushButton").possible)
            compare(findChild(view, "pushRowReason").text, "The attested tip is level with Monero: there is nothing to push.")
        }

        // On a phone the heights are cards, the push card stays inside the screen, and the
        // folded details of the attestation are folded.
        function test_headers_on_a_phone() {
            const view = loaded(top.loadFixture(), 390)
            view.show("headers")
            tryVerify(() => findChild(view, "headersCardList").visible, 2000)
            verify(!findChild(view, "headersTable").visible)
            tryVerify(() => findChild(view, "headersCardList").count === 10, 2000)
            const card = findChild(view, "pushCard")
            verify(card.width <= view.width, card.width + " of " + view.width)
            verify(findChild(view, "programDetails") !== null)
            verify(!findChild(view, "programDetails").expanded)
            // A desktop shows the table, not the cards.
            const wide = loaded(top.loadFixture())
            wide.show("headers")
            tryVerify(() => findChild(wide, "headersTable").visible, 2000)
            verify(!findChild(wide, "headersCardList").visible)
        }

        // The wheel scrolls the page wherever it is over the page: in the margins, in the gaps between the
        // cards, in a card; over the list it scrolls the list only, and stops at the list's top and end.
        function test_headers_page_scrolls_wherever_the_wheel_is() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const page = findChild(view, "relayView").headersPage
            const flick = page.flickable.contentItem
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            verify(flick.contentHeight > flick.height)
            const tips = findChild(view, "tipsCard")
            const cards = findChild(view, "headersCard")
            const at = (item, x, y) => item.mapToItem(page, x, y)
            const spots = [
                ["left margin", { x: 4, y: 400 }],
                ["right margin", { x: page.width - 4, y: 400 }],
                ["above the first card", { x: page.width / 2, y: 6 }],
                ["in a card", at(tips, tips.width / 2, tips.height - 4)],
                ["in the gap between cards", at(tips, tips.width / 2, tips.height + 3)]
            ]
            for (const [name, p] of spots) {
                flick.contentY = 0
                wait(20)
                mouseWheel(page, p.x, p.y, 0, -240)
                tryVerify(() => flick.contentY > 0, 1000, name + ": the page did not scroll")
            }
            // In the headers card, above the list (the last card: the page is scrolled to bring it into view).
            flick.contentY = Math.max(0, Math.min(cards.mapToItem(flick.contentItem, 0, 0).y - 100, flick.contentHeight - flick.height - 150))
            wait(20)
            const inCard = at(cards, 30, 30)
            const start = flick.contentY
            mouseWheel(page, inCard.x, inCard.y, 0, -240)
            tryVerify(() => flick.contentY > start, 1000, "in the headers card, above the list: the page did not scroll")
            // Over the list, at its top: the wheel upwards stops there, the page stays.
            // The page a little above its end, the list well in view.
            flick.contentY = Math.max(0, Math.min(table.mapToItem(flick.contentItem, 0, 0).y - 100, flick.contentHeight - flick.height - 150))
            const before = flick.contentY
            table.view.contentY = 0
            wait(20)
            const over = at(table, table.width / 2, table.height / 2)
            mouseWheel(page, over.x, over.y, 0, 240)
            wait(100)
            compare(flick.contentY, before, "the page scrolled at the list's top")
            compare(table.view.contentY, 0)
            // Downwards: the list scrolls, all the way to its end in one turn, the page stays.
            // (Any move of this list near its end asks for older heights, of which the fixture has one page.)
            const end = table.view.contentHeight - table.view.height
            mouseWheel(page, over.x, over.y, 0, -2400)
            tryVerify(() => table.view.contentY === end, 1000, "the list did not scroll to its end")
            compare(flick.contentY, before)
            // At the list's end, the wheel stops: the page stays, the list stays.
            mouseWheel(page, over.x, over.y, 0, -240)
            wait(100)
            compare(flick.contentY, before, "the page scrolled at the list's end")
            compare(table.view.contentY, end)
            // Beside the list the page scrolls again.
            const side = at(table, -30, table.height / 2)
            mouseWheel(page, side.x, side.y, 0, -240)
            tryVerify(() => flick.contentY > before, 1000, "beside the list the page did not scroll")
        }

        // The words a cell of the table shows, as wide as the cell sets them.
        Component { id: probeComponent; Text { font.family: Theme.typography.publicSans; font.pixelSize: Theme.typography.primaryText } }
        function widthOf(text, mono, size, weight) {
            const t = createTemporaryObject(probeComponent, top, { text: text })
            if (mono) t.font.family = Theme.typography.mono
            if (size) t.font.pixelSize = size
            if (weight) t.font.weight = weight
            return t.implicitWidth
        }

        // The table is as wide as its columns (their widest words and a little padding), never wider than the
        // page, in the middle of its card; Follow and the hints stand on its left edge. The empty sides are
        // where the wheel scrolls the page.
        function test_headers_table_is_as_wide_as_its_columns_and_centred() {
            const view = loaded(top.loadFixture(), 2000)
            view.show("headers")
            const page = findChild(view, "relayView").headersPage
            const table = findChild(view, "headersTable")
            const card = findChild(view, "headersCard")
            tryVerify(() => table.visible && table.model.count === 10, 2000)
            let sum = 0
            for (const c of table.columns) sum += c.minWidth
            verify(Math.abs(table.width - sum) < 1, "the table is " + table.width + " wide, its columns " + sum)
            verify(table.width < 1300, "a table as wide as its columns, not the page: " + table.width)
            verify(table.width < card.width - 200, "room on both sides: " + table.width + " in " + card.width)
            // In the middle of the card.
            const left = table.mapToItem(card, 0, 0).x
            const right = card.width - left - table.width
            verify(Math.abs(left - right) < 2, "left " + left + ", right " + right)
            // Follow, its help and the hint under the table begin where the table does.
            for (const name of ["followRow", "followHelp", "olderNote"]) {
                const item = findChild(view, name)
                verify(item.visible, name)
                compare(Math.round(item.mapToItem(card, 0, 0).x), Math.round(left), name + " is on the table's left edge")
            }
            // Every column fits what it shows, padding included: its title, a height, the hashes, a time and
            // a status as the rows have them.
            const pad = 2 * Theme.spacing.medium
            const need = [
                widthOf(table.columns[0].title, false, Theme.typography.secondaryText, Theme.typography.weightMedium),
                widthOf(table.columns[1].title, false, Theme.typography.secondaryText, Theme.typography.weightMedium),
                widthOf("59 min ago"),
                widthOf("another block", true),
                widthOf("0000…0000", true) + Theme.spacing.tiny + 24,
                widthOf("Pushed, final in 1 h 59 min", false, Theme.typography.secondaryText, Theme.typography.weightMedium)
            ]
            verify(table.columns[0].minWidth >= need[0] + pad, "height column: " + table.columns[0].minWidth)
            verify(table.columns[1].minWidth >= need[1] + pad, "hash column: " + table.columns[1].minWidth)
            verify(table.columns[2].minWidth >= need[2] + pad, "mined column: " + table.columns[2].minWidth)
            verify(table.columns[3].minWidth >= need[3] + pad, "LEZ column: " + table.columns[3].minWidth)
            verify(table.columns[4].minWidth >= need[4] + pad, "relayer column: " + table.columns[4].minWidth)
            verify(table.columns[5].minWidth >= need[5] + pad, "status column: " + table.columns[5].minWidth)
            // ... and no more than that and a little room: no column is a wide empty stretch.
            for (let i = 0; i < table.columns.length; ++i)
                verify(table.columns[i].minWidth < 340, "column " + i + " is " + table.columns[i].minWidth)
            // The widths stay while the rows come and go (a read of older heights, a new tip).
            const before = table.width
            view.client.headersFollow = "lez"
            tryVerify(() => !view.client.headersReading, 2000)
            compare(table.width, before)
            // A page narrower than its columns holds the table inside it.
            const narrow = loaded(top.loadFixture(), 900)
            narrow.show("headers")
            const nt = findChild(narrow, "headersTable")
            const np = findChild(narrow, "relayView").headersPage
            tryVerify(() => nt.visible && nt.model.count === 10, 2000)
            verify(nt.mapToItem(np, nt.width, 0).x <= np.width, "inside the page: " + nt.width + " of " + np.width)
        }

        // The table is the last thing on the page: every card is above it, and under it is only its own hint.
        function test_headers_table_is_the_last_thing_on_the_page() {
            const f = fraudFixture()
            const view = loaded(f)
            view.show("headers")
            const page = findChild(view, "relayView").headersPage
            const flick = page.flickable.contentItem
            const table = findChild(view, "headersTable")
            const card = findChild(view, "headersCard")
            tryVerify(() => table.visible && table.model.count === 10, 2000)
            tryVerify(() => findChild(view, "forgeCard") !== null, 2000)
            const top_ = item => item.mapToItem(flick.contentItem, 0, 0).y
            let shown = 0
            for (const name of ["tipsCard", "pushCard", "forgeCard", "programCard", "relayGapsCard"]) {
                const item = findChild(view, name)
                if (!item || !item.visible) continue
                ++shown
                verify(top_(item) + item.height <= top_(table), name + " ends at " + (top_(item) + item.height) + ", the table begins at " + top_(table))
            }
            verify(shown >= 3, "cards were looked at: " + shown)
            // The program's card is one of them, whatever it was before.
            verify(top_(findChild(view, "programCard")) < top_(card))
            // The heights' card is the last of the page, and the table is the last in it but for its hint.
            const older = findChild(view, "olderNote")
            verify(older.visible)
            verify(top_(older) >= top_(table) + table.height, "the hint is under the table")
            verify(Math.abs(top_(card) + card.height - (top_(older) + older.height + Theme.spacing.large)) < 2, "nothing else in the card under the hint")
            // Nothing of the page lies below the card.
            for (const sibling of card.parent.children)
                if (sibling.visible === true && sibling.height > 0 && sibling !== card)
                    verify(sibling.y + sibling.height <= card.y + 1, "below the heights' card: " + sibling)
        }

        // In the empty sides of the table's card the wheel scrolls the page, and the table stays where it was.
        function test_headers_wheel_beside_the_table_scrolls_the_page() {
            const view = loaded(top.loadFixture(), 2000)
            view.show("headers")
            const page = findChild(view, "relayView").headersPage
            const flick = page.flickable.contentItem
            const table = findChild(view, "headersTable")
            tryVerify(() => table.visible && table.model.count === 10, 2000)
            const rowY = table.height / 2
            for (const [name, x] of [["left of the table", -30], ["right of the table", table.width + 30]]) {
                // The table in view, the page above its end.
                flick.contentY = Math.max(0, Math.min(table.mapToItem(flick.contentItem, 0, 0).y - 100, flick.contentHeight - flick.height - 150))
                table.view.contentY = 0
                wait(20)
                const before = flick.contentY
                const p = table.mapToItem(page, x, rowY)
                verify(p.x > 0 && p.x < page.width, name + " is on the page: " + p.x)
                mouseWheel(page, p.x, p.y, 0, -240)
                tryVerify(() => flick.contentY > before, 1000, name + ": the page did not scroll")
                compare(table.view.contentY, 0, name + ": the table scrolled")
            }
        }

        // The list of heights is its own scroll area, a page high; at its end it asks for the next page
        // of older heights, which zxmr_module has read already or reads.
        function test_headers_list_scrolls_and_reads_older() {
            const calls = []
            const view = loaded(top.loadFixture())
            view.client.calling.connect((m, a) => calls.push([m, a]))
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            // Ten rows, eight of them in view: it scrolls.
            verify(table.view.contentHeight > table.view.height, table.view.contentHeight + " in " + table.view.height)
            verify(table.height < 12 * 48, "not the whole list: " + table.height)
            compare(view.client.headersShown, 20)
            verify(view.client.headersMore)
            verify(findChild(view, "olderNote").visible)
            // To the end: twenty more heights asked for.
            table.view.contentY = table.view.contentHeight - table.view.height
            tryVerify(() => view.client.headersShown === 40, 2000)
            tryVerify(() => calls.some(c => c[0] === "headers_view" && JSON.parse(c[1][0]).shown === 40), 2000)
            // The list stays where it was scrolled.
            verify(table.view.contentY > 0)
            // A chain with nothing older has no more to ask for.
            const small = top.loadFixture()
            small.headersScenario = "short"
            const few = loaded(small)
            few.show("headers")
            tryVerify(() => few.client.headersWindow !== null, 2000)
            compare(few.client.headersWindow, { from: 0, to: 8 })
            verify(!few.client.headersMore)
            verify(!findChild(few, "olderNote").visible)
        }

        // Follow: Monero keeps the list at Monero's tip; LEZ at the newest header the attestation has,
        // one still in its challenge window included. Pushing switches to LEZ.
        function test_headers_follow_monero_or_lez() {
            const f = fraudFixture()
            // Monero is ten blocks ahead of the newest header pushed (3,412,090).
            f.headersScenario = "ahead"
            const calls = []
            const view = loaded(f)
            view.client.calling.connect((m, a) => calls.push([m, a]))
            view.show("headers")
            tryVerify(() => view.client.headersWindow !== null && !view.client.headersReading, 2000)
            compare(view.client.headersFollow, "monero")
            verify(findChild(view, "followMonero").checked)
            verify(!findChild(view, "followLez").checked)
            compare(view.client.headersWindow, { from: 3412081, to: 3412100 })
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            findChild(view, "followLez").clicked()
            compare(view.client.headersFollow, "lez")
            // Re-drawn from what the module holds: the rows are not emptied and nothing says it reads.
            verify(table.model.count > 0)
            verify(!findChild(view, "headersNote").visible)
            tryVerify(() => view.client.headersWindow.to === 3412090 && !view.client.headersReading, 2000)
            compare(view.client.headersWindow, { from: 3412071, to: 3412090 })
            compare(view.client.lezNewest, 3412090)
            verify(!findChild(view, "headersNote").visible)
            tryVerify(() => table.model.count > 0 && table.model.get(0).height === "3,412,090", 2000)
            compare(table.model.get(0).state, "window")
            findChild(view, "followMonero").clicked()
            compare(view.client.headersFollow, "monero")
            tryVerify(() => view.client.headersWindow.to === 3412100, 2000)
            verify(!findChild(view, "headersNote").visible)
            verify(table.model.count > 0)
            // The page itself reads nothing from the node or the attestation: zxmr_module holds what was read.
            compare(calls.filter(c => c[0].indexOf("monero_node_module.") === 0 || c[0] === "monero_attestation_module.headers").length, 0)
            compare(calls.filter(c => c[0] === "headers_view").map(c => JSON.parse(c[1][0]).follow).filter((x, i, l) => l.indexOf(x) === i), ["monero", "lez"])
        }

        // The hash columns say whose hash it is, and the card says what it is.
        function test_headers_hash_columns_in_plain_words() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            const titles = Array.prototype.map.call(table.columns, c => c.title)
            // One column each, in this order; the event text and "On LEZ" are not columns.
            compare(titles, ["Monero block height", "Monero block hash", "Mined", "Block hash on LEZ", "Relayer", "Status"])
            const sub = findChild(view, "headersCard").subtitle
            verify(sub.indexOf("the one the attestation program holds for that height on LEZ") >= 0, sub)
            verify(sub.indexOf("what was pushed") >= 0)
            verify(sub.indexOf("the relayer is who pushed it") >= 0)
        }

        // A block's time is in the past: a time ahead of the clock (regtest allows it) is "just now",
        // never "in 4 min".
        function test_headers_times_in_the_past_never_say_in() {
            const f = top.loadFixture()
            f.headersScenario = "future-times"
            const view = loaded(f)
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            for (let i = 0; i < table.model.count; ++i) compare(table.model.get(i).mined, "just now")
            tryVerify(() => findChild(view, "moneroTipLine").when === "just now", 2000)
            verify(findChild(view, "moneroTipLine").when.indexOf("in ") < 0)
        }

        // A read of the attestation that fails says so on the rows, with a way to try again; the Monero
        // side stands all the while.
        function test_headers_unreadable_lez_and_try_again() {
            const f = fraudFixture()
            f.headersScenario = "lez-failed"
            const view = loaded(f)
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10 && table.model.get(0).state === "unreadable", 2000)
            compare(table.model.get(0).stateText, "Couldn't read LEZ")
            verify(table.model.get(0).retry)
            // Why, in words under the status; the module's own words stay on hover.
            compare(table.model.get(0).detail, "LEZ did not answer in time. Try again in a moment.")
            compare(table.model.get(0).note, "lez_core: timeout")
            compare(view.client.lez, "failed")
            // The Monero side did not wait for it.
            compare(table.model.get(0).moneroHash.length > 0, true)
            // The tip's rows come from the attestation's root: they still read.
            let tips = 0
            for (let i = 0; i < table.model.count; ++i) if (table.model.get(i).state === "final") ++tips
            compare(tips, 2)
            // Try again, now that it answers.
            view.client.fixture.headersScenario = ""
            view.client.readHeaders()
            tryVerify(() => table.model.get(0).state === "window", 2000)
            compare(view.client.lez, "ok")
        }

        // The rows stand before LEZ's answer is in: "Checking…", not a failure.
        function test_headers_rows_stand_with_their_monero_side() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const table = findChild(view, "headersTable")
            tryVerify(() => table.model.count === 10, 2000)
            // The states set: never the old words.
            const seen = ({})
            for (let i = 0; i < table.model.count; ++i) seen[table.model.get(i).stateText] = true
            for (const s of Object.keys(seen))
                verify(["Not on LEZ", "Final", "Checking…", "Couldn't read LEZ", "Different block on LEZ", "False header: challenge it"].indexOf(s) >= 0
                       || s.indexOf("Pushed, ") === 0, s)
        }

        // The push is the module's job (v0.3.8): the view reads its progress (`push_status`, every 2 s while
        // it runs) and says how many header transactions are sent; Cancel stops it, and is greyed out when
        // nothing runs.
        function test_push_is_a_job_the_view_can_cancel() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            const cancel = findChild(view, "pushCancelButton")
            verify(!cancel.possible, "nothing runs: Cancel is greyed out")
            compare(findChild(view, "pushCancelButtonReason").text, "No push is running.")
            verify(findChild(view, "pushCancelButtonReason").visible)
            const calls = []
            view.client.calling.connect((m, a) => calls.push(m))
            view.client.pushing = true
            view.client.pushStatus = { job: 3, state: "running", running: true, cancelling: false, total: 1836, sent: 312 }
            tryVerify(() => findChild(view, "pushProgress").visible, 2000)
            tryVerify(() => findChild(view, "pushProgress").text === "312 of 1,836 header transactions sent.", 2000)
            compare(findChild(view, "pushButton").text, "Pushing 1,836 headers…")
            verify(cancel.possible)
            cancel.clicked()
            tryVerify(() => calls.indexOf("monero_attestation_module.push_cancel") >= 0, 2000)
            // Asked to stop: Cancel is greyed out again until it has.
            view.client.pushStatus = { job: 3, state: "running", running: true, cancelling: true, total: 1836, sent: 312 }
            tryVerify(() => !cancel.possible, 2000)
            view.client.pushing = false
            verify(!cancel.possible)
        }

        // Push says what it is doing, then what it did.
        function test_push_says_what_it_does() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            compare(findChild(view, "pushButton").text, "Push missing headers")
            verify(!findChild(view, "pushProgress").visible)
            // Under way: the button names the count, the line says how many header transactions are sent, and,
            // apart, when the headers become final.
            view.client.pushing = true
            card.askText({ stage: "pushing", count: 12, sent: 5, elapsedMs: 0, fraud: false, windowMs: 0 })
            tryVerify(() => findChild(view, "pushButton").text === "Pushing 12 headers…", 2000)
            tryVerify(() => findChild(view, "pushProgress").visible, 1000)
            compare(findChild(view, "pushProgress").text, "5 of 12 header transactions sent.")
            verify(!findChild(view, "pushFinalNote").visible)
            card.askText({ stage: "pushing", count: 1836, sent: 312, etaMs: 1524000, elapsedMs: 312000, fraud: true, windowMs: 3600000 })
            tryVerify(() => findChild(view, "pushProgress").text === "312 of 1,836 header transactions sent, about 25 min left.", 2000)
            tryVerify(() => findChild(view, "pushFinalNote").visible, 1000)
            compare(findChild(view, "pushFinalNote").text, "Each header is final once its challenge window has passed, about 1 h after it is sent.")
            verify(!findChild(view, "pushButton").possible)
            view.client.pushing = false
            // Done: the heights, and when they are final.
            const f = fraudFixture()
            f.modules.monero_attestation_module.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active", pending: 0, claimed: 5, finalized: 3, actsFor: null }
            const staked = loaded(f)
            staked.show("headers")
            tryVerify(() => findChild(staked, "pushHeightField").text === "3,412,090" && staked.client.standing !== null, 2000)
            top.confirmClick(staked, "pushButton")
            tryVerify(() => findChild(staked, "pushDone").visible, 2000)
            compare(findChild(staked, "pushDone").text, "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091; final in about 1 h.")
        }

        // A push whose calls get no answer says so (v0.3.9): the module waits to try again, and says why and
        // for how long; and the view does not go on saying "Pushing N headers" when push_status itself is not
        // answered.
        function test_push_that_gets_no_answer_says_so() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            view.client.pushing = true
            view.client.pushStatus = { job: 3, state: "running", running: true, total: 596, sent: 312,
                                       retry: { attempt: 1, of: 3, nextInMs: 9400, error: "lez_core: no answer within 420 s (send)" } }
            tryVerify(() => findChild(view, "pushProgress").visible, 2000)
            tryVerify(() => findChild(view, "pushProgress").text.indexOf("LEZ (lez_core) did not answer: try 1 of 3 failed.") === 0, 2000)
            compare(findChild(view, "pushProgress").text,
                    "LEZ (lez_core) did not answer: try 1 of 3 failed. Trying again in 10 s. 312 header transactions are sent and stay sent.")
            compare(findChild(view, "pushButton").text, "Trying again…")
            // Its status is not answered either: the old words go.
            view.client.pushUnanswered = 3
            tryVerify(() => findChild(view, "pushProgress").text.indexOf("The attestation module isn't answering") === 0, 2000)
            compare(findChild(view, "pushButton").text, "Waiting for your node…")
            view.client.pushUnanswered = 0
            view.client.pushing = false
        }

        // push_status that is not answered is asked again, not given up on: the push is not shown as running on
        // the strength of its last answer, and the view takes it up again when the module answers.
        function test_push_status_not_answered_is_asked_again() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.push_status = { error: "monero_attestation_module.push_status did not answer" }
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            view.client.pushRetryMs = 20
            view.client.pushing = true
            view.client.readPush()
            tryVerify(() => view.client.pushSilent, 3000)
            tryVerify(() => findChild(view, "pushProgress").text.indexOf("The attestation module isn't answering") === 0, 2000)
            verify(view.client.pushUnanswered >= 3)
            // The module answers again: the push, over, is shown as over.
            view.client.fixture.modules.monero_attestation_module.push_status = { job: 1, state: "done", running: false, cancelling: false, total: 5,
                sent: 5, remaining: 0, transactions: 5, failed: 0, lastError: null, heightsDone: { from: 3412087, to: 3412092 } }
            tryVerify(() => !view.client.pushing, 3000)
            compare(view.client.pushUnanswered, 0)
            verify(!view.client.pushSilent)
        }

        // What automatic pushing is doing, from push_status.autoRelay (v0.3.11), as a fixture's status.
        function autoStatus(state, why, extra) {
            const rest = Object.assign({}, extra || {})
            delete rest.autoRelay
            const auto = Object.assign({ enabled: true, state: state, why: why || null, reason: null, error: null, behind: null, failures: 0,
                                         nextInMs: null, held: false, at: 1 }, (extra || {}).autoRelay || {})
            return Object.assign({ job: 0, state: "idle", running: false, cancelling: false, total: null, sent: 0, remaining: 0, auto: false,
                                   autoRelay: auto }, rest)
        }
        function autoView(fixture, status) {
            fixture.modules.monero_attestation_module.get_config.autoRelay = true
            fixture.modules.monero_attestation_module.push_status = status
            const view = loaded(fixture)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            return view
        }

        // Automatic pushing that waits for the stake says so, and does not say the node pushes.
        function test_automatic_pushing_waiting_for_a_stake() {
            const view = autoView(fraudFixture(), autoStatus("waiting", "not_staked", { autoRelay: { reason: "the configured account is not staked on the attestation (call stake)" } }))
            tryVerify(() => findChild(view, "autoRelayState").visible, 2000)
            compare(findChild(view, "autoRelayState").text, "Waiting for your stake: your node pushes nothing until the account is staked. It starts by itself once it is.")
            verify(findChild(view, "autoRelayLink").visible)
            compare(findChild(view, "autoRelayLink").text, "Go to Stakes ›")
            verify(findChild(view, "autoRelaySwitch").checked)
            verify(!findChild(view, "pushProgress").visible)
            verify(!view.client.pushing)
            verify(findChild(view, "autoRelayState").text.indexOf("pushes each") < 0)
            compare(findChild(view, "pushRowReason").text, "Automatic pushing is on: your node pushes the headers itself. Switch it off to push by hand.")
        }

        // Each thing automatic pushing can wait for, or fail on, in plain words with the way out where there is one.
        function test_automatic_pushing_data() {
            return [
                { tag: "wallet", why: "wallet_closed", starts: "Your LEZ wallet is closed", link: "Open the LEZ App ›" },
                { tag: "node", why: "node_unreachable", starts: "Your node cannot reach the Monero node", link: "Open Settings ›" },
                { tag: "account", why: "no_account", starts: "No account to push as: select one at the top of this page.", link: "" },
                { tag: "program", why: "program_refused", starts: "The attestation program failed its check", link: "Open Settings ›" },
                { tag: "manual", why: "manual_push", starts: "A push you started is running", link: "" }
            ]
        }
        function test_automatic_pushing(row) {
            const view = autoView(top.loadFixture(), autoStatus("waiting", row.why))
            tryVerify(() => findChild(view, "autoRelayState").visible, 2000)
            verify(findChild(view, "autoRelayState").text.indexOf(row.starts) === 0, findChild(view, "autoRelayState").text)
            compare(findChild(view, "autoRelayLink").visible, row.link !== "")
            if (row.link !== "") compare(findChild(view, "autoRelayLink").text, row.link)
        }

        function test_automatic_pushing_level_relaying_and_failing() {
            const view = autoView(top.loadFixture(), autoStatus("level"))
            tryVerify(() => findChild(view, "autoRelayState").visible, 2000)
            compare(findChild(view, "autoRelayState").text, "Level with Monero: your node pushes each new header as it is mined.")
            view.client.pushStatus = autoStatus("relaying", null, { autoRelay: { behind: 12 } })
            tryVerify(() => findChild(view, "autoRelayState").text === "Your node pushes the next headers, a batch at a time. 12 still to go.", 2000)
            view.client.pushStatus = autoStatus("retrying", null, { autoRelay: { error: "lez_core: no answer within 60 s", failures: 2, nextInMs: 41500 } })
            tryVerify(() => findChild(view, "autoRelayState").text.indexOf("The last try failed: LEZ (lez_core) did not answer. Trying again in 42 s.") === 0, 2000)
            view.client.pushStatus = autoStatus("starting")
            tryVerify(() => findChild(view, "autoRelayState").text.indexOf("Starting") === 0, 2000)
        }

        // Automatic pushing off says nothing, and a module that does not say gives no claim that the node pushes.
        function test_automatic_pushing_off_and_unread() {
            const off = loaded(top.loadFixture())
            off.show("headers")
            tryVerify(() => findChild(off, "pushHeightField").text === "3,412,090", 2000)
            verify(!findChild(off, "autoRelayState").visible)
            const f = top.loadFixture()
            f.modules.monero_attestation_module.get_config.autoRelay = true
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            tryVerify(() => findChild(view, "autoRelayState").visible, 2000)
            compare(findChild(view, "autoRelayState").text, "Automatic pushing is on. What it is doing has not been read yet.")
        }

        // A catch-up of autoRelay's own is shown as a push is: progress, time left, Cancel, and what Cancel does.
        function test_automatic_catch_up_shows_progress_and_cancel() {
            const status = autoStatus("catching_up", null, { job: 4, state: "running", running: true, total: 1836, sent: 312, remaining: 1524, auto: true,
                                                              autoRelay: { behind: 1524 } })
            const view = autoView(top.loadFixture(), status)
            const calls = []
            view.client.calling.connect((m, a) => calls.push(m))
            tryVerify(() => view.client.pushing, 2000)
            verify(view.client.pushAuto)
            tryVerify(() => findChild(view, "pushProgress").visible, 2000)
            tryVerify(() => findChild(view, "pushProgress").text === "312 of 1,836 header transactions sent.", 2000)
            compare(findChild(view, "pushButton").text, "Catching up…")
            verify(!findChild(view, "pushButton").possible)
            compare(findChild(view, "pushRowReason").text, "Your node is catching up on its own: Cancel that, or switch automatic pushing off, to push by hand.")
            tryVerify(() => findChild(view, "pushCancelNote").visible, 2000)
            verify(findChild(view, "pushCancelNote").text.indexOf("Automatic pushing stays on") >= 0)
            verify(!findChild(view, "autoRelayNote").visible, "the switch's manual-push line is not about a catch-up")
            tryVerify(() => findChild(view, "autoRelayState").text.indexOf("Catching up on its own") === 0, 2000)
            const cancel = findChild(view, "pushCancelButton")
            verify(cancel.possible)
            cancel.clicked()
            tryVerify(() => calls.indexOf("monero_attestation_module.push_cancel") >= 0, 2000)
        }

        // push_headers answering that the catch-up runs: that is the push; no second one, no error.
        function test_push_headers_while_a_catch_up_runs_follows_it() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.push_headers = { error: "autoRelay is catching up on its own: its push is running (1,836 headers)" }
            f.modules.monero_attestation_module.push_status = autoStatus("catching_up", null, { job: 4, state: "running", running: true, total: 1836, sent: 10, remaining: 1826, auto: true,
                                                                                               autoRelay: { enabled: false } })
            const view = loaded(f)
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            view.client.pushing = false
            card.pushTo(3412100)
            tryVerify(() => findChild(view, "pushNotice").visible, 3000)
            compare(findChild(view, "pushNotice").text, "Your node is already catching up on its own, so no second push was started. Its progress is shown here; Cancel stops it.")
            verify(!findChild(view, "pushError").visible)
            verify(view.client.pushing)
            verify(view.client.pushAuto)
            tryVerify(() => findChild(view, "pushProgress").text === "10 of 1,836 header transactions sent.", 2000)
        }

        // The tries spent: the push ends as failed, and the card says so in plain words, with what was sent.
        function test_push_whose_tries_are_spent_is_said_to_have_failed() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.push_status = { job: 1, state: "failed", running: false, cancelling: false, total: 596,
                sent: 312, remaining: 284, transactions: 312, failed: 1, retries: 2, retry: null, heightsDone: { from: 3412087, to: 3412399 },
                lastError: "gave up after 3 tries in a row: lez_core: no answer within 420 s (send)" }
            const view = loaded(f)
            view.show("headers")
            const field = findChild(view, "pushHeightField")
            tryVerify(() => field.text === "3,412,090", 2000)
            field.text = "3412089"
            top.confirmClick(view, "pushButton")
            tryVerify(() => findChild(view, "pushError").visible, 2000)
            compare(findChild(view, "pushError").text,
                    "The push stopped after 312 of 596 header transactions: LEZ (lez_core) did not answer. What was sent stays sent; push again when it is back.")
            verify(!view.client.pushing)
            compare(findChild(view, "pushButton").text, "Push missing headers")
            verify(findChild(view, "pushButton").possible)
        }

        // Try the protocol: on mainnet nothing is shown, not even greyed (the one exception to "greyed,
        // never hidden"), by the module's word and by the configured network's, which is not even asked.
        function test_false_header_is_not_shown_on_mainnet() {
            const f = fraudFixture()
            f.forgeState = "mainnet"
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => view.client.forge !== null, 2000)
            compare(view.client.forge.hidden, true)
            verify(!findChild(view, "forgeCard").visible)
            verify(!findChild(view, "forgeButtonAsk").visible)
            // The network is mainnet whatever the module would say: it is not asked at all.
            const g = fraudFixture()
            g.modules.monero_attestation_module.get_config.network = "mainnet"
            const calls = []
            const mainnet = createTemporaryObject(mainComponent, top, { fixture: g, width: 1280, height: 1000 })
            mainnet.client.calling.connect(m => calls.push(m))
            tryVerify(() => mainnet.client.refreshedAt > 0 && !mainnet.client.loading, 5000)
            mainnet.show("headers")
            wait(200)
            compare(mainnet.client.headersNetwork, "mainnet")
            verify(!findChild(mainnet, "forgeCard").visible)
            compare(calls.indexOf("forge_status"), -1)
            // Elsewhere it is shown.
            const regtest = loaded(fraudFixture())
            regtest.show("headers")
            tryVerify(() => findChild(regtest, "forgeCard").visible, 2000)
            compare(findChild(regtest, "forgeCard").title, "Try the protocol")
        }

        // Greyed, with the module's reason under it, whatever keeps a false header from being pushed.
        function test_false_header_is_greyed_with_its_reason() {
            const forge = top.loadFixture().forgeCalls
            const expect = {
                unchecked: "fraud proofs", wallet_closed: "Unlock your LEZ wallet", no_block: "mine a block first",
                too_poor: "costs 5.20 LGO", no_attestation: "No attestation is set"
            }
            for (const state of Object.keys(expect)) {
                const f = fraudFixture()
                f.forgeState = state
                const view = loaded(f)
                view.show("headers")
                tryVerify(() => findChild(view, "forgeCard").visible, 2000)
                const ask = findChild(view, "forgeButtonAsk")
                verify(!ask.enabled, state)
                compare(findChild(view, "forgeButtonReason").label.text, forge[state].reason, state)
                verify(forge[state].reason.indexOf(expect[state]) >= 0, state + ": " + forge[state].reason)
                // Greyed: the confirmation is not open.
                verify(!findChild(view, "forgeButtonConfirm").visible, state)
                // A missing attestation or account is set in Settings: a link there.
                compare(findChild(view, "forgeButtonReasonLink").visible, state === "no_attestation", state)
            }
            // A node that is busy with the push cannot be asked again.
            const ok = loaded(fraudFixture())
            ok.show("headers")
            tryVerify(() => findChild(ok, "forgeCard").visible, 2000)
            verify(findChild(ok, "forgeButtonAsk").enabled)
            verify(findChild(ok, "forgeButtonReason").text === "" || !findChild(ok, "forgeButtonReason").visible)
            ok.client.forging = true
            verify(!findChild(ok, "forgeButtonAsk").enabled)
            verify(findChild(ok, "forgeProgress").visible)
            ok.client.forging = false
        }

        // The confirmation says what is sent, from which account, what it costs and that it is not the
        // person's own stake; nothing goes out before it is confirmed; then the result, with a link to Disputes.
        function test_false_header_is_confirmed_then_pushed() {
            const view = loaded(fraudFixture())
            const calls = []
            view.client.calling.connect(m => calls.push(m))
            view.show("headers")
            tryVerify(() => findChild(view, "forgeCard").visible, 2000)
            verify(!findChild(view, "forgeResult").visible)
            findChild(view, "forgeButtonAsk").clicked()
            const detail = findChild(view, "forgeButtonDetail")
            tryVerify(() => detail.visible, 1000)
            for (const part of ["Push a false header?", "Monero block 3,412,087", "false on purpose",
                                "not by your relayer account", "your own stake is never at risk",
                                "Your account 3eHkM3…11jV pays the throwaway account 5.20 LGO",
                                "stake of 3.20 LGO and 2.00 LGO for fees", "You do not get it back",
                                "the challenger takes 50% of it"])
                verify(detail.text.indexOf(part) >= 0, part + " in: " + detail.text)
            compare(findChild(view, "forgeButtonConfirm").text, "Push the false header")
            compare(calls.indexOf("forge_header"), -1)
            // Cancel changes nothing.
            findChild(view, "forgeButtonCancel").clicked()
            verify(!detail.visible)
            compare(calls.indexOf("forge_header"), -1)
            findChild(view, "forgeButtonAsk").clicked()
            findChild(view, "forgeButtonConfirm").clicked()
            tryVerify(() => findChild(view, "forgeResult").visible, 2000)
            compare(calls.filter(m => m === "forge_header").length, 1)
            compare(findChild(view, "forgeDone").text,
                    "Pushed a false header for height 3,412,087 from the throwaway account BcGQUH…JJdz, paid 5.20 LGO from your account. "
                    + "Your node's watcher flags it once it has checked it; then challenge it in Disputes within 1 h.")
            compare(findChild(view, "forgeHeight").value, "3,412,087")
            compare(findChild(view, "forgeForger").copyValue, "BcGQUH7bqpdZuDGgUuDFgSAmKw2bjynjj4e29g34JJdz")
            compare(findChild(view, "forgeForger").value, "Account BcGQ · BcGQUH…JJdz")
            verify(!view.client.forging)
            // Disputes is one link away, where the watcher lists it once it has checked it.
            compare(findChild(view, "relayView").section, 1)
            findChild(view, "forgeDisputesLink").activated("")
            compare(findChild(view, "relayView").section, 2)
        }

        // A push the module refuses or that fails says why, and shows no result.
        function test_false_header_failure_is_said() {
            const f = fraudFixture()
            f.forgeError = "paying the throwaway account BcGQUH…JJdz: lez_core: not sent: insufficient funds"
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "forgeCard").visible, 2000)
            findChild(view, "forgeButtonAsk").clicked()
            findChild(view, "forgeButtonConfirm").clicked()
            tryVerify(() => findChild(view, "forgeError").visible, 2000)
            verify(findChild(view, "forgeError").text.indexOf("insufficient funds") >= 0)
            verify(!findChild(view, "forgeResult").visible)
            verify(!view.client.forging)
        }

        // While the false header is pushed, the card says what the module's job says it is doing, in
        // its words, in place of the one fixed sentence; the line every page has stays quiet meanwhile
        // so the same words are not said twice.
        function test_false_header_shows_the_jobs_words_while_pushing() {
            const f = fraudFixture()
            const staking = "Pushing a false header: paying the throwaway account BcGQUH…JJdz, then staking it (24 s)"
            f.calls.jobs = { forge_header: [{ state: "running", text: staking }] }
            const view = loaded(f)
            view.client.jobPollMs = 5
            const calls = []
            view.client.calling.connect(m => calls.push(m))
            view.show("headers")
            tryVerify(() => findChild(view, "forgeCard").visible, 2000)
            const progress = findChild(view, "forgeProgress")
            verify(!progress.visible)
            findChild(view, "forgeButtonAsk").clicked()
            findChild(view, "forgeButtonConfirm").clicked()
            tryVerify(() => progress.visible && progress.text === staking, 2000)
            verify(view.client.forging)
            verify(!findChild(view, "forgeResult").visible)
            verify(!findChild(view, "jobLine").visible)
            // The job ends: its result is shown and the progress is gone.
            view.client.fixtureJobs[Object.keys(view.client.fixtureJobs)[0]].polls = [{ state: "done", text: "", result: top.loadFixture().forgeCalls.result }]
            tryVerify(() => findChild(view, "forgeResult").visible, 2000)
            verify(!progress.visible)
            verify(!view.client.forging)
            compare(view.client.forgeText, "")
            compare(findChild(view, "forgeHeight").value, "3,412,087")
            compare(calls.filter(m => m === "forge_header").length, 1)
        }

        // What a job of the module is doing is said once, above every page, for as long as it runs.
        function test_the_running_job_is_said_on_every_page() {
            const f = top.loadFixture()
            const text = "Sending request deposit to LEZ: waiting for its block (12 s)"
            f.calls.jobs = { submit: [{ state: "running", text: text }] }
            const view = loaded(f)
            view.client.jobPollMs = 5
            const line = findChild(view, "jobLine")
            verify(!line.visible)
            let done = null
            view.client.submitJson("deposit", "{}", (e, r) => done = { e: e, r: r })
            tryVerify(() => line.visible && line.text === text, 2000)
            view.show("curate")
            verify(line.visible)
            compare(line.text, text)
            view.client.fixtureJobs[1].polls = [{ state: "done", result: { id: 5 } }]
            tryVerify(() => done !== null, 2000)
            tryVerify(() => !line.visible, 1000)
        }

        // The stake is explained where it is shown: one covers any number of headers, what loses it, when
        // it can be taken back.
        function test_the_stake_is_explained() {
            const view = loaded(fraudFixture())
            view.show("headers")
            tryVerify(() => findChild(view, "pushCard").visible, 2000)
            const push = findChild(findChild(view, "pushCard"), "stakeExplainer")
            verify(push.visible)
            verify(findChild(push, "stakeCovers").text.indexOf("One stake covers every header you push, however many") === 0)
            verify(findChild(push, "stakeCovers").text.indexOf("still in its challenge window stands on the same stake") > 0)
            verify(findChild(push, "stakeLost").text.indexOf("the whole stake is lost and the headers still waiting are rejected") > 0)
            verify(findChild(push, "stakeWithdraw").text.indexOf("once none of your headers is waiting, after the unstaking wait (24 h)") > 0)
            const stakes = findChild(findChild(view, "relayerCard"), "stakeExplainer")
            verify(stakes !== null)
            // A test attestation has no stake: nothing to explain.
            const test = loaded(top.loadFixture())
            test.show("headers")
            tryVerify(() => findChild(test, "pushCard").visible, 2000)
            verify(!findChild(findChild(test, "pushCard"), "stakeExplainer").visible)
        }

        // A FraudProof attestation: what the module finds false and the
        // disputes this account is party to. Challenge only what a fraud
        // proof can show, never twice, and only once the warning naming the
        // bond and what loses it was confirmed.
        function test_relay_disputes() {
            const view = loaded(fraudFixture())
            view.show("disputes")
            const card = findChild(view, "disputesCard")
            tryVerify(() => card.visible, 1000)
            compare(view.client.suspicious.length, 3)
            compare(view.client.disputes.length, 2)
            const forged = findChild(view, "challengeButton0")
            verify(forged.visible && forged.enabled)
            compare(forged.text, "Challenge · bond 5.2 LGO")
            // A valid proof of work off the node's chain: nothing to challenge.
            verify(!findChild(view, "challengeButton1").visible)
            // Already challenged by this account.
            const mine = findChild(view, "challengeButton2")
            verify(mine.visible && !mine.enabled)
            compare(mine.text, "Challenged")

            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            // Below the fold at this height: clicked as a press would.
            forged.clicked()
            const dialog = findChild(view, "relayView").challengeDialog
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("5.2 LGO") >= 0, dialog.message)
            verify(dialog.message.indexOf("you lose the bond") >= 0, dialog.message)
            verify(dialog.message.indexOf("within 30 min") >= 0, dialog.message)
            compare(calls.filter(c => c[0] !== "spend_estimate").length, 0, "nothing is sent before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.challenge"), 2000)
            const sent = calls.filter(c => c[0] === "monero_attestation_module.challenge")[0]
            compare(sent[1], ["", "d0975590938948772dec85018bcf2ba21a9615bc0bcbad3bf8d2aa51f8c538b6"])
            tryVerify(() => !dialog.visible, 2000)
            // Then the disputes are read again.
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.disputes"), 2000)
        }

        // ── Answering disputes: no transaction without the person's say ─────

        // The attestation module v0.3.7's: `autoDefend` as set, and what awaits an answer. The challenged
        // header of this account is at 3,412,087 (claim a1a1…), challenged by 6464…, whose move to answer is
        // due in 14 minutes of the fixture's clock.
        readonly property string answerAccount: "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0"
        readonly property string answerProgram: "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2"
        readonly property string answerClaim: "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1"
        readonly property string answerChallenger: "6464646464646464646464646464646464646464646464646464646464646464"
        function claimantDue(left) {
            return { program: answerProgram, claim: answerClaim, challenger: answerChallenger, role: "claimant",
                     outcome: "open", rounds: 0, roundsLeft: 6, height: 3412087, blockHash: "1ac2795d7fb21f7b11e02a43766a12a69a7669bfc220038092dfa4a0995c29ef",
                     reason: null, lo: 0, hi: 4237358, turn: "ours", bond: "5200000000", note: "challenged", move: "bisect",
                     deadline: 1797069600000 + left, now: 1797069600000, timeLeft: left, account: answerAccount }
        }
        function answerFixture(auto, due) {
            const f = fraudFixture()
            const att = f.modules.monero_attestation_module
            att.get_config.autoDefend = auto
            att.awaiting = due || []
            att.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active", pending: 2, claimed: 5, finalized: 3, actsFor: null }
            // Our header at 3,412,087 is under challenge: its dispute is one of ours to answer.
            att.disputes = att.disputes.concat([Object.assign({}, claimantDue(840000), { move: null })])
            return f
        }
        // The time of day as zxmr_module words it, with the zone: the fixture's is UTC.
        function clockOf(ms) { return new Date(ms).toISOString().substr(11, 5) + " UTC" }

        // Off, a challenged header says when to respond, with a Respond button, and nothing is sent until the move is confirmed.
        function test_answer_a_challenged_header_on_headers() {
            const f = answerFixture(false, [claimantDue(840000)])
            const view = loaded(f)
            view.show("headers")
            const until = clockOf(1797069600000 + 840000)
            const relay = findChild(view, "relayView")
            tryVerify(() => view.client.answers.items.length === 1, 2000)
            const rows = findChild(view, "headersTable").model
            tryVerify(() => rows.count === 10 && rows.get(3).answerKey !== "", 2000)
            compare(rows.get(3).height, "3,412,087")
            compare(rows.get(3).answerKey, answerClaim + ":" + answerChallenger)
            compare(rows.get(3).answerLine, "Respond before " + until + ": it costs a LEZ transaction.")
            compare(rows.get(3).answerButton, "Respond")
            // The page says so first, with the deadline and what a missed one loses.
            const attention = findChild(view, "headersAttentionText")
            tryVerify(() => attention.visible, 2000)
            verify(attention.text.indexOf("respond before " + until) >= 0, attention.text)
            verify(attention.text.indexOf("Your node does not answer for you") >= 0, attention.text)
            // Others rows say nothing.
            compare(rows.get(0).answerKey, "")

            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            const button = findChild(view, "respondButton")
            tryVerify(() => !!button && button.visible && button.possible, 2000)
            compare(button.text, "Respond")
            verify(button.primary)
            button.clicked()
            const dialog = relay.headersPage.respondDialog
            tryVerify(() => dialog.opened, 2000)
            compare(dialog.title, "Respond to this dispute?")
            verify(dialog.message.indexOf("Your header for block 3,412,087 was challenged") === 0, dialog.message)
            verify(dialog.message.indexOf("one LEZ transaction from your account " + short0) >= 0, dialog.message)
            verify(dialog.message.indexOf("before " + until) >= 0 && dialog.message.indexOf("your stake is slashed") >= 0, dialog.message)
            compare(calls.filter(c => c[0] === "monero_attestation_module.respond").length, 0, "nothing is sent before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.respond"), 2000)
            compare(calls.filter(c => c[0] === "monero_attestation_module.respond").length, 1)
            compare(calls.find(c => c[0] === "monero_attestation_module.respond")[1], [answerProgram, answerClaim, answerChallenger])
            tryVerify(() => !dialog.visible, 2000)
            // The disputes are read again.
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.awaiting"), 2000)
        }

        // The same header on a phone: a card with its line and button.
        function test_answer_on_a_phone() {
            const view = loaded(answerFixture(false, [claimantDue(840000)]), 420)
            view.show("headers")
            tryVerify(() => view.client.answers.items.length === 1, 2000)
            const list = findChild(view, "headersCardList")
            tryVerify(() => list.visible && list.count === 10, 2000)
            tryVerify(() => !!findChild(view, "respondButtonCard") && findChild(view, "respondButtonCard").visible, 2000)
            verify(findChild(view, "respondLineCard").text.indexOf("Respond before ") === 0)
        }

        // Respond is greyed out, with why, never hidden.
        function test_respond_is_greyed_with_a_reason() {
            const f = answerFixture(false, [claimantDue(840000)])
            f.modules.monero_attestation_module.attestation.programCheck.ok = false
            f.modules.monero_attestation_module.attestation.programCheck.reason = "its build is not the reviewed one"
            const view = loaded(f)
            view.show("disputes")
            tryVerify(() => view.client.answers.items.length === 1, 2000)
            compare(view.client.answers.blocked, "The attestation program failed its check, so nothing is sent to it. Choose another in Settings.")
            const button = findChild(view, "respondButton")
            tryVerify(() => !!button && button.visible, 2000)
            verify(!button.possible)
            const why = view.client.answers.blocked
            compare(button.why, why)
            compare(findChild(view, "disputesAttentionBlocked").text, "Respond is greyed out: " + why)
            // Its row of the Headers table keeps the deadline: the card above the table says why.
            view.show("headers")
            tryVerify(() => !!findChild(view, "respondLine") && findChild(view, "respondLine").visible, 3000)
            verify(findChild(view, "respondLine").text.indexOf("Respond before ") === 0, findChild(view, "respondLine").text)
            // Nor are answers turned on for a program that gets none.
            verify(!findChild(view, "pushAnswerSwitch").enabled)
            verify(findChild(view, "pushAnswerWhy").visible)
        }

        // Disputes: both sides' moves that await an answer have a Respond with their own words.
        function test_answer_on_disputes() {
            const f = answerFixture(false, [claimantDue(840000)])
            // The dispute we started awaits our choice too.
            const mine = f.modules.monero_attestation_module.disputes[0]
            mine.turn = "ours"
            mine.move = "choose"
            f.modules.monero_attestation_module.awaiting.push(Object.assign({}, mine, { deadline: 1797069600000 + 120000, now: 1797069600000, timeLeft: 120000, account: answerAccount }))
            const view = loaded(f)
            view.show("disputes")
            tryVerify(() => view.client.answers.items.length === 2, 2000)
            // The soonest deadline first; two minutes is urgent.
            compare(view.client.answers.items.map(i => i.move), ["choose", "bisect"])
            compare(view.client.answers.items[0].tone, "bad")
            const attention = findChild(view, "disputesAttentionText")
            tryVerify(() => attention.visible, 2000)
            verify(attention.text.indexOf("2 disputes await your move: the first is due before " + clockOf(1797069600000 + 120000)) === 0, attention.text)
            compare(attention.tone, "bad")
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            const button = findChild(view, "respondButton")
            tryVerify(() => !!button && button.visible && button.possible, 2000)
            button.clicked()
            const dialog = findChild(view, "relayView").respondDialog
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("Your challenge of block 3,412,087") === 0, dialog.message)
            verify(dialog.message.indexOf("you lose your bond") >= 0, dialog.message)
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.respond"), 2000)
            compare(calls.find(c => c[0] === "monero_attestation_module.respond")[1][1], "9a3e5c7b1d2f4a6c8e0b1d3f5a7c9e1b3d5f7a9c1e3b5d7f9a1c3e5b7d9f1a3c")
        }

        // A move the other side missed has no deadline: nothing is lost by waiting, so only an info line.
        function test_a_collect_has_no_deadline() {
            const due = Object.assign(claimantDue(0), { move: "claim_bond", deadline: null, timeLeft: null })
            const view = loaded(answerFixture(false, [due]))
            view.show("disputes")
            tryVerify(() => view.client.answers.items.length === 1, 2000)
            compare(view.client.answers.items[0].line, "It costs a LEZ transaction; no deadline presses.")
            const attention = findChild(view, "disputesAttentionText")
            tryVerify(() => attention.visible, 2000)
            compare(attention.tone, "info")
            verify(attention.text.indexOf("Nothing is lost by waiting") > 0)
        }

        // On: no attention, no ask; the node answers.
        function test_nothing_is_asked_while_the_node_answers() {
            const view = loaded(answerFixture(true, []))
            view.show("stakes")
            tryVerify(() => view.client.answers.mode === "on", 2000)
            verify(!findChild(view, "stakesAttentionCard").visible)
            verify(findChild(view, "stakesAnswerSwitch").checked)
            verify(findChild(view, "stakesAnswerLine").text.indexOf("On. Your account " + short0 + " signs each move") === 0)
        }

        // The switch: off by default, turning it on asks first, off needs no question.
        function test_answer_automatically_switch() {
            const view = loaded(answerFixture(false, []))
            view.show("stakes")
            tryVerify(() => view.client.answers.mode === "off", 2000)
            const sw = findChild(view, "stakesAnswerSwitch")
            verify(!sw.checked && sw.enabled)
            const able = view.client.able, cannot = "Your LEZ wallet can't sign as this account. Select another (top of this page)."
            view.client.able = { relayer: { account: view.client.attestationConfig.account, reason: cannot, short: {} } }
            verify(!sw.enabled)
            compare(findChild(view, "stakesAnswerWhy").text, cannot)
            view.client.able = able
            verify(sw.enabled)
            verify(findChild(view, "stakesAnswerLine").text.indexOf("Off. Your node reads each dispute and sends nothing.") === 0)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            const dialog = findChild(view, "stakesAnswerAutomatically").dialog
            sw.toggle()
            sw.toggled()
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("hot wallet") >= 0, dialog.message)
            verify(dialog.message.indexOf("with no question asked") >= 0, dialog.message)
            verify(dialog.message.indexOf("from your account " + short0) >= 0, dialog.message)
            compare(calls.filter(c => c[0] === "monero_attestation_module.set_auto_defend").length, 0, "nothing changes before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.set_auto_defend"), 2000)
            compare(calls.find(c => c[0] === "monero_attestation_module.set_auto_defend")[1], [true])
            tryVerify(() => view.client.attestationConfig.autoDefend === true, 2000)
            tryVerify(() => view.client.answers.mode === "on", 2000)
            tryVerify(() => !dialog.visible, 2000)
            // Once on, it can be turned off whatever the account can send.
            view.client.setup = "wallet_closed"
            verify(sw.enabled)
            view.client.setup = ""
            // The same switch on Headers and Disputes.
            verify(findChild(view, "pushAnswerSwitch").checked)
            verify(findChild(view, "disputesAnswerSwitch").checked)
            // Off again: no question.
            calls.length = 0
            sw.toggle()
            sw.toggled()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.set_auto_defend"), 2000)
            compare(calls.find(c => c[0] === "monero_attestation_module.set_auto_defend")[1], [false])
            tryVerify(() => view.client.answers.mode === "off", 2000)
            verify(!dialog.visible)
            verify(!findChild(view, "pushAnswerSwitch").checked)
        }

        // An older module answers on its own and cannot be switched: said, greyed out, with why.
        function test_an_older_module_cannot_be_switched() {
            const view = loaded(fraudFixture())
            view.show("stakes")
            tryVerify(() => view.client.answers.mode === "always", 2000)
            const sw = findChild(view, "stakesAnswerSwitch")
            verify(sw.checked && !sw.enabled)
            verify(findChild(view, "stakesAnswerWhy").text.indexOf("older than v0.3.7") >= 0)
        }

        // The texts that said the node defends say it only when it does.
        function test_texts_follow_who_answers() {
            for (const auto of [true, false]) {
                const view = loaded(answerFixture(auto, []))
                view.show("stakes")
                tryVerify(() => view.client.answers.mode === (auto ? "on" : "off"), 2000)
                const page = findChild(view, "relayView").stakesPage
                page.unstakeDialog.open()
                const dialog = page.unstakeDialog
                tryVerify(() => dialog.opened, 2000)
                compare(dialog.message.indexOf("keeps defending them") >= 0, auto, dialog.message)
                verify(dialog.message.indexOf("respond yourself") >= 0 !== auto, dialog.message)
                dialog.close()
                compare(findChild(view, "challengedField").value.indexOf("your node defends them") >= 0, auto)
                compare(findChild(view, "hotText").text.indexOf("stops defending a challenged header") >= 0, auto)
                // The challenge dialog.
                view.show("disputes")
                const forged = findChild(view, "challengeButton0")
                forged.clicked()
                const challenge = findChild(view, "relayView").challengeDialog
                tryVerify(() => challenge.opened, 2000)
                compare(challenge.message.indexOf("plays every round of the dispute for you") >= 0, auto, challenge.message)
                compare(challenge.message.indexOf("you respond to each round yourself") >= 0, !auto, challenge.message)
                verify(challenge.message.indexOf("5.2 LGO") >= 0 && challenge.message.indexOf("each within 30 min") >= 0, challenge.message)
                challenge.close()
                compare(findChild(view, "ongoingCard").subtitle.indexOf("Your node plays each move") === 0, auto)
            }
        }

        // ── The price feeds (Relay · Oracle) ────────────────────────────

        // The fixture's feeds, in order: 0 XMR/USDL (this feed persona's, markets 1 and 5), 1 XMR/LGO
        // (its, kept fresh, markets 1 and 6), 2 XMR/USDL (its, no price, market 8), 3 XMR/LGO posted by
        // quarry.lez, 4 XMR in another token that is also called USDL, posted by harbor.lez.
        function oracleView(persona) {
            const f = top.loadFixture()
            if (persona) top.asAll(f, f.personas[persona])
            const view = loaded(f)
            view.show("oracle")
            return view
        }

        // The sidebar's fourth Relay page opens it; the feeds are read with every refresh (the markets' prices are theirs) and again as it shows.
        function test_oracle_is_a_relay_page() {
            const view = loaded(top.loadFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push(m))
            verify(view.client.oracle !== null, "read with the markets")
            mouseClick(findChild(view, "sideRole3"))
            verify(calls.indexOf("oracle_status") < 0, "not read again while another page shows")
            clickPage(view, "sidePage3")
            compare(view.page, 3)
            verify(findChild(view, "sidePage3").current)
            tryVerify(() => calls.indexOf("oracle_status") >= 0, 2000)
            verify(findChild(view, "oracleBanner").visible)
        }

        // Testnet only, said before anything else, whatever the account.
        function test_oracle_says_testnet_only_data() { return [{ tag: "feed", persona: "feed" }, { tag: "not the poster", persona: null }] }
        function test_oracle_says_testnet_only(row) {
            const view = oracleView(row.persona)
            const banner = findChild(view, "oracleBanner")
            tryVerify(() => banner.visible, 1000)
            compare(banner.title, "Testnet only")
            verify(banner.message.indexOf("one person's typed-in price") >= 0, banner.message)
            verify(banner.message.indexOf("not a market price") >= 0, banner.message)
            verify(banner.message.indexOf("real price oracle") >= 0, banner.message)
        }

        // No price-feed program: said, and the Deploy page is pointed to; nothing can be made.
        function test_oracle_without_a_feed_program() {
            const f = top.loadFixture()
            f.calls.oracle_status.program = null
            f.calls.oracle_status.feeds = []
            const view = loaded(f)
            view.show("oracle")
            const card = findChild(view, "oracleNoProgram")
            tryVerify(() => card.visible, 2000)
            verify(card.title.indexOf("No price-feed program") >= 0)
            verify(card.subtitle.indexOf("Deploy page") >= 0, card.subtitle)
            verify(card.subtitle.indexOf("Settings, under Advanced") >= 0, card.subtitle)
            verify(!findChild(view, "oracleNoFeeds").visible)
            verify(!findChild(view, "oracleFeedsCard").visible)
            const create = findChild(view, "oracleCreate")
            verify(!create.possible)
            verify(create.why.indexOf("deploy it on the Deploy page") >= 0, create.why)
            const asked = []
            findChild(view, "relayView").deployRequested.connect(() => asked.push(true))
            findChild(view, "oracleOpenDeploy").clicked()
            compare(asked.length, 1)
        }

        // A program with no feed yet: said, with where to make one.
        function test_oracle_no_feed_yet() {
            const f = top.loadFixture()
            f.calls.oracle_status.feeds = []
            const view = loaded(f)
            view.show("oracle")
            const card = findChild(view, "oracleNoFeeds")
            tryVerify(() => card.visible, 2000)
            verify(card.title.indexOf("No price feed yet") >= 0)
            verify(!findChild(view, "oracleNoProgram").visible)
            verify(!findChild(view, "oracleFeedsCard").visible)
            verify(!findChild(view, "oraclePostCard").visible)
            verify(findChild(view, "oracleCreateCard").visible)
        }

        // With the LEZ wallet locked, Create a feed stays on screen, greyed, saying why.
        function test_oracle_create_stays_with_the_wallet_closed() {
            const f = top.loadFixture()
            const closed = { error: "wallet_closed: LEZ gave no account at ab: is the LEZ wallet unlocked and synced?" }
            f.calls.state = closed
            f.calls.oracle_status = closed
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("oracle")
            const card = findChild(view, "oracleCreateCard")
            tryVerify(() => card.visible, 2000)
            verify(/Unlock your LEZ wallet/.test(findChild(view, "oracleCreateRow").reason))
        }

        // Every feed is listed: its pair by asset id, price, age, state, poster and the markets using it.
        function test_oracle_lists_the_feeds() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            verify(findChild(view, "oracleFeedsCard").visible)
            verify(!findChild(view, "oracleNoFeeds").visible)
            compare(findChild(view, "oracleFeedList").count, 3, "only this account's own feeds offer a post")
            const f = page.feeds
            compare(page.priceText(f[0]), "165.8 USDL")
            compare(page.priceText(f[1]), "412 LGO")
            compare(page.priceText(f[2]), "—")
            compare(page.ageText(f[0]), "2 min ago")
            compare(page.ageText(f[2]), "never set")
            compare(page.stateText(f[0]), "Fresh")
            compare(page.stateText(f[2]), "No price yet")
            compare(page.stateTone(f[2]), "info")
            compare(page.pairName(f[0]), "XMR / USDL")
            compare(page.pairName(f[1]), "XMR / LGO (native)")
            compare(page.posterText(f[0]), "You")
            compare(page.posterText(f[3]), "quarry.lez · 2AisVx…QxJU")
            compare(page.usedText(f[0]), "Markets 1, 5")
            compare(page.usedText(f[1]), "Markets 1, 6")
            compare(page.usedText(f[2]), "Market 8")
            compare(page.usedText(f[3]), "No market yet")
            compare(findChild(view, "oracleTable").model.count, 5)
            compare(findChild(view, "oracleTable").model.get(4).pair, "XMR / USDL")
        }

        // The poster and a feed's address are base58, wider than the hex they replaced: at the usual window width no line of the
        // Feed column is cut short with "…" (the column is as wide as the widest, as Headers' Relayer column is).
        function test_oracle_cells_are_not_truncated() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            const view = loaded(f, 1280)
            view.show("oracle")
            const table = findChild(view, "oracleTable")
            tryVerify(() => table.model.count === 5, 2000)
            wait(100)
            const cut = []
            const lines = []
            const walk = item => {
                if (item.visible && item.truncated === true) cut.push((item.objectName || "?") + ": " + item.text)
                if (item.visible && typeof item.text === "string" && item.text.indexOf("by ") === 0) lines.push(item.text)
                for (const c of item.children) walk(c)
                if (item.contentItem) walk(item.contentItem)
            }
            walk(table)
            compare(cut, [])
            verify(lines.some(l => l.indexOf("2AisVx…QxJU") >= 0), lines.join(" | "))
        }

        // Past the age the markets allow a feed is stale, and says deposits are refused.
        function test_oracle_stale_feed() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            const feed = f.calls.oracle_status.feeds[0]
            feed.state = "stale"
            feed.ageMs = 3 * 3600000
            feed.timestamp = f.calls.oracle_status.now - feed.ageMs
            const view = loaded(f)
            view.show("oracle")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            compare(page.ageText(page.feeds[0]), "3 h ago")
            compare(page.stateText(page.feeds[0]), "Stale")
            compare(page.stateTone(page.feeds[0]), "wait")
            compare(page.stateTone(page.feeds[1]), "ok")
        }

        function test_oracle_amounts() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            compare(page.toBase("165.8", 6), "165800000")
            compare(page.toBase("0.000001", 6), "1")
            compare(page.toBase("1,200", 6), "1200000000")
            compare(page.toBase("165800000", 0), "165800000")
            compare(page.toBase("0", 6), null)
            compare(page.toBase("0.0000001", 6), null, "more places than the token has")
            compare(page.toBase("1.5", 0), null)
            compare(page.toBase("", 6), null)
            compare(page.toBase(".", 6), null)
            compare(page.toBase("-1", 6), null)
            compare(page.toBase("1e3", 6), null)
            compare(page.toBase("1" + "0".repeat(39), 0), null, "past a u128's digits")
            compare(page.fromBase("165800000", 6), "165.8")
            compare(page.fromBase("1", 6), "0.000001")
            compare(page.fromBase("412000000000", 9), "412")
            compare(page.fromBase("165800000", 0), "165,800,000")
        }

        // Post price: edit, confirm, then the call to the feed's account, with the price in base units.
        function test_oracle_post() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const field = findChild(view, "oraclePrice0")
            const post = findChild(view, "oraclePost0")
            // The price the feed has, to edit.
            compare(field.text, "165.8")
            verify(post.possible)
            field.text = "abc"
            verify(!post.possible)
            compare(post.reason, "A number above zero, with at most 6 decimals.")
            compare(findChild(view, "oracleReason0").text, post.reason, "the reason is next to the button")
            field.text = ""
            verify(!post.possible)
            compare(post.reason, "Type a price first.")
            field.text = "170.5"
            verify(post.possible)

            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            post.clicked()
            const dialog = findChild(view, "relayView").oracleDialog
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("170.5 USDL") >= 0, dialog.message)
            verify(dialog.message.indexOf("base units") < 0, dialog.message)
            verify(dialog.message.indexOf("markets 1, 5") >= 0, dialog.message)
            compare(calls.filter(c => c[0] === "feed_post").length, 0, "nothing is sent before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "feed_post"), 2000)
            compare(calls.filter(c => c[0] === "feed_post")[0][1], [page.feeds[0].account, "170500000"])
            tryVerify(() => !dialog.visible, 2000)
            // What the post came to, as its LEZ transaction's state.
            compare(findChild(view, "oraclePostNote").text, "Included in a LEZ block: the price is posted.")
            // The feeds are read again.
            tryVerify(() => calls.filter(c => c[0] === "oracle_status").length > 0, 2000)
            compare(calls.filter(c => c[0] === "oracle_post").length, 0)
        }

        // The feeds are read again as the page shows, and each read has LEZ's new time in it: a price being
        // typed stays, no question is asked again for it, and the age shown follows the clock.
        function test_oracle_read_again_leaves_what_is_typed() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            f.autoReadMs = 50
            const view = loaded(f)
            view.show("oracle")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const q = createTemporaryObject(curateQueryComponent, top, { client: view.client, request: { method: "use_view", args: [{}] } })
            tryVerify(() => q.result !== null && !q.pending, 2000)
            const field = findChild(view, "oraclePrice0")
            compare(field.text, "165.8")
            field.text = "171"
            const pendings = []
            q.pendingChanged.connect(() => pendings.push(q.pending))
            const reads = []
            view.client.calling.connect(m => { if (m === "oracle_status") reads.push(m) })
            const st = view.client.fixture.calls.oracle_status
            const tick = ms => {
                const next = JSON.parse(JSON.stringify(st))
                next.now += ms
                for (const x of next.feeds) if (x.ageMs !== null) x.ageMs += ms
                return next
            }
            view.client.fixture.calls.oracle_status = tick(60000)
            view.client.now += 60000
            tryVerify(() => reads.length > 2, 3000)
            const shown = findChild(view, "oraclePrice0")
            verify(shown === field, "the row is the same one")
            compare(shown.text, "171")
            compare(pendings, [])
            compare(page.ageText(page.feeds[0]), "3 min ago")
            // What did change is taken: the feed goes stale.
            const stale = tick(7200000)
            stale.feeds[0].state = "stale"
            view.client.fixture.calls.oracle_status = stale
            tryVerify(() => page.feeds[0].state === "stale", 3000)
            compare(findChild(view, "oraclePrice0").text, "171")
            q.request = null
            q.destroy()
            wait(0)
        }

        // On a phone the feeds are cards, not a table with columns that do not fit.
        function test_oracle_on_a_phone() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            const view = loaded(f, 390)
            view.show("oracle")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            tryVerify(() => findChild(view, "oracleCards").visible, 2000)
            verify(!findChild(view, "oracleTable").visible)
        }

        // On a phone the greyed-out Relay pages are greyed in the switcher too, with the same note.
        function test_phone_switcher_greys_relay_pages() {
            const view = loaded(top.loadFixture(), 390)
            mouseClick(findChild(view, "topRole3"))
            tryVerify(() => findChild(view, "topPage3") !== null, 2000)
            verify(!findChild(view, "topPage0").enabled)
            verify(findChild(view, "topPage1").enabled)
            verify(!findChild(view, "topPage2").enabled)
            verify(findChild(view, "topPagesNote").visible)
            // A FraudProof attestation has both.
            const fraud = loaded(fraudFixture(), 390)
            mouseClick(findChild(fraud, "topRole3"))
            tryVerify(() => findChild(fraud, "topPage3") !== null, 2000)
            verify(findChild(fraud, "topPage0").enabled && findChild(fraud, "topPage2").enabled)
            verify(!findChild(fraud, "topPagesNote").visible)
        }

        // A feed this account does not post is listed, with its poster, and offers no post: only the
        // feeds it posts have a price field. Feeds that look alike say who made them.
        function test_oracle_others_feeds_are_not_posted_to() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            for (const i of [3, 4]) {
                verify(findChild(view, "oraclePost" + i) === null, "feed " + i)
                verify(findChild(view, "oraclePrice" + i) === null)
            }
            for (const i of [0, 1]) verify(findChild(view, "oraclePost" + i).possible, "feed " + i)
            verify(findChild(view, "oraclePost2") !== null, "its own feed with no price yet is offered too")
            const rows = findChild(view, "oracleTable").model
            verify(rows.get(3).address.indexOf("quarry.lez") >= 0, rows.get(3).address)
            // Two feeds both called XMR / USDL are told apart by their short ids.
            verify(page.lookalike(page.feeds[0]))
            verify(page.feedName(page.feeds[0]).indexOf("XMR / USDL · ") === 0, page.feedName(page.feeds[0]))
            verify(!page.lookalike(page.feeds[4]), "another poster's feed is told apart by its poster")
            // Without being a poster at all, no feed can be posted: said, with where to make one.
            const other = oracleView(null)
            tryVerify(() => findChild(other, "oraclePage").feeds.length === 5, 2000)
            compare(findChild(other, "oracleFeedList").count, 0)
            verify(findChild(other, "oraclePostCard").subtitle.indexOf("You post no feed yet") === 0)
        }

        // A refused post stays in the dialog, with the module's reason.
        function test_oracle_post_refused() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            f.calls.feed_post = { error: "refused: Unauthorized" }
            const view = loaded(f)
            view.show("oracle")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            findChild(view, "oraclePost1").clicked()
            const dialog = findChild(view, "relayView").oracleDialog
            tryVerify(() => dialog.opened, 2000)
            dialog.rightActions[0].clicked()
            tryVerify(() => page.postError === "refused: Unauthorized", 2000)
            verify(dialog.opened)
            verify(dialog.message.indexOf("412 LGO") >= 0, dialog.message)
        }

        // What the node's own last post of a feed failed with, in the module's words.
        function test_oracle_says_what_a_feed_post_failed_with() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            f.calls.oracle_status.feeds[0].error = { message: "no gas", failures: 2, at: f.now, retryInMs: 60000,
                                                     text: "The last 2 posts of this feed failed: no gas Trying again in 1 min." }
            const view = loaded(f)
            view.show("oracle")
            const err = findChild(view, "oracleFeedError0")
            tryVerify(() => err && err.visible, 3000)
            compare(err.text, "The last 2 posts of this feed failed: no gas Trying again in 1 min.")
            const other = findChild(view, "oracleFeedError1")
            verify(other && !other.visible)
        }

        // Saved settings that could not be read: said at the top of every page, in the module's words.
        function test_unreadable_saved_settings_are_said_on_every_page() {
            const f = top.loadFixture()
            const problem = "The saved settings (/x/zxmr.json) could not be read: expected value. The file is kept as it is. Nothing is signed or sent until you save the settings again (Settings)."
            f.calls.verification.config = { ok: false, problem: problem }
            const view = loaded(f)
            const line = findChild(view, "configProblem")
            tryVerify(() => line.visible, 3000)
            compare(line.text, problem)
            view.show("markets")
            verify(findChild(view, "configProblem").visible)
            const g = top.loadFixture()
            g.calls.verification.config = { ok: true, problem: "" }
            const fine = loaded(g)
            verify(!findChild(fine, "configProblem").visible)
        }

        // Keep fresh automatically: on with a typed price, off for one that is on.
        function test_oracle_keep_fresh() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            const off = findChild(view, "oracleKeep0")
            const on = findChild(view, "oracleKeep1")
            verify(!off.checked)
            verify(on.checked)
            // Turned on at the price in the field.
            findChild(view, "oraclePrice0").text = "171"
            off.checked = true
            off.toggled()
            page.keepDialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "oracle_keep_fresh"), 2000)
            compare(calls.filter(c => c[0] === "oracle_keep_fresh")[0][1], [page.feeds[0].account, "171000000"])
            // Turned off.
            on.checked = false
            on.toggled()
            tryVerify(() => calls.some(c => c[0] === "oracle_stop_keeping"), 2000)
            compare(calls.filter(c => c[0] === "oracle_stop_keeping")[0][1], [page.feeds[1].account])
            // With no price typed, it is the module's to choose (the one it keeps, else LEZ's).
            wait(50)
            tryVerify(() => findChild(view, "oracleKeep2") !== null, 2000)
            findChild(view, "oraclePrice2").text = ""
            const third = findChild(view, "oracleKeep2")
            third.checked = true
            third.toggled()
            page.keepDialog.rightActions[0].clicked()
            tryVerify(() => calls.filter(c => c[0] === "oracle_keep_fresh").length === 2, 2000)
            compare(calls.filter(c => c[0] === "oracle_keep_fresh")[1][1], [page.feeds[2].account, ""])
        }

        // A switch whose change failed goes back, and then still follows what is read.
        function test_oracle_keep_fresh_follows_after_a_failure() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const keep = findChild(view, "oracleKeep1")
            verify(keep.checked)
            view.client.fixture.calls.oracle_stop_keeping = { error: "no answer" }
            keep.checked = false
            keep.toggled()
            tryVerify(() => keep.checked, 2000)
            const st = JSON.parse(JSON.stringify(view.client.oracle))
            for (const f of st.feeds) f.keepFresh = false
            view.client.oracle = st
            tryVerify(() => !keep.checked, 1000)
        }

        // Create a feed: XMR is the base; the quote is the shared token control. LGO (native) is a choice, not 64 zeros.
        function test_oracle_create_a_feed() {
            const view = oracleView(null)
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const create = findChild(view, "oracleCreate")
            const quote = findChild(view, "feedQuote")
            compare(quote.kind, 0)
            verify(create.possible, create.why)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            top.confirmClick(view, "oracleCreate")
            tryVerify(() => calls.some(c => c[0] === "feed_create"), 2000)
            compare(calls.filter(c => c[0] === "feed_create")[0][1], ["native"])
            tryVerify(() => findChild(view, "oracleCreateNote").visible, 2000)
            compare(findChild(view, "oracleCreateNote").text, "Included in a LEZ block: the feed of XMR in LGO (native) is made, with no price yet. Post its price below.")
            // A token of the token program: its details first, then the feed.
            quote.kind = 1
            verify(!create.possible)
            compare(create.why, "Enter the token's definition account.")
            quote.setAddress("fc5d9b3a" + "b639df65368e4107d0570fd7ef61e188861a3110ea55cd11c36ebf3d")
            tryVerify(() => quote.loaded, 2000)
            verify(create.possible, create.why)
            top.confirmClick(view, "oracleCreate")
            tryVerify(() => calls.filter(c => c[0] === "feed_create").length === 2, 2000)
            compare(calls.filter(c => c[0] === "feed_create")[1][1], ["fc5d9b3ab639df65368e4107d0570fd7ef61e188861a3110ea55cd11c36ebf3d"])
        }

        // One feed per account and token: a second is said to exist, not made.
        function test_oracle_create_refuses_a_duplicate() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const create = findChild(view, "oracleCreate")
            verify(!create.possible)
            verify(create.why.indexOf("You already post a feed of XMR in LGO (native)") === 0, create.why)
            compare(findChild(view, "oracleCreateRowReason").text, create.why, "written once, above the button")
        }

        // A module without the oracle says so; the banner stays.
        function test_oracle_error() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            f.calls.oracle_status = { error: "no such method: oracle_status" }
            const view = loaded(f)
            view.show("oracle")
            const err = findChild(view, "oracleError")
            tryVerify(() => err.visible, 2000)
            compare(err.message, "no such method: oracle_status")
            verify(findChild(view, "oracleBanner").visible)
            verify(!findChild(view, "oracleNoFeeds").visible)
        }

        // Push missing headers by hand, up to Monero's tip by default: on an
        // Unchecked attestation, submitted at once; the signing account
        // marked as a hot wallet.
        function test_push_headers_unchecked() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const field = findChild(view, "pushHeightField")
            tryVerify(() => field.text === "3,412,090", 2000)
            // By hand the node signs when asked: not called hot until it pushes on its own.
            compare(findChild(view, "hotText").text, "Your node signs with you · 3eHkM3…11jV when you push, and pays each header's fee. With automatic pushing on it signs on its own: a hot wallet.")
            view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { autoRelay: true })
            tryVerify(() => findChild(view, "hotText").text.indexOf("Used as a hot wallet: your node signs with you · 3eHkM3…11jV on its own") === 0, 2000)
            view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { autoRelay: false })
            compare(findChild(view, "missingField").value, "4 blocks (attested 3,412,086, Monero 3,412,090)")
            verify(!findChild(view, "stakeField").visible)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            field.text = "3412089"
            top.confirmClick(view, "pushButton")
            tryVerify(() => findChild(view, "pushDone").visible, 2000)
            compare(calls.find(c => c[0] === "monero_attestation_module.push_headers")[1], [3412089])
            compare(calls.filter(c => c[0] === "monero_attestation_module.stake").length, 0)
            compare(findChild(view, "pushDone").text, "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091.")
            // The list follows LEZ now, so the headers can be seen arriving.
            compare(view.client.headersFollow, "lez")
            // A height at or below the attested tip is not sent.
            field.text = "3412086"
            verify(!findChild(view, "pushButton").possible)
            compare(findChild(view, "pushButtonReason").text, "Give a height above the attested tip (3,412,086).")
        }

        // Under FraudProof, an account that is not staked cannot push: the buttons are greyed
        // out with the reason and a link to Stakes, and no stake dialog opens here.
        function test_push_headers_needs_stake() {
            const view = loaded(fraudFixture())
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090" && view.client.standing !== null, 2000)
            compare(findChild(view, "stakeField").value, "not staked: stake 3.2 LGO before the first header")
            verify(findChild(view, "hotText").text.indexOf("stake is at risk") >= 0)
            verify(!findChild(view, "pushButton").possible)
            verify(!findChild(view, "autoRelaySwitch").enabled)
            compare(findChild(view, "pushRowReason").text, "Stake 3.2 LGO to push headers.")
            verify(findChild(view, "pushRowReason").visible)
            verify(findChild(view, "pushRowReasonLink").visible)
            compare(findChild(view, "pushRowReasonLink").text, "Go to Stakes ›")
            verify(!findChild(view, "autoBlocked").visible, "the reason is written once")
            verify(findChild(view, "pushCard").stakeDialog === undefined, "no inline stake dialog")
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            findChild(view, "pushRowReasonLink").activated("")
            compare(findChild(view, "relayView").section, 0)
            verify(findChild(view, "sidePage0").current)
            compare(calls.length > 0 ? calls.filter(c => c[0].indexOf("push_headers") >= 0).length : 0, 0)
        }

        // A short balance is said: fund the account first.
        function test_push_headers_needs_funds() {
            const f = fraudFixture()
            f.modules.lez_core.get_balance.answers[f.modules.monero_attestation_module.get_config.account] = "1000000000"
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => view.client.standing !== null, 2000)
            compare(findChild(view, "pushRowReason").text, "Stake 3.2 LGO to push headers; your account holds 1 LGO, so fund it first.")
            verify(!findChild(view, "pushButton").possible)
        }

        // Once staked, pushing is offered and claims go out; the stake is not asked for again.
        function test_push_headers_when_staked() {
            const f = fraudFixture()
            f.modules.monero_attestation_module.get_config.autoWatch = true
            f.modules.monero_attestation_module.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active", pending: 2, claimed: 5, finalized: 3, actsFor: null }
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090" && view.client.standing !== null, 2000)
            verify(findChild(view, "pushButton").possible)
            verify(findChild(view, "autoRelaySwitch").enabled)
            verify(!findChild(view, "pushRowReason").visible)
            verify(!findChild(view, "pushRowReasonLink").visible)
            compare(findChild(view, "stakeField").value, "3.2 LGO staked; 2 headers waiting out their challenge window, 3 final")
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            top.confirmClick(view, "pushButton")
            tryVerify(() => findChild(view, "pushDone").visible, 2000)
            compare(findChild(view, "pushDone").text, "Included in LEZ: 5 headers, heights 3,412,087\u20133,412,091; final in about 1 h.")
            compare(calls.filter(c => c[0] === "monero_attestation_module.stake").length, 0)
            // Automatic pushing: autoRelay on, the other settings kept.
            calls.length = 0
            findChild(view, "autoRelaySwitch").toggle()
            findChild(view, "autoRelaySwitch").toggled()
            findChild(view, "pushCard").autoDialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.configure"), 2000)
            const cfg = JSON.parse(calls.find(c => c[0] === "monero_attestation_module.configure")[1][0])
            compare(cfg.autoRelay, true)
            compare(cfg.autoWatch, true)
            compare(cfg.attestation, view.client.attestationConfig.attestation)
        }

        // Automatic pushing can be switched on while a push runs (it takes over when the push is done); the
        // line under the switch says so.
        function test_auto_push_can_be_switched_during_a_push() {
            const view = loaded(top.loadFixture())
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            const sw = findChild(view, "autoRelaySwitch")
            verify(!findChild(view, "autoRelayNote").visible, "no push: no line")
            view.client.pushing = true
            card.askText({ stage: "pushing", count: 12, sent: 5, autoRelay: false, etaMs: null, memo: null, elapsedMs: 0, fraud: false, windowMs: 0 })
            tryVerify(() => findChild(view, "autoRelayNote").visible, 2000)
            compare(findChild(view, "autoRelayNote").text, "Switch it on and your node takes over when this push is done.")
            verify(sw.enabled, "a push running: the switch is free")
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            sw.toggle()
            sw.toggled()
            card.autoDialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.configure"), 2000)
            compare(JSON.parse(calls.find(c => c[0] === "monero_attestation_module.configure")[1][0]).autoRelay, true)
            view.client.pushing = false
            verify(!findChild(view, "autoRelayNote").visible)
        }

        // A stake that is not read (a read behind the push's transactions timed out) does not grey the switch
        // while a push runs; it does when nothing runs.
        function test_auto_push_is_not_greyed_by_an_unread_stake_during_a_push() {
            const view = loaded(fraudFixture())
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090" && view.client.standing !== null, 2000)
            const sw = findChild(view, "autoRelaySwitch")
            verify(!sw.enabled, "not staked, nothing running: greyed out")
            compare(card.autoBlocked, card.ready.text)
            view.client.pushing = true
            compare(card.autoBlocked, "")
            tryVerify(() => sw.enabled, 2000)
            view.client.pushing = false
        }

        // The switch is on already: the line says what happens, and that turning it off stops nothing.
        function test_auto_push_on_during_a_push_takes_over_after_it() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.get_config.autoRelay = true
            const view = loaded(f)
            view.show("headers")
            const card = findChild(view, "pushCard")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            view.client.pushing = true
            card.askText({ stage: "pushing", count: 12, sent: 5, autoRelay: true, etaMs: null, memo: null, elapsedMs: 0, fraud: false, windowMs: 0 })
            tryVerify(() => findChild(view, "autoRelayNote").visible, 2000)
            compare(findChild(view, "autoRelayNote").text, "Takes over when this push is done: your node then pushes each new header itself.")
            verify(findChild(view, "autoRelaySwitch").enabled)
            verify(findChild(view, "autoRelaySwitch").checked)
            view.client.pushing = false
        }

        // A busy module (its duties worker holds what the call needs): said
        // plainly, and Push stays there to try again.
        function test_push_headers_busy() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.push_headers = { error: "busy: the duties are running" }
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushHeightField").text === "3,412,090", 2000)
            top.confirmClick(view, "pushButton")
            tryVerify(() => findChild(view, "pushError").visible, 2000)
            compare(findChild(view, "pushError").text, "Your node is busy with its duties right now; nothing was sent. Try again in a few seconds.")
            verify(findChild(view, "pushButton").possible)
        }

        // With autoRelay on, pushing by hand is not offered, and says why.
        function test_push_headers_blocked_while_automatic() {
            const f = top.loadFixture()
            f.modules.monero_attestation_module.get_config.autoRelay = true
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "pushRowReason").visible, 2000)
            compare(findChild(view, "pushRowReason").text, "Automatic pushing is on: your node pushes the headers itself. Switch it off to push by hand.")
            verify(!findChild(view, "pushButton").possible)
            verify(findChild(view, "autoRelaySwitch").checked)
        }

        // Opening a page writes no setting. With the module's watcher off, Disputes and Headers say so, and
        // the person turns it on there.
        function test_opening_a_page_configures_nothing() {
            const f = fraudFixture()
            delete f.modules.monero_attestation_module.get_config.autoWatch
            const calls = []
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1000 })
            view.client.calling.connect((m, a) => calls.push([m, a]))
            view.client.refresh()
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            for (const screen of ["overview", "markets", "market/1", "deposits", "tokens", "redeem", "operate", "curate", "stakes", "headers", "disputes", "oracle", "deploy", "settings"]) {
                view.show(screen)
                wait(50)
            }
            tryVerify(() => !view.client.loading, 5000)
            compare(calls.filter(c => /configure$/.test(c[0])).length, 0)
            view.show("headers")
            verify(findChild(view, "headersWatchOff").visible)
            view.show("disputes")
            verify(findChild(view, "disputesWatchOff").visible)
            verify(!findChild(view, "watchCard").visible)
            compare(findChild(view, "disputesWatchOffText").text, "Your node is not checking new headers for forgeries.")
            // (The demo module's settings are what the test makes them: saved, they say so.)
            view.client.fixture.modules.monero_attestation_module.get_config =
                Object.assign({}, view.client.fixture.modules.monero_attestation_module.get_config, { autoWatch: true })
            findChild(view, "disputesStartChecking").clicked()
            tryVerify(() => view.client.autoWatch, 2000)
            const sets = calls.filter(c => /configure$/.test(c[0]))
            compare(sets.length, 1)
            compare(JSON.parse(sets[0][1][0]), view.client.fixture.modules.monero_attestation_module.get_config)
            tryVerify(() => !findChild(view, "disputesWatchOff").visible && findChild(view, "watchCard").visible, 5000)
        }

        // ── Relay · Stakes ───────────────────────────────────────────────

        function stakedFixture(status, more) {
            const f = fraudFixture()
            f.modules.monero_attestation_module.relayer = Object.assign(
                { relayer: "27", staked: true, amount: "3200000000", status: status, pending: 0, claimed: 5, finalized: 5, actsFor: null }, more || {})
            return f
        }

        function stakesView(f) {
            const view = loaded(f)
            view.show("stakes")
            tryVerify(() => view.client.standing !== null && view.client.accountBalance !== null, 2000)
            return view
        }

        // Amounts are LGO, exact.
        function test_stakes_lgo() {
            compare(S.lgo("3200000000"), "3.2 LGO")
            compare(S.lgo("5200000000"), "5.2 LGO")
            compare(S.lgo("10000000000"), "10 LGO")
            compare(S.lgo("1"), "0.000000001 LGO")
            compare(S.lgo("0"), "0 LGO")
            compare(S.lgo("1234567890123"), "1,234.567890123 LGO")
        }

        // The Relay menu: Headers, Disputes, Stakes, Oracle.
        function test_stakes_is_a_relay_page() {
            const view = loaded(fraudFixture())
            mouseClick(findChild(view, "sideRole3"))
            tryVerify(() => findChild(view, "sidePage3") !== null, 2000)
            compare(view.pages.map(p => p.title.split(" · ")[0]), ["Stakes", "Headers", "Disputes", "Oracle"])
            // Not staked yet: Relay opens on Stakes.
            compare(view.page, 0)
            clickPage(view, "sidePage1")
            compare(view.page, 1)
            clickPage(view, "sidePage0")
            compare(view.page, 0)
            verify(findChild(view, "relayerCard").visible)
        }

        // Not staked: what is needed, with the balance that pays it; Stake is the one thing possible.
        function test_stakes_not_staked() {
            const view = stakesView(fraudFixture())
            compare(findChild(view, "readyPushText").text, "Stake 3.2 LGO to push headers.")
            compare(findChild(view, "readyChallengeText").text, "Ready to challenge: your account holds 20 LGO, enough for a bond of 5.2 LGO each.")
            compare(findChild(view, "heldStakeField").value, "not staked")
            compare(findChild(view, "bondBalanceField").value, "20 LGO")
            verify(findChild(view, "stakeButton").possible)
            compare(findChild(view, "stakeButton").text, "Stake 3.2 LGO")
            verify(!findChild(view, "unstakeButton").possible)
            compare(findChild(view, "unstakeButton").reason, "Nothing is staked to unstake or withdraw.")
            verify(findChild(view, "unstakeButtonReason").visible)
            verify(!findChild(view, "withdrawButtonReason").visible, "the same reason is written once")
            verify(!findChild(view, "withdrawButton").possible)
        }

        // The account is funded on chain while the page shows: its balance follows by itself, with no
        // "not read" and no empty value in between, and Stake becomes possible.
        function test_stakes_balance_follows_the_chain() {
            const f = fraudFixture()
            const account = f.modules.monero_attestation_module.get_config.account
            f.modules.lez_core.get_balance.answers[account] = "0"
            f.autoReadMs = 100
            const view = stakesView(f)
            const field = findChild(view, "bondBalanceField")
            compare(field.value, "0 LGO")
            verify(!findChild(view, "stakeButton").possible)
            const seen = []
            const note = () => seen.push([view.client.accountBalance, view.client.standing === null, field.value, view.client.balancesReading])
            view.client.accountBalanceChanged.connect(note)
            view.client.standingChanged.connect(note)
            field.valueChanged.connect(note)
            view.client.fixture.modules.lez_core.get_balance.answers[account] = "1000000000000"
            tryVerify(() => field.value === "1,000 LGO", 3000)
            tryVerify(() => findChild(view, "stakeButton").possible, 3000)
            for (const row of seen) {
                verify(row[0] !== null, "the balance was never cleared")
                verify(!row[1], "the stake was never cleared")
                verify(row[2] !== "not read", "never 'not read'")
            }
            view.destroy()
        }

        // A read that fails keeps what was read before.
        function test_stakes_failed_periodic_read_keeps_the_last_value() {
            const f = fraudFixture()
            const account = f.modules.monero_attestation_module.get_config.account
            f.autoReadMs = 100
            const view = stakesView(f)
            const field = findChild(view, "bondBalanceField")
            compare(field.value, "20 LGO")
            const reads = []
            view.client.calling.connect((m, a) => reads.push(m))
            view.client.fixture.modules.lez_core.get_balance.answers[account] = { error: "lez_core: timed out" }
            view.client.fixture.modules.monero_attestation_module.relayer = { error: "timed out" }
            const balanceReads = () => reads.filter(m => m === "lez_core.get_balance").length
            // A read already under way when the answers turned to errors may still land:
            // take the stake after one failing read, then check further ones keep it.
            tryVerify(() => balanceReads() >= 1, 3000)
            const was = view.client.standing
            verify(was !== null, "a failed read did not clear the stake")
            tryVerify(() => balanceReads() >= 4, 3000)
            compare(field.value, "20 LGO")
            compare(view.client.accountBalance, "20000000000")
            compare(view.client.standing, was)
            // And once it answers again, it is read.
            view.client.fixture.modules.lez_core.get_balance.answers[account] = "7000000000"
            tryVerify(() => field.value === "7 LGO", 3000)
            view.destroy()
        }

        // A zXMR balance the user receives shows on Use · zXMR Balances without pressing refresh.
        function test_balances_poll_reads_zxmr_and_collateral_balances() {
            const f = top.loadFixture()
            f.autoReadMs = 100
            const view = loaded(f)
            const before = view.client.tokens["1"].balance
            const next = String(Number(before) + 12345)
            view.client.fixture.calls.token["1"].balance = next
            tryVerify(() => view.client.tokens["1"].balance === next, 3000)
            const key = Object.keys(view.client.collaterals)[0]
            if (key !== undefined) {
                const [m, i] = key.split("/")
                const c = view.client.fixture.calls.collateral[m][i]
                const had = c.balance
                c.balance = String(Number(had) + 777)
                tryVerify(() => view.client.collaterals[key].balance === c.balance, 3000)
                // One that cannot be read keeps its last balance.
                view.client.fixture.calls.collateral[m][i] = undefined
                const reads = []
                view.client.calling.connect((mm, a) => reads.push(mm))
                tryVerify(() => reads.filter(mm => mm === "collateral").length >= 2, 3000)
                compare(view.client.collaterals[key].balance, c.balance)
            }
            view.destroy()
        }

        // A fixture that does not ask for it is not read by itself, so the other tests' calls stay as they are.
        function test_balances_poll_is_off_in_a_fixture_by_default() {
            const view = loaded(fraudFixture())
            const reads = []
            view.client.calling.connect((m, a) => reads.push(m))
            view.show("stakes")
            wait(400)
            // Every read of the balances starts with the stake. What follows the first load (the setup's
            // sentences, the views' queries) may still come in on a busy machine, and is not one.
            compare(reads.filter(m => m === "monero_attestation_module.relayer").length, 0)
            verify(!view.client.balancesPoll.running)
            view.destroy()
        }

        // The periodic read is one at a time, off while the wallet is locked or while the full read runs,
        // and off in a fixture that does not ask for it.
        function test_balances_poll_conditions() {
            const f = fraudFixture()
            f.autoReadMs = 600000
            const view = loaded(f)
            const reads = []
            view.client.calling.connect((m, a) => reads.push(m))
            // Only one is under way at a time.
            view.client.readBalances()
            view.client.readBalances()
            verify(view.client.balancesReading)
            tryVerify(() => !view.client.balancesReading, 3000)
            compare(reads.filter(m => m === "monero_attestation_module.relayer").length, 1)
            // The wallet is locked: nothing is read.
            view.client.setup = "wallet_closed"
            reads.length = 0
            view.client.readBalances()
            verify(!view.client.balancesReading)
            compare(reads.length, 0)
            view.client.setup = ""
            // The full read runs: nothing is read beside it.
            view.client.loading = true
            view.client.readBalances()
            verify(!view.client.balancesReading)
            compare(reads.length, 0)
            view.client.loading = false
            view.destroy()
        }

        // Switching to a page that shows a balance reads it again at once, not more than once in 5 s.
        function test_balances_read_when_a_page_is_switched_to() {
            const f = fraudFixture()
            const account = f.modules.monero_attestation_module.get_config.account
            f.autoReadMs = 600000
            const view = loaded(f)
            view.show("stakes")
            tryVerify(() => view.client.accountBalance === "20000000000", 3000)
            tryVerify(() => !view.client.balancesReading, 3000)
            view.client.fixture.modules.lez_core.get_balance.answers[account] = "9000000000"
            view.show("markets")
            wait(200)
            compare(view.client.accountBalance, "20000000000", "a second switch within 5 s reads nothing")
            view.client.balancesStartedAt = 0
            view.show("stakes")
            tryVerify(() => view.client.accountBalance === "9000000000", 3000)
            view.destroy()
        }

        // Stake asks first, and then sends one `stake`.
        function test_stakes_stake() {
            const view = stakesView(fraudFixture())
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            findChild(view, "stakeButton").button.clicked()
            const dialog = findChild(view, "relayView").stakesPage.stakeDialog
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("3.2 LGO") >= 0, dialog.message)
            compare(calls.filter(c => c[0] === "monero_attestation_module.stake").length, 0, "nothing is sent before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.stake"), 2000)
            tryVerify(() => findChild(view, "stakeDone").visible, 2000)
            compare(findChild(view, "stakeDone").text, "Staked 3.2 LGO: your account can push headers.")
            tryVerify(() => !dialog.visible, 2000)
        }

        // A balance below the stake greys Stake out, with the reason.
        function test_stakes_short_balance() {
            const f = fraudFixture()
            f.modules.lez_core.get_balance.answers[f.modules.monero_attestation_module.get_config.account] = "1000000000"
            const view = stakesView(f)
            verify(!findChild(view, "stakeButton").possible)
            compare(findChild(view, "stakeButton").reason, "Your account holds 1 LGO, short of the 3.2 LGO stake: fund it first.")
            compare(findChild(view, "stakeButtonReason").text, findChild(view, "stakeButton").reason)
            verify(findChild(view, "stakeButtonReason").visible)
            compare(findChild(view, "readyChallengeText").text, "Hold 5.2 LGO to challenge: that is the bond each challenge posts, and your account holds 1 LGO.")
            compare(findChild(view, "bondCoverField").value, "no challenge: the balance does not cover one bond and its fee")
        }

        // Staked, with claims in their window: all of it is locked; Unstake starts leaving, after a warning.
        function test_stakes_active_locked() {
            const view = stakesView(stakedFixture("active", { pending: 2, claimed: 7, finalized: 3 }))
            compare(findChild(view, "readyPushText").text, "Ready to push headers: 3.2 LGO staked.")
            compare(findChild(view, "heldStakeField").value, "3.2 LGO, staked")
            compare(findChild(view, "freeStakeField").value, "nothing yet")
            verify(findChild(view, "stakeWhy").text.indexOf("stands behind 2 headers still in their challenge window") >= 0)
            compare(findChild(view, "claimsField").value, "2 in their challenge window, 7 pushed, 3 final")
            verify(!findChild(view, "stakeButton").possible)
            compare(findChild(view, "stakeButton").reason, "Already staked.")
            verify(findChild(view, "unstakeButton").possible)
            verify(!findChild(view, "withdrawButton").possible)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            findChild(view, "unstakeButton").button.clicked()
            const dialog = findChild(view, "relayView").stakesPage.unstakeDialog
            tryVerify(() => dialog.opened, 2000)
            verify(dialog.message.indexOf("2 now") >= 0, dialog.message)
            compare(calls.filter(c => c[0] === "monero_attestation_module.unstake").length, 0)
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.unstake"), 2000)
            tryVerify(() => findChild(view, "stakeDone").visible, 2000)
            verify(findChild(view, "stakeDone").text.indexOf("Leaving: no new headers.") === 0)
        }

        // Automatic pushing keeps claiming: Unstake waits until it is off.
        function test_stakes_unstake_while_automatic() {
            const f = stakedFixture("active")
            f.modules.monero_attestation_module.get_config.autoRelay = true
            const view = stakesView(f)
            verify(!findChild(view, "unstakeButton").possible)
            verify(findChild(view, "unstakeButton").reason.indexOf("Automatic pushing is on") === 0)
        }

        // Leaving: the wait left, then free once it has run and no claim is pending.
        function test_stakes_leaving() {
            // `since` is the attestation's clock (ms here): 23 h ago of the 24 h wait.
            const now = 1797069600000
            const view = stakesView(stakedFixture("leaving", { since: now - 23 * 3600 * 1000, pending: 0 }))
            compare(findChild(view, "readyPushText").text, "Your stake is leaving: withdraw it, then stake 3.2 LGO again to push headers.")
            compare(findChild(view, "waitField").value, "1 h left (of 24 h)")
            compare(findChild(view, "freeStakeField").value, "nothing yet")
            verify(!findChild(view, "withdrawButton").possible)
            compare(findChild(view, "withdrawButton").reason, "Leaving: it can be withdrawn in 1 h.")
            verify(!findChild(view, "unstakeButton").possible)
            verify(!findChild(view, "stakeButton").possible)
        }

        function test_stakes_leaving_pending() {
            const now = 1797069600000
            const view = stakesView(stakedFixture("leaving", { since: now - 30 * 3600 * 1000, pending: 1 }))
            compare(findChild(view, "waitField").value, "over: it can be withdrawn once none of its headers is in its window")
            compare(findChild(view, "withdrawButton").reason, "1 header is still in its challenge window: withdraw once it is final.")
            verify(!findChild(view, "withdrawButton").possible)
        }

        function test_stakes_withdraw() {
            const now = 1797069600000
            const view = stakesView(stakedFixture("leaving", { since: now - 30 * 3600 * 1000, pending: 0 }))
            compare(findChild(view, "freeStakeField").value, "3.2 LGO")
            const w = findChild(view, "withdrawButton")
            verify(w.possible)
            compare(w.text, "Withdraw 3.2 LGO")
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            w.button.clicked()
            findChild(view, "relayView").stakesPage.withdrawDialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.withdraw"), 2000)
            tryVerify(() => findChild(view, "stakeDone").visible, 2000)
            compare(findChild(view, "stakeDone").text, "Withdrew 3.2 LGO to your account.")
        }

        function test_stakes_slashed() {
            const view = stakesView(stakedFixture("slashed"))
            compare(findChild(view, "readyPushText").text, "Your stake was lost, so this account can no longer push headers.")
            verify(!findChild(view, "stakeButton").possible)
            verify(!findChild(view, "unstakeButton").possible)
            verify(!findChild(view, "withdrawButton").possible)
        }

        // A challenger's bond is posted per challenge: no deposit. What is locked is what open disputes hold.
        function test_stakes_bonds() {
            const view = stakesView(fraudFixture())
            compare(findChild(view, "bondPerChallengeField").value, "5.2 LGO")
            compare(findChild(view, "bondBalanceField").value, "20 LGO")
            compare(findChild(view, "bondCoverField").value, "3 challenges at a time")
            compare(findChild(view, "bondLockedField").value, "5.2 LGO, in 1 dispute")
        }

        // No relayer account selected: everything is greyed out, and says where to select it.
        function test_stakes_no_account() {
            const f = fraudFixture()
            f.modules.monero_attestation_module.get_config.account = ""
            const view = loaded(f)
            view.show("stakes")
            compare(findChild(view, "readyPushText").text, "No account is chosen for the relayer: select one at the top of this page.")
            const bar = barOf(view, "relayer")
            verify(bar)
            compare(bar.account, "")
            compare(findChild(bar, "selectAccount").text, "Select account")
            verify(!findChild(view, "stakeButton").possible)
            // All three buttons wait for the same: said once, above them.
            verify(findChild(view, "stakeButtonReason").visible === false)
        }

        // An Unchecked attestation has nothing to stake.
        function test_stakes_unchecked() {
            const view = loaded(top.loadFixture())
            view.show("stakes")
            verify(findChild(view, "stakesState").visible)
            verify(!findChild(view, "relayerCard").visible)
        }

        // Challenge: without the bond in the account it is greyed out, with the reason and a link to Stakes.
        function test_challenge_needs_bond() {
            const f = fraudFixture()
            f.modules.lez_core.get_balance.answers[f.modules.monero_attestation_module.get_config.account] = "1000000000"
            const view = loaded(f)
            view.show("disputes")
            tryVerify(() => findChild(view, "challengeButton0").visible, 2000)
            verify(!findChild(view, "challengeButton0").enabled)
            compare(findChild(view, "challengeBlocked0").text, "Hold 5.2 LGO to challenge: that is the bond each challenge posts, and your account holds 1 LGO.")
            verify(findChild(view, "goToStakesLink0").visible)
            findChild(view, "goToStakesLink0").activated("")
            compare(findChild(view, "relayView").section, 0)
        }

        // What stops every send of the relayer's greys out each of Relay's actions, with the one reason.
        function test_what_stops_the_relayer_is_said_at_every_action_data() {
            const cannot = "Your LEZ wallet can't sign as this account. Select another (top of this page)."
            return [
                { tag: "the program failed its check", failed: true, why: "The attestation program failed its check, so nothing is sent to it. Choose another in Settings." },
                { tag: "cannot sign", able: { reason: cannot, short: {} }, why: cannot },
                { tag: "no account", none: true, why: "Select the relayer's account first: at the top of this page." }
            ]
        }
        function test_what_stops_the_relayer_is_said_at_every_action(d) {
            const f = stakedFixture("active", { pending: 2 })
            const att = f.modules.monero_attestation_module
            f.calls.finalize_ready = { pending: 2, ready: 2, transactions: 1, spend: [{ spend: "finalize_batch", count: 1 }], button: "Finalize 2 ready headers", reason: "", nextAt: null }
            if (d.failed) att.attestation.programCheck.ok = false
            if (d.able) f.calls.able_roles = { relayer: Object.assign({ account: att.get_config.account }, d.able) }
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => findChild(view, "finalizeButton").visible, 2000)
            if (d.able) tryVerify(() => view.client.able.relayer !== undefined, 2000)
            if (d.none) view.client.attestationConfig = Object.assign({}, view.client.attestationConfig, { account: "" })
            compare(findChild(view, "pushRowReason").text, d.why)
            verify(!findChild(view, "pushRowReasonLink").visible)
            verify(!findChild(view, "pushButton").possible && !findChild(view, "pushButtonReason").visible)
            verify(!findChild(view, "autoRelaySwitch").enabled && !findChild(view, "autoBlocked").visible)
            compare(findChild(view, "forgeButtonReason").text, d.why)
            if (!d.none) compare(findChild(view, "finalizeButtonReason").text, d.why)
            view.show("stakes")
            compare(findChild(view, "stakeSharedReason").text, d.why)
            for (const name of ["stakeButton", "unstakeButton", "withdrawButton"]) verify(!findChild(view, name).possible, name)
            view.show("disputes")
            tryVerify(() => findChild(view, "challengeButton0") !== null, 2000)
            verify(!findChild(view, "challengeButton0").enabled)
            compare(findChild(view, "challengeBlocked0").text, d.why)
            verify(!findChild(view, "goToStakesLink0").visible)
        }

        // Turning something off is always possible, whatever stops the sends.
        function test_what_sends_on_its_own_can_always_be_turned_off() {
            const f = stakedFixture("active")
            const att = f.modules.monero_attestation_module
            att.get_config.autoRelay = true
            att.attestation.programCheck.ok = false
            const view = loaded(f)
            view.show("headers")
            const sw = findChild(view, "autoRelaySwitch")
            tryVerify(() => sw.checked && sw.enabled, 2000)
            const calls = []
            view.client.calling.connect((m, a) => calls.push([m, a]))
            sw.toggle()
            sw.toggled()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.configure"), 2000)
            compare(JSON.parse(calls.find(c => c[0] === "monero_attestation_module.configure")[1][0]).autoRelay, false)
            // A feed kept fresh, as an account the wallet can no longer sign as.
            const o = oracleView("feed")
            tryVerify(() => findChild(o, "oracleKeep1") !== null, 2000)
            o.client.able = { oracle: { account: o.client.oracleAccount, reason: "Your LEZ wallet can't sign as this account.", short: {} } }
            verify(findChild(o, "oracleKeep1").checked && findChild(o, "oracleKeep1").enabled)
            verify(!findChild(o, "oracleKeep0").enabled)
        }

        // The stake and the bond come out of the same balance as their fee.
        function test_a_stake_and_a_bond_leave_the_fee() {
            const f = fraudFixture()
            const account = f.modules.monero_attestation_module.get_config.account
            const fee = { needed: "4318704", amount: "0.0029 LGO" }
            f.calls.able_roles = { relayer: { account: account, reason: "", short: {}, fees: { stake: fee, challenge: fee } } }
            f.modules.lez_core.get_balance.answers[account] = "3200000000"
            const view = stakesView(f)
            tryCompare(findChild(view, "stakeButton"), "reason", "Your account holds 3.2 LGO, short of the 3.2 LGO stake and about 0.0029 LGO in fees: fund it first.", 2000)
            verify(!findChild(view, "stakeButton").possible)
            view.client.accountBalance = "3204318704"
            verify(findChild(view, "stakeButton").possible)
            view.client.accountBalance = "5200000000"
            compare(findChild(view, "readyChallengeText").text, "Hold 5.2 LGO and about 0.0029 LGO in fees to challenge: that is the bond each challenge posts, and your account holds 5.2 LGO.")
            compare(findChild(view, "bondCoverField").value, "no challenge: the balance does not cover one bond and its fee")
            view.client.accountBalance = "5204318704"
            compare(findChild(view, "bondCoverField").value, "1 challenge at a time")
        }

        // What only the fee stops: a stake to leave, a push, the switch.
        function test_a_fee_the_relayer_cannot_pay_is_said() {
            const f = stakedFixture("active")
            const fund = "Your account has no LGO; this needs about 0.027 LGO for fees. Fund it first."
            f.calls.able_roles = { relayer: { account: f.modules.monero_attestation_module.get_config.account, reason: "", short: { unstake: fund, claim_batch: fund }, fees: {} } }
            const view = stakesView(f)
            tryCompare(findChild(view, "unstakeButton"), "reason", fund, 2000)
            compare(findChild(view, "stakeButton").reason, "Already staked.")
            view.show("headers")
            tryVerify(() => findChild(view, "pushButtonReason").visible, 2000)
            compare(findChild(view, "pushButtonReason").text, fund)
            verify(!findChild(view, "autoRelaySwitch").enabled)
            verify(!findChild(view, "autoBlocked").visible, "said once")
        }

        // Pushing and finalizing are the same account's transactions: one waits for the other.
        function test_pushing_waits_for_finalizing_by_hand() {
            const view = loaded(stakedFixture("active"))
            view.show("headers")
            tryVerify(() => findChild(view, "pushButton").possible, 2000)
            findChild(view, "pushCard").finalizing = true
            compare(findChild(view, "pushRowReason").text, "Your headers are being finalized. Push once that is done.")
            verify(!findChild(view, "pushButton").possible)
            findChild(view, "pushCard").finalizing = false
            verify(findChild(view, "pushButton").possible)
        }

        // A feed with no price typed, kept or posted has nothing to keep fresh.
        function test_keeping_fresh_needs_a_price() {
            const view = oracleView("feed")
            const page = findChild(view, "oraclePage")
            tryVerify(() => page.feeds.length === 5, 2000)
            const st = JSON.parse(JSON.stringify(view.client.oracle))
            Object.assign(st.feeds.find(x => x.account === page.myFeeds[0].account), { price: null, timestamp: null, state: "none", configuredPrice: null })
            view.client.oracle = st
            findChild(view, "oraclePrice0").text = ""
            const sw = findChild(view, "oracleKeep0")
            verify(!sw.enabled)
            compare(findChild(view, "oracleKeepReason0").text, "Type the price to keep fresh first.")
            verify(findChild(view, "oracleKeepReason0").visible)
            findChild(view, "oraclePrice0").text = "171"
            verify(sw.enabled && !findChild(view, "oracleKeepReason0").visible)
        }

        function test_challenge_ready_hides_reason() {
            const view = loaded(fraudFixture())
            view.show("disputes")
            tryVerify(() => findChild(view, "challengeButton0").visible, 2000)
            verify(findChild(view, "challengeButton0").enabled)
            verify(!findChild(view, "challengeBlocked0").visible)
        }

        // A click on a field focuses its editor, and keys typed then land in
        // it. (The QML inspector's qml_send_keys sends to the application's
        // focus widget, which is none while Basecamp's window is inactive:
        // README, "Driving it with the QML inspector".)
        function test_fields_take_focus_and_keys() {
            const view = loaded(top.loadFixture())
            view.show("settings")
            const field = findChild(view, "programIdField")
            tryVerify(() => field.visible, 1000)
            mouseClick(field)
            verify(field.textInput.activeFocus)
            field.text = ""
            keyClick(Qt.Key_A)
            keyClick(Qt.Key_B)
            keyClick(Qt.Key_1)
            compare(field.text, "ab1")
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    // Operate: Dashboard, Activities, Parameters, Balances, and Open a vault,
    // over the fixture (its backend a fake that records each call).
    TestCase {
        name: "Operate"
        when: windowShown

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        function findAll(item, test, out) {
            if (test(item)) out.push(item)
            for (let i = 0; i < item.children.length; ++i) findAll(item.children[i], test, out)
            return out
        }

        function loaded(persona, width, screen, tweak) {
            const fx = top.loadFixture()
            if (persona) top.asAll(fx, fx.personas[persona])
            if (tweak) tweak(fx)
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width || 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show(screen || "operate")
            return view
        }

        // The calls the page makes as it shows are recorded: `calls` is filled once `show` is called.
        function loadedRecording(persona, width, screen, tweak) {
            const view = loaded(persona, width, "operate", tweak)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show(screen)
            return { view: view, calls: calls }
        }

        // The reserve account the person picked in the Monero wallet app (the backend's reservePick).
        function picked(fx, wallet) {
            const w = fx.walletApp.reserve.wallets.find(x => x.name === (wallet || "reserve-north"))
            w.address = top.freeReserve
            fx.walletApp.reservePick = { state: "ok", wallet: w.name, address: w.address, network: "regtest", error: "" }
        }

        function press(item) {
            waitForItemPolished(item.parent)
            wait(50)
            const p = item.mapToItem(top, item.width / 2, item.height / 2)
            if (p.x >= 0 && p.y >= 0 && p.x < top.width && p.y < top.height && item.visible) mouseClick(item)
            else item.clicked()
        }

        function record(view) {
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            return calls
        }

        // A change that needs a second click.
        function confirm(view, name) {
            const ask = findChild(view, name + "Ask")
            verify(ask)
            tryVerify(() => ask.enabled, 2000)
            press(ask)
            tryVerify(() => findChild(view, name + "Confirm").visible, 1000)
            press(findChild(view, name + "Confirm"))
        }

        function reason(view, name) {
            const r = findChild(view, name + "Reason")
            return r.visible ? r.text : ""
        }

        // Why Open a vault cannot go on: the reason under Review, or under Open the vault once reviewing.
        function blocker(view) {
            return findChild(view, "reviewButton").visible ? reason(view, "reviewButton") : reason(view, "sendButton")
        }

        function widths_data() {
            return [{ tag: "desktop", width: 1280 }, { tag: "phone", width: 390 }]
        }

        function test_pages() {
            const view = loaded("operate")
            compare(view.role, 1)
            compare(view.pages.map(p => p.title), ["Dashboard", "Activities", "Parameters", "Balances"])
            for (const [i, name] of ["", "activities", "parameters", "balances"].entries()) {
                view.show(name === "" ? "operate" : "operate/" + name)
                compare(view.page, i)
            }
            view.show("operate/open")
            compare(view.page, 0)
            verify(findChild(view, "marketCard").visible)
        }

        // Each vault with its state; a vault pending approval, or none.
        function test_dashboard_data() { return widths_data() }
        function test_dashboard(row) {
            const view = loaded("operate", row.width)
            verify(findChild(view, "vaultCard4"))
            compare(findChild(view, "vaultState4").text, "Active")
            verify(!findChild(view, "noVaultState").visible)
            compare(findChild(view, "vaultTerms4").children.length > 0, true)
            compare(findChild(view, "openVaultButton").visible, true)
            verify(findChild(view, "automationCard"))
        }

        function test_dashboard_without_a_vault_data() { return widths_data() }
        function test_dashboard_without_a_vault(row) {
            const view = loaded(null, row.width)
            verify(findChild(view, "noVaultState").visible)
            verify(findChild(view, "openVaultLink").visible)
            verify(!findChild(view, "openVaultButton").visible)
            press(findChild(view, "openVaultLink"))
            tryVerify(() => findChild(view, "marketCard").visible, 1000)
        }

        // Where the curator's approval of a vault stands is in words, from the module (operate_view).
        function test_dashboard_says_an_approved_vault_takes_deposits() {
            const view = loaded("operate")
            const line = findChild(view, "vaultApproval4")
            tryVerify(() => line.visible, 2000)
            compare(line.text, "Approved, taking deposits")
            // Closing at once is only for a vault that waits: greyed out, with why.
            const close = findChild(view, "withdrawAndClose4")
            verify(close.visible)
            verify(!findChild(view, "withdrawAndClose4Ask").enabled)
            verify(/^Only a vault still waiting for approval closes at once/.test(reason(view, "withdrawAndClose4")))
        }

        function test_dashboard_says_a_proposed_approval_is_due() {
            const view = loaded("proposed")
            const line = findChild(view, "vaultApproval27")
            tryVerify(() => line.visible, 2000)
            compare(line.text, "Approval proposed, due: it takes effect once it is executed")
        }

        function test_dashboard_says_a_vault_waits_for_the_curator() {
            const view = loaded("waiting")
            const line = findChild(view, "vaultApproval28")
            tryVerify(() => line.visible, 2000)
            compare(line.text, "Waiting for the curator's approval")
            // No card of markets "waiting to open": the vault is what waits.
            verify(findChild(view, "waitingCard") === null)
        }

        // "Withdraw and close": one transaction, all the collateral back, then the vault is gone from the list.
        function test_withdraw_and_close_a_waiting_vault() {
            const view = loaded("waiting")
            const calls = record(view)
            const ask = findChild(view, "withdrawAndClose28Ask")
            tryVerify(() => findChild(view, "withdrawAndClose28").visible, 2000)
            compare(ask.enabled, true)
            compare(reason(view, "withdrawAndClose28"), "")
            // Said before the second click: the amount, no delay, the reserve freed.
            press(ask)
            tryVerify(() => findChild(view, "withdrawAndClose28Confirm").visible, 1000)
            const detail = findChild(view, "withdrawAndClose28Detail").text
            verify(/all 3,000 LGO of its collateral comes back/.test(detail), detail)
            verify(/no exit delay/.test(detail), detail)
            verify(/reserve address is freed/.test(detail), detail)
            // Nothing is sent until the second click.
            verify(!calls.some(c => c.m === "submit"))
            press(findChild(view, "withdrawAndClose28Confirm"))
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.filter(c => c.m === "submit").pop().a[0]), { op: "close_vault", vault: 28 })
        }

        // Open a vault, with a market that approved the account: everything the form asks, then the order.
        function test_open_a_vault_data() { return widths_data() }
        function test_open_a_vault(row) {
            const { view, calls } = loadedRecording("approved", row.width, "operate/open", fx => picked(fx))
            const send = findChild(view, "sendButton"), review = findChild(view, "reviewButton")
            tryVerify(() => findChild(view, "marketRow6").visible, 2000)
            press(findChild(view, "marketRow6"))
            tryVerify(() => findChild(view, "marketRow6").selected, 2000)
            // One column, in the order it is done.
            const y = n => findChild(view, n).mapToItem(view, 0, 0).y
            verify(y("marketCard") < y("openTermsCard") && y("openTermsCard") < y("reserveCard"))
            // The wallets and the grant are read when the page shows.
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.listReserveWallets"), 1000)
            compare(calls.find(c => c.m === "zxmr_ui.listReserveWallets").a, ["regtest"])
            verify(calls.some(c => c.m === "wallet_automation"))
            // Nothing to lock yet.
            verify(!review.possible)
            tryVerify(() => blocker(view) === "Give the collateral to lock, in LGO.", 2000)
            // The curator's minimum for the token is shown, before anything is typed.
            tryVerify(() => findChild(view, "minimumText").text === "The curator's minimum for this token: 10.00 LGO.", 2000)
            findChild(view, "vaultAmountField").text = "100"
            tryVerify(() => review.possible, 1000)
            compare(blocker(view), "")
            tryVerify(() => /^Your vault can take up to .* XMR: the least of the market's limit per operator \(1,000\) and what your collateral covers/.test(findChild(view, "limitText").text), 2000)
            verify(!findChild(view, "limitWarning").visible)
            verify(findChild(view, "reserveMessage") !== null)
            tryVerify(() => /zXMR reserve of operator/.test(findChild(findChild(view, "reserveMessage"), "fieldValue").text), 2000)
            verify(!findChild(view, "confirmCard").visible)
            press(review.button)
            tryVerify(() => findChild(view, "confirmCard").visible, 1000)
            verify(send.visible)
            compare(calls.filter(c => c.m === "zxmr_ui.openVault").length, 0)
            press(send.button)
            const sent = calls.filter(c => c.m === "zxmr_ui.openVault")
            compare(sent.length, 1)
            compare(JSON.parse(sent[0].a[0]), { market: 6, index: 0, collateral: "100000000000", bondBps: 500, feeBps: 30,
                                                 reserve: top.freeReserve,
                                                 wallet: "reserve-north", network: "regtest" })
            // No password anywhere, and the wallet app is where it is asked.
            compare(findAll(view, i => i.echoMode === TextInput.Password || /password/i.test(String(i.placeholderText || "")), []).length, 0)
            verify(!calls.some(c => c.m === "register_vault" || c.m === "submit"))
        }

        // The minimum is red for an amount under it, and for nothing else: not once the vault is open.
        function test_the_minimum_is_red_only_under_it() {
            const red = view => Qt.colorEqual(findChild(view, "minimumText").color, Theme.palette.error)
            const under = loaded("approved", 1280, "operate/open", fx => picked(fx))
            press(findChild(under, "marketRow6"))
            findChild(under, "vaultAmountField").text = "5"
            tryVerify(() => red(under), 2000)
            // The account operates a vault in this market: the form has no more to ask.
            const open = loaded("operate", 1280, "operate/open", fx => picked(fx))
            findChild(open, "vaultAmountField").text = "5000"
            tryVerify(() => /operates vault 4 in market 1/.test(blocker(open)), 2000)
            verify(!red(open))
            // Opened: what was typed for it goes.
            open.client.backend.vaultJson = JSON.stringify({ market: 1, step: "done", state: "ok", wallet: "reserve-north", reserve: "r", error: "" })
            tryCompare(findChild(open, "vaultAmountField"), "text", "")
            verify(!red(open))
        }

        // Each reason the form is not ready, greyed out with the reason.
        function test_open_blockers_data() {
            return [
                { tag: "has a vault already", persona: "operate", market: 1, amount: "5000", text: /operates vault 4 in market 1/ },
                { tag: "below the minimum", persona: "approved", market: 6, amount: "5", text: /^Lock at least 10\.00 LGO: the curator's minimum for LGO \(native\) in market 6\.$/ },
                { tag: "below the minimum, a token", persona: "applicant", market: 1, amount: "999", text: /^Lock at least 1,000 USDL: the curator's minimum for USDL in market 1\.$/ },
                { tag: "no grant", persona: "approved", market: 6, amount: "100", text: /may not sign for reserve-north yet/,
                  tweak: fx => { fx.calls.wallet_automation.grants = [] } },
                { tag: "grant, wallet closed", persona: "approved", market: 6, amount: "100", text: /access to reserve-north is not in force/,
                  tweak: fx => { fx.calls.wallet_automation.grants[0].open = false } },
                { tag: "more than held", persona: "approved", market: 6, amount: "5000", text: /You hold 2,400 LGO; that is more/ },
                { tag: "all that is held, the fee left out", persona: "approved", market: 6, amount: "2400",
                  text: /^You hold 2,400 LGO; locking 2,400 LGO leaves too little for the fee \(about 0\.027 LGO\)\. Lock at most 2,399\.95 LGO, or add LGO to this account\.$/ },
                { tag: "bond too small", persona: "approved", market: 6, amount: "100", fee: "9", text: /The bond must cover your fee/ },
                { tag: "bond too big", persona: "approved", market: 6, amount: "100", bond: "11", text: /The bond is at most 10%/ },
                { tag: "fraction of a unit", persona: "approved", market: 6, amount: "0.0000000001", text: /Give the collateral to lock/ },
                { tag: "no account picked", persona: "approved", market: 6, amount: "100", text: /^Select the reserve account in the Monero wallet app\.$/,
                  tweak: fx => { delete fx.walletApp.reservePick } },
                { tag: "waiting for the pick", persona: "approved", market: 6, amount: "100", text: /^Waiting for you to pick the reserve account/,
                  tweak: fx => { fx.walletApp.reservePick = { state: "asking" } } },
                { tag: "account closed", persona: "approved", market: 6, amount: "100", text: /^Open reserve-north in the Monero wallet app\.$/,
                  tweak: fx => { fx.walletApp.reserve.wallets[0].open = false } },
                { tag: "another vault's reserve", persona: "approved", market: 6, amount: "100", text: /^Vault 4 already uses this reserve\. Select another account\.$/,
                  tweak: fx => { top.holdsReserveOf(fx, 4); fx.walletApp.reservePick.address = fx.walletApp.reserve.wallets[0].address } },
                { tag: "the access could not be read", persona: "approved", market: 6, amount: "100", text: /^Your node could not read the wallet's access\./,
                  tweak: fx => { fx.calls.wallet_automation = { error: "no answer" } } },
                { tag: "no automation in the wallet app", persona: "approved", market: 6, amount: "100", text: /^The Monero wallet app here can't automate a wallet\./,
                  tweak: fx => { fx.calls.wallet_automation = { available: false, grants: [], wallet: null, error: "not loaded" } } },
                { tag: "the account cannot sign", persona: "approved", market: 6, amount: "100", text: /^Your LEZ wallet can't sign as this account\./,
                  tweak: fx => cannotSign(fx, "approved") },
                { tag: "market unverified", persona: "approved", market: 6, amount: "100", text: /Market 6 is not verified/,
                  tweak: fx => { fx.calls.verification.markets.find(m => m.market === 6).ok = false } }
            ]
        }
        function test_open_blockers(row) {
            const view = loaded(row.persona, 1280, "operate/open", fx => { picked(fx); if (row.tweak) row.tweak(fx) })
            const calls = record(view)
            press(findChild(view, "marketRow" + row.market))
            tryVerify(() => findChild(view, "marketRow" + row.market).selected, 1000)
            if (row.amount) findChild(view, "vaultAmountField").text = row.amount
            if (row.fee) findChild(view, "feeField").text = row.fee
            if (row.bond) findChild(view, "bondField").text = row.bond
            tryVerify(() => row.text.test(blocker(view)), 2000)
            verify(!findChild(view, "reviewButton").possible)
            verify(!calls.some(c => c.m === "zxmr_ui.openVault"))
        }

        // The market list: chosen and hovered are told apart, and none is dimmed. Each says what it asks.
        function test_market_rows_say_their_state() {
            const view = loaded("applicant", 1280, "operate/open")
            const r1 = findChild(view, "marketRow1"), r8 = findChild(view, "marketRow8")
            tryVerify(() => r1.visible && r8.visible, 1000)
            // Each market's minimum collateral, per token, from the module; this account has no vault in either.
            tryVerify(() => r1.subtitleItem.text === "At least 1,000 USDL, or 10.00 LGO.", 2000)
            compare(r8.subtitleItem.text, "At least 1,000 USDL.")
            compare(r1.statusItem.text, "")
            // Not dimmed.
            compare(r8.opacity, 1)
            compare(r1.opacity, 1)
            // The first market is chosen: an accent border and a filled mark; the other is plain.
            verify(r1.selected && !r8.selected)
            const mark = row => findChild(row, "rowMark")
            compare(r1.frame.border.width, 2)
            verify(r8.frame.border.width < 2)
            verify(r1.frame.border.color != r8.frame.border.color)
            verify(r1.frame.color != r8.frame.color)
            verify(mark(r1).children[0].visible && !mark(r8).children[0].visible)
            verify(!r8.hintItem.visible)
            // Hovering is lighter than plain and not the chosen look.
            waitForItemPolished(r8.parent)
            wait(50)
            mouseMove(r8, 10, 10)
            mouseMove(r8, 20, 20)
            tryVerify(() => r8.hovered, 1000)
            verify(r8.frame.color != "transparent" && r8.frame.color != r1.frame.color)
            verify(r8.frame.border.width < 2)
            verify(!r8.selected)
            // Clicking chooses it: the mark and border follow.
            mouseClick(r8, 20, 20)
            tryVerify(() => r8.selected && !r1.selected, 1000)
            compare(r8.frame.border.width, 2)
            verify(mark(r8).children[0].visible && !mark(r1).children[0].visible)
        }

        // A market where the account has a vault, or is approved, says so.
        function test_market_rows_say_where_the_account_stands() {
            const view = loaded("operate", 1280, "operate/open")
            tryVerify(() => findChild(view, "marketRow1").statusItem.text === "You operate vault 4 here", 2000)
            const approved = loaded("approved", 1280, "operate/open")
            tryVerify(() => findChild(approved, "marketRow6").statusItem.text === "Approved, up to 1,000 XMR each", 2000)
        }

        // An operator registers first and is approved after: nothing on the page asks the curator.
        function test_nothing_asks_the_curator_to_approve_first() {
            const view = loaded("applicant", 1280, "operate/open")
            tryVerify(() => findChild(view, "marketRow8").visible, 1000)
            press(findChild(view, "marketRow8"))
            verify(findChild(view, "requestCard") === null)
            verify(findChild(view, "capField") === null)
            compare(findAll(view, i => /Ask the curator|Cap to ask for/.test(String(i.text || i.title || "")), []).length, 0)
            // Not being approved is no reason: with the rest in place the vault may be opened.
            const ready = loaded("applicant", 1280, "operate/open", fx => picked(fx))
            tryVerify(() => findChild(ready, "marketRow8").visible, 1000)
            press(findChild(ready, "marketRow8"))
            tryVerify(() => findChild(ready, "marketRow8").selected, 1000)
            findChild(ready, "vaultAmountField").text = "1100"
            tryVerify(() => blocker(ready) === "", 3000)
            verify(findChild(ready, "reviewButton").possible)
        }

        // The native token and a token: each is posted in its own units.
        function test_collateral_options() {
            const view = loaded("approved", 1280, "operate/open", fx => {
                // market 6 lists a second collateral, a token
                const m = fx.calls.records.market.find(r => r.id === 6)
                m.approvals = m.approvals
            })
            tryVerify(() => findChild(view, "marketRow6").visible, 1000)
            press(findChild(view, "marketRow6"))
            tryVerify(() => findChild(view, "marketRow6").selected, 1000)
            verify(findChild(view, "collateralOption0"))
            verify(/^LGO \(native\) · secure 175%, liquidation 130%$/.test(findChild(view, "collateralOption0").text))
            compare(findChild(view, "heldText").text, "You hold 2,400 LGO")
            press(findChild(view, "marketRow1"))
            tryVerify(() => findChild(view, "collateralOption1") !== null, 1000)
            verify(/^USDL · secure /.test(findChild(view, "collateralOption0").text))
            verify(/LGO \(native\)/.test(findChild(view, "collateralOption1").text))
            mouseClick(findChild(view, "collateralOption1"))
            findChild(view, "vaultAmountField").text = "1"
            tryVerify(() => /^Your vault can take up to /.test(findChild(view, "limitText").text), 1000)
        }

        // The market limits what one operator may back: collateral that covers more says so, softly, and is no refusal.
        function test_collateral_beyond_the_markets_limit_is_a_soft_warning() {
            const view = loaded("approved", 1280, "operate/open")
            tryVerify(() => findChild(view, "marketRow1").visible, 1000)
            press(findChild(view, "marketRow1"))
            tryVerify(() => findChild(view, "marketRow1").selected, 1000)
            // Before an amount: only the market's limit.
            tryVerify(() => /^This market lets one operator back at most 1,000 XMR\.$/.test(findChild(view, "limitText").text), 2000)
            verify(!findChild(view, "limitWarning").visible)
            findChild(view, "vaultAmountField").text = "100000000"
            tryVerify(() => findChild(view, "limitWarning").visible, 2000)
            verify(/^Your collateral covers .* XMR but this market lets one operator back at most 1,000 XMR\. The extra won't let you take more deposits; it only keeps you further from liquidation if the price drops\.$/.test(findChild(view, "limitWarning").text))
            verify(/^Your vault can take up to 1,000 XMR: the least of/.test(findChild(view, "limitText").text))
            // A warning, not a blocker: what stops the opening is not the limit.
            verify(!/limit/.test(blocker(view)))
        }

        // The backend's flow, state by state.
        function test_open_flow_states_data() {
            const flow = (step, state, extra) => Object.assign({ market: 6, step: step, state: state, wallet: "reserve-north", reserve: "r", error: "" }, extra || {})
            return [
                { tag: "unlocking", flow: flow("unlock", "waiting"), rows: ["wait", "todo", "todo", "todo"], notice: "" },
                { tag: "signing", flow: flow("sign", "working"), rows: ["done", "done", "now", "todo"], notice: "" },
                { tag: "sending", flow: flow("send", "working"), rows: ["done", "done", "done", "now"], notice: "" },
                { tag: "needs a grant", flow: flow("grant", "needs_grant", { error: "zxmr_module has no automation grant on reserve-north: grant it in the Monero wallet app" }),
                  rows: ["done", "failed", "todo", "todo"], notice: "Nothing was signed or sent" },
                { tag: "declined", flow: flow("unlock", "cancelled", { error: "cancelled" }), rows: ["failed", "todo", "todo", "todo"], notice: "Cancelled: nothing was signed or sent" },
                { tag: "refused", flow: flow("send", "failed", { error: "NotApproved" }), rows: ["done", "done", "done", "failed"], notice: "Not opened" },
                { tag: "not signed", flow: flow("sign", "failed", { error: "the wallet is locked" }), rows: ["done", "done", "failed", "todo"], notice: "Not opened: nothing was sent" },
                { tag: "answer lost", flow: flow("send", "failed", { error: "lez_core: no answer within 180 s (send)", unsure: true }),
                  rows: ["done", "done", "done", "failed"], notice: "The vault may not be open" },
                { tag: "no wallet", flow: flow("unlock", "needs_wallet", { error: "no regtest wallet named x" }), rows: ["failed", "todo", "todo", "todo"], notice: "Open the reserve wallet first" },
                { tag: "opened", flow: flow("done", "ok"), rows: ["done", "done", "done", "done"], notice: "Vault opened" }
            ]
        }
        function test_open_flow_states(row) {
            const view = loaded("approved", 1280, "operate/open")
            const calls = record(view)
            view.client.backend.vaultJson = JSON.stringify(row.flow)
            const steps = findChild(view, "vaultSteps")
            tryVerify(() => steps.visible, 1000)
            const rows = findAll(steps, i => i.stepState !== undefined, []).map(t => t.stepState)
            compare(rows, row.rows)
            const notice = findChild(view, "vaultNotice")
            compare(notice.visible, row.notice !== "")
            if (row.notice !== "") compare(notice.title, row.notice)
            // Not twice: the form waits while the flow runs.
            compare(findChild(view, "actionCard").visible, false)
            if (row.flow.state === "ok") {
                verify(calls.some(c => c.m === "get_config"))
                press(findChild(view, "seeVaultButton"))
                compare(calls.filter(c => c.m === "zxmr_ui.dismissVault").length, 1)
            } else if (row.flow.state !== "working" && row.flow.state !== "waiting") {
                press(findChild(view, "dismissVaultButton"))
                compare(calls.filter(c => c.m === "zxmr_ui.dismissVault").length, 1)
            }
        }

        // A transaction that was not sent: the cause and what to do; the wallet's own words are folded away.
        function test_open_refused_for_funds() {
            const view = loaded("approved", 1280, "operate/open")
            const calls = record(view)
            const text = "Account BrGB6S…3hhk holds 1,000 LGO. This transaction was not sent and cost nothing."
            const flow = refusal => JSON.stringify({ market: 6, step: "send", state: "failed", wallet: "reserve-north", reserve: "r",
                                                     error: "Not enough LGO. " + text, refusal: refusal, unsure: false })
            view.client.backend.vaultJson = flow({ kind: "funds", cause: "not enough LGO", text: text, technical: "wallet FFI error 26 (holds less)" })
            const notice = findChild(view, "vaultNotice")
            tryVerify(() => notice.visible, 1000)
            compare(notice.title, "Vault not opened: not enough LGO")
            compare(notice.message, text)
            const technical = findChild(view, "vaultTechnicalText")
            verify(!technical.visible)
            findChild(view, "vaultTechnical").expanded = true
            tryVerify(() => technical.visible, 1000)
            compare(technical.text, "wallet FFI error 26 (holds less)")
            verify(findChild(view, "addFundsButton").visible && findChild(view, "addFundsButton").enabled)
            compare(findChild(view, "dismissVaultButton").text, "Lock less")
            press(findChild(view, "dismissVaultButton"))
            compare(calls.filter(c => c.m === "zxmr_ui.dismissVault").length, 1)
            // Another refusal has no such way out.
            view.client.backend.vaultJson = flow({ kind: "", cause: "the transaction would fail", text: "Try again.", technical: "x" })
            tryVerify(() => notice.title === "Vault not opened: the transaction would fail", 1000)
            verify(!findChild(view, "addFundsButton").visible)
            compare(findChild(view, "dismissVaultButton").text, "Back to the form")
        }

        // "If the answer was lost" is said only when it may have been.
        function test_open_says_a_lost_answer_only_when_it_can_be() {
            const view = loaded("approved", 1280, "operate/open")
            const notice = findChild(view, "vaultNotice")
            const lost = (step, unsure) => {
                view.client.backend.vaultJson = JSON.stringify({ market: 6, step: step, state: "failed", wallet: "w", reserve: "r", error: "no answer " + step + unsure, refusal: null, unsure: unsure })
                tryVerify(() => notice.visible && notice.message.indexOf("no answer " + step + unsure) === 0, 1000)
                return /If the answer was lost/.test(notice.message)
            }
            verify(lost("send", true))
            verify(!lost("send", false))
            verify(!lost("sign", false))
        }

        // A vault that was opened says the state of its LEZ transaction, when the module said it.
        function test_open_flow_ok_says_the_block() {
            const view = loaded("approved", 1280, "operate/open")
            const flow = extra => JSON.stringify(Object.assign({ market: 6, step: "done", state: "ok", wallet: "reserve-north", reserve: "r", error: "" }, extra))
            view.client.backend.vaultJson = flow({ note: "Included in LEZ block 1234" })
            const notice = findChild(view, "vaultNotice")
            tryVerify(() => notice.visible, 1000)
            verify(notice.message.indexOf("Included in LEZ block 1234: it is in the list of your vaults") === 0, notice.message)
            view.client.backend.vaultJson = flow({})
            tryVerify(() => notice.message.indexOf("It is in the list of your vaults") === 0, 1000)
        }

        // While the vault is signed and sent, the backend says what the module's job is doing, as one line.
        function test_open_flow_says_what_the_job_is_doing() {
            const view = loaded("approved", 1280, "operate/open")
            const note = findChild(view, "vaultNote")
            const flow = (state, extra) => JSON.stringify(Object.assign({ market: 6, step: "send", state: state, wallet: "reserve-north", reserve: "r", error: "" }, extra))
            const text = "Registering the vault: sending the transaction and waiting for its block (6 s)"
            view.client.backend.vaultJson = flow("working", { note: text })
            tryVerify(() => note.visible, 1000)
            compare(note.text, text)
            view.client.backend.vaultJson = flow("failed", { error: "NotApproved", note: text })
            tryVerify(() => !note.visible, 1000)
        }

        // The reserve account is what the person picks in the Monero wallet app: however many wallets the app
        // lists, none is preselected, and no address is shown, before the pick.
        function test_no_reserve_account_is_preselected() {
            const { view, calls } = loadedRecording("approved", 1280, "operate/open")
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.listReserveWallets"), 1000)
            // Two wallets are listed, one of them open: the page still names none.
            compare(view.client.reserves.wallets.length, 2)
            compare(view.client.reservePick, null)
            verify(!findChild(view, "reserveFieldAddress").visible)
            verify(!findChild(view, "reserveFieldWallet").visible)
            verify(!findChild(view, "grantNote").visible)
            verify(!findChild(view, "grantWhy").visible)
            verify(findChild(view, "unlockWalletButton") !== null && !findChild(view, "unlockWalletButton").visible)
            // Nothing to choose from on the page: no radio button for a wallet.
            compare(findAll(view, i => String(i.objectName).indexOf("walletOption") === 0, []).length, 0)
            // The one action is Select; granting access waits for it, with why.
            const select = findChild(view, "selectReserveButton"), grant = findChild(view, "grantAccessButton")
            compare(select.text, "Select reserve account in Monero wallet")
            verify(select.primary && select.possible)
            verify(!grant.possible && !grant.primary)
            compare(grant.text, "Grant your node signing access")
            compare(grant.reason, "Select the reserve account first.")
            findChild(view, "vaultAmountField").text = "100"
            tryVerify(() => /^Select the reserve account in the Monero wallet app\.$/.test(blocker(view)), 1000)
            verify(!findChild(view, "reviewButton").possible)
        }

        // Select, then grant, then the form: one next action at a time.
        function test_reserve_account_pick_and_grant() {
            const { view, calls } = loadedRecording("approved", 1280, "operate/open", fx => {
                fx.calls.wallet_automation.grants = []
            })
            const select = findChild(view, "selectReserveButton"), grant = findChild(view, "grantAccessButton")
            tryVerify(() => select.possible, 1000)
            press(select)
            compare(calls.filter(c => c.m === "zxmr_ui.chooseReserve").map(c => c.a), [["regtest"]])
            // In the wallet app: asked, then picked.
            tryCompare(view.client.reservePick, "state", "asking")
            compare(findChild(view, "pickNote").text, "Waiting for you to pick an account in the Monero wallet app…")
            verify(!select.possible)
            compare(select.reason, "Waiting for the Monero wallet app.")
            view.client.backend.reservePickJson = JSON.stringify({ state: "ok", wallet: "reserve-north", network: "regtest", error: "",
                                                                    address: view.client.reserves.wallets[0].address })
            tryVerify(() => findChild(view, "reserveFieldAddress").visible, 1000)
            compare(findChild(findChild(view, "reserveFieldWallet"), "fieldValue").text, "reserve-north")
            verify(!findChild(view, "pickNote").visible)
            // Not granted: granting is the next action, and the warning comes with it, once.
            compare(select.text, "Select another account")
            verify(!select.primary && grant.primary && grant.possible)
            // Before the click it says which scope is asked for, and why it is that one.
            verify(/^Asked for: duties only\. Your node proves the address is yours/.test(findChild(view, "grantWhy").text), findChild(view, "grantWhy").text)
            verify(/registers each deposit's key image by itself while the account is open\. Your LEZ operator account pays the fees\. You pay and prove each redemption yourself\.$/.test(findChild(view, "grantWhy").text))
            tryVerify(() => /^Each key image costs about [0-9.]+ LGO in LEZ fees at the current price\.$/.test(findChild(view, "grantFee").text), 1000, findChild(view, "grantFee").text)
            compare(findChild(view, "grantNote").text, "Granting access makes this a hot wallet: keep in it only what the reserve needs (testnet only).")
            press(grant)
            // The wallet app is asked for it, with the wallet, not sent to its front page.
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").map(c => c.a), [["reserve-north"]])
            compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 0)
            verify(!grant.possible)
            compare(grant.reason, "Waiting for you in the Monero wallet app.")
            // The grant is read again by itself while the person is in the wallet app: no button to read again.
            verify(findChild(view, "refreshWalletsButton") === null)
            verify(findChild(view, "openVaultPage").refresher.running)
            const before = calls.filter(c => c.m === "wallet_automation").length
            tryVerify(() => calls.filter(c => c.m === "wallet_automation").length > before, 5000)
            // The grant is made: the page reads it, and nothing is asked any more.
            view.client.automation = { available: true, module: "zxmr_module", wallet: "reserve-north", error: null,
                grants: [{ wallet: "reserve-north", module: "zxmr_module", scope: "duties", hot: true, open: true }] }
            tryVerify(() => /^Your node may sign for this account/.test(findChild(view, "grantWhy").text), 1000)
            compare(findChild(view, "grantNote").text, "Hot wallet while access stands: keep in it only what the reserve needs (testnet only).")
            compare(grant.text, "Manage access in the Monero wallet app")
            verify(!grant.primary)
            tryVerify(() => !findChild(view, "openVaultPage").refresher.running, 1000)
        }

        // Every answer of the wallet app to "let my node use this wallet", in the backend's words: allowed (only when the
        // status shows it), declined, refused, failed (checked first), and a wallet app without the intent.
        function test_grant_answers_data() {
            const asked = { wallet: "reserve-north", module: "zxmr_module", scope: "duties", purpose: "p", error: "", checked: false, canAsk: true, fallback: false, shown: null }
            return [
                { tag: "declined", state: Object.assign({}, asked, { state: "declined", checked: true, text: "You declined. The wallet app's status shows no access for your node to reserve-north, so it cannot sign for the reserve. Ask again whenever you want it." }),
                  button: "Ask again", possible: true, check: false, bad: false },
                { tag: "refused", state: Object.assign({}, asked, { state: "refused", error: "bad_request", text: "The wallet app refused the request (bad_request). Nothing was granted." }),
                  button: "Ask again", possible: true, check: false, bad: true },
                { tag: "failed, checked", state: Object.assign({}, asked, { state: "failed", error: "failed", checked: true, text: "The request failed: it gave no reason. The wallet app's status shows no access for your node, so nothing was granted. You can ask again." }),
                  button: "Ask again", possible: true, check: true, bad: true },
                { tag: "failed, status unread", state: Object.assign({}, asked, { state: "failed", error: "failed", canAsk: false, text: "The request failed: it gave no reason. The wallet app's status could not be read, so whether access was granted is not known. Check before asking again." }),
                  button: "Ask again", possible: false, reason: "Check first whether the last request went through.", check: true, bad: true },
                { tag: "unconfirmed", state: Object.assign({}, asked, { state: "unconfirmed", checked: true, text: "The wallet app said access was allowed, but its status does not show your node's access to reserve-north, so it is not counted. Check again in a moment." }),
                  button: "Ask again", possible: true, check: true, bad: false },
                { tag: "no such intent", state: Object.assign({}, asked, { state: "failed", error: "not_declared", checked: true, fallback: true, text: "The request failed: this Monero wallet app does not offer monero.wallet.automate (it needs the zxmr-intents-automate build). Nothing was granted." }),
                  button: "Grant in the Monero wallet app", possible: true, check: true, bad: true, manual: true }
            ]
        }
        function test_grant_answers(row) {
            const { view, calls } = loadedRecording("approved", 1280, "operate/open", fx => {
                picked(fx)
                fx.calls.wallet_automation.grants = []
            })
            const grant = findChild(view, "grantAccessButton")
            tryVerify(() => grant.possible, 1000)
            view.client.backend.automateJson = JSON.stringify(row.state)
            const text = findChild(view, "grantText")
            tryVerify(() => view.client.automate !== null, 1000)
            tryVerify(() => text.visible, 1000)
            compare(text.text, row.state.text)
            compare(grant.text, row.button)
            compare(grant.possible, row.possible)
            if (row.reason) compare(grant.reason, row.reason)
            compare(findChild(view, "checkGrantButton").visible, row.check)
            // Never "granted" on a refusal or a failure the status does not back.
            verify(!/Your node may use/.test(text.text))
            verify(!/^Manage/.test(grant.text))
            if (row.check) {
                press(findChild(view, "checkGrantButton"))
                compare(calls.filter(c => c.m === "zxmr_ui.checkAutomation").map(c => c.a), [["reserve-north"]])
            }
            calls.length = 0
            if (row.possible) {
                press(grant)
                compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, row.manual ? 1 : 0)
                compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").length, row.manual ? 0 : 1)
            }
        }

        // Access that the status shows is the only access called granted; then the button manages it.
        function test_grant_shown_by_the_status_is_granted() {
            const { view, calls } = loadedRecording("approved", 1280, "operate/open", fx => {
                picked(fx)
                fx.calls.wallet_automation.grants = []
            })
            const grant = findChild(view, "grantAccessButton")
            tryVerify(() => grant.possible && grant.text === "Grant your node signing access", 1000)
            press(grant)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").length, 1)
            tryVerify(() => view.client.automate !== null && view.client.automate.state === "asking", 1000)
            compare(grant.reason, "Waiting for you in the Monero wallet app.")
            verify(!findChild(view, "checkGrantButton").visible)
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", module: "zxmr_module", scope: "duties", state: "granted", checked: true, canAsk: true,
                                                               shown: { scope: "duties", open: true }, text: "Your node may use reserve-north to do the reserve's duties (it sends no Monero), without your password. reserve-north is a hot wallet while this stands." })
            tryVerify(() => grant.text === "Manage access in the Monero wallet app", 1000)
            verify(!grant.primary)
            compare(findChild(view, "grantText").text.indexOf("Your node may use reserve-north"), 0)
            // The grant is read again by itself after an answer.
            const before = calls.filter(c => c.m === "wallet_automation").length
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "granted", checked: true, canAsk: true, text: "x" })
            tryVerify(() => calls.filter(c => c.m === "wallet_automation").length > before, 2000)
            calls.length = 0
            press(grant)
            compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 1)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").length, 0)
        }

        // A pick the page cannot use says why, and picks nothing.
        function test_reserve_account_pick_refused_or_declined_data() {
            return [
                { tag: "declined", pick: { state: "cancelled", error: "cancelled" }, text: "No account was picked." },
                { tag: "a subaddress", pick: { state: "failed", error: "That was a subaddress. The reserve is the wallet's primary address: choose it again and take the primary address (address 0)." },
                  text: "The account was not picked: That was a subaddress. The reserve is the wallet's primary address: choose it again and take the primary address (address 0)." }
            ]
        }
        function test_reserve_account_pick_refused_or_declined(row) {
            const view = loaded("approved", 1280, "operate/open", fx => { fx.walletApp.reservePick = row.pick })
            const note = findChild(view, "pickNote")
            tryVerify(() => note.visible, 1000)
            compare(note.text, row.text)
            verify(!findChild(view, "reserveFieldAddress").visible)
            verify(findChild(view, "selectReserveButton").primary)
            verify(!findChild(view, "grantAccessButton").possible)
        }

        // The picked account is closed: opening it is the next action, and granting waits.
        function test_reserve_account_closed() {
            const { view, calls } = loadedRecording("approved", 1280, "operate/open", fx => {
                picked(fx, "cold")
                // Granted, and the wallet is not open.
                Object.assign(fx.calls.wallet_automation.grants[0], { wallet: "cold", open: false })
            })
            const unlock = findChild(view, "unlockWalletButton"), grant = findChild(view, "grantAccessButton")
            tryVerify(() => unlock.visible, 1000)
            compare(unlock.text, "Open cold in the Monero wallet app")
            tryCompare(findChild(view, "grantNote"), "text", "Your node has access to this account, but the wallet is locked: unlock it in the Monero wallet app.")
            verify(unlock.primary && !grant.primary)
            // The wallet app opens the account itself when it is asked: no "open it first" before granting.
            compare(grant.reason, "")
            tryCompare(findChild(view, "grantNote"), "text", "Your node has access to this account, but the wallet is locked: unlock it in the Monero wallet app.")
        }

        function test_no_backend_blocks_the_opening() {
            const view = loaded("approved", 1280, "operate/open", fx => picked(fx))
            findChild(view, "vaultAmountField").text = "100"
            tryVerify(() => findChild(view, "reviewButton").possible, 1000)
            view.client.backendReady = false
            tryVerify(() => /cannot reach the Monero wallet app/.test(blocker(view)), 1000)
            verify(!findChild(view, "reviewButton").possible)
            verify(!findChild(view, "selectReserveButton").possible)
            verify(!findChild(view, "grantAccessButton").possible)
        }

        // Activities: what is due, with what can be done from here, then the history.
        function test_activities_key_image() {
            const { view, calls } = loadedRecording("keyimage", 1280, "operate/activities", fx => top.holdsReserveOf(fx, 9))
            tryVerify(() => findChild(view, "act_keyimage_15") !== null, 1000)
            compare(findChild(view, "nothingDue").visible, false)
            // The reserve wallet is granted and open: the node registers it, and nothing is asked of the person.
            const said = text => findAll(view, it => it.visible && it.text === text, []).length === 1
            tryVerify(() => said("Your node registers it by itself, usually within a minute. The operator account pays the LEZ fee."), 2000)
            verify(!findChild(view, "act_keyimage_15").visible)
            // It could not: why, and the person can register it from here too.
            view.client.fixture.calls.wallet_automation.keyImageErrors = [{ deposit: 15, error: "the LEZ account has no funds for the fee", failures: 2 }]
            view.client.readAutomation()
            tryVerify(() => said("Your node could not register it yet and keeps trying: the LEZ account has no funds for the fee"), 2000)
            tryVerify(() => findChild(view, "act_keyimage_15").visible && reason(view, "act_keyimage_15") === "", 2000)
            confirm(view, "act_keyimage_15")
            tryVerify(() => calls.some(c => c.m === "register_deposit_key_image"), 1000)
            compare(calls.find(c => c.m === "register_deposit_key_image").a, [15, ""])
        }

        // The node cannot even look at what is due: the person is not left waiting for it.
        function test_activities_key_image_look_failed() {
            const view = loaded("keyimage", 1280, "operate/activities",
                                fx => { top.holdsReserveOf(fx, 9); fx.calls.wallet_automation.keyImagesError = "lez_core did not answer" })
            tryVerify(() => findChild(view, "act_keyimage_15") !== null, 1000)
            tryVerify(() => findChild(view, "act_keyimage_15").visible && reason(view, "act_keyimage_15") === "", 2000)
            verify(findAll(view, it => it.visible && it.text === "Your node could not register it yet and keeps trying: lez_core did not answer", []).length > 0)
        }

        function test_activities_greyed_out_data() {
            return [
                { tag: "not granted", persona: "keyimage", name: "act_keyimage_15", text: /^Open reserve-north in the Monero wallet app and allow your node to use it/,
                  tweak: fx => { top.holdsReserveOf(fx, 9); fx.calls.wallet_automation.grants = [] } },
                { tag: "granted, closed", persona: "keyimage", name: "act_keyimage_15", text: /^Open reserve-north in the Monero wallet app\.$/,
                  tweak: fx => { top.holdsReserveOf(fx, 9); fx.calls.wallet_automation.grants[0].open = false } },
                { tag: "granted on another wallet", persona: "keyimage", name: "act_keyimage_15",
                  text: /^No open wallet holds this vault's reserve\. Restore or open it in the Monero wallet app, and allow your node to use it\.$/ },
                { tag: "the access could not be read", persona: "keyimage", name: "act_keyimage_15",
                  text: /^Your node could not read the wallet's access\. Check that the Monero wallet app is running\.$/,
                  tweak: fx => { fx.calls.wallet_automation = { error: "no answer" } } },
                { tag: "no automation in the wallet app", persona: "keyimage", name: "act_keyimage_15", text: /^The Monero wallet app here can't automate a wallet\./,
                  tweak: fx => { fx.calls.wallet_automation = { available: false, grants: [], wallet: null, error: "not loaded" } } },
                { tag: "waiting on the depositor", persona: "operate", name: "act_none_17", text: null }
            ]
        }
        function test_activities_greyed_out(row) {
            const view = loaded(row.persona, 1280, "operate/activities", row.tweak)
            const calls = record(view)
            tryVerify(() => findChild(view, row.name) !== null, 1000)
            if (row.text === null) { verify(!findChild(view, row.name).visible); return }
            const ask = findChild(view, row.name + "Ask")
            tryVerify(() => !ask.enabled && row.text.test(reason(view, row.name)), 2000)
            press(ask)
            verify(!findChild(view, row.name + "Confirm").visible)
            verify(!calls.some(c => c.m === "register_deposit_key_image"))
        }

        readonly property string payTx: "a48ad8fbf39b22f1640cf39f8d73640ccdef1ab8089770aa5969e910b8809f47"
        // The attestation has the payment `placed` blocks deep (null: not at all).
        function withEvidence(fx, placed) {
            fx.modules.monero_attestation_module.evidence = { attested: placed === null ? null : { confirmations: placed } }
        }

        // A redemption is paid from the reserve wallet: the exact amount, to its address, in the wallet app.
        function test_activities_pay_a_redemption() {
            const { view, calls } = loadedRecording("operate", 1280, "operate/activities")
            tryVerify(() => findChild(view, "act_pay_19") !== null, 1000)
            tryVerify(() => reason(view, "act_pay_19") === "", 2000)
            confirm(view, "act_pay_19")
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.payRedemption"), 1000)
            const order = JSON.parse(calls.find(c => c.m === "zxmr_ui.payRedemption").a[0])
            const r = view.client.redemptions.find(x => Number(x.id) === 19), v = view.client.vault(r.vault)
            const net = view.client.market(v.market).source.network
            compare(order.redemption, 19)
            compare(order.amount, String(r.amount))
            compare(order.address, Z.addressString(r.address, net))
            compare(order.reserve, Z.addressString(v.reserve_address, net))
            compare(order.program, view.client.config.programId)
            compare(order.network, view.client.config.network)
            verify(!findChild(view, "act_prove_19").visible)
        }

        // Paid, it is proven once the attestation has it deep enough, and never offered for payment again.
        function test_activities_prove_a_redemption_data() {
            return [ { tag: "not there yet", placed: null, text: /has 0 of the/ }, { tag: "deep enough", placed: 1000, text: null } ]
        }
        function test_activities_prove_a_redemption(row) {
            const { view, calls } = loadedRecording("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payouts = { "19": { state: "paid", txid: payTx } }
                fx.calls.wallet_automation.grants[0].open = true
                withEvidence(fx, row.placed)
            })
            tryVerify(() => findChild(view, "act_prove_19") !== null && findChild(view, "act_prove_19").visible, 2000)
            verify(!findChild(view, "act_pay_19").visible)
            verify(!findChild(view, "act_byhand_19").visible)
            if (row.text !== null) {
                tryVerify(() => row.text.test(reason(view, "act_prove_19")), 2000)
                verify(!findChild(view, "act_prove_19Ask").enabled)
                return
            }
            tryVerify(() => reason(view, "act_prove_19") === "", 2000)
            confirm(view, "act_prove_19")
            tryVerify(() => calls.some(c => c.m === "justify_spend"), 1000)
            const vault = Number(view.client.redemptions.find(x => Number(x.id) === 19).vault)
            compare(calls.find(c => c.m === "justify_spend").a, [vault, payTx, '[{"redemption":19}]', "", ""])
        }

        // The wallet app still shows an earlier payment, and refuses this one: what to do about it.
        function test_activities_the_wallet_app_is_showing_another_payment() {
            const view = loaded("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payout = { redemption: 19, step: "review", state: "failed", error: "failed", wallet: "reserve-north" }
            })
            tryVerify(() => findChild(view, "payoutFlow_19") !== null && /still shows an earlier one/.test(findChild(view, "payoutFlow_19").text), 2000)
            tryVerify(() => reason(view, "act_pay_19") === "", 2000)
        }

        // Not in a block yet: what the wallet just sent is not offered to be forgotten, what the person entered is.
        function test_activities_a_payment_not_found_data() {
            return [ { tag: "just sent", ago: 60000, wrong: false }, { tag: "sent long ago", ago: 3600000, wrong: true }, { tag: "entered", ago: -1, wrong: true } ]
        }
        function test_activities_a_payment_not_found(row) {
            const view = loaded("operate", 1280, "operate/activities", fx => {
                const now = fx.now || Date.now()
                fx.walletApp.payouts = { "19": { state: "paid", txid: payTx, at: row.ago < 0 ? 0 : now - row.ago } }
                fx.calls.wallet_automation.grants[0].open = true
                fx.modules.monero_attestation_module.evidence = { error: "transaction not found" }
            })
            tryVerify(() => findChild(view, "act_prove_19") !== null && /does not find/.test(reason(view, "act_prove_19")) , 2000)
            compare(findChild(view, "act_wrong_19").visible, row.wrong)
        }

        // Paid, but the redeemer was paid from collateral meanwhile: the spend is still proven, never paid again.
        function test_activities_a_payment_that_came_too_late() {
            const { view, calls } = loadedRecording("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payouts = { "19": { state: "paid", txid: payTx } }
                fx.calls.wallet_automation.grants[0].open = true
                fx.calls.records.redemption.find(r => Number(r.id) === 19).status = "Defaulted"
                withEvidence(fx, 1000)
            })
            tryVerify(() => findChild(view, "act_prove_19") !== null && reason(view, "act_prove_19") === "", 2000)
            verify(!findChild(view, "act_pay_19").visible)
            confirm(view, "act_prove_19")
            tryVerify(() => calls.some(c => c.m === "justify_spend"), 1000)
        }

        // One transaction is accounted for once: its proof names every redemption it paid.
        function test_activities_one_payment_for_two_redemptions() {
            const { view, calls } = loadedRecording("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payouts = { "19": { state: "paid", txid: payTx }, "900": { state: "paid", txid: payTx } }
                fx.calls.wallet_automation.grants[0].open = true
                const all = fx.calls.records.redemption
                all.push(Object.assign({}, all.find(r => Number(r.id) === 19), { id: 900 }))
                withEvidence(fx, 1000)
            })
            tryVerify(() => findChild(view, "act_prove_900") !== null && reason(view, "act_prove_900") === "", 2000)
            confirm(view, "act_prove_900")
            tryVerify(() => calls.some(c => c.m === "justify_spend"), 1000)
            compare(JSON.parse(calls.find(c => c.m === "justify_spend").a[2]).map(p => p.redemption).sort(), [19, 900])
        }

        // A refresh leaves what the person typed.
        function test_activities_a_refresh_keeps_the_row() {
            const view = loaded("operate", 1280, "operate/activities")
            tryVerify(() => findChild(view, "act_byhand_19") !== null, 1000)
            findChild(view, "act_byhand_19").clicked()
            findChild(view, "payoutTxid_19").text = payTx
            view.client.redemptions = view.client.redemptions.map(r => Object.assign({}, r))
            wait(50)
            compare(findChild(view, "payoutTxid_19").text, payTx)
            verify(findChild(view, "payoutTxid_19").visible)
        }

        // The wallet never said how the payment ended: it is not offered again until the person says.
        function test_activities_a_payment_that_may_have_gone_out() {
            const { view, calls } = loadedRecording("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payouts = { "19": { state: "asked", txid: "" } }
            })
            tryVerify(() => findChild(view, "payoutUnsure_19") !== null && findChild(view, "payoutUnsure_19").visible, 2000)
            verify(!findChild(view, "act_pay_19").visible)
            verify(!findChild(view, "act_prove_19").visible)
            // Found in the wallet's activity: its id is enough.
            verify(/64 hexadecimal/.test(reason(view, "act_note_19")))
            findChild(view, "payoutTxid_19").text = payTx
            tryVerify(() => reason(view, "act_note_19") === "", 1000)
            findChild(view, "act_note_19").clicked()
            compare(calls.find(c => c.m === "zxmr_ui.notePayout").a[1], payTx)
            // Or it was not sent: said twice.
            confirm(view, "act_unsent_19")
            tryVerify(() => calls.some(c => c.m === "zxmr_ui.forgetPayout"), 1000)
        }

        // A reported spend is a duty to justify while the vault can still be slashed for it: active, or liquidated at a
        // capped rate and not swept. A theft liquidation is final.
        function test_activities_a_report_is_a_duty_while_the_vault_can_be_slashed() {
            const reported = liquidated => loaded("operate", 1280, "operate/activities", fx => {
                const v = fx.calls.records.vault.find(r => r.id === 4)
                v.open_challenges = 1
                if (liquidated)
                    v.status = { Liquidated: Object.assign({ at: 1, collateral: "1", obligations: "1", stake_drawn: "0", stake_left: "0",
                                                             reporter: null, swept: false, stake_pending: false }, liquidated) }
            })
            const open = reported(null)
            tryVerify(() => findChild(open, "act_justify_0") !== null, 2000)
            for (const reason of ["Undercollateralized", "Expired", "Settled"]) {
                const capped = reported({ reason: reason, cap_per_xmr: "500000000" })
                tryVerify(() => findChild(capped, "act_justify_0") !== null, 2000, reason)
            }
            for (const over of [{ reason: "Theft", cap_per_xmr: null }, { reason: "Settled", cap_per_xmr: "500000000", swept: true }]) {
                const view = reported(over)
                wait(300)
                verify(findChild(view, "act_justify_0") === null, over.reason)
            }
        }

        function test_activities_history() {
            const view = loaded("minted", 1280, "operate/activities")
            const card = findChild(view, "historyCard")
            const rows = findAll(card, i => i.text !== undefined && /^(Deposit|Redemption|Handover|Liquidation) #\d+ · /.test(String(i.text)), []).map(t => t.text)
            compare(rows.length, 2)
            // The fee is paid from the bond, so it is in the vault's collateral.
            compare(rows[0], "Deposit #14 · Minted 4.75 XMR; fee 1.57 USDL")
            verify(/^Redemption #16 · Paid/.test(rows[1]))
            // Another vault's: nothing yet.
            const idle = loaded("operate", 1280, "operate/activities")
            compare(findAll(findChild(idle, "historyCard"), i => i.text !== undefined && /^(Deposit|Redemption|Handover|Liquidation) #\d+ · /.test(String(i.text)), []).length, 0)
        }

        readonly property string noSign: "Your LEZ wallet can't sign as this account. Select another (top of this page)."
        function cannotSign(fx, persona) { fx.calls.able_roles = { operator: { account: fx.personas[persona], reason: noSign, short: {} } } }

        // What the app knows would fail is greyed out, with why, before it is pressed.
        function test_greyed_before_it_can_fail_data() {
            const balance = (all, free) => fx => { Object.assign(fx.walletApp.balance, { balanceXmr: all, unlockedXmr: free }) }
            const noAutomation = fx => { fx.calls.wallet_automation = { available: false, grants: [], wallet: null, error: "not loaded" } }
            return [
                { tag: "add: the fee comes out of it too", persona: "waiting", screen: "balances", name: "addCollateral", type: ["addField", "2400"],
                  why: "You hold 2,400 LGO; add at most 2,399.95 LGO, keeping about 0.027 LGO for the fee." },
                { tag: "add: what it says can be added", persona: "waiting", screen: "balances", name: "addCollateral", type: ["addField", "2399.95"], why: "" },
                { tag: "withdraw: the minimum stays until approved", persona: "waiting", screen: "balances", name: "withdrawCollateral", type: ["takeField", "2995"],
                  why: "Until the curator approves you, at least 10.00 LGO must stay. To take it all, use Withdraw and close on the Dashboard." },
                { tag: "withdraw: an old price", persona: "operate", screen: "balances", name: "withdrawCollateral",
                  tweak: fx => withdrawIs(fx, "operate", 4, { most: null, over: "", reason: "The price is 2 h old, and the market accepts 1 h at most. You can withdraw once a new one is posted." }),
                  why: "The price is 2 h old, and the market accepts 1 h at most. You can withdraw once a new one is posted." },
                { tag: "read the reserve: closed", persona: "operate", screen: "balances", name: "readReserveBalance",
                  tweak: fx => { fx.walletApp.reserve.wallets[0].open = false }, why: "Open reserve-north in the Monero wallet app first." },
                { tag: "pay: no wallet has the reserve", persona: "operate", screen: "activities", name: "act_pay_19",
                  tweak: fx => { fx.walletApp.reserve.wallets[0].address = "" },
                  why: "No open wallet holds this vault's reserve. Restore or open it in the Monero wallet app first." },
                { tag: "pay: too little for the fee", persona: "operate", screen: "activities", name: "act_pay_19", tweak: balance("2", "2"),
                  why: "The reserve has 2 XMR; this needs 2 XMR plus the fee." },
                { tag: "pay: still locked", persona: "operate", screen: "activities", name: "act_pay_19", tweak: balance("5", "0.5"),
                  why: "The reserve can spend 0.5 XMR now; this needs 2 XMR plus the fee. What it has just received unlocks after 10 Monero blocks (about 20 min)." },
                { tag: "pay: the proof could not be signed", persona: "operate", screen: "activities", name: "act_pay_19", tweak: fx => cannotSign(fx, "operate"), why: noSign },
                { tag: "dashboard: the wallet app cannot automate", persona: "operate", screen: "", name: "manageWalletButton", tweak: noAutomation,
                  why: "The Monero wallet app here can't automate a wallet. Check that it is running and up to date." },
                { tag: "open a vault: the wallet app cannot automate", persona: "approved", screen: "open", name: "grantAccessButton",
                  tweak: fx => { picked(fx); noAutomation(fx) }, why: "The Monero wallet app here can't automate a wallet. Check that it is running and up to date." },
                { tag: "open another vault: no signature", persona: "operate", screen: "", name: "openVaultButton", tweak: fx => cannotSign(fx, "operate"), why: noSign }
            ]
        }
        function test_greyed_before_it_can_fail(row) {
            const view = loaded(row.persona, 1280, row.screen === "" ? "operate" : "operate/" + row.screen, row.tweak)
            if (row.type) findChild(view, row.type[0]).text = row.type[1]
            tryVerify(() => findChild(view, row.name) !== null, 2000)
            const button = findChild(view, row.name)
            tryCompare(button, "why", row.why, 3000)
            compare(findChild(view, row.name + "Reason").visible, row.why !== "")
            compare((findChild(view, row.name + "Ask") || button.button).enabled, row.why === "")
        }

        // What stops every send of the operator greys out each of its buttons that sends to LEZ.
        function test_every_send_of_the_operator_waits_for_its_account_data() {
            return [ { tag: "dashboard", screen: "operate", persona: "operate", names: ["withdrawAndClose4"] },
                     { tag: "activities", screen: "operate/activities", persona: "keyimage", names: ["act_keyimage_15"] },
                     { tag: "parameters", screen: "operate/parameters", persona: "leaving",
                       names: ["saveTerms", "toggleAccepting", "leaveVault", "announceSettlement", "settleExit", "closeVault", "sweepVault"] },
                     { tag: "balances", screen: "operate/balances", persona: "operate", names: ["addCollateral", "withdrawCollateral"] } ]
        }
        function test_every_send_of_the_operator_waits_for_its_account(row) {
            const view = loaded(row.persona, 1280, row.screen, fx => cannotSign(fx, row.persona))
            for (const name of row.names) tryVerify(() => findChild(view, name) !== null && findChild(view, name).why === noSign, 2000, name)
        }

        // The LEZ wallet is locked: what the account operates is not known, so the page does not say "no vault".
        function test_a_locked_wallet_is_not_no_vault() {
            const open = loaded(null, 1280)
            compare(findChild(open, "noVaultState").title, "This account operates no vault")
            verify(findChild(open, "openVaultLink").enabled)
            const view = loaded(null, 1280, "operate", fx => { fx.calls.state = { error: "wallet_closed: LEZ gave no account at ab" } })
            const state = findChild(view, "noVaultState")
            tryCompare(state, "title", "Your LEZ wallet is locked")
            compare(state.message, "Unlock your LEZ wallet in the LEZ App first (top of this page).")
            verify(!findChild(view, "openVaultLink").enabled)
        }

        // While a change is sent, the page's others wait for it, and say so.
        function test_the_other_changes_wait_for_the_one_being_sent() {
            const view = loaded("operate", 1280, "operate/parameters", fx => { fx.calls.jobs = { submit: [{ state: "running", text: "Waiting for LEZ" }] } })
            confirm(view, "toggleAccepting")
            tryVerify(() => reason(view, "leaveVault") === "Waiting for the transaction being sent.", 1000)
            verify(!findChild(view, "leaveVaultAsk").enabled)
        }

        // The backend is gone: what was asked of the wallet is not known, so only paying is listed, and it says why it cannot be.
        function test_activities_without_the_backend() {
            const view = loaded("operate", 1280, "operate/activities", fx => {
                fx.walletApp.payouts = { "19": { state: "asked", txid: "" } }
                fx.walletApp.payout = { redemption: 19, step: "review", state: "uncertain", error: "", wallet: "reserve-north" }
            })
            tryVerify(() => findChild(view, "act_check_19") !== null && findChild(view, "act_check_19").visible && findChild(view, "act_unsent_19").visible, 2000)
            view.client.backendReady = false
            verify(!findChild(view, "act_check_19").visible && !findChild(view, "act_unsent_19").visible)
            compare(reason(view, "act_pay_19"), "The app cannot reach the Monero wallet app right now.")
        }

        // Parameters: what may change, each after a confirmation; the rest greyed out.
        function test_parameters_terms() {
            const view = loaded("operate", 1280, "operate/parameters")
            const calls = record(view)
            const fee = findChild(view, "paramFeeField"), bond = findChild(view, "paramBondField")
            tryVerify(() => fee.text === "0.3" && bond.text === "5", 1000)
            compare(reason(view, "saveTerms"), "These are the terms already.")
            fee.text = "9"
            tryVerify(() => /The bond must cover your fee/.test(reason(view, "saveTerms")), 1000)
            verify(!findChild(view, "saveTermsAsk").enabled)
            fee.text = "0.5"
            tryVerify(() => reason(view, "saveTerms") === "", 1000)
            confirm(view, "saveTerms")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.find(c => c.m === "submit").a[0]), { op: "set_deposit_terms", vault: 4, terms: { bond_bps: 500, operator_fee_bps: 50 } })
        }

        function test_parameters_accepting_and_exit() {
            const view = loaded("operate", 1280, "operate/parameters")
            const calls = record(view)
            compare(findChild(view, "toggleAcceptingAsk").text, "Close to deposits")
            confirm(view, "toggleAccepting")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "set_accepting_deposits", vault: 4, accepting: false })
            // Leaving: the notice is said before the second click.
            press(findChild(view, "leaveVaultAsk"))
            tryVerify(() => findChild(view, "leaveVaultDetail").visible, 1000)
            verify(/must owe nothing within 4 days/.test(findChild(view, "leaveVaultDetail").text))
            press(findChild(view, "leaveVaultCancel"))
            verify(!findChild(view, "leaveVaultConfirm").visible)
            confirm(view, "leaveVault")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "leave", vault: 4 })
        }

        function pending0(view) { return findChild(view, "pendingCard") }

        function test_parameters_greyed_out() {
            const view = loaded("operate", 1280, "operate/parameters")
            const calls = record(view)
            // It owes zXMR: closing waits for holders.
            verify(!findChild(view, "closeVaultAsk").enabled)
            verify(/still owes .* XMR/.test(reason(view, "closeVault")))
            press(findChild(view, "closeVaultAsk"))
            verify(!findChild(view, "closeVaultConfirm").visible)
            // Fixed at opening, or the curator's.
            verify(/only the curator changes it/.test(findChild(view, "capReason").text))
            compare(findChild(view, "reserveField").copyValue, view.client.vault(4).reserve_address)
            compare(findChild(findChild(view, "reserveField"), "fieldValue").text, Z.short(view.client.vault(4).reserve_address, 8))
            // The curator's unstake names its amount with the symbol.
            verify(findAll(pending0(view), i => /^Withdraw [0-9,]+ USDL of the curator's stake$/.test(String(i.text || "")), []).length >= 1)
            // The curator's changes waiting on the timelock, with when each takes effect.
            const pending = findChild(view, "pendingCard")
            verify(!findChild(view, "noPending").visible)
            verify(findAll(pending, i => /takes effect in/.test(String(i.text || "")), []).length >= 1)
            verify(!calls.some(c => c.m === "submit"))
        }

        function test_parameters_of_a_vault_that_left() {
            const view = loaded("operate", 1280, "operate/parameters", fx => {
                const v = fx.calls.records.vault.find(r => r.id === 4)
                v.exit = { kind: "Leaving", deadline: fx.now + 3600000, params: fx.calls.records.market[0].params }
                v.accepting_deposits = false
            })
            tryVerify(() => /already winding down/.test(reason(view, "leaveVault")), 1000)
            tryVerify(() => /cannot reopen/.test(reason(view, "toggleAccepting")), 1000)
            verify(!findChild(view, "toggleAcceptingAsk").enabled)
            verify(/frozen for it/.test(findAll(findChild(view, "pendingCard"), i => /frozen/.test(String(i.text || "")), [])[0].text))
        }

        // A vault that left: what happens next in the module's words, announce (for good) and settle with its reason.
        function test_parameters_of_a_leaving_vault_announces_and_settles() {
            const view = loaded("leaving", 1280, "operate/parameters")
            const calls = record(view)
            const line = findChild(view, "exitLine")
            tryVerify(() => line.visible, 3000)
            verify(/^Winding down \(leaving\): it must owe nothing by /.test(line.text), line.text)
            verify(findChild(view, "exitNext0").text.indexOf("Holders may keep redeeming") >= 0)
            const next = findAll(findChild(view, "exitCard"), i => /do not move or spend the reserve/.test(String(i.text || "")), [])
            compare(next.length, 1)
            // Announcing is said before the second click, and cannot be taken back.
            tryVerify(() => findChild(view, "announceSettlementAsk").enabled, 2000)
            compare(reason(view, "announceSettlement"), "")
            press(findChild(view, "announceSettlementAsk"))
            tryVerify(() => findChild(view, "announceSettlementDetail").visible, 1000)
            verify(/cannot be taken back/.test(findChild(view, "announceSettlementDetail").text))
            verify(!calls.some(c => c.m === "submit"))
            press(findChild(view, "announceSettlementConfirm"))
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "announce_settlement", vault: 12 })
            // Settling waits for the announcement, with why.
            verify(!findChild(view, "settleExitAsk").enabled)
            compare(reason(view, "settleExit"), "The operator has not announced the settlement yet.")
        }

        function test_parameters_of_a_vault_whose_settlement_is_announced() {
            // The module's answer for the announced vault: the one it gives for the leaving one, as announced two hours ago.
            const view = loaded("leaving", 1280, "operate/parameters", fx => {
                const v = fx.calls.records.vault.find(r => r.id === 12)
                v.exit.settling = fx.now - 2 * 3600000
                const key = Z.canonicalJson([{ account: fx.personas.leaving }])
                const e = fx.curateCalls.operate_view[key].vaults["12"].exit
                e.announced = v.exit.settling
                e.line = "Settlement announced 2 h ago. Anyone can settle the vault once a price observed after 2026-12-10 10:00 UTC is posted."
                e.announce.reason = "The settlement is announced: it cannot be taken back or repeated."
                e.settle.reason = ""
            })
            tryVerify(() => /^Settlement announced /.test(findChild(view, "exitLine").text), 3000)
            compare(reason(view, "announceSettlement"), "The settlement is announced: it cannot be taken back or repeated.")
            // The price delay (30 blocks, an hour) has passed: settling is open.
            tryVerify(() => findChild(view, "settleExitAsk").enabled, 2000)
            const calls = record(view)
            confirm(view, "settleExit")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "settle_exit", vault: 12, as: "operator" })
        }

        // A liquidated vault: when payouts start, and not to move the reserve until reports end (the module's answer, injected).
        function test_parameters_of_a_liquidated_vault_says_when_payouts_start() {
            const answer = {
                markets: {}, vaults: {}, register: null,
                liquidated: { "4": {
                    market: 1, reason: "Settled", at: 1, payouts: { state: "reports_open", earliest: 2, latest: 3,
                        text: "Payouts start after 2026-12-15 12:00 UTC (in 1 h 30 min). Until then anyone may still report a spend." },
                    line: "Liquidated 5 min ago: a settlement its operator announced.",
                    warning: "Do not move or spend the reserve before 2026-12-15 14:00 UTC: a spend reported until then is slashed.",
                    sweep: { text: "Finish the vault", detail: "Finishes the vault.", reason: "Not before payouts start: the reports window is still open." } } } }
            const key = Z.canonicalJson([{ account: "7651e4f57f6869dae92fde78f91136495509e5af7d8572bee19de81b2a7472ba" }])
            const view = loaded("operate", 1280, "operate/parameters", fx => {
                const v = fx.calls.records.vault.find(r => r.id === 4)
                v.status = { Liquidated: { reason: "Settled", at: 1, collateral: "1", obligations: "1", cap_per_xmr: null, stake_drawn: "0",
                                           stake_left: "0", reporter: null, swept: false, stake_pending: false } }
                fx.curateCalls.operate_view[key] = answer
            })
            const card = findChild(view, "liquidatedCard")
            tryVerify(() => card.visible, 3000)
            verify(/^Payouts start after /.test(findChild(view, "payoutsText").text))
            verify(/^Do not move or spend the reserve before /.test(findChild(view, "reserveWarning").text))
            verify(!findChild(view, "sweepVaultAsk").enabled)
            verify(/^Not before payouts start/.test(reason(view, "sweepVault")))
        }

        // Said before the person pays: paying less costs the bond's share for the missing part, to the operator.
        function test_deposit_says_before_paying_that_paying_less_costs_the_bonds_share() {
            const view = loaded(null, 1280, "deposit/17")
            const says = () => findAll(view, i => /for each part you do not pay, your bond's share for it goes to the operator/.test(String(i.text || "")), []).length > 0
            tryVerify(says, 3000)
            view.show("market/1")
            tryVerify(() => findAll(view, i => /bond's share for the missing part goes to the operator too/.test(String(i.text || "")), []).length > 0, 3000)
        }

        function test_parameters_closing_an_idle_vault() {
            const view = loaded("operate", 1280, "operate/parameters", fx => {
                const v = fx.calls.records.vault.find(r => r.id === 4)
                Object.assign(v, { issued: 0, to_be_issued: 0, unpaid: 0, to_be_redeemed: 0, to_be_received: 0, handing_over: 0 })
            })
            const calls = record(view)
            tryVerify(() => reason(view, "closeVault") === "", 1000)
            confirm(view, "closeVault")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "close_vault", vault: 4 })
        }

        // Balances: collateral to add, and to withdraw within the secure ratio; fees; the reserve.
        function test_balances_collateral() {
            const view = loaded("operate", 1280, "operate/balances")
            const calls = record(view)
            const v = view.client.vault(4), m = view.client.market(1)
            const value = n => findChild(findChild(view, n), "fieldValue").text
            compare(value("collateralNow"), view.client.collateral(m, 0, v.collateral))
            tryVerify(() => value("collateralFree") === view.client.collateral(m, 0, "17015410000"), 1000)
            // Withdraw more than the secure ratio lets go.
            const take = findChild(view, "takeField")
            take.text = "20000"
            tryVerify(() => /The secure ratio \(.*\) needs .* at most .* can leave/.test(reason(view, "withdrawCollateral")), 1000)
            verify(!findChild(view, "withdrawCollateralAsk").enabled)
            take.text = "1"
            tryVerify(() => reason(view, "withdrawCollateral") === "", 1000)
            confirm(view, "withdrawCollateral")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "withdraw_collateral", vault: 4, amount: "1000000" })
            // The answer clears the form.
            tryVerify(() => take.text === "", 1000)
            // Add: no more than the account holds (1,250 USDL).
            const add = findChild(view, "addField")
            add.text = "2000"
            tryVerify(() => /Your account holds 1,250 USDL/.test(reason(view, "addCollateral")), 1000)
            add.text = "10"
            tryVerify(() => reason(view, "addCollateral") === "", 1000)
            confirm(view, "addCollateral")
            tryVerify(() => calls.some(c => c.m === "submit"), 1000)
            compare(JSON.parse(calls.pop().a[0]), { op: "add_collateral", vault: 4, amount: "10000000" })
        }

        // What the module answers of withdrawing from vault `id` (operate.rs).
        function withdrawIs(fx, persona, id, answer) {
            fx.curateCalls.operate_view[Z.canonicalJson([{ account: fx.personas[persona] }])].vaults[id].withdraw = answer
        }

        function test_balances_spend_report_blocks_a_withdrawal() {
            const view = loaded("operate", 1280, "operate/balances", fx => {
                withdrawIs(fx, "operate", 4, { most: "0", reason: "A reported spend is open: justify it first.", over: "" })
            })
            findChild(view, "takeField").text = "1"
            tryVerify(() => /reported spend is open/.test(reason(view, "withdrawCollateral")), 1000)
            verify(!findChild(view, "withdrawCollateralAsk").enabled)
        }

        function test_balances_fees_and_reserve() {
            const view = loaded("minted", 1280, "operate/balances")
            const calls = record(view)
            const earned = findChild(findChild(view, "feesEarned"), "fieldValue").text
            verify(earned !== "" && earned.indexOf("0.00") < 0 || earned !== "")
            // One sentence for the fees, and no button that can never be pressed.
            verify(findChild(findChild(view, "vaultFeesCard"), "withdrawFees") === null)
            verify(/nothing to withdraw/.test(findChild(findChild(view, "vaultFeesCard"), "withdrawFeesReason").text))
            const rec = loadedRecording("operate", 1280, "operate/balances")
            const op = rec.view
            const opCalls = rec.calls
            compare(findChild(findChild(op, "feesEarned"), "fieldValue").text, "0.00 USDL")
            // The reserve as the wallet reports it, beside what the program registered.
            tryVerify(() => findChild(findChild(op, "reserveReported"), "fieldValue").text === "4102.5 XMR (4100 spendable) in reserve-north", 1000)
            compare(findChild(findChild(op, "reserveRegistered"), "fieldValue").text, "410.2 XMR in 3 outputs")
            tryVerify(() => opCalls.some(c => c.m === "zxmr_ui.readReserveBalance"), 1000)
            compare(opCalls.find(c => c.m === "zxmr_ui.readReserveBalance").a, ["reserve-north"])
            press(findChild(op, "readReserveBalance").button)
            compare(opCalls.filter(c => c.m === "zxmr_ui.readReserveBalance").length >= 2, true)
        }

        function test_balances_reserve_not_found() {
            const view = loaded("operate", 1280, "operate/balances", fx => { fx.walletApp.reserve.wallets[0].address = "" })
            tryVerify(() => /not known/.test(findChild(findChild(view, "reserveReported"), "fieldValue").text), 1000)
            verify(!findChild(view, "readReserveBalance").possible)
            verify(/None of the Monero wallet app's wallets/.test(reason(view, "readReserveBalance")))
        }

        // A second vault: one page shows one, the picker moves between them.
        function test_vault_picker() {
            const view = loaded("operate", 1280, "operate/parameters", fx => {
                const copy = JSON.parse(JSON.stringify(fx.calls.records.vault.find(r => r.id === 4)))
                copy.id = 30
                copy.market = 5
                copy.collateral_index = 0
                fx.calls.records.vault.push(copy)
            })
            const picker = findChild(view, "parametersPickerBox")
            tryVerify(() => picker.visible, 1000)
            compare(picker.model.length, 2)
            compare(findChild(view, "closeVaultAsk").parent.parent !== null, true)
            picker.activated(1)
            tryVerify(() => view.client.vault(30) !== null && findChild(findChild(view, "reserveField"), "fieldValue").text !== "", 1000)
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    // Paying from the Monero wallet app, choosing a payout address there,
    // and the reserve wallet's automation: the view over zxmr_ui's backend
    // (a fake that records each call; a test sets its JSON as the backend
    // would) and zxmr_module's wallet_automation.
    TestCase {
        name: "WalletApp"
        when: windowShown

        readonly property string paidTx: "4a1f0c6f6b2d8e3a9c5b7d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1a"
        readonly property string regtestSub: "8Bh2T3wQjo9NZKt2WsEQKMKgN1PJLcvPqb5a6UN7akpkXsxrF3Y34ed4ENvGDqquVxDsD9RrRRoKu1gziXCR5aHeHQFD4UT"

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        function findAll(item, test, out) {
            if (test(item)) out.push(item)
            for (let i = 0; i < item.children.length; ++i) findAll(item.children[i], test, out)
            return out
        }

        function loaded(fx, width, screen) {
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show(screen)
            return view
        }

        // A click, or the button's own signal where the page runs below the
        // test window (the screens are taller than it; Basecamp scrolls them).
        function confirmPress(view, name) {
            press(findChild(view, name + "Ask"))
            press(findChild(view, name + "Confirm"))
        }

        function press(item) {
            waitForItemPolished(item.parent)
            wait(50)
            const p = item.mapToItem(top, item.width / 2, item.height / 2)
            if (p.x >= 0 && p.y >= 0 && p.x < top.width && p.y < top.height) mouseClick(item)
            else item.clicked()
        }

        function record(view) {
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            return calls
        }

        function setPay(view, p) {
            const proof = p && ["confirm", "prove", "done"].indexOf(p.step) >= 0
            view.client.backend.payJson = p && !proof ? JSON.stringify(p) : ""
            view.client.backend.proofsJson = proof ? JSON.stringify({ [p.deposit]: p }) : ""
        }

        function flow(step, state, extra) {
            return Object.assign({ deposit: 17, step: step, state: state, wallet: "main", requestId: "s4", txid: "", error: "" }, extra || {})
        }

        function widths_data() {
            return [{ tag: "desktop", width: 1280 }, { tag: "phone", width: 390 }]
        }

        // The tracker sends the deposit, the reserve and the exact amount;
        // zXMR asks for no wallet password anywhere.
        function test_pay_from_wallet_data() { return widths_data() }
        function test_pay_from_wallet(row) {
            const view = loaded(top.loadFixture(), row.width, "deposit/17")
            const calls = record(view)
            const button = findChild(view, "payWalletButton")
            tryVerify(() => button.visible && button.possible, 2000)
            compare(button.text, "Pay from my Monero wallet")
            verify(!findChild(view, "paySteps").visible)
            confirmPress(view, "payWalletButton")
            const sent = calls.filter(c => c.m === "zxmr_ui.payDeposit")
            compare(sent.length, 1)
            compare(JSON.parse(sent[0].a[0]), { deposit: 17, reserve: view.client.vault(4).reserve_address,
                                                 amount: "2500000000000", network: "regtest", program: view.client.programId, confirmations: 30, wallet: "" })
            const secret = findAll(view, i => i.echoMode === TextInput.Password || /password/i.test(String(i.placeholderText || "")), [])
            compare(secret.length, 0)
        }

        // Each state of the flow: its steps, what it says, and what the person
        // can do next (the wallet README's rule: `failed` is no proof nothing
        // was sent, so an uncertain payment offers a check, never a payment).
        function test_pay_states_data() {
            const rows = [
                { tag: "unlock", pay: flow("unlock", "waiting"), rows: ["wait", "todo", "todo", "todo", "todo", "todo"], notice: "", next: "", payBtn: false },
                { tag: "review", pay: flow("review", "waiting"), rows: ["done", "done", "wait", "todo", "todo", "todo"], notice: "", next: "", payBtn: false },
                { tag: "cancelled", pay: flow("review", "cancelled", { error: "cancelled" }), rows: ["done", "done", "failed", "todo", "todo", "todo"],
                  notice: "Cancelled: nothing was sent", next: "", payBtn: true },
                { tag: "not paid", pay: flow("prepare", "failed", { error: "the wallet is moving to Tor: pay again in a moment" }),
                  rows: ["done", "failed", "todo", "todo", "todo", "todo"], notice: "Not paid: nothing was sent", next: "", payBtn: true },
                { tag: "needs wallet", pay: flow("unlock", "needs_wallet", { wallet: "", error: "2 regtest wallets to choose from" }),
                  rows: ["failed", "todo", "todo", "todo", "todo", "todo"], notice: "Open a wallet to pay from", next: "", payBtn: true },
                { tag: "uncertain", pay: flow("review", "uncertain", { error: "the send is committing" }), rows: ["done", "done", "failed", "todo", "todo", "todo"],
                  notice: "The payment may have gone out", next: "Check the payment again", call: "zxmr_ui.checkSend", payBtn: false },
                { tag: "key declined", pay: flow("txkey", "cancelled", { txid: paidTx, error: "cancelled" }), rows: ["done", "done", "done", "failed", "todo", "todo"],
                  notice: "Paid, not proven yet", next: "Ask my wallet for the key again", call: "zxmr_ui.askTxKey", payBtn: false },
                { tag: "proof refused", pay: flow("prove", "failed", { txid: paidTx, error: "3 confirmations, 10 needed" }),
                  rows: ["done", "done", "done", "done", "done", "failed"], notice: "Paid, not proven yet", next: "Prove again", call: "zxmr_ui.prove", payBtn: false },
                { tag: "waiting for a block", pay: flow("confirm", "working", { txid: paidTx, confirmations: -1, needed: 3 }),
                  rows: ["done", "done", "done", "done", "now", "todo"], notice: "", next: "", payBtn: false,
                  text: "Waiting for the payment to be in a Monero block." },
                { tag: "waiting for confirmations", pay: flow("confirm", "working", { txid: paidTx, confirmations: 1, needed: 3 }),
                  rows: ["done", "done", "done", "done", "now", "todo"], notice: "", next: "", payBtn: false,
                  text: "LEZ has 1 of the 3 confirmations it needs. New Monero blocks count once their challenge window has passed." },
                { tag: "proving", pay: flow("prove", "working", { txid: paidTx }), rows: ["done", "done", "done", "done", "done", "now"],
                  notice: "", next: "", payBtn: false },
                { tag: "proven", pay: flow("done", "ok", { txid: paidTx }), rows: ["done", "done", "done", "done", "done", "done"],
                  notice: "Proven", next: "", payBtn: false }
            ]
            const out = []
            for (const w of widths_data())
                for (const r of rows) out.push(Object.assign({}, r, { tag: r.tag + " · " + w.tag, width: w.width }))
            return out
        }

        function test_pay_states(row) {
            const view = loaded(top.loadFixture(), row.width, "deposit/17")
            const calls = record(view)
            setPay(view, row.pay)
            compare(Z.payRows(view.client.payFlow(17)).map(r => r.state), row.rows)
            const steps = findChild(view, "paySteps")
            tryVerify(() => steps.visible, 1000)
            const notice = findChild(view, "payNotice")
            compare(notice.visible, row.notice !== "")
            if (row.notice !== "") compare(notice.title, row.notice)
            // Proving again sends, so it asks first; checking and asking for the key do not.
            const again = row.next === "Prove again"
            const next = findChild(view, again ? "proveAgainButton" : "payNextButton")
            compare(findChild(view, "payNextButton").visible, row.next !== "" && !again)
            compare(findChild(view, "proveAgainButton").visible, again)
            if (row.next !== "") {
                compare(next.text, row.next)
                if (again) confirmPress(view, "proveAgainButton")
                else press(next)
                compare(calls.filter(c => c.m === row.call).length, 1)
            }
            if (row.payBtn !== undefined) {
                const pay = findChild(view, "payWalletButton")
                compare(pay.visible, row.payBtn)
                if (row.payBtn) compare(pay.text, "Pay again from my Monero wallet")
            }
            // A proof that landed reads the bridge again.
            if (row.pay.state === "ok") verify(calls.some(c => c.m === "get_config"))
            // While it waits, the step says how far it is, and that nothing more is asked of the person.
            compare(findChild(view, "payWaiting").visible, row.pay.step === "confirm")
            if (row.text) verify(findAll(view, it => it.visible && it.text === row.text, []).length > 0, row.text)
        }

        // A proof that landed says the state of its LEZ transaction, when the module said it.
        function test_pay_proven_says_the_block() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            setPay(view, flow("done", "ok", { txid: paidTx, note: "Included in LEZ block 1234" }))
            const notice = findChild(view, "payNotice")
            tryVerify(() => notice.visible, 1000)
            compare(notice.title, "Proven")
            compare(notice.message, "Included in LEZ block 1234: your payment is proven. The operator registers the output next.")
            setPay(view, flow("done", "ok", { txid: paidTx }))
            tryCompare(notice, "message", "Your payment is proven. The operator registers the output next.")
        }

        // While the proof is made and sent, the backend says what the module's job is doing, as one line.
        function test_pay_says_what_the_proof_is_doing() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            const note = findChild(view, "payNote")
            verify(!note.visible)
            const text = "Proving deposit 17: building the evidence and waiting for the block (8 s)"
            setPay(view, flow("prove", "working", { txid: paidTx, note: text }))
            tryVerify(() => note.visible, 1000)
            compare(note.text, text)
            // A flow that stopped says why in its notice, not with the job's last words.
            setPay(view, flow("prove", "failed", { txid: paidTx, error: "3 confirmations, 10 needed", note: text }))
            tryVerify(() => !note.visible, 1000)
        }

        // Another deposit's flow running: this one waits its turn.
        function test_one_payment_at_a_time() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            setPay(view, Object.assign(flow("review", "waiting"), { deposit: 18 }))
            const pay = findChild(view, "payWalletButton")
            tryVerify(() => pay.visible, 1000)
            verify(!pay.possible)
            compare(pay.reason, "Deposit #18 is being paid from your wallet: one payment at a time.")
            verify(!findChild(view, "paySteps").visible)
        }

        // One deposit waiting for its confirmations holds no other back: each shows its own.
        function test_a_waiting_proof_lets_another_deposit_be_paid() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            view.client.backend.proofsJson = JSON.stringify({
                18: Object.assign(flow("confirm", "working", { txid: paidTx, confirmations: 0, needed: 10 }), { deposit: 18 }) })
            const pay = findChild(view, "payWalletButton")
            tryVerify(() => pay.visible && pay.possible, 1000)
            verify(!findChild(view, "paySteps").visible)
            compare(view.client.payFlow(18).step, "confirm")
            compare(view.client.payFlow(17), null)
        }

        // A transaction that is not found does not hold the deposit: the person can give another, warned first.
        function test_another_payment_can_be_given() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            const calls = record(view)
            const forget = findChild(view, "forgetProof"), pay = findChild(view, "payWalletButton")
            setPay(view, flow("confirm", "working", { txid: paidTx, confirmations: 0, needed: 30 }))
            tryVerify(() => findChild(view, "paidTxid").visible, 1000)
            verify(!forget.visible && !pay.visible, "a payment on its way is not replaced")
            verify(!findChild(view, "payAnywhere").visible, "nor paid twice from elsewhere")
            setPay(view, flow("confirm", "working", { txid: paidTx, confirmations: -1, needed: 30, note: "monero: transaction not found" }))
            tryVerify(() => forget.visible, 1000)
            press(findChild(view, "forgetProofAsk"))
            tryVerify(() => findChild(view, "forgetProofDetail").visible, 1000)
            press(findChild(view, "forgetProofConfirm"))
            compare(calls.filter(c => c.m === "zxmr_ui.forgetProof").map(c => c.a), [[17]])
            tryVerify(() => pay.visible && pay.possible, 1000)
        }

        // Paid from another wallet: the txid and key go to the backend, which
        // waits for the confirmations as for its own payment; with the txid
        // alone, the wallet app is asked for the key.
        function test_paid_elsewhere_data() { return widths_data() }
        function test_paid_elsewhere(row) {
            const view = loaded(top.loadFixture(), row.width, "deposit/17")
            const calls = record(view)
            const txid = findChild(view, "txidField"), key = findChild(view, "txKeyField")
            const prove = findChild(view, "proveButton"), ask = findChild(view, "askKeyButton")
            tryVerify(() => txid.visible, 1000)
            txid.text = paidTx
            verify(!prove.possible)
            verify(ask.possible)
            confirmPress(view, "askKeyButton")
            const asked = calls.filter(c => c.m === "zxmr_ui.proveTxid")
            compare(asked.length, 1)
            compare(JSON.parse(asked[0].a[0]).deposit, 17)
            compare(asked[0].a[1], paidTx)
            key.text = "ab".repeat(32)
            tryVerify(() => prove.possible, 1000)
            confirmPress(view, "proveButton")
            const proved = calls.filter(c => c.m === "zxmr_ui.proveWithKey")
            compare(proved.length, 1)
            compare(JSON.parse(proved[0].a[0]), { deposit: 17, reserve: view.client.vault(4).reserve_address,
                                                   amount: "2500000000000", network: "regtest", program: view.client.programId, confirmations: 30, wallet: "" })
            compare(proved[0].a.slice(1), [paidTx, "ab".repeat(32)])
            compare(key.text, "", "the key is not kept on the page")
            setPay(view, flow("confirm", "working", { txid: paidTx, confirmations: 1, needed: 10 }))
            tryVerify(() => !prove.possible, 1000)
            compare(prove.reason, "Waiting for its confirmations.")
        }

        // Redeem: the wallet app's address fills the field when its network is
        // the bridge's; another network's, a decline or a failure leave it.
        function test_choose_address_data() {
            const rows = [
                { tag: "ok", answer: { state: "ok", address: regtestSub, wallet: "main", network: "regtest", accountIndex: 0, addressIndex: 3, label: "zXMR redemption" },
                  filled: true, error: false, note: "From main, subaddress 3 (\"zXMR redemption\")." },
                { tag: "other network", answer: { state: "ok", address: regtestSub, wallet: "main", network: "stagenet", accountIndex: 0, addressIndex: 3, label: "" },
                  filled: false, error: true, note: "That address is on stagenet; this bridge is on regtest. Choose one in a regtest wallet." },
                { tag: "declined", answer: { state: "cancelled", error: "cancelled" }, filled: false, error: false, note: "Declined in the Monero wallet app." },
                { tag: "failed", answer: { state: "failed", error: "unavailable" }, filled: false, error: true,
                  note: "The Monero wallet app did not give an address (unavailable)." }
            ]
            const out = []
            for (const w of widths_data())
                for (const r of rows) out.push(Object.assign({}, r, { tag: r.tag + " · " + w.tag, width: w.width }))
            return out
        }

        function test_choose_address(row) {
            const f = top.loadFixture()
            delete f.extras.redeemAddress
            const view = loaded(f, row.width, "redeem")
            const calls = record(view)
            const button = findChild(view, "chooseAddressButton")
            tryVerify(() => button.visible && button.possible, 1000)
            press(button)
            const asked = calls.filter(c => c.m === "zxmr_ui.chooseAddress")
            compare(asked.length, 1)
            compare(asked[0].a, ["zXMR redemption"])
            verify(!button.possible)
            view.client.backend.addressJson = JSON.stringify(row.answer)
            const note = findChild(view, "walletAddressNote")
            tryVerify(() => note.visible, 1000)
            compare(note.text, row.note)
            compare(findChild(view, "addressField").text, row.filled ? regtestSub : "")
            verify(button.possible)
            // Pasting stays possible, and an answer nobody asked for here is not used.
            findChild(view, "addressField").text = "pasted"
            view.client.backend.addressJson = JSON.stringify({ state: "ok", address: regtestSub, network: "regtest", wallet: "w" })
            compare(findChild(view, "addressField").text, "pasted")
        }

        // Use's pages are in the order of the flow, and each page's title is its tab's name.
        function test_use_pages_match_their_tabs() {
            const view = loaded(top.loadFixture(), 1280, "markets")
            compare(view.pages.map(p => p.title), ["Markets", "Mint", "zXMR Balances", "Burn & Redeem"])
            compare(view.pages.map(p => p.short || p.title), ["Markets", "Mint", "Balances", "Redeem"])
            const screens = ["markets", "deposits", "tokens", "redeem"]
            for (let i = 0; i < screens.length; ++i) {
                view.show(screens[i])
                compare(view.page, i)
                const shown = findAll(view, it => it.visible && it.title !== undefined && it.canGoBack !== undefined && it.width > 0 && String(it).indexOf("Header") < 0, [])
                compare(shown.length, 1, screens[i])
                compare(shown[0].title, view.pages[i].title)
            }
        }

        // Minting starts from the Mint page's primary button, which goes to the markets.
        function test_mint_page_has_a_mint_button() {
            const view = loaded(top.loadFixture(), 1280, "deposits")
            const button = findChild(view, "mintButton")
            verify(button)
            verify(button.visible && button.primary && button.possible)
            compare(button.text, "Mint zXMR")
            press(button)
            compare(view.page, 0)
        }

        // A market with no operator open lists its Choose operator button, greyed, with why.
        function test_closed_market_has_a_greyed_choose_operator() {
            const view = loaded(top.loadFixture(), 1280, "markets")
            const buttons = findAll(view, it => it.objectName === "chooseOperator", [])
            compare(buttons.length, 4)
            compare(buttons.filter(b => b.possible).length, 3)
            const closed = buttons.filter(b => !b.possible)
            compare(closed.length, 1)
            compare(closed[0].text, "Choose operator")
            compare(closed[0].reason, "No operator is taking deposits yet.")
            verify(!closed[0].primary)
            // Minters are not shown what only operators use.
            verify(findAll(view, it => it.text === "Relaying", []).length === 0)
        }

        // A market is its zXMR's name, its number the small print.
        function test_market_page_names_the_market_by_its_symbol() {
            const view = loaded(top.loadFixture(), 1280, "market/1")
            const titles = findAll(view, it => it.visible && it.title === "zXMR-EMB" && it.canGoBack !== undefined && String(it).indexOf("Header") < 0, [])
            compare(titles.length, 1)
            verify(titles[0].subtitle.indexOf("Market 1 · curated by") === 0, titles[0].subtitle)
            verify(findAll(view, it => it.text === "Secure ratio", []).length === 0)
            // Nothing to reserve with no amount: greyed, with why.
            const reserve = findChild(view, "reserveButton")
            view.client.fixture.extras.mintAmount = ""
            const field = findChild(view, "amountField")
            field.text = ""
            verify(!reserve.possible)
            compare(reserve.reason, "Enter an amount of XMR to mint.")
            field.text = "0.0001"
            tryCompare(reserve, "reason", "The smallest deposit is 0.001 XMR.")
            field.text = "2.5"
            tryVerify(() => reserve.possible, 1000)
            // More than the vault has free: the program would refuse it, so it is greyed with how much fits.
            field.text = "1000000"
            tryVerify(() => /^This vault/.test(reserve.reason), 1000)
            verify(/^This vault can take [0-9.,]+ XMR more at most\. Enter less, or choose another operator\.$/.test(reserve.reason), reserve.reason)
            // What it says fits, fits.
            field.text = reserve.reason.match(/take ([0-9.,]+) XMR/)[1].replace(/,/g, "")
            tryVerify(() => reserve.possible, 1000, reserve.reason)
        }

        // What the app knows would be refused is greyed out, with why and what to do beside it.
        function test_use_says_why_not_data() {
            const none = f => top.asAll(f, ""), noAccount = "Select the depositor's account first: at the top of this page."
            const answer = more => f => { none(f); f.curateCalls.use_view["[{}]"] = Object.assign({ liquidations: {}, settlements: {} }, more) }
            return [
                { tag: "mint, no account", screen: "market/1", button: "reserveButton", f: none, why: noAccount },
                { tag: "mint, the bond is more than the account holds", screen: "market/1", button: "reserveButton",
                  f: f => f.calls.collateral["1"]["0"].balance = "10000000",
                  why: "Your bond is 20.73 USDL, but this account holds 10.00 USDL. Add funds or enter less." },
                { tag: "burn, no account", screen: "redeem", button: "burnButton", f: none, why: noAccount },
                { tag: "burn, more than the account holds", screen: "redeem", button: "burnButton", f: f => f.extras.redeemAmount = "5",
                  why: "You hold 4.75 zXMR, less than that." },
                { tag: "a redemption's collateral, before its deadline", screen: "redeem", button: "takeCollateral19",
                  why: "Available after 2026-12-13 03:40 UTC (in 17 h 40 min) if the operator hasn't delivered." },
                { tag: "a deposit's collateral, before its deadline", screen: "deposit/15", button: "takeCollateralButton",
                  why: "Available after 2026-12-12 17:00 UTC (in 7 h) if the operator hasn't delivered." },
                { tag: "a liquidated vault, no account", screen: "redeem", button: "redeemLiquidated4", why: noAccount,
                  f: answer({ liquidations: { "4": { vault: 4, market: 1, line: "", redeemable: "1", payouts: { text: "" }, redeem: { text: "Redeem", reason: "" } } } }) },
                { tag: "a settlement, no account", screen: "redeem", button: "settleVault12", why: noAccount,
                  f: answer({ settlements: { "12": { vault: 12, market: 1, line: "", price: "", settle: { text: "Settle", detail: "", reason: "" } } } }) }
            ]
        }
        function test_use_says_why_not(d) {
            const f = top.loadFixture()
            if (d.f) d.f(f)
            const view = loaded(f, 1280, d.screen)
            tryVerify(() => findChild(view, d.button) !== null && findChild(view, d.button + "Ask").visible, 2000)
            tryCompare(findChild(view, d.button + "Reason"), "text", d.why, 2000)
            verify(findChild(view, d.button + "Reason").visible)
            verify(!findChild(view, d.button + "Ask").enabled)
        }

        // No account is selected: no other role's balance is shown as the depositor's.
        function test_mint_shows_no_balance_without_an_account() {
            const f = top.loadFixture()
            f.calls.get_config.accounts.user = ""
            const view = loaded(f, 1280, "market/1")
            const line = () => findAll(findChild(view, "mintCard"), it => it.visible && it.label === "Your USDL", [])[0]
            tryVerify(() => line() !== undefined, 2000)
            compare(line().value, "—, select an account")
        }

        // An answer about what was typed before does not enable the button for what is typed now.
        function test_a_changed_amount_waits_for_its_own_answer() {
            const view = loaded(top.loadFixture(), 1280, "market/1")
            const reserve = findChild(view, "reserveButton"), field = findChild(view, "amountField")
            tryVerify(() => reserve.possible, 2000)
            field.text = "0.0001"
            verify(!reserve.possible)
            tryCompare(reserve, "reason", "The smallest deposit is 0.001 XMR.")
            // The same question asked again (the records are read again) keeps its answer, and the question to the person.
            field.text = "2.5"
            tryVerify(() => reserve.possible, 1000)
            reserve.asking = true
            view.client.refresh()
            tryVerify(() => !view.client.loading, 3000)
            wait(50)
            verify(reserve.asking)
            // Liquidated since it was picked.
            view.client.vaults = view.client.vaults.filter(v => Z.num(v.id) !== 4)
            compare(reserve.why, "This operator can't take deposits now. Choose another.")
        }

        // A burn that went through is said, and the emptied form is not found wanting until it is used again.
        function test_a_burn_that_went_through_is_said() {
            const view = loaded(top.loadFixture(), 1280, "redeem")
            const burn = findChild(view, "burnButton"), notice = findChild(view, "burnedNotice"), amount = findChild(view, "burnAmount")
            tryVerify(() => burn.possible, 2000)
            verify(!notice.visible)
            top.confirmClick(view, "burnButton")
            tryVerify(() => notice.visible, 2000)
            verify(/ now owes you 1\.2 XMR\. Follow it under Your redemptions\.$/.test(notice.message), notice.message)
            compare(amount.text, "")
            verify(!findChild(view, "burnButtonReason").visible)
            verify(!findChild(view, "burnButtonAsk").enabled)
            amount.text = "0"
            verify(!notice.visible)
            compare(findChild(view, "burnButtonReason").text, "Enter an amount of zXMR-EMB to burn.")
        }

        // Mint's steps and forms say what to do in plain words.
        function test_deposit_page_in_plain_words() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            const words = findAll(view, it => it.visible && typeof it.text === "string" && it.text !== "", []).map(it => it.text).join("\n")
            verify(!/get_tx_key|zxmr_module|monero-wallet-cli|backend module/.test(words), words)
            verify(words.indexOf("2.5 XMR") >= 0)
            verify(words.indexOf("2.500000000000") < 0)
            // Without a transaction id, Prove and Ask say what is missing.
            compare(findChild(view, "proveButton").reason, "Enter the transaction id: 64 hexadecimal digits.")
            compare(findChild(view, "askKeyButton").reason, "Enter the transaction id first.")
        }

        // Past the operator's deadline, taking its collateral is said plainly.
        function test_deposit_overdue_takes_the_collateral() {
            const f = top.loadFixture()
            const view = loaded(f, 1280, "deposit/15")
            view.client.now = 5000000000000
            const card = findAll(view, it => it.objectName === "takeCollateralButton", [])
            compare(card.length, 1)
            compare(card[0].text, "Take the collateral")
            const words = findAll(view, it => it.visible && typeof it.text === "string", []).map(it => it.text).join("\n")
            verify(!/[Cc]laim/.test(words), words)
        }

        // The time left to pay counts down without a refresh, and the steps stay the same items.
        function test_deposit_counts_down() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            const left = () => findAll(view, it => it.visible && /^Waiting for your payment\. .* left\./.test(String(it.text)), [])
            compare(left().length, 1)
            const item = left()[0], before = item.text
            view.client.now += 3600000
            tryVerify(() => item.text !== before, 1000)
            compare(left()[0], item)
        }

        // As time passes the words about a liquidated vault change; the amount being typed stays.
        function test_the_clock_keeps_what_is_typed_to_redeem() {
            const f = top.loadFixture()
            const liquidation = text => ({ liquidations: { "9": { vault: 9, market: 1, line: "Vault 9 was liquidated.", redeemable: "1000000000000",
                                                                  payouts: { text: text }, redeem: { text: "Redeem", reason: "" } } } })
            f.curateCalls.use_view["[{}]"] = liquidation("Payouts start in 9 min.")
            const view = loaded(f, 1280, "redeem")
            tryVerify(() => findChild(view, "liquidatedAmount9") !== null, 2000)
            const field = findChild(view, "liquidatedAmount9")
            field.text = "0.5"
            view.client.fixture.curateCalls.use_view["[{}]"] = liquidation("Payouts start in 8 min.")
            view.client.now += 60000
            tryVerify(() => findChild(view, "liquidatedPayouts9").text === "Payouts start in 8 min.", 2000)
            compare(findChild(view, "liquidatedAmount9"), field)
            compare(field.text, "0.5")
        }

        // The tokens page keeps its ids under Technical details, and the JSON copy under More.
        function test_balances_ids_and_json_are_folded() {
            const view = loaded(top.loadFixture(), 1280, "tokens")
            const ids = findChild(view, "tokenIds")
            const more = findChild(view, "tokenMore")
            verify(!ids.expanded && !more.expanded)
            const copy = findChild(view, "copyJson")
            verify(!copy.visible)
            verify(!copy.primary)
            ids.expanded = true
            verify(findAll(view, it => it.visible && it.label === "Token id", []).length === 1)
            more.expanded = true
            verify(copy.visible)
            compare(copy.text, "Copy details as JSON")
            // "Copied" is shorter: the button keeps its width.
            const w = copy.button.width
            verify(w > 0)
            copy.clicked()
            compare(copy.text, "Copied")
            compare(copy.button.width, w)
            wait(50)
            compare(copy.button.width, w)
        }

        // Redeem: the best vault is chosen for you (it can pay, the shortest queue, the best-backed),
        // the others are one click away, and Burn asks first.
        // A holder redeeming from a liquidated vault: when payouts start, greyed with that until then.
        function test_redeem_from_a_liquidated_vault_waits_for_the_reports() {
            const f = top.loadFixture()
            const line = { vault: 4, market: 1, issued: "410200000000000",
                           line: "Vault 4 of market 1 was liquidated 5 min ago: a settlement its operator announced. It still holds 410.2 zXMR of its holders'.",
                           payouts: { state: "reports_open", text: "Payouts start after 2026-12-15 12:00 UTC (in 1 h 30 min)." },
                           redeem: { text: "Redeem from this vault", reason: "Payouts start after 2026-12-15 12:00 UTC (in 1 h 30 min).", open: false } }
            f.curateCalls.use_view[Z.canonicalJson([{}])] = { liquidations: { "4": line } }
            const view = loaded(f, 1280, "redeem")
            const text = findChild(view, "liquidatedPayouts4")
            tryVerify(() => text && text.visible, 3000)
            verify(/^Payouts start after /.test(text.text))
            findChild(view, "liquidatedAmount4").text = "1"
            tryVerify(() => /^Payouts start after /.test(String(findChild(view, "redeemLiquidated4Reason").text)), 1000)
            verify(!findChild(view, "redeemLiquidated4Ask").enabled)
            // Open: the amount is burned for the vault's collateral, after the second click.
            line.redeem = { text: "Redeem from this vault", reason: "", open: true }
            line.redeemable = "2000000000000"
            const g = top.loadFixture()
            g.curateCalls.use_view[Z.canonicalJson([{}])] = { liquidations: { "4": line } }
            const open = loaded(g, 1280, "redeem")
            const sent = []
            open.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            tryVerify(() => findChild(open, "liquidatedAmount4") !== null, 3000)
            findChild(open, "liquidatedAmount4").text = "1"
            tryVerify(() => findChild(open, "redeemLiquidated4Ask").enabled, 2000)
            // More than the vault can pay out (the rest is set aside for a handover): greyed, with how much it can.
            findChild(open, "liquidatedAmount4").text = "3"
            tryVerify(() => /^Only 2 .* can be redeemed from this vault now\.$/.test(String(findChild(open, "redeemLiquidated4Reason").text)), 1000)
            verify(!findChild(open, "redeemLiquidated4Ask").enabled)
            findChild(open, "liquidatedAmount4").text = "1"
            tryVerify(() => findChild(open, "redeemLiquidated4Ask").enabled, 2000)
            findChild(open, "redeemLiquidated4Ask").clicked()
            wait(50)
            compare(sent.length, 0)
            tryVerify(() => findChild(open, "redeemLiquidated4Confirm").visible, 1000)
            findChild(open, "redeemLiquidated4Confirm").clicked()
            tryVerify(() => sent.length === 1, 2000)
            const ix = JSON.parse(sent[0].replace(/"amount":(\d+)/, '"amount":"$1"'))
            compare(ix.op, "redeem_liquidated")
            compare(ix.vault, 4)
            compare(ix.amount, "1000000000000")
        }

        function test_redeem_defaults_to_the_best_vault() {
            const view = loaded(top.loadFixture(), 1280, "redeem")
            const chosen = findChild(view, "chosenVault")
            tryVerify(() => chosen.visible, 2000)
            const texts = findAll(chosen, it => typeof it.text === "string", []).map(it => it.text).join("\n")
            verify(texts.indexOf("basalt") >= 0, texts)
            verify(texts.indexOf("Chosen for you") >= 0, texts)
            const others = findChild(view, "otherVaults")
            verify(others.visible && !others.expanded)
            compare(others.title, "Choose another operator")
            others.expanded = true
            const radios = findAll(others, it => it.hasOwnProperty("checked") && typeof it.text === "string" && it.text !== "", [])
            compare(radios.length, 5)
            compare(radios.filter(r => r.checked).length, 1)
        }

        // Burn is greyed with its reason until it can be sent, and asks before it burns.
        function test_burn_is_greyed_with_a_reason_and_confirms() {
            const f = top.loadFixture()
            delete f.extras.redeemAmount
            const view = loaded(f, 1280, "redeem")
            const burn = findChild(view, "burnButton")
            compare(burn.reason, "Enter an amount of zXMR-EMB to burn.")
            verify(!burn.possible)
            // With an amount and an address it can be asked, still nothing sent until Confirm.
            const calls = record(view)
            findChild(view, "addressField").text = view.client.fixture.extras.redeemAddress
            const amount = findAll(view, it => it.placeholderText === "1.2", [])[0]
            amount.text = "1.2"
            tryCompare(burn, "reason", "", 1000)
            const ask = findChild(view, "burnButtonAsk")
            ask.clicked()
            wait(50)
            verify(findChild(view, "burnButtonConfirm").visible)
            compare(calls.filter(c => c.m === "submit").length, 0)
        }

        // What a burn does is read before it is confirmed: all of it, inside its card.
        function test_burn_confirmation_stays_in_its_card_data() { return [{ tag: "1600", width: 1600 }, { tag: "1280", width: 1280 }, { tag: "390", width: 390 }] }
        function test_burn_confirmation_stays_in_its_card(row) {
            const view = loaded(top.loadFixture(), row.width, "redeem")
            const card = findChild(view, "newRedemption")
            findChild(view, "burnButtonAsk").clicked()
            const detail = findChild(view, "burnButtonDetail")
            tryVerify(() => detail.visible, 1000)
            tryVerify(() => detail.lineCount > 1, 1000)
            const right = detail.mapToItem(card, detail.width, 0).x
            verify(right <= card.width, right + " of " + card.width)
            verify(detail.contentWidth <= detail.width + 1)
        }

        // Operate: the reserve wallet's grant, as wallet_automation reports
        // it, and the wallet app to grant or revoke there.
        function test_automation_data() {
            const rows = [
                { tag: "hot", a: null, hot: true, lead: "Your node registers key images with reserve-north, without your password.",
                  unavailable: false, button: "Revoke in the Monero wallet app" },
                { tag: "not granted", a: { available: true, module: "zxmr_module", grants: [], wallet: null, error: "no grant" },
                  hot: false, lead: "Not automated: duties need you.", unavailable: false, button: "Let your node use the reserve wallet" },
                { tag: "no automation", a: { available: false, module: "zxmr_module", grants: [], wallet: null, error: "phi_monero_wallet_backend: not loaded" },
                  hot: false, lead: "Not automated: duties need you.", unavailable: false, button: "Let your node use the reserve wallet", stuck: true },
                { tag: "not read", a: { error: "no answer" },
                  hot: false, lead: "Not automated: duties need you.", unavailable: true, button: "Let your node use the reserve wallet" },
                { tag: "granted, closed", a: { available: true, module: "zxmr_module", wallet: null, error: "not open",
                                               grants: [{ wallet: "reserve-north", module: "zxmr_module", scope: "duties+payouts", grantedAt: 1, expiresAt: null, hot: true, open: false }] },
                  hot: true, lead: "Your node registers key images with reserve-north, without your password.",
                  unavailable: false, button: "Revoke in the Monero wallet app" }
            ]
            const out = []
            for (const w of widths_data())
                for (const r of rows) out.push(Object.assign({}, r, { tag: r.tag + " · " + w.tag, width: w.width }))
            return out
        }

        function test_automation(row) {
            const f = top.loadFixture()
            top.asAll(f, f.personas.operate)
            if (row.a) f.calls.wallet_automation = row.a
            const view = loaded(f, row.width, "operate")
            const calls = record(view)
            tryVerify(() => findChild(view, "automationLead").visible, 1000)
            verify(findChild(view, "automationBadge") === null)
            compare(findChild(view, "automationLead").text, row.lead)
            tryVerify(() => /^Each key image costs about [0-9.]+ LGO in LEZ fees at the current price\.$/.test(findChild(view, "automationFee").text), 1000, findChild(view, "automationFee").text)
            // A hot wallet is a plain sentence, with no module name.
            if (row.hot) verify(/your operator account pays the LEZ fee\. You pay and prove redemptions in Activities\. This is a hot wallet: your node can sign with its keys/.test(findChild(view, "automationText").text))
            verify(!/zxmr_module|phi_monero_wallet_backend/.test(findChild(view, "automationText").text + findChild(view, "automationLead").text))
            compare(findChild(view, "automationUnavailable").visible, row.unavailable)
            if (row.tag.startsWith("not granted"))
                verify(/key image is due 12 h after a deposit is proven, each redemption 24 h/.test(findChild(view, "automationText").text))
            const manage = findChild(view, "manageWalletButton")
            compare(manage.text, row.button)
            compare(manage.reason, row.stuck ? "The Monero wallet app here can't automate a wallet. Check that it is running and up to date." : "")
            if (row.stuck) return
            press(manage)
            if (row.hot) {
                compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 1)
            } else {
                // Not granted: the wallet app is asked, for the wallet that holds a vault's reserve, in one review.
                const asked = calls.filter(c => c.m === "zxmr_ui.automateReserve")
                compare(asked.length, 1)
                compare(asked[0].a[1], "regtest")
                compare(asked[0].a[0].length, 95)
                compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 0)
                verify(!manage.possible, "waiting for the person in the wallet app")
                compare(manage.reason, "Waiting for you in the Monero wallet app.")
                verify(/^Asked for: duties only\./.test(findChild(view, "automationAsk").text))
            }
        }

        // The Dashboard asks the same way, and says what the wallet app answered; a wallet it cannot name goes the manual way.
        function test_dashboard_grant_answers() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.operate)
            f.calls.wallet_automation = { available: true, module: "zxmr_module", grants: [], wallet: null, error: "no grant" }
            const view = loaded(f, 1280, "operate")
            const calls = record(view)
            const manage = findChild(view, "manageWalletButton")
            tryVerify(() => findChild(view, "automationLead").visible, 1000)
            compare(manage.text, "Let your node use the reserve wallet")
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "failed", checked: false, canAsk: false, fallback: false,
                text: "The request failed: it gave no reason. The wallet app's status could not be read, so whether access was granted is not known. Check before asking again." })
            tryVerify(() => findChild(view, "automateText").visible, 1000)
            compare(manage.text, "Ask again")
            verify(!manage.possible)
            compare(manage.reason, "Check first whether the last request went through.")
            const check = findChild(view, "reserveCheckGrantButton")
            verify(check.visible)
            press(check)
            compare(calls.filter(c => c.m === "zxmr_ui.checkAutomation").map(c => c.a), [["reserve-north"]])
            // A reserve whose wallet is not known: the manual way, and why.
            view.client.backend.automateJson = JSON.stringify({ wallet: "", state: "unknown_wallet", checked: false, canAsk: true, fallback: true,
                text: "zXMR cannot tell which Monero wallet holds the reserve: open it in the Monero wallet app, or select it under Open a vault." })
            tryVerify(() => manage.text === "Grant in the Monero wallet app", 1000)
            verify(manage.possible)
            press(manage)
            compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 1)
            // Granted, as the status shows it: the card says so in its own words and offers to revoke.
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "granted", checked: true, canAsk: true,
                text: "Your node may use reserve-north to do the reserve's duties (it sends no Monero), without your password. reserve-north is a hot wallet while this stands." })
            tryVerify(() => findChild(view, "automateText").text.indexOf("Your node may use reserve-north") === 0, 1000)
        }

        // Settings shows the chosen network's Monero node and sets it.
        function test_settings_monero_node() {
            const view = loaded(top.loadFixture(), 1280, "settings")
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            const field = findChild(view, "nodeUrlField")
            tryVerify(() => field.text === "http://127.0.0.1:18081", 2000)
            tryVerify(() => findChild(view, "nodeStatus").text === "Reached: height 3412091.", 2000)
            verify(findChild(view, "lezWalletCard").visible)
            field.text = "http://127.0.0.1:28081"
            const save = findChild(view, "saveNodeButton")
            verify(save.possible)
            press(save.button)
            tryVerify(() => calls.some(c => c.m === "monero_node_module.set_node_config"), 2000)
            const set = calls.find(c => c.m === "monero_node_module.set_node_config")
            compare(set.a[0], "regtest")
            compare(JSON.parse(set.a[1]), { url: "http://127.0.0.1:28081" })
            // Greyed out, with why: the node in use, nothing typed, no address (the field says that one).
            tryCompare(save, "reason", "This node is already in use.", 2000)
            verify(!save.possible && findChild(view, "saveNodeButtonReason").visible)
            field.text = ""
            compare(findChild(view, "saveNodeButtonReason").text, "Type an address like http://host:port.")
            verify(!save.possible && findChild(view, "saveNodeButtonReason").visible)
            field.text = "127.0.0.1"
            verify(!save.possible && !findChild(view, "saveNodeButtonReason").visible)
        }

        // A node read that failed (the module still starting) fills nothing,
        // and the next read fills the field.
        function test_settings_monero_node_after_a_failed_read() {
            const f = top.loadFixture()
            const cfg = f.modules.monero_node_module.get_node_config
            f.modules.monero_node_module.get_node_config = { error: "monero_node_module did not answer" }
            const view = loaded(f, 1280, "settings")
            const field = findChild(view, "nodeUrlField")
            const page = findChild(view, "settingsPage")
            tryVerify(() => page.nodeFilledFor === "" && view.client.nodeError !== "", 2000)
            compare(field.text, "")
            view.client.fixture.modules.monero_node_module.get_node_config = cfg
            page.readNode()
            tryVerify(() => field.text === "http://127.0.0.1:18081", 2000)
        }

        // wallet_automation is read for every account: Relay and Curate show the banner too (the Expiry tests).
        function test_automation_is_read_for_every_account() {
            for (const persona of [null, "operate"]) {
                const f = top.loadFixture()
                if (persona) top.asAll(f, f.personas[persona])
                const c = createTemporaryObject(clientComponent, top, { fixture: f })
                const calls = []
                c.calling.connect(m => calls.push(m))
                c.refresh()
                tryVerify(() => !c.loading && c.refreshedAt > 0 && c.automation !== null, 5000)
                verify(calls.indexOf("wallet_automation") >= 0, String(persona))
            }
        }

        function init() {
            failOnWarning(/.*/)
        }
    }


    // When the node's access to the operator's reserve wallet ends: the banner at the top of Operate, Relay and
    // Curate, its Renew, and the cards that say the same. What it says is zxmr_module's (fixtures/expiry.json holds
    // its answers for a wallet 60, 10 and 2 days from the end, and 1 day after it; module/rust-lib/src/wallet.rs pins
    // the same words); here is the layout and what Renew does.
    TestCase {
        name: "Expiry"
        when: windowShown

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        function expiryOf(state) {
            return JSON.parse(top.readFile(Qt.resolvedUrl("fixtures/expiry.json")))[state]
        }

        // Each role's banner, its screen and the account that shows it.
        readonly property var roles: [
            { role: "operate", banner: "operateExpiry", persona: "operate", named: false },
            { role: "relay", banner: "relayExpiry", persona: null, named: true },
            { role: "curate", banner: "curateExpiry", persona: "curate", named: true }
        ]
        readonly property var widths: [1280, 700, 390]

        function rowsOf(states) {
            const out = []
            for (const r of roles)
                for (const w of widths)
                    for (const st of states) out.push(Object.assign({ tag: r.role + " · " + st + " · " + w, width: w, state: st }, r))
            return out
        }

        function oneWide(width) {
            return roles.map(r => Object.assign({ tag: r.role, width: width }, r))
        }

        function loaded(row, state, tweak) {
            const fx = top.loadFixture()
            if (row.persona) top.asAll(fx, fx.personas[row.persona])
            if (state !== null) fx.calls.wallet_automation.expiry = expiryOf(state)
            if (tweak) tweak(fx)
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: row.width || 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show(row.role)
            return view
        }

        function press(item) {
            waitForItemPolished(item.parent)
            wait(50)
            item.clicked()
        }

        function record(view) {
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            return calls
        }

        function gridField(view, label) {
            const found = []
            const collect = it => { if (it.label === label) found.push(it); for (const ch of it.children) collect(ch) }
            collect(findChild(view, "automationCard"))
            return found
        }

        // The banner in each state: the words are the module's, the tone the state's, nothing leaves its width.
        // It is the last step of the page's setup block, and shows only when the access needs the person.
        function test_banner_in_each_state_data() { return rowsOf(["soon", "urgent", "expired"]) }
        function test_banner_in_each_state(row) {
            const view = loaded(row, row.state)
            const banner = findChild(view, row.banner)
            tryVerify(() => banner.visible, 2000)
            const e = expiryOf(row.state)
            const title = findChild(view, row.banner + "Title")
            compare(title.text, e.title)
            compare(findChild(view, row.banner + "Text").text, e.text)
            verify(!/zxmr_module|phi_monero_wallet_backend/.test(e.title + e.text))
            // Relay and Curate say whose wallet it is; Operate is the operator's own.
            const kicker = findChild(view, row.banner + "Kicker")
            compare(kicker.visible, row.named)
            if (row.named) compare(kicker.text, "The operator's reserve wallet")
            const tone = { ok: Theme.palette.text, soon: Theme.palette.warning, urgent: Theme.palette.error, expired: Theme.palette.error }[row.state]
            compare(title.color.toString(), tone.toString())
            const renew = findChild(view, row.banner + "Renew")
            compare(renew.text, "Renew")
            verify(renew.visible && renew.possible)
            verify(renew.primary)
            compare(findAll(view, roleOf(row))[0].step, "authorise")
            // Inside its width, whatever the window's, and above the page it belongs to.
            tryVerify(() => banner.width > 0, 2000)
            waitForItemPolished(banner)
            verify(banner.width <= view.width, "width " + banner.width)
            const at = renew.mapToItem(banner, 0, 0)
            verify(at.x >= 0 && at.x + renew.width <= banner.width + 1, "Renew at " + at.x + " + " + renew.width + " of " + banner.width)
            verify(title.contentWidth <= title.width + 1)
            verify(banner.height > 0)
            const bar = findAll(view, roleOf(row))[0]
            const stack = bar.parent.children.find(c => c.currentIndex !== undefined && c.count !== undefined)
            verify(stack.y >= bar.y + bar.height - 1, "the page starts under the block")
            const inBar = banner.mapToItem(bar, 0, 0)
            verify(inBar.y >= 0 && inBar.y + banner.height <= bar.height + 1, "the banner is inside the block")
        }

        function roleOf(row) { return row.role === "operate" ? "operator" : row.role === "relay" ? "relayer" : "curator" }

        // Access in force needs nobody: no banner on any page. The operator's own line says until when (or that it has no
        // end date); Relay and Curate say nothing of it.
        function test_access_in_force_is_a_phrase_not_a_banner_data() { return rowsOf(["ok", "no_end"]) }
        function test_access_in_force_is_a_phrase_not_a_banner(row) {
            const view = loaded(row, row.state)
            const bar = findAll(view, roleOf(row))[0]
            tryVerify(() => bar.step === "ready", 2000)
            const banner = findChild(view, row.banner)
            verify(!banner.visible)
            verify(!findChild(bar, "setupStep").visible)
            const line = findChild(bar, "roleAccess")
            if (row.role === "operate") {
                verify(line.visible)
                verify(row.state === "ok" ? line.text.indexOf("reserve access until ") === 0 : line.text === "reserve access has no end date", line.text)
            } else {
                verify(!line.visible)
            }
        }

        function findAll(view, role) {
            const out = []
            const collect = it => { if (it.objectName === "roleAccountBar" && it.role === role) out.push(it); for (const ch of it.children) collect(ch) }
            collect(view)
            return out
        }

        // Not shown when there is no access or it has no end date, or the module says nothing of it (an older one).
        function test_no_banner_without_an_end_data() { return rowsOf(["none", "no_end", "absent"]) }
        function test_no_banner_without_an_end(row) {
            const view = loaded(row, row.state === "absent" ? null : row.state, row.state === "absent" ? fx => { delete fx.calls.wallet_automation.expiry } : null)
            const banner = findChild(view, row.banner)
            wait(100)
            verify(!banner.visible)
            compare(banner.height, 0)
            compare(view.client.error, "")
        }

        // Renew asks the Monero wallet app for the same wallet; while it waits it is greyed, with why.
        function test_renew_asks_for_the_wallet_data() { return oneWide(1280) }
        function test_renew_asks_for_the_wallet(row) {
            const view = loaded(row, "soon")
            const calls = record(view)
            const banner = findChild(view, row.banner)
            const renew = findChild(view, row.banner + "Renew")
            tryVerify(() => banner.visible, 2000)
            verify(renew.possible)
            press(renew)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").map(c => c.a), [["reserve-north"]])
            // Waiting on the person: greyed, the reason written, and a second press asks nothing.
            tryVerify(() => !renew.possible, 1000)
            compare(renew.reason, "Waiting for you in the Monero wallet app.")
            verify(renew.reasonText.visible)
            verify(!renew.button.enabled)
            // The wallet app's answer shows in the banner: declined, and the access stands as it was.
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "declined", checked: true, canAsk: true, fallback: false,
                text: "You declined this request. The access your node already had to reserve-north stays as it was." })
            const outcome = findChild(view, row.banner + "Outcome")
            tryVerify(() => outcome.visible, 1000)
            compare(outcome.text, "You declined this request. The access your node already had to reserve-north stays as it was.")
            tryVerify(() => renew.possible, 1000)
            verify(!findChild(view, row.banner + "Check").visible)
        }

        // A request that failed has to be checked before it is asked again.
        function test_renew_failed_must_be_checked() {
            const row = roles[1]
            const view = loaded(row, "urgent")
            const calls = record(view)
            const renew = findChild(view, row.banner + "Renew")
            tryVerify(() => renew.visible, 2000)
            press(renew)
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "failed", checked: false, canAsk: false, fallback: false,
                text: "The request failed: it gave no reason. The wallet app's status could not be read, so whether access was granted is not known. Check before asking again." })
            const outcome = findChild(view, row.banner + "Outcome")
            tryVerify(() => outcome.visible, 1000)
            verify(outcome.text.indexOf("The request failed") === 0)
            tryVerify(() => !renew.possible, 1000)
            compare(renew.reason, "Check first whether the last request went through.")
            const check = findChild(view, row.banner + "Check")
            verify(check.visible && check.possible)
            press(check)
            compare(calls.filter(c => c.m === "zxmr_ui.checkAutomation").map(c => c.a), [["reserve-north"]])
        }

        // A wallet app that does not answer the request: the renewal is made by hand there.
        function test_renew_by_hand_when_the_wallet_app_has_no_such_request() {
            const row = roles[2]
            const view = loaded(row, "expired")
            const calls = record(view)
            const renew = findChild(view, row.banner + "Renew")
            tryVerify(() => renew.visible, 2000)
            press(renew)
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "failed", checked: true, canAsk: true, fallback: true,
                text: "The request failed: this Monero wallet app does not offer monero.wallet.automate (it needs the zxmr-intents-automate build). Nothing was granted." })
            tryVerify(() => renew.text === "Renew in the Monero wallet app", 1000)
            verify(renew.possible)
            press(renew)
            compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 1)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").length, 1)
        }

        // The wallet app out of reach: greyed with the reason written, and nothing is asked.
        function test_renew_greyed_when_the_wallet_app_cannot_be_reached_data() { return oneWide(390) }
        function test_renew_greyed_when_the_wallet_app_cannot_be_reached(row) {
            const view = loaded(row, "soon")
            const calls = record(view)
            const renew = findChild(view, row.banner + "Renew")
            tryVerify(() => renew.visible, 2000)
            view.client.backendReady = false
            tryVerify(() => !renew.possible, 1000)
            verify(!renew.button.enabled)
            const why = findChild(view, row.banner + "RowReason")
            tryVerify(() => why.visible, 1000, "step " + findAll(view, roleOf(row))[0].step + " banner " + findChild(view, row.banner).visible)
            compare(why.label.text, "The app cannot reach the Monero wallet app right now.")
            const banner = findChild(view, row.banner)
            tryVerify(() => banner.width > 0, 2000)
            waitForItemPolished(banner)
            const at = why.label.mapToItem(banner, 0, 0)
            verify(at.x >= 0 && at.x + why.label.width <= banner.width + 1, "at " + at.x + " w " + why.label.width + " banner " + banner.width)
            wait(50)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").length, 0)
            view.client.backendReady = true
            tryVerify(() => renew.possible, 1000)
        }

        // A renewal with no end date takes the reason for the banner away; its outcome stays until the role is left.
        function test_the_outcome_outlives_the_end_it_removed() {
            const row = roles[0]
            const view = loaded(row, "urgent")
            const banner = findChild(view, row.banner)
            const renew = findChild(view, row.banner + "Renew")
            tryVerify(() => banner.visible, 2000)
            press(renew)
            view.client.fixture.calls.wallet_automation.expiry = expiryOf("no_end")
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "granted", checked: true, canAsk: true,
                text: "Your node may use reserve-north to do the reserve's duties (it sends no Monero), without your password. reserve-north is a hot wallet while this stands. It has no end date." })
            tryVerify(() => view.client.expiry.state === "no_end", 2000)
            verify(banner.visible)
            compare(findChild(view, row.banner + "Title").text, "reserve-north")
            verify(findChild(view, row.banner + "Outcome").text.indexOf("Your node may use reserve-north") === 0)
            verify(!findChild(view, row.banner + "Renew").visible)
            // Leaving the role clears it.
            view.show("use")
            tryVerify(() => !banner.visible, 1000)
            view.show("operate")
            wait(50)
            verify(!banner.visible)
        }

        // A re-read changes nothing on screen: the last answer stands while the next is awaited, and a read that
        // fails leaves it. Where the words differ ("in 10 days", "in 9") the box holds its size.
        function test_a_refresh_does_not_move_the_page_data() { return oneWide(1280) }
        function test_a_refresh_does_not_move_the_page(row) {
            const view = loaded(row, "soon")
            const banner = findChild(view, row.banner)
            tryVerify(() => banner.visible, 2000)
            const bar = findAll(view, row.role === "operate" ? "operator" : row.role === "relay" ? "relayer" : "curator")[0]
            const lay = () => {
                const at = banner.mapToItem(view, 0, 0)
                const top0 = bar.mapToItem(view, 0, 0)
                return [at.x, at.y, banner.width, banner.height, top0.y, banner.visible].join("/")
            }
            // Laid out: the first read shows the banner, which is what the page then keeps.
            wait(200)
            const before = lay()
            let changed = 0
            view.client.expiryChanged.connect(() => ++changed)
            const seen = new Set()
            const sample = () => {
                seen.add(lay())
                verify(banner.visible)
                compare(findChild(view, row.banner + "Title").text, expiryOf("soon").title)
            }
            // Several reads, sampled all the way.
            for (let n = 0; n < 3; ++n) {
                view.client.refresh()
                for (let i = 0; i < 25; ++i) { sample(); wait(4) }
            }
            tryVerify(() => !view.client.loading, 3000)
            compare(Array.from(seen), [before])
            compare(changed, 0, "the same answer does not replace the last")
            // A read that fails leaves it, and shows no error.
            const good = view.client.fixture.calls.wallet_automation
            view.client.fixture.calls.wallet_automation = { error: "phi_monero_wallet_backend did not answer" }
            let done = false
            view.client.readAutomation(() => done = true)
            tryVerify(() => done, 1000)
            compare(view.client.automationError, "phi_monero_wallet_backend did not answer")
            compare(changed, 0)
            sample()
            compare(view.client.error, "")
            verify(!findChild(view, "errorNotice").visible)
            // The same state in other words: the box keeps its size.
            const soon = expiryOf("soon")
            const later = Object.assign({}, soon, { title: soon.title.replace("in 10 days", "in 9 days") })
            view.client.fixture.calls.wallet_automation = Object.assign({}, good, { expiry: later })
            done = false
            view.client.readAutomation(() => done = true)
            tryVerify(() => done, 1000)
            compare(changed, 1)
            compare(findChild(view, row.banner + "Title").text, later.title)
            compare(lay(), before)
        }

        // Relay and Curate read it without holding their screens: the load is over before the read is asked, and a
        // failing read is no error there. An operator's load waits for it, as its Dashboard needs.
        function test_the_read_does_not_hold_the_screens_data() {
            return [{ tag: "relay", persona: null }, { tag: "curate", persona: "curate" }, { tag: "operate", persona: "operate" }]
        }
        function test_the_read_does_not_hold_the_screens(row) {
            const fx = top.loadFixture()
            if (row.persona) top.asAll(fx, fx.personas[row.persona])
            fx.calls.wallet_automation = { error: "phi_monero_wallet_backend is not loaded" }
            const c = createTemporaryObject(clientComponent, top, { fixture: fx })
            const loadingWhenAsked = []
            c.calling.connect(m => { if (m === "wallet_automation") loadingWhenAsked.push(c.loading) })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            tryVerify(() => loadingWhenAsked.length > 0, 2000)
            compare(loadingWhenAsked[0], row.tag === "operate")
            // Failing: nothing new, no error, no banner.
            compare(c.error, "")
            compare(c.expiry, null)
        }

        // An account that is not an operator reads it too: Relay's and Curate's banner has the answer.
        function test_the_access_is_read_for_every_account() {
            for (const persona of [null, "curate", "operate"]) {
                const f = top.loadFixture()
                if (persona) top.asAll(f, f.personas[persona])
                f.calls.wallet_automation.expiry = expiryOf("ok")
                const c = createTemporaryObject(clientComponent, top, { fixture: f })
                const calls = []
                c.calling.connect(m => calls.push(m))
                c.refresh()
                tryVerify(() => !c.loading && c.refreshedAt > 0 && c.expiry !== null, 5000)
                verify(calls.indexOf("wallet_automation") >= 0, String(persona))
                compare(c.expiry.state, "ok")
            }
        }

        // The Dashboard's Reserve wallet card says until when, with Renew beside Revoke; what it costs is the banner's, once.
        function test_dashboard_card_says_it_and_renews_data() { return [{ tag: "desktop", width: 1280 }, { tag: "tablet", width: 700 }, { tag: "phone", width: 390 }] }
        function test_dashboard_card_says_it_and_renews(row) {
            const view = loaded(Object.assign({ role: "operate", persona: "operate" }, row), "soon", fx => {
                Object.assign(fx.calls.wallet_automation.grants[0], { expiresAt: expiryOf("soon").expiresAt, until: "until 22 Dec 2026, 10:00 UTC (in 10 days)" })
            })
            const calls = record(view)
            const renew = findChild(view, "renewAccessButton"), revoke = findChild(view, "manageWalletButton")
            tryVerify(() => renew.visible && renew.possible, 2000)
            compare(findChild(view, "operateExpiryText").text, expiryOf("soon").text)
            compare(findChild(view, "automationExpiry"), null)
            compare(revoke.text, "Revoke in the Monero wallet app")
            verify(renew.parent === revoke.parent, "next to Revoke")
            press(renew)
            compare(calls.filter(c => c.m === "zxmr_ui.automateWallet").map(c => c.a), [["reserve-north"]])
            tryVerify(() => !renew.possible, 1000)
            compare(renew.reason, "Waiting for you in the Monero wallet app.")
            // The grant's end reads as zxmr_module says it, the same on every machine.
            const fields = gridField(view, "Grant")
            compare(fields.length, 1)
            verify(fields[0].value.indexOf("until 22 Dec 2026, 10:00 UTC (in 10 days)") > 0, fields[0].value)
        }

        function test_dashboard_card_without_an_end_has_no_renew() {
            const view = loaded({ role: "operate", persona: "operate", width: 1280 }, "no_end")
            tryVerify(() => findChild(view, "automationLead").visible, 2000)
            verify(!findChild(view, "renewAccessButton").visible)
            const fields = gridField(view, "Grant")
            verify(fields[0].value.indexOf("no end date") > 0, fields[0].value)
        }

        // Ended: the banner says so, in red, and what that costs; the card says the duties need the person.
        function test_dashboard_card_when_it_has_ended() {
            const view = loaded({ role: "operate", persona: "operate", width: 1280 }, "expired", fx => {
                fx.calls.wallet_automation.grants = []
                fx.calls.wallet_automation.wallet = null
                fx.calls.wallet_automation.error = "no grant"
                fx.calls.wallet_automation.expired = [{ wallet: "reserve-north", module: "zxmr_module", scope: "duties", grantedAt: 1, expiresAt: expiryOf("expired").expiresAt }]
            })
            const title = findChild(view, "operateExpiryTitle")
            tryVerify(() => title.visible, 2000)
            compare(title.text, "Your node's access to reserve-north has ended")
            compare(title.color.toString(), Theme.palette.error.toString())
            compare(findChild(view, "automationLead").text, "Not automated: duties need you.")
            verify(findChild(view, "manageWalletButton").primary)
            verify(!findChild(view, "renewAccessButton").visible)
        }

        // Open a vault: once access is granted, until when.
        function test_open_a_vault_says_until_when() {
            const fx = top.loadFixture()
            top.asAll(fx, fx.personas.approved)
            const w = fx.walletApp.reserve.wallets.find(x => x.name === "reserve-north")
            fx.walletApp.reservePick = { state: "ok", wallet: w.name, address: w.address, network: "regtest", error: "" }
            fx.calls.wallet_automation.grants[0].until = "until 10 Feb 2027, 10:00 UTC (in 60 days)"
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("operate/open")
            const until = findChild(view, "grantUntil")
            tryVerify(() => until.visible, 2000)
            compare(until.text, "Access: until 10 Feb 2027, 10:00 UTC (in 60 days).")
            // The wallet app's answer after a grant says it itself: not said twice.
            view.client.backend.automateJson = JSON.stringify({ wallet: "reserve-north", state: "granted", checked: true, canAsk: true,
                text: "Your node may use reserve-north to do the reserve's duties (it sends no Monero), without your password. reserve-north is a hot wallet while this stands. It lasts until 10 Feb 2027, 10:00 UTC." })
            tryVerify(() => !until.visible, 1000)
            verify(findChild(view, "grantText").text.indexOf("It lasts until 10 Feb 2027, 10:00 UTC.") > 0)
        }

        // A vault's duties: access that has ended says so where it says whether the node may sign.
        function test_activities_say_access_has_ended() {
            const fx = top.loadFixture()
            top.asAll(fx, fx.personas.keyimage)
            fx.calls.wallet_automation.grants = []
            fx.calls.wallet_automation.expiry = expiryOf("expired")
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("operate/activities")
            const ask = findChild(view, "act_keyimage_15Ask")
            tryVerify(() => ask !== null, 2000)
            const why = findChild(view, "act_keyimage_15Reason")
            tryVerify(() => why.visible && why.text.indexOf("Your node's access to reserve-north has ended: renew it with the button at the top of this page") === 0, 2000)
            verify(!ask.enabled)
        }

        // Each role's banner is its own: the component names no role, and no view names another's.
        function test_the_banner_keeps_the_roles_separable() {
            const strip = f => top.readFile(Qt.resolvedUrl("../qml/" + f)).replace(/^\s*\/\/.*$/gm, "")
            const banner = strip("ExpiryBanner.qml")
            verify(banner.length > 1000)
            verify(!/\b(UseView|OperateView|CurateView|RelayView|DashboardPage|ActivitiesPage|StakesPage|HeadersPage|CurateDashboardPage)\b/.test(banner))
            const others = { "OperateView.qml": /\b(CurateView|RelayView|UseView)\b/, "RelayView.qml": /\b(CurateView|OperateView|UseView)\b/,
                             "CurateView.qml": /\b(RelayView|OperateView|UseView)\b/ }
            // The setup block (AccountSelect) holds the banner as its last step; each view only names it.
            const block = strip("AccountSelect.qml")
            verify(/\bExpiryBanner\b/.test(block))
            verify(!/\b(UseView|OperateView|CurateView|RelayView)\b/.test(block))
            for (const f in others) {
                const code = strip(f)
                verify(/\bexpiryName\b/.test(code), f)
                verify(!others[f].test(code), f)
            }
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    // Curate: the four pages and the curator's forms.
    TestCase {
        name: "Curate"
        when: windowShown

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        function fixtureFor(persona) {
            const f = top.loadFixture()
            if (persona) top.asAll(f, f.personas[persona])
            return f
        }

        function loaded(fx, width) {
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width || 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            return view
        }

        // Scroll the page so `item` is on screen.
        function reveal(page, item) {
            const flick = page.flickable.contentItem
            flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, item.mapToItem(flick.contentItem, 0, 0).y - 300))
            wait(20)
        }

        // Closed for good (its fade over) before the test ends, so the view goes alone.
        function closeDialog(d) {
            d.close()
            tryVerify(() => !d.visible, 2000)
        }

        // Parameters keeps each group of rules closed: open the one holding `key`.
        function expand(page, key) {
            settled(page)
            const first = page.client.curateMeta.params.find(g => g.items.some(f => f.key === key)).items[0].key
            const g = findChild(page, "group_" + first)
            g.expanded = true
            return g
        }

        // A page shows what the module says of its market (curate_view) once it has answered;
        // Parameters also holds the parameters' labels (curate_meta).
        function settled(page) {
            tryVerify(() => page.view !== null, 3000)
            if (page.objectName === "curateParametersPage") tryVerify(() => page.client.curateMeta !== null && findChild(page, "param_timelock") !== null, 3000)
        }

        // The form holds what the module has answered for its values: Review is on.
        function answered(dlg) {
            tryVerify(() => !dlg.planQuery.pending, 3000)
        }

        // Review, once the answer to the form is in.
        function review(dlg) {
            tryVerify(() => dlg.nextButton.enabled, 3000)
            dlg.review()
        }

        // An account that curates nothing is offered Open a market; this is its look at another's.
        function browsing(view) {
            findChild(view, "curateView").browse = true
        }

        function submits(view) {
            const sent = []
            view.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            return sent
        }

        // The role has four pages, as Use has several; the sidebar and `show` open them.
        function test_four_pages() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            compare(view.role, 2)
            compare(view.pages.map(p => p.title), ["Dashboard", "Operators", "Parameters", "Balances"])
            const stack = findChild(view, "curateView")
            compare(stack.section, 0)
            tryVerify(() => findChild(view, "sidePage3") !== null, 2000)
            wait(100)
            mouseClick(findChild(view, "sidePage1"))
            compare(stack.section, 1)
            verify(findChild(view, "curateOperatorsPage").visible)
            view.show("curate")
            compare(stack.section, 0)
            view.show("curate/operators")
            compare(stack.section, 1)
            compare(findChild(view, "sidePage1").current, true)
            view.show("curate/parameters")
            compare(stack.section, 2)
            view.show("curate/balances")
            compare(stack.section, 3)
            mouseClick(findChild(view, "sidePage0"))
            compare(stack.section, 0)
        }

        // The operators in one list, grouped by where each stands. A row says who (a name or "Account 3eHk", its
        // short base58 address), the vault, and where it is, with times; no hexadecimal anywhere.
        function opRow(page, op) { return findChild(page, "operator_" + op) }

        function opened(page, op) {
            const row = opRow(page, op)
            verify(row, op)
            findChild(row, "operatorHead").clicked(null)
            tryVerify(() => row.panel.visible, 2000)
            return row
        }

        function actionsOf(row) {
            const out = []
            for (const k of ["approve", "execute", "cancel", "remove", "flag", "liquidate", "liquidate_exited", "settle_exit"])
                if (findChild(row.panel, "action_" + k)) out.push(k)
            return out
        }
        // Those that are not greyed out.
        function possibleOf(row) { return actionsOf(row).filter(k => findChild(row.panel, "action_" + k).possible) }

        function test_operators_are_listed_by_status() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            settled(page)
            const list = page.list
            tryVerify(() => findChild(list, "operator_" + f.personas.waiting) !== null, 3000)
            const inGroup = (g, op) => findChild(findChild(list, "group_" + g), "operator_" + op) !== null
            // reed registered a vault (waiting); dune's approval is executable (ready); quarry-2's, for an account
            // with no vault, waits out the timelock (proposed); north-1 is approved; mesa is leaving.
            verify(inGroup("waiting", f.personas.waiting))
            verify(inGroup("ready", f.personas.proposed))
            verify(inGroup("proposed", f.personas.applicant))
            verify(inGroup("approved", f.personas.operate))
            verify(inGroup("ended", f.personas.leaving))
            compare(findChild(list, "group_waiting").title, "Waiting for your approval")
            compare(findChild(list, "group_proposed").title, "Approval proposed")
            compare(findChild(list, "group_ready").title, "Ready to execute")
            compare(findChild(list, "group_approved").title, "Approved")
            // The groups come in that order.
            const ys = ["waiting", "proposed", "ready", "approved", "ended"].map(g => findChild(list, "group_" + g).mapToItem(list, 0, 0).y)
            tryVerify(() => { const y = ["waiting", "proposed", "ready", "approved", "ended"].map(g => findChild(list, "group_" + g).mapToItem(list, 0, 0).y); return y.every((v, i) => i === 0 || v > y[i - 1]) }, 3000)
            verify(!findChild(list, "noOperators").visible)
            // The old cards are gone: one list, no Approve card, no primary button but a row's.
            verify(!findChild(page, "approveCard") && !findChild(page, "waitingVaultsCard") && !findChild(page, "operatorsCard") && !findChild(page, "approveOperator"))
            // A row: the name (else "Account …"), the short base58 address, the vault, the status with its times.
            const reed = opRow(page, f.personas.waiting)
            compare(findChild(reed, "operatorName").text, "reed")
            compare(findChild(reed, "operatorShort").text, "5VUoRn\u2026fjvj")
            verify(/^Vault 28 \u00b7 3,000 LGO collateral \u00b7 Its collateral covers up to 4\.16 XMR$/.test(findChild(reed, "operatorSummary").text), findChild(reed, "operatorSummary").text)
            compare(findChild(reed, "operatorStatus").text, "Waiting for your approval")
            compare(findChild(opRow(page, f.personas.applicant), "operatorStatus").text, "Approval proposed \u00b7 executable in 2 days")
            compare(findChild(opRow(page, f.personas.proposed), "operatorStatus").text, "Ready to execute \u00b7 executable now")
            verify(findChild(opRow(page, f.personas.leaving), "operatorStatus").text.indexOf("Leaving: 9 days") === 0)
            // The status is said once: the line (with its times), no badge repeating it.
            verify(!findChild(reed, "operatorLabel"))
            const waitingTexts = allText(reed).split("Waiting for your approval").length - 1
            compare(waitingTexts, 1, allText(reed))
            // Nothing a person reads has the account's hexadecimal digits.
            for (const op of [f.personas.waiting, f.personas.proposed, f.personas.applicant, f.personas.operate, f.personas.leaving]) {
                const row = opRow(page, op)
                const text = allText(row)
                verify(text.indexOf(op.slice(0, 8)) < 0, text)
                verify(text.indexOf(op.slice(-8)) < 0, text)
            }
            // The ended group is kept short: a vault's row is one line.
            verify(!findChild(opRow(page, f.personas.leaving), "operatorSummary").visible)
        }

        // A click on a row opens its panel, with the actions of where it stands: one that cannot be done yet is
        // greyed out with its reason; one that can is primary.
        function test_a_row_opens_with_its_actions() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            settled(page)
            tryVerify(() => opRow(page, f.personas.waiting) !== null, 3000)
            verify(!opRow(page, f.personas.waiting).panel.visible)
            // Waiting: Approve, one button, no field, primary. Nothing is proposed, so there is no Execute.
            const reed = opened(page, f.personas.waiting)
            compare(actionsOf(reed), ["approve"])
            compare(findChild(reed, "action_approve").primary, true)
            compare(findChild(reed, "action_approve").text, "Approve")
            compare(findChild(reed, "action_approve").possible, true)
            verify(findChild(reed.panel, "operatorNoActions") !== null && !findChild(reed.panel, "operatorNoActions").visible)
            verify(findChild(findChild(reed.panel, "fact_Account"), "fieldValue").text === "5VUoRnWaECGDKGuLJ7XdMYQnAZzcPQk5Rk4qaLmfjvj" || findChild(findChild(reed.panel, "fact_Account"), "fieldValue").text.length >= 32)
            // Opening another closes it.
            const dune = opened(page, f.personas.proposed)
            verify(!reed.panel.visible)
            // Ready: Execute is primary, Cancel secondary.
            compare(actionsOf(dune), ["execute", "cancel"])
            compare(findChild(dune, "action_execute").primary, true)
            compare(findChild(dune, "action_cancel").primary, false)
            // Proposed: Execute waits out the timelock, and says when; cancelling is possible.
            const quarry = opened(page, f.personas.applicant)
            compare(actionsOf(quarry), ["execute", "cancel"])
            compare(possibleOf(quarry), ["cancel"])
            compare(findChild(quarry, "action_execute").reasonText.text, "Not due yet: it can be executed in 2 days (2026-12-14 10:00 UTC).")
            verify(findChild(quarry, "action_execute").reasonText.visible)
            verify(findChild(quarry.panel, "operatorHelp").text.indexOf("Nothing executes it by itself") > 0)
            verify(findChild(quarry.panel, "operatorHelp").text.indexOf("whenever you like") > 0)
            verify(findChild(quarry.panel, "operatorHelp").text.indexOf("expire") < 0)
            compare(findChild(findChild(quarry.panel, "fact_Executable from"), "fieldValue").text, "in 2 days (2026-12-14 10:00 UTC)")
            compare(findChild(quarry.panel, "fact_Expires"), null)
            // Approved: remove (its vault is healthy, and its duties say so); nothing is primary.
            const north = opened(page, f.personas.operate)
            compare(possibleOf(north), ["remove"])
            verify(findChild(north, "action_flag").reasonText.text.indexOf("Not under-collateralised: its ratio is 176%") === 0)
            compare(findChild(north, "action_remove").primary, false)
            // A vault that is leaving says when it may be liquidated for it.
            const mesa = opened(page, f.personas.leaving)
            compare(possibleOf(mesa), ["remove"])
            verify(findChild(mesa, "action_liquidate_exited").reasonText.text.indexOf("Its exit deadline has not passed: it opens in 9 days") === 0)
            // Closing it again.
            findChild(mesa, "operatorHead").clicked(null)
            tryVerify(() => !mesa.panel.visible, 2000)
        }

        // Approve is one press: the module's plan, with no cap (an approval is yes or no); Send sends it.
        function test_a_waiting_operator_is_approved_with_one_button() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            tryVerify(() => opRow(page, f.personas.waiting) !== null, 3000)
            const reed = opened(page, f.personas.waiting)
            findChild(reed, "action_approve").clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened && dlg.step === "confirm", 3000)
            compare(dlg.title, "Approve reed")
            tryVerify(() => dlg.sendButton.enabled, 3000)
            const change = JSON.parse(dlg.instruction).change.ApproveOperator
            compare(change, { operator: f.personas.waiting })
            verify(dlg.effectItem.text.indexOf("not applied yet") > 0)
            compare(sent.length, 0, "nothing is sent until the curator presses Send")
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(dlg)
        }

        // A ready approval is executed by a click; it is not done by itself.
        function test_a_ready_approval_is_executed_by_a_click() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            tryVerify(() => opRow(page, f.personas.proposed) !== null, 3000)
            const dune = opened(page, f.personas.proposed)
            findChild(dune, "action_execute").clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened && dlg.step === "confirm", 3000)
            tryVerify(() => dlg.sendButton.enabled, 3000)
            compare(JSON.parse(dlg.instruction), { op: "execute", market: 1, change: 26 })
            verify(dlg.contentItem.visible)
            compare(sent.length, 0)
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(dlg)
            // The page says to press Execute, and no longer explains that nothing does it by itself.
            verify(page.subtitle.indexOf("press Execute") > 0, page.subtitle)
            verify(page.subtitle.indexOf("by itself") < 0, page.subtitle)
        }

        function test_a_proposed_approval_is_cancelled_by_a_click() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            tryVerify(() => opRow(page, f.personas.applicant) !== null, 3000)
            const quarry = opened(page, f.personas.applicant)
            findChild(quarry, "action_cancel").clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened && dlg.step === "confirm", 3000)
            tryVerify(() => dlg.sendButton.enabled, 3000)
            compare(JSON.parse(dlg.instruction), { op: "cancel_change", market: 1, change: 23 })
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(dlg)
        }

        // An account that has not registered: a quiet link under the list, an address in base58, no hexadecimal said.
        function test_approve_an_account_with_no_vault_yet() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            const link = findChild(page, "approveAccount")
            verify(link.visible && link.enabled)
            verify(link.y > page.list.y, "under the list")
            compare(link.text, "Approve an account that has no vault yet\u2026")
            link.activated("")
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            compare(dlg.step, "form")
            verify(dlg.contentItem.visible)
            const typed = "CZ8YUVdk7znjrUmnb5n7kgySk9yRAsQDYmyCxzfSky9t"
            dlg.field("operator").text = typed
            // An approval takes no cap: the account is all the form asks.
            verify(dlg.field("cap") === null || dlg.field("cap") === undefined)
            review(dlg)
            const change = JSON.parse(dlg.instruction).change.ApproveOperator
            compare(change, { operator: "ab".repeat(32) })
            verify(dlg.shown.summary.indexOf("CZ8YUV\u2026ky9t") > 0, dlg.shown.summary)
            verify(allText(dlg.contentItem).indexOf("hexadecimal") < 0, "no hexadecimal wording")
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(dlg)
        }

        // Nothing is registered: the list says so, and where operators register.
        function test_no_operator_has_registered_a_vault() {
            const f = fixtureFor("curate")
            const v = f.curateCalls.curate_view["[1]"].operatorList
            v.count = 0
            for (const g of v.groups) { g.rows = []; g.count = 0 }
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            settled(page)
            tryVerify(() => findChild(page.list, "noOperators").visible, 3000)
            verify(findChild(page.list, "noOperators").text.indexOf("No operator has registered a vault in this market yet. Operators register from Operate; they appear here to approve.") === 0)
            verify(!findChild(page.list, "group_waiting").visible)
        }

        // An account that is not the market's curator sees the list, its buttons greyed out, why said once.
        function test_not_the_curator_operators_greyed_out() {
            const view = loaded(fixtureFor(null))
            view.show("curate/operators")
            browsing(view)
            const page = findChild(view, "curateOperatorsPage")
            verify(page)
            settled(page)
            verify(!page.canAct)
            tryVerify(() => opRow(page, view.client.vault(7).operator) !== null, 3000)
            verify(!findChild(page, "approveAccount").enabled)
            const north = opened(page, view.client.market(1).approvals[0])
            const remove = findChild(north, "action_remove")
            compare(remove.possible, false)
            compare(remove.why, page.curatorReason)
        }

        // Edit, a small form, the confirmation with what is sent, then submit.
        function test_change_a_parameter_end_to_end() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            const sent = submits(view)
            settled(page)
            const row = findChild(page, "param_curator_fee_bps")
            verify(row)
            compare(row.editButton.possible, true)
            // The rules are folded by group, with what each holds in a line.
            const group = findChild(page, "group_curator_fee_bps")
            verify(!row.visible)
            verify(findChild(group.parent, "groupSummary").text.indexOf("Curator fee 0.1%") === 0)
            expand(page, "curator_fee_bps")
            verify(row.visible)
            reveal(page, row)
            mouseClick(row.editButton.button)
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            compare(dlg.step, "form")
            compare(dlg.title, "Change curator fee")
            compare(dlg.field("value").text, "0.1")
            // Nothing is sent from the form; the same value is refused in words.
            answered(dlg)
            verify(!dlg.nextButton.enabled)
            compare(findChild(dlg.contentItem, "formError").text, "That is the value now.")
            dlg.field("value").text = "0.25"
            // Review waits for the module's answer to what the form holds now.
            verify(!dlg.nextButton.enabled)
            tryVerify(() => dlg.nextButton.enabled, 3000)
            mouseClick(dlg.nextButton)
            compare(dlg.step, "confirm")
            // The confirmation says when it takes effect, and shows the exact message.
            verify(dlg.effectItem.text.indexOf("not applied yet") > 0)
            verify(dlg.effectItem.text.indexOf("2026-12-15 10:00 UTC") > 0)
            const shown = dlg.instructionItem.text.replace(/\s+/g, "")
            compare(shown, dlg.instruction)
            compare(JSON.parse(dlg.instruction).change.SetParams.curator_fee_bps, 25)
            compare(sent.length, 0)
            mouseClick(dlg.sendButton)
            tryVerify(() => dlg.step === "sent", 2000)
            compare(sent.length, 1)
            compare(sent[0], dlg.instruction)
            compare(findChild(dlg.contentItem, "sentNote").text, "Included in a LEZ block: change #24 is waiting on the timelock.")
            mouseClick(dlg.doneButton)
            tryVerify(() => !dlg.opened, 2000)
        }

        // A time is typed in the unit of its value, whatever the network (the fixture's app is on regtest):
        // a market opened with 3 days reads 3 and takes 4 for four days, a price age of an hour reads in hours.
        function test_a_time_is_typed_in_the_unit_of_its_value() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            settled(page)
            compare(page.view.params.timelock.text, "3 days")
            compare(page.view.params.timelock.input, "3")
            compare(page.view.params.timelock.suffix, "days")
            compare(page.view.params.max_price_age.suffix, "hours")
            expand(page, "timelock")
            const row = findChild(page, "param_timelock")
            reveal(page, row)
            // Clicked as a press would: a real click can land before the page has laid out, on a loaded machine.
            row.editButton.clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            compare(dlg.field("value").text, "3")
            answered(dlg)
            compare(findChild(dlg.contentItem, "formError").text, "That is the value now.")
            dlg.field("value").text = "4"
            tryVerify(() => dlg.nextButton.enabled, 3000)
            mouseClick(dlg.nextButton)
            compare(dlg.step, "confirm")
            compare(JSON.parse(dlg.instruction).change.SetParams.timelock, 345600000)
            closeDialog(dlg)
        }

        // A rise of the stake minimum applies at once, and the form says so.
        function test_raise_stake_minimum_applies_now() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            const sent = submits(view)
            settled(page)
            findChild(page, "param_min_stake_bps").editButton.clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            dlg.field("value").text = "12"
            review(dlg)
            compare(dlg.effectItem.text, "Takes effect at once, when the transaction is on LEZ.")
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(sent[0], '{"op":"raise_min_stake","market":1,"min_stake_bps":1200}')
        }

        // The cap per operator can also be lowered at once: a quiet button next to it, the module's plan, at once.
        function test_the_cap_per_operator_is_lowered_now() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            const sent = submits(view)
            settled(page)
            expand(page, "max_per_operator")
            const row = findChild(page, "param_max_per_operator")
            reveal(page, row)
            verify(row.showAlso)
            compare(row.alsoText, "Lower it now")
            compare(row.alsoReason, "")
            // Only that parameter has it.
            verify(!findChild(page, "param_penalty_bps").showAlso)
            row.alsoButton.clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            compare(dlg.field("value").text, "1,000")
            // A rise is refused in words, as a form error.
            dlg.field("value").text = "2000"
            answered(dlg)
            verify(findChild(dlg.contentItem, "formError").text.indexOf("Not lower than now") === 0)
            dlg.field("value").text = "500"
            review(dlg)
            compare(dlg.effectItem.text, "Takes effect at once, when the transaction is on LEZ.")
            compare(JSON.parse(dlg.instruction).max_per_operator, 500000000000000)
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(sent[0], '{"op":"lower_max_per_operator","market":1,"max_per_operator":500000000000000}')
        }

        // What the module refuses is shown, and nothing says it is done.
        function test_refusal_is_shown() {
            const f = fixtureFor("curate")
            f.calls.submit = { error: "refused: Unauthorized" }
            const view = loaded(f)
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            settled(page)
            findChild(page, "param_penalty_bps").editButton.clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            dlg.field("value").text = "12"
            review(dlg)
            mouseClick(dlg.sendButton)
            tryVerify(() => findChild(dlg.contentItem, "sendError").visible, 2000)
            compare(findChild(dlg.contentItem, "sendError").text, "refused: Unauthorized")
            compare(dlg.step, "confirm")
            verify(dlg.sendButton.enabled)
            closeDialog(dlg)
        }

        // While more than one replacement of the parameters waits, the page says only one can apply
        // (the module words it: `paramsNote`); with one, it says nothing.
        function test_two_pending_replacements_of_the_parameters_say_only_one_applies() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            settled(page)
            tryVerify(() => findChild(page, "pending22") !== null, 3000)
            compare(findChild(page, "paramsNote").visible, false)
            const note = "Only one of these can apply: whichever is executed first makes the others stale."
            const v = JSON.parse(JSON.stringify(page.view))
            v.paramsNote = note
            page.view = v
            tryVerify(() => findChild(page, "paramsNote").visible, 2000)
            compare(findChild(page, "paramsNote").text, note)
            // Each is still cancellable.
            compare(findChild(page, "cancelChange22").possible, true)
        }

        // A second approval for an operator is not in its row: it is listed on the Operators page, with
        // Cancel, so every pending change can be cancelled.
        function test_a_second_approval_is_listed_apart_with_cancel() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            settled(page)
            tryVerify(() => findChild(page, "extraApprovals") !== null, 3000)
            compare(findChild(page, "extraApprovals").visible, false)
            const v = JSON.parse(JSON.stringify(page.view))
            const first = v.pending.find(c => c.kind === "ApproveOperator")
            v.pending.push(Object.assign({}, first, { id: 77, extra: true, line: "Approve quarry-2 again" }))
            page.view = v
            tryVerify(() => findChild(page, "extraApprovals").visible, 2000)
            const cancel = findChild(findChild(page, "extraApprovals"), "cancelChange77")
            verify(cancel)
            compare(cancel.possible, true)
            // The one its row shows is not listed twice.
            compare(findChild(findChild(page, "extraApprovals"), "pending" + first.id), null)
        }

        // Pending changes: due ones can be executed, waiting ones say when; every
        // pending change can be cancelled.
        function test_pending_changes() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            const sent = submits(view)
            settled(page)
            settled(findChild(view, "curateBalancesPage"))
            tryVerify(() => findChild(page, "executeChange24") !== null && findChild(findChild(view, "curateBalancesPage"), "executeChange25") !== null, 3000)
            const due = findChild(page, "executeChange24")
            // The stake withdrawal is on Balances.
            const waiting = findChild(findChild(view, "curateBalancesPage"), "executeChange25")
            verify(due && waiting)
            compare(due.possible, true)
            compare(waiting.possible, false)
            verify(waiting.reason.indexOf("Not due yet: it can be executed in 3 days (2026-12-15 10:00 UTC)") === 0)
            compare(findChild(findChild(view, "curateBalancesPage"), "cancelChange25").possible, true)
            // The pending parameter change shows on its row, with when it takes effect.
            const timing = findChild(findChild(page, "pending22"), "pendingTiming").text
            compare(timing.indexOf("Effective in 3 days (2026-12-15 10:00 UTC)."), 0)
            // What is waiting comes before the rules.
            // (The layout settles a frame after the cards are made.)
            tryVerify(() => findChild(page, "marketChanges").y < findChild(page, "rulesCard").y, 2000)
            due.clicked()
            tryVerify(() => page.dialog.opened, 2000)
            compare(page.dialog.step, "confirm")
            tryVerify(() => page.dialog.sendButton.enabled, 3000)
            // The fee of that instruction, before it is sent.
            const fee = findChild(page.dialog.body, "planFee")
            compare(fee.spend, [{ spend: "execute" }])
            tryCompare(fee, "text", "About 0.027 LGO in LEZ fees at the current price.", 2000)
            mouseClick(page.dialog.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(sent[0], '{"op":"execute","market":1,"change":24}')
            closeDialog(page.dialog)
        }

        // A pending SetParams shows on the row of each parameter it changes.
        function test_pending_value_on_its_row() {
            const f = fixtureFor("curate")
            // What the module says of the market's parameters (curate_view) is shown on their rows.
            f.curateCalls.curate_view["[1]"].params.penalty_bps.pending = "Pending: 15%, effective in 3 days (2026-12-15 10:00 UTC)."
            const view = loaded(f)
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            settled(page)
            const row = findChild(page, "param_penalty_bps")
            compare(findChild(row, "rowValue").text, "10%")
            compare(findChild(row, "rowPending").text, "Pending: 15%, effective in 3 days (2026-12-15 10:00 UTC).")
            verify(!findChild(findChild(page, "param_curator_fee_bps"), "rowPending").visible)
        }

        // Every action is listed; for an account that is not the curator each
        // is greyed out with the reason, which hovering shows.
        function test_not_the_curator_sees_every_action_greyed_out() {
            const view = loaded(fixtureFor(null))
            view.show("curate/parameters")
            browsing(view)
            const page = findChild(view, "curateParametersPage")
            settled(page)
            settled(findChild(view, "curateBalancesPage"))
            verify(!page.canAct)
            const reason = page.curatorReason
            verify(reason.indexOf("Only the market's curator, ") === 0)
            // Said once, by the notice at the top; the buttons are greyed out for it, none repeats it.
            verify(findChild(page, "notCuratorNotice").visible)
            const buttons = ["param_curator_fee_bps", "param_timelock", "collateral0", "collateral1"]
            for (const name of buttons) {
                const row = findChild(page, name)
                verify(row, name)
                compare(row.editButton.possible, false)
                compare(row.editButton.why, reason)
                compare(row.editButton.reason, "")
            }
            for (const row of ["param_curator_fee_bps", "collateral0"]) compare(findChild(findChild(page, row), "rowReasons").text.indexOf(reason), -1)
            compare(findChild(page, "listToken").possible, false)
            compare(findChild(page, "listToken").why, reason)
            const bal = findChild(view, "curateBalancesPage")
            compare(findChild(bal, "stakeRow").editButton.possible, false)
            compare(findChild(bal, "stakeRow").editButton.why, reason)
            compare(findChild(bal, "stakeRow").alsoButton.why, reason)
            compare(findChild(page, "executeChange24").why, reason)
            compare(findChild(page, "cancelChange22").why, reason)
            // No price is set here any more: a price is its feed's (Relay · Oracle).
            compare(findChild(page, "collateral0").thirdText, "Change minimum")
            compare(findChild(page, "collateral0").thirdButton.why, reason)
            // Hovering a greyed-out button shows why.
            expand(page, "curator_fee_bps")
            const b = findChild(page, "param_curator_fee_bps").editButton
            reveal(page, b)
            verify(!b.tip.visible)
            mouseMove(b, b.width / 2, b.height / 2)
            tryVerify(() => b.tip.visible, 2000)
            compare(b.tip.text, reason)
            mouseMove(top, 0, 0)
            tryVerify(() => !b.tip.visible, 2000)
            // And the form is not opened by it.
            mouseClick(b)
            compare(page.dialog.opened, false)
        }

        // An account that curates nothing is offered to open a market, not another curator's;
        // it looks at one when it asks to, and every action is greyed out, with a notice saying whose it is.
        function test_a_market_that_is_not_yours() {
            const view = loaded(fixtureFor(null))
            view.show("curate/parameters")
            const stack = findChild(view, "curateView")
            compare(stack.mine.length, 0)
            compare(stack.market, null)
            const page = findChild(view, "curateParametersPage")
            verify(findChild(page, "curatesNoneCard").visible)
            compare(findChild(page, "openFirstMarket").possible, true)
            verify(!findChild(page, "notCuratorNotice").visible)
            verify(!findChild(page, "rulesCard").visible)
            // Open a market takes the person to the wizard on the Dashboard.
            findChild(page, "openFirstMarket").clicked()
            const dash = findChild(view, "curateDashboardPage")
            tryVerify(() => dash.wizard.opened, 2000)
            compare(stack.section, 0)
            closeDialog(dash.wizard)
            view.show("curate/parameters")
            findChild(page, "browseMarkets").clicked()
            compare(stack.market.id, 1)
            settled(page)
            verify(!findChild(page, "curatesNoneCard").visible)
            verify(findChild(page, "notCuratorNotice").visible)
            compare(findChild(page, "marketPicker").visible, true)
            compare(page.curatorReason.indexOf("Only the market's curator"), 0)
            compare(findChild(page, "param_timelock").editButton.possible, false)
            compare(findChild(page, "listToken").possible, false)
            // The picker moves to another market.
            stack.picked = 1
            compare(stack.market.id, 5)
            view.show("curate/operators")
            const ops = findChild(view, "curateOperatorsPage")
            settled(ops)
            verify(findChild(ops, "notCuratorNotice").visible)
            compare(findChild(ops, "approveAccount").enabled, false)
        }

        // The account that curates a market sees its own first.
        function test_own_market_first() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const stack = findChild(view, "curateView")
            compare(stack.mine.map(m => m.id), [1])
            compare(stack.choices.map(m => m.id), [1, 5, 6, 8])
            verify(!findChild(findChild(view, "curateDashboardPage"), "notCuratorNotice").visible)
        }

        // Collateral actions: retire is refused for the stake's token; a retired
        // listing says so.
        function test_collateral_actions() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            settled(page)
            const stake = findChild(page, "collateral0"), other = findChild(page, "collateral1")
            compare(stake.alsoButton.reason, "The stake's token cannot be retired: the stake is held in it.")
            compare(other.alsoButton.possible, true)
            compare(other.editButton.possible, true)
            const sent = submits(view)
            other.alsoButton.clicked()
            tryVerify(() => page.dialog.opened, 2000)
            compare(page.dialog.step, "confirm")
            tryVerify(() => page.dialog.sendButton.enabled, 3000)
            mouseClick(page.dialog.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(sent[0], '{"op":"retire_collateral","market":1,"index":1}')
            closeDialog(page.dialog)
        }

        // The Operators page: a duty's button is greyed out until the rules allow it, and says what it does.
        function test_vault_duties() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            tryVerify(() => opRow(page, view.client.vault(11).operator) !== null, 3000)
            // A healthy vault has no duty to do.
            compare(possibleOf(opened(page, view.client.vault(7).operator)), ["remove"])
            // One under the ratio with no flag: flag it, the primary action, said in its row.
            const cinder = opened(page, view.client.vault(11).operator)
            compare(possibleOf(cinder), ["remove", "flag"])
            compare(findChild(cinder, "action_flag").primary, true)
            compare(findChild(cinder, "action_remove").primary, false)
            verify(findChild(cinder, "operatorStatus").text.indexOf("Flag under-collateralised \u00b7 due now") > 0)
            findChild(cinder, "action_flag").clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            compare(dlg.step, "confirm")
            compare(dlg.title, "Flag cinder, vault 11")
            tryVerify(() => dlg.sendButton.enabled, 3000)
            compare(sent.length, 0)
            closeDialog(dlg)
        }

        // A vault whose operator announced its settlement: the curator may settle it from its duties, when the module
        // says it is possible. It is sent as the curator's account.
        function test_vault_duties_offer_settling_an_announced_vault() {
            const g = fixtureFor("curate")
            const open = g.curateCalls.curate_view["[1]"].operatorList.groups.find(x => x.key === "ended").rows[0]
            open.actions = open.actions.filter(a => a.key !== "settle_exit")
            open.actions.push({ key: "settle_exit", label: "Settle", primary: true, title: "Settle mesa, vault 12", intro: "", action: "settle_exit", args: { vault: 12 } })
            const plan = JSON.parse(JSON.stringify(g.curateCalls.curate_plan[Object.keys(g.curateCalls.curate_plan)[0]]))
            plan.instruction = '{"as":"curator","op":"settle_exit","vault":12}'
            plan.title = "Settle a vault"
            plan.summary = "Settle north-1, vault 12"
            plan.sections = []
            plan.caveats = []
            g.curateCalls.curate_plan[Z.canonicalJson(["settle_exit", 1, { vault: 12 }])] = plan
            const two = loaded(g)
            two.show("curate/operators")
            const pg = findChild(two, "curateOperatorsPage")
            const sent = submits(two)
            settled(pg)
            tryVerify(() => opRow(pg, two.client.vault(12).operator) !== null, 3000)
            const row = opened(pg, two.client.vault(12).operator)
            const btn = findChild(row, "action_settle_exit")
            compare(btn.possible, true)
            compare(btn.primary, true)
            // A vault not announced offers none.
            verify(!findChild(opened(pg, two.client.vault(7).operator), "action_settle_exit"))
            btn.clicked()
            tryVerify(() => pg.dialog.opened && pg.dialog.step === "confirm", 3000)
            tryVerify(() => pg.dialog.sendButton.enabled, 3000)
            mouseClick(pg.dialog.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(JSON.parse(sent[0]), { as: "curator", op: "settle_exit", vault: 12 })
            closeDialog(pg.dialog)
        }

        // A holder sees a vault whose operator announced its settlement, in Use: what it does, the price now, the fee,
        // greyed with why until it can be; open, it is sent as the user's account.
        function test_redeem_offers_a_holder_to_settle_an_announced_vault() {
            const entry = open => ({ vault: 12, market: 1, operator: "73e29454", announced: 1, from: 2,
                line: "The operator of vault 12 (market 1) announced 2 h ago that it settles what it owes (410.2 XMR) at a later price.",
                price: "The price now is 412 LGO per XMR, posted 1 min ago.",
                settle: { text: "Settle vault 12",
                          detail: "This settles vault 12 of market 1 now, for everyone. It costs a LEZ fee, paid from your account. You may wait: the operator can then post a price that suits it, and that is the price the vault settles at.",
                          reason: open ? "" : "Not yet: settling needs a price posted after 2026-12-11 12:00 UTC (1 h after the announcement), and the one there was posted before." } })
            const f = top.loadFixture()
            f.curateCalls.use_view[Z.canonicalJson([{}])] = { liquidations: {}, settlements: { "12": entry(false) } }
            const view = loaded(f)
            view.show("redeem")
            const line = findChild(view, "settlementLine12")
            tryVerify(() => line && line.visible, 3000)
            verify(/^The operator of vault 12 /.test(line.text))
            verify(/^The price now is /.test(findChild(view, "settlementPrice12").text))
            verify(!findChild(view, "settleVault12Ask").enabled)
            tryVerify(() => /^Not yet: settling needs a price posted after /.test(String(findChild(view, "settleVault12Reason").text)), 1000)
            const g = top.loadFixture()
            g.curateCalls.use_view[Z.canonicalJson([{}])] = { liquidations: {}, settlements: { "12": entry(true) } }
            const open = loaded(g)
            open.show("redeem")
            const sent = []
            open.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            tryVerify(() => findChild(open, "settleVault12Ask") !== null && findChild(open, "settleVault12Ask").enabled, 3000)
            findChild(open, "settleVault12Ask").clicked()
            wait(50)
            compare(sent.length, 0)
            tryVerify(() => findChild(open, "settleVault12Confirm").visible, 1000)
            verify(/LEZ fee/.test(String(findChild(open, "settleVault12Detail").text)))
            findChild(open, "settleVault12Confirm").clicked()
            tryVerify(() => sent.length === 1, 2000)
            compare(JSON.parse(sent[0]), { op: "settle_exit", vault: 12, as: "user" })
        }

        function test_operator_actions() {
            const f = fixtureFor("curate")
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            const sent = submits(view)
            settled(page)
            tryVerify(() => opRow(page, f.personas.operate) !== null, 3000)
            const north = opened(page, f.personas.operate)
            // Its limit is said as text, what its collateral covers; nothing to change it.
            verify(/Limit 484\.1174 XMR/.test(findChild(north, "operatorSummary").text), findChild(north, "operatorSummary").text)
            compare(possibleOf(north), ["remove"])
            // Removal applies at once: the confirmation says what becomes of the vault.
            findChild(north, "action_remove").clicked()
            const dlg = page.dialog
            tryVerify(() => dlg.opened && dlg.step === "confirm", 2000)
            compare(dlg.title, "Remove north-1")
            tryVerify(() => dlg.sendButton.enabled, 3000)
            compare(dlg.effectItem.text, "Takes effect at once, when the transaction is on LEZ.")
            compare(sent.length, 0)
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(sent[0], '{"op":"remove_operator","market":1,"operator":"' + f.personas.operate + '"}')
            closeDialog(dlg)
        }

        // The least collateral of a vault: shown with each token, changed through the timelock.
        function test_change_the_least_collateral_of_a_token() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/parameters")
            const page = findChild(view, "curateParametersPage")
            const sent = submits(view)
            settled(page)
            const row = findChild(page, "collateral0")
            tryVerify(() => row.value.indexOf("least collateral of a vault 1,000 USDL") > 0, 3000)
            compare(row.thirdText, "Change minimum")
            compare(row.thirdButton.possible, true)
            row.third()
            const dlg = page.dialog
            tryVerify(() => dlg.opened, 2000)
            dlg.field("amount").text = "2,000"
            review(dlg)
            const change = JSON.parse(dlg.instruction).change.SetMinCollateral
            compare(change.index, 0)
            compare(String(change.amount), "2000000000")
            verify(dlg.effectItem.text.indexOf("not applied yet") > 0)
            mouseClick(dlg.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(dlg)
        }

        // Each role's code stays its own: Curate's files name no other role's view.
        // The dashboard: what the fee has paid, and the activity, newest first.
        function test_dashboard() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            settled(page)
            compare(page.fees.length, 1)
            compare(page.feesText(), "0.78 USDL")
            const ids = page.feed.map(a => a.id)
            verify(ids.length > 5)
            for (let i = 1; i < ids.length; ++i) verify(ids[i - 1] > ids[i], "newest first")
            compare(ids[0], 28)
            verify(page.feed[0].text.indexOf("Vault 28 of reed") === 0)
            verify(page.feed.find(a => a.id === 25).text.indexOf("Change proposed: Withdraw") === 0)
            // Ten at first, all on request.
            verify(findChild(page, "activity_" + ids[0]))
            // Another market's deposits are not this one's.
            verify(page.feed.every(a => a.kind !== "deposit" || a.text.indexOf("(") > 0))
        }

        // The balances: add stake, and a fee that is paid at each mint has nothing to withdraw.
        function test_balances() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/balances")
            const page = findChild(view, "curateBalancesPage")
            const sent = submits(view)
            settled(page)
            const row = findChild(page, "stakeRow")
            compare(row.editButton.possible, true)
            row.editButton.clicked()
            tryVerify(() => page.dialog.opened, 2000)
            page.dialog.field("amount").text = "1"
            tryCompare(page.dialog, "planOk", true, 3000)
            page.dialog.nextButton.clicked()
            mouseClick(page.dialog.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            verify(sent[0].indexOf('"op":"add_stake","market":1,"amount":"') > 0 || sent[0].indexOf('"op":"add_stake","market":1,"amount":') > 0)
            closeDialog(page.dialog)
            // Fees are paid at each mint: one sentence says so, there is no button that can never work.
            verify(!findChild(page, "withdrawFees"))
            verify(findChild(page, "feesCard").subtitle.indexOf("paid straight to your account when the deposit is minted") > 0)
            verify(findChild(page, "fees_0") || findChild(page, "fees_1"))
            // A withdrawal on the timelock is listed once, in its card first.
            verify(!findChild(findChild(page, "stakeRow"), "rowPending").visible)
            verify(findChild(page, "stakeChanges").y < findChild(page, "stakeCard").y)
            // The stake withdrawal is on the timelock, and listed here.
            verify(findChild(page, "executeChange25"))
        }

        // What stops the curator's sends, as able_roles says it (able.rs): the fee of one kind of send.
        readonly property string tooPoor: "Your account has no LGO; this needs about 0.027 LGO for fees. Fund it first."
        readonly property string cannotSign: "Your LEZ wallet can't sign as this account. Select another (top of this page)."
        function cannotPay(view, spend) {
            const why = ({})
            why[spend] = tooPoor
            view.client.able = ({ curator: { account: view.client.curatorAccount, reason: "", short: why } })
        }

        // What is known to be refused is greyed out, with the reason: `greyed` names the buttons, `free` those the same
        // rule leaves alone, `notice` where the page says it once.
        readonly property string full: "16 changes are waiting on the timelock, the most a market may have. Execute or cancel one first."
        readonly property string noFeed: "No other feed prices XMR in this token. Create one on Relay \u00b7 Oracle first."
        function test_what_would_be_refused_is_greyed_out_data() {
            const params = p => [findChild(p, "listToken"), findChild(p, "param_timelock").editButton,
                                 findChild(p, "collateral1").editButton, findChild(p, "collateral1").thirdButton]
            const now = p => [findChild(p, "param_min_stake_bps").editButton, findChild(p, "param_max_per_operator").alsoButton, findChild(p, "collateral1").alsoButton]
            return [
                { tag: "no fee for a change", page: "parameters", set: v => cannotPay(v, "propose"), why: tooPoor, notice: "cannotSendNotice",
                  greyed: p => params(p).concat(now(p)), free: p => [] },
                { tag: "a wallet that cannot sign", page: "parameters", notice: "cannotSendNotice",
                  set: v => v.client.able = ({ curator: { account: v.client.curatorAccount, reason: cannotSign, short: ({}) } }), why: cannotSign,
                  greyed: p => params(p).concat(now(p)), free: p => [] },
                { tag: "the timelock is full", page: "parameters", fx: a => a.proposeReason = full, why: full, notice: "timelockFullNotice", greyed: params, free: now },
                { tag: "the timelock is full, stake", page: "balances", fx: a => a.proposeReason = full, why: full,
                  greyed: p => [findChild(p, "stakeRow").alsoButton], free: p => [findChild(p, "stakeRow").editButton] },
                { tag: "one feed for the token", page: "parameters", fx: a => a.feedReason["0"] = noFeed, why: noFeed,
                  greyed: p => [findChild(p, "collateral0").editButton], free: p => [findChild(p, "collateral1").editButton] },
                { tag: "no stake token held", page: "balances", why: "You hold no USDL here. Fund this account first.",
                  set: v => v.client.curatorCollaterals = ({ "1/0": { balance: "0" } }),
                  greyed: p => [findChild(p, "stakeRow").editButton], free: p => [findChild(p, "stakeRow").alsoButton] },
                { tag: "no fee to open a market", page: "dashboard", set: v => cannotPay(v, "open_market"), why: tooPoor, greyed: p => [p.openButton], free: p => [] }
            ]
        }
        function test_what_would_be_refused_is_greyed_out(data) {
            const f = fixtureFor("curate")
            if (data.fx) data.fx(f.curateCalls.curate_view["[1]"])
            const view = loaded(f)
            view.show(data.page === "dashboard" ? "curate" : "curate/" + data.page)
            const page = findChild(view, { parameters: "curateParametersPage", balances: "curateBalancesPage", dashboard: "curateDashboardPage" }[data.page])
            settled(page)
            if (data.set) {
                for (const b of data.greyed(page)) verify(b.possible, b.text + ": " + b.why)
                data.set(view)
            }
            for (const b of data.greyed(page)) tryCompare(b, "why", data.why, 1000)
            for (const b of data.free(page)) verify(b.possible, b.text + ": " + b.why)
            if (data.notice) {
                tryVerify(() => findChild(page, data.notice).visible, 1000)
                compare(findChild(page, data.notice).message, data.why)
            } else verify(data.greyed(page).some(b => b.reason === data.why), "written beside the button")
            verify(data.notice === "cannotSendNotice" || !findChild(page, "cannotSendNotice").visible)
        }

        function test_an_approval_waits_while_the_timelock_is_full() {
            const f = fixtureFor("curate")
            const answer = f.curateCalls.curate_view["[1]"]
            answer.proposeReason = full
            answer.operatorList.groups.find(g => g.key === "waiting").rows[0].actions[0].reason = full
            const view = loaded(f)
            view.show("curate/operators")
            const page = findChild(view, "curateOperatorsPage")
            settled(page)
            tryVerify(() => opRow(page, f.personas.waiting) !== null, 3000)
            compare(findChild(opened(page, f.personas.waiting), "action_approve").reasonText.text, full)
            verify(!findChild(page, "approveAccount").enabled)
            compare(findChild(page, "approveAccountReason").text, full)
        }

        // More than the account holds does not go to Review; what stops the account after Review greys Send.
        function test_stake_is_not_sent_when_it_would_be_refused() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate/balances")
            const page = findChild(view, "curateBalancesPage"), dlg = page.dialog
            const sent = submits(view)
            settled(page)
            findChild(page, "stakeRow").editButton.clicked()
            tryVerify(() => dlg.opened, 2000)
            dlg.field("amount").text = "2,000"
            tryCompare(dlg.reasonItem, "text", "You hold 1,250 USDL: lock less, or fund the curator's account.", 3000)
            verify(!dlg.nextButton.enabled)
            dlg.field("amount").text = "1"
            review(dlg)
            verify(dlg.sendButton.enabled)
            cannotPay(view, "add_stake")
            verify(!dlg.sendButton.enabled)
            compare(findChild(dlg.contentItem, "planBlocked").text, tooPoor)
            dlg.sendNow()
            compare(sent.length, 0)
            // So does what the module says of it by then.
            view.client.able = ({})
            verify(dlg.sendButton.enabled)
            dlg.planQuery.result = { error: "It changed." }
            verify(!dlg.sendButton.enabled)
            compare(findChild(dlg.contentItem, "planBlocked").text, "It changed.")
            closeDialog(dlg)
        }

        // Opening a market makes its token first: neither is sent once the review knows that the market would be refused.
        function test_no_token_is_made_for_a_market_that_would_not_open() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const w = openedMarketDialog(view)
            const calls = []
            view.client.calling.connect((m, a) => { if (m === "create_token" || m === "submit") calls.push(m) })
            tryVerify(() => w.sendButton.enabled, 2000)
            cannotPay(view, "open_market")
            verify(!w.sendButton.enabled)
            compare(findChild(w.body, "planBlocked").text, tooPoor)
            view.client.able = ({})
            verify(w.sendButton.enabled)
            // The stake left the account since the review.
            w.draft.stake = "600"
            w.changed()
            tryCompare(findChild(w.body, "planBlocked"), "text", "You hold 500.00 LGO: lock less, or fund the curator's account.", 2000)
            verify(!w.sendButton.enabled)
            w.sendNow()
            compare(calls, [])
            closeDialog(w)
        }

        // Every text under an item.
        function allText(item) {
            let out = item.text !== undefined ? String(item.text) : ""
            for (let i = 0; i < item.children.length; ++i) out += " " + allText(item.children[i])
            return out
        }

        // A part of the open wizard (its body is the dialog's, not the view's child).
        function wz(view, name) {
            return findChild(findChild(view, "curateDashboardPage").wizard.body, name)
        }

        // The index of the wizard's step with this id (fees, ratios, bonds, penalties, amounts, periods,
        // confirmations) or kind (collaterals).
        function stepAt(w, id) {
            const at = w.stepDefs.findIndex(d => d.id === id || d.kind === id)
            verify(at >= 0, id)
            return at
        }

        // Next until the wizard is at step `target` (the review is `w.reviewStep`): the stake is
        // typed where it is asked.
        function advanceTo(view, w, target) {
            while (w.step < target) {
                const from = w.step
                if (w.stepDef.extra === "stake" && w.draft.stake === "") wz(view, "wizStake").field.text = "50"
                goNext(w)
                tryVerify(() => w.step === from + 1, 2000)
            }
        }

        // The wizard, to its review: the native collateral and its feed, the defaults and a stake.
        function openedMarketDialog(view) {
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, w.reviewStep)
            return w
        }

        // Next, once the module has answered the draft as it stands: it does not go on before.
        function goNext(w) {
            tryVerify(() => w.canGoOn, 2000)
            w.nextButton.clicked()
        }

        // The feed picker of collateral `i`: the option whose account is `account`.
        function pickFeed(view, i, account) {
            const box = wz(view, "wizFeed" + i)
            tryVerify(() => box.options.some(o => o.value === account), 1000)
            const at = box.options.findIndex(o => o.value === account)
            box.currentIndex = at
            box.activated(at)
        }

        // Opening a market: the wizard's three steps, the attestation read when
        // Review is pressed, the exact instruction in the review.
        function test_open_a_market() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            const sent = submits(view)
            const asked = []
            view.client.calling.connect((m, a) => { if (m === "attestation_choice") asked.push(a) })
            compare(page.openButton.possible, true)
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            compare(w.step, 0)
            // One attestation exists (the markets name it, and the node relays for it): it is the choice, with nothing picked.
            tryVerify(() => w.attSection.mode === "one", 2000)
            compare(w.attSection.known.length, 1)
            compare(w.attSection.selected, w.attSection.known[0].key)
            compare(w.attSection.effective.program, "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2")
            compare(w.attSection.effective.image, "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72")
            compare(w.attSection.effective.network, "Mainnet")
            compare(wz(view, "wizAtt0").checked, true)
            // The steps after the collaterals hold every parameter, prefilled, each once.
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            const meta = view.client.curateMeta
            verify(meta.params.length > 0)
            for (const g of meta.params) for (const f of g.items) {
                verify(wz(view, "wiz_p_" + f.key), f.key)
                compare(wz(view, "wiz_p_" + f.key).field.text, meta.wizardParams[f.key])
            }
            advanceTo(view, w, w.reviewStep)
            compare(asked.length, 1)
            // No exposure cap: the market opens with none.
            compare(asked[0], ["813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2", "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72", ""])
            const ix = JSON.parse(w.frozen.instruction)
            compare(ix.op, "open_market")
            compare(ix.network, "Mainnet")
            compare(ix.stake_index, 0)
            compare(String(ix.stake), "50000000000")
            compare(ix.collaterals.length, 1)
            compare(ix.collaterals[0].secure_ratio_bps, 15000)
            // The listing names its feed and the program that owns it.
            compare(ix.collaterals[0].feed, nativeFeed(view))
            compare(ix.collaterals[0].feed_program, view.client.oracle.program)
            compare(ix.collaterals[0].token, "0".repeat(64))
            compare(ix.attestation.config, "e5f86ec0079e30c286d18535ee03ef0af9fa455db4c6b7474a4806ef616e55dc")
            compare(ix.params.timelock, 600000)
            compare(ix.params.min_amount, 1000000000)
            // The regtest app's own starting values: 3 confirmations, 10 minutes to pay a deposit.
            compare(ix.params.min_confirmations, 3)
            compare(ix.params.deposit_period, 600000)
            compare(ix.params.payment_grace, 1440000)
            verify(ix.attestation.exposure_cap === null || ix.attestation.exposure_cap === undefined)
            verify(w.summaryItem.effectItem.text.indexOf("at once") > 0)
            // The token is named by the id the market takes: made first.
            verify(w.frozen.createToken)
            compare(findChild(w.body, "planFee").spend, [{ spend: "create_token" }, { spend: "open_market" }], "two transactions, one fee")
            verify(w.frozen.caveats.some(c => c.indexOf("token is created first") >= 0))
            const order = []
            view.client.calling.connect((m, a) => { if (["state", "create_token", "submit"].indexOf(m) >= 0) order.push([m, m === "submit" ? "" : a]) })
            mouseClick(w.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            compare(order.map(o => o[0]).slice(0, 3), ["state", "create_token", "submit"])
            compare(order[1][1], [24])
            verify(sent[0].indexOf('"op":"open_market"') === 1)
            verify(sent[0].indexOf('"min_amount":1000000000') > 0)
            // Opened: the draft is gone.
            tryVerify(() => w.step === w.reviewStep + 1, 2000)
            compare(view.client.marketDraft, null)
            closeDialog(w)
            compare(page.openButton.text, "Open another market")
        }

        // The fixture's feed of XMR in LGO that this account posts.
        function nativeFeed(view) { return view.client.feeds[1].account }

        // A token that was made already (a market that did not open, or another
        // curator's) is used; any other refusal stops before the market is sent.
        function test_open_a_market_token_errors() {
            const f = fixtureFor("curate")
            f.calls.create_token = { error: "market 24's token exists already" }
            const view = loaded(f)
            view.show("curate")
            const sent = submits(view)
            let d = openedMarketDialog(view)
            mouseClick(d.sendButton)
            tryVerify(() => sent.length === 1, 2000)
            closeDialog(d)

            const g = fixtureFor("curate")
            g.calls.create_token = { error: "lez_core: the account holds no LEZ" }
            const view2 = loaded(g)
            view2.show("curate")
            const sent2 = submits(view2)
            d = openedMarketDialog(view2)
            mouseClick(d.sendButton)
            tryVerify(() => d.sendError !== "", 2000)
            compare(d.sendError, "The market's token was not created: lez_core: the account holds no LEZ")
            compare(sent2.length, 0)
            verify(!d.sending)
            closeDialog(d)
        }

        // Another market took the id in between: said, with what to do.
        function test_open_a_market_took_another_id() {
            const f = fixtureFor("curate")
            f.calls.submit = { id: 25 }
            const view = loaded(f)
            view.show("curate")
            const d = openedMarketDialog(view)
            mouseClick(d.sendButton)
            tryVerify(() => d.step === d.reviewStep + 1, 2000)
            verify(d.sentNote.indexOf("Included in a LEZ block. The market took id 25, but its token was made for market 24") === 0, d.sentNote)
            closeDialog(d)
        }

        // The review is in sections a person can scan, each with its heading: what happens, in
        // numbered steps, what is fixed for good, what comes next, and who signs. The app is set
        // to regtest, so the market is on "regtest", not "Mainnet" (the address format).
        function test_review_is_in_sections() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const d = openedMarketDialog(view)
            const sections = findChild(d.contentItem, "planSections")
            verify(sections !== null)
            const titles = []
            const numbered = []
            for (let i = 0; i < 8; ++i) {
                const sec = findChild(d.contentItem, "planSection" + i)
                if (!sec) break
                titles.push(findChild(sec, "planSectionTitle").text)
                numbered.push(findChild(sec, "planItemMark") !== null && /^1[.)]?$/.test(findChild(sec, "planItemMark").text))
            }
            compare(titles.slice(0, 3), ["What happens", "What is fixed for good", "What comes next"])
            compare(titles[titles.length - 1], "Who signs")
            // What happens is numbered, what is fixed is not.
            compare(numbered[0], true)
            compare(numbered[1], false)
            const what = findChild(findChild(d.contentItem, "planSection0"), "planItemText")
            verify(what.text !== "")
            const signs = findChild(findChild(d.contentItem, "planSection" + (titles.length - 1)), "planItemText")
            verify(signs.text.indexOf("Your node sends both transactions, signed by your account (") === 0, signs.text)
            const summary = findChild(d.contentItem, "summary").text
            verify(summary.indexOf("Open a market on regtest in ") === 0, summary)
            verify(summary.indexOf("Mainnet") < 0, summary)
            closeDialog(d)
        }

        // What a send came to is said in the states of its LEZ transaction, the state first and
        // then what it did; the job says the block, and a module that does not still says it.
        function test_a_send_says_its_transaction_state() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const d = openedMarketDialog(view)
            mouseClick(d.sendButton)
            tryVerify(() => d.step === d.reviewStep + 1, 2000)
            const result = findChild(d.contentItem, "sentResult")
            verify(result.visible)
            compare(findChild(result, "sentNote").text, "Included in a LEZ block: market 24 is open.")
            compare(d.sentNote, "Included in a LEZ block: market 24 is open.")
            closeDialog(d)
            const plan = { outcome: "the market is open", outcomeWithId: "market {id} is open" }
            compare(Z.sentNote(plan, { id: 7 }, { sent: "Included in LEZ block 1234" }), "Included in LEZ block 1234: market 7 is open.")
            compare(Z.sentNote(plan, null, { sent: "Included in LEZ blocks 7 and 9" }), "Included in LEZ blocks 7 and 9: the market is open.")
            compare(Z.sentNote(plan, null, null), "Included in a LEZ block: the market is open.")
            compare(Z.sentNote({ outcome: "" }, null, { sent: "Included in LEZ block 5" }), "Included in LEZ block 5.")
        }

        // The wizard's first step: a greyed Next says what is missing, the field is marked
        // once the person pressed it, and a feed of that token lets it go on.
        function test_wizard_reasons_and_marks() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            verify(!w.nextButton.enabled)
            tryCompare(w.reasonItem, "text", "Needed before going on: price feed for collateral 1.")
            verify(w.reasonItem.visible)
            // Nothing is marked before the person tried or left the field.
            verify(!wz(view, "wizFeedProblem0").visible)
            mouseClick(w.nextButton)
            tryVerify(() => w.tried, 1000)
            tryVerify(() => wz(view, "wizFeedProblem0").visible, 1000)
            compare(wz(view, "wizFeedProblem0").text, "Choose the feed that prices XMR in this token.")
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.nextButton.enabled, 2000)
            verify(!w.reasonItem.visible)
            verify(!wz(view, "wizFeedProblem0").visible)
            // The review of a feed names it: its pair, price and age.
            verify(/XMR \/ LGO \(native\)/.test(wz(view, "wizFeedLine0").text))
            verify(/412,000,000,000 base units per XMR/.test(wz(view, "wizFeedLine0").text))
            // A second collateral lists the tokens' feeds, named in the reason.
            wz(view, "wizAddCollateral").clicked()
            tryVerify(() => wz(view, "wizToken1"), 1000)
            verify(!w.nextButton.enabled)
            tryVerify(() => /token for collateral 2/.test(w.reasonItem.text), 1000)
            tryVerify(() => /price feed for collateral 2/.test(w.reasonItem.text), 1000)
            closeDialog(w)
        }

        // The feeds offered for a token are those of XMR in that token, by its account:
        // another token with the same symbol is not the same.
        function test_wizard_feeds_are_filtered_by_token_id() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            const feeds = view.client.feeds
            const realUsdl = Z.feedQuote(feeds[0]), lookalike = Z.feedQuote(feeds[4])
            verify(realUsdl !== lookalike)
            const tf = wz(view, "wizToken0")
            tf.kind = 1
            tf.setAddress(realUsdl)
            tryVerify(() => tf.loaded, 2000)
            const box = wz(view, "wizFeed0")
            tryVerify(() => box.options.length > 1, 1000)
            const offered = box.options.map(o => o.value).filter(v => v !== "")
            compare(offered.sort(), [feeds[0].account, feeds[2].account].sort())
            tf.setAddress(lookalike)
            tryVerify(() => tf.loaded && tf.tokenId === lookalike, 2000)
            tryVerify(() => box.options.some(o => o.value === feeds[4].account), 1000)
            compare(box.options.map(o => o.value).filter(v => v !== ""), [feeds[4].account])
            // A feed picked, then the token changed to another of the same name: refused by id.
            pickFeed(view, 0, feeds[4].account)
            tryVerify(() => w.canGoOn, 2000)
            tf.setAddress(realUsdl)
            tryVerify(() => tf.loaded && tf.tokenId === realUsdl, 2000)
            verify(!w.canGoOn)
            tryVerify(() => /prices XMR in token fc5d/.test(w.problems.map(p => p.message).join(" ")) || /prices XMR in/.test(w.problems.map(p => p.message).join(" ")), 1000)
            w.tried = true
            verify(wz(view, "wizFeedProblem0").visible)
            closeDialog(w)
        }

        // Collaterals: a "+" adds, each can be removed, never below one.
        function test_wizard_collaterals_add_and_remove() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            const rm = wz(view, "wizRemove0")
            verify(!rm.possible)
            compare(rm.reason, "A market lists at least one collateral.")
            verify(rm.reasonText.visible)
            wz(view, "wizAddCollateral").clicked()
            tryVerify(() => wz(view, "wizToken1"), 1000)
            compare(w.draft.rows.length, 2)
            verify(wz(view, "wizRemove0").possible)
            wz(view, "wizRemove0").clicked()
            tryVerify(() => wz(view, "wizToken1") === null, 1000)
            compare(w.draft.rows.length, 1)
            verify(!wz(view, "wizRemove0").possible)
            // The stake follows a removed row.
            compare(w.draft.stakeId, w.draft.rows[0].id)
            closeDialog(w)
        }

        // Two collaterals, the stake in the second: the instruction and the conversions.
        function test_wizard_two_collaterals_stake_and_conversions() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            const feeds = view.client.feeds
            pickFeed(view, 0, nativeFeed(view))
            wz(view, "wizAddCollateral").clicked()
            tryVerify(() => wz(view, "wizToken1"), 1000)
            const tf = wz(view, "wizToken1")
            tf.kind = 1
            tf.setAddress(Z.feedQuote(feeds[0]))
            tryVerify(() => tf.loaded, 2000)
            pickFeed(view, 1, feeds[0].account)
            tryVerify(() => w.canGoOn, 2000)
            wz(view, "wizStakeIn1").clicked()
            compare(w.draft.stakeId, w.draft.rows[1].id)
            advanceTo(view, w, stepAt(w, "ratios"))
            compare(wz(view, "wizSecure1").field.text, "150")
            advanceTo(view, w, stepAt(w, "bonds"))
            // The stake token (USDL, no decimals) is in base units: 165.8 USDL's worth is 1 XMR.
            wz(view, "wizStake").field.text = "165800000"
            tryVerify(() => /About 1 XMR/.test(wz(view, "wizStakeXmr").text), 1000)
            verify(/covers up to/.test(wz(view, "wizStakeCovers").text))
            advanceTo(view, w, w.reviewStep)
            const ix = JSON.parse(w.frozen.instruction)
            compare(ix.collaterals.length, 2)
            compare(ix.stake_index, 1)
            compare(String(ix.stake), "165800000")
            compare(ix.collaterals[1].token, Z.feedQuote(feeds[0]))
            compare(ix.collaterals[1].feed, feeds[0].account)
            compare(ix.collaterals[1].feed_program, view.client.oracle.program)
            closeDialog(w)
        }

        // The stake in LGO, with 9 decimals: shown in XMR at the feed's price. The wizard has no exposure cap.
        function test_wizard_conversions_native() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "bonds"))
            verify(!w.nextButton.enabled)
            tryCompare(w.reasonItem, "text", "Needed before going on: stake.")
            wz(view, "wizStake").field.text = "412"
            tryVerify(() => /About 1 XMR at the feed's price/.test(wz(view, "wizStakeXmr").text), 1000)
            // No step asks for an exposure cap: a market opens with none.
            verify(wz(view, "wizCap") === null)
            verify(!/exposure cap/i.test(allText(w.body)))
            closeDialog(w)
        }

        // On a test network (the fixture's app is on regtest) a market starts with a timelock of 10 minutes,
        // typed in minutes, and the step says what a later change goes through, expiry included.
        function test_wizard_timelock_starts_at_ten_minutes_on_a_test_network() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            compare(view.client.curateMeta.wizardParams.timelock, "10")
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "periods"))
            compare(wz(view, "wiz_p_timelock").field.text, "10")
            compare(wz(view, "wiz_p_timelock").suffix, "minutes")
            compare(wz(view, "wiz_p_max_price_age").suffix, "minutes")
            // The other times follow their value: under an hour in minutes.
            compare(wz(view, "wiz_p_deposit_period").field.text, "10")
            compare(wz(view, "wiz_p_deposit_period").suffix, "minutes")
            compare(wz(view, "wiz_p_payment_grace").field.text, "24")
            compare(wz(view, "wiz_p_liquidation_delay").field.text, "5")
            compare(wz(view, "wiz_p_max_chain_lag").field.text, "12")
            compare(wz(view, "wiz_p_removal_notice").field.text, "58")
            const note = "A later change to these rules waits out the timelock (10 min), and can then be executed at any time until it is cancelled."
            tryVerify(() => wz(view, "wizStepText").text.indexOf(note) > 0, 2000)
            closeDialog(w)
        }

        // What was typed stays across Back and Next, and across closing and opening the wizard,
        // until the market is opened or the draft discarded.
        function test_wizard_draft_persists() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            let w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "ratios"))
            wz(view, "wizSecure0").field.text = "170"
            advanceTo(view, w, stepAt(w, "bonds"))
            wz(view, "wizStake").field.text = "7"
            advanceTo(view, w, stepAt(w, "periods"))
            wz(view, "wiz_p_timelock").field.text = "4"
            while (w.step > 0) w.backButton.clicked()
            compare(w.step, 0)
            compare(wz(view, "wizFeed0").currentIndex > 0, true)
            advanceTo(view, w, stepAt(w, "ratios"))
            compare(wz(view, "wizSecure0").field.text, "170")
            advanceTo(view, w, stepAt(w, "periods"))
            compare(wz(view, "wiz_p_timelock").field.text, "4")
            closeDialog(w)
            compare(page.openButton.text, "Continue opening a market")
            page.openButton.clicked()
            tryVerify(() => w.opened && w.draft !== null, 2000)
            compare(w.step, stepAt(w, "periods"))
            compare(wz(view, "wiz_p_timelock").field.text, "4")
            while (w.step > stepAt(w, "bonds")) w.backButton.clicked()
            compare(wz(view, "wizStake").field.text, "7")
            while (w.step > stepAt(w, "ratios")) w.backButton.clicked()
            compare(wz(view, "wizSecure0").field.text, "170")
            w.backButton.clicked()
            w.backButton.clicked()
            tryVerify(() => wz(view, "wizFeed0").currentIndex > 0, 1000)
            // Discarded: a fresh one.
            w.discard()
            tryVerify(() => !w.visible, 2000)
            compare(view.client.marketDraft, null)
            compare(page.openButton.text, "Open another market")
            page.openButton.clicked()
            tryVerify(() => w.opened && w.draft !== null, 2000)
            compare(w.step, 0)
            compare(wz(view, "wizFeed0").currentIndex, 0)
            closeDialog(w)
        }

        // "Reset to defaults" of a step touches that step's fields only.
        function test_wizard_reset_is_per_step() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "ratios"))
            wz(view, "wizSecure0").field.text = "170"
            advanceTo(view, w, stepAt(w, "bonds"))
            wz(view, "wizStake").field.text = "7"
            wz(view, "wiz_p_max_bond_bps").field.text = "20"
            advanceTo(view, w, stepAt(w, "periods"))
            wz(view, "wiz_p_timelock").field.text = "4"
            // The periods' reset: its parameters only.
            w.resetButton.triggered()
            compare(wz(view, "wiz_p_timelock").field.text, view.client.curateMeta.wizardParams.timelock)
            compare(w.draft.stake, "7")
            compare(w.draft.params.max_bond_bps, "20")
            compare(w.draft.rows[0].secure, "170")
            // The bonds' reset: its parameters and the stake, not the ratios or the feed.
            while (w.step > stepAt(w, "bonds")) w.backButton.clicked()
            w.resetButton.triggered()
            compare(wz(view, "wizStake").field.text, "")
            compare(w.draft.params.max_bond_bps, view.client.curateMeta.wizardParams.max_bond_bps)
            compare(w.draft.rows[0].secure, "170")
            // The ratios' reset: the ratios only.
            while (w.step > stepAt(w, "ratios")) w.backButton.clicked()
            w.resetButton.triggered()
            compare(wz(view, "wizSecure0").field.text, "150")
            verify(w.draft.rows[0].feed !== "")
            // The first step's reset: collaterals and the attestation.
            while (w.step > 0) w.backButton.clicked()
            w.resetButton.triggered()
            compare(wz(view, "wizFeed0").currentIndex, 0)
            closeDialog(w)
        }

        // Fields that cannot be used say so, and the button's reason lists them.
        function test_wizard_validation_messages() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "ratios"))
            // Secure below the liquidation ratio.
            wz(view, "wizSecure0").field.text = "100"
            verify(!w.nextButton.enabled)
            tryVerify(() => /secure ratio of collateral 1 at least its liquidation ratio/.test(w.reasonItem.text), 1000)
            compare(wz(view, "wizSecure0").message, "")
            mouseClick(w.nextButton)
            tryVerify(() => wz(view, "wizSecure0").message === "The secure ratio is at least the liquidation ratio.", 1000)
            verify(wz(view, "wizSecure0Message").visible)
            wz(view, "wizSecure0").field.text = "150"
            wz(view, "wizLiq0").field.text = "abc"
            tryVerify(() => wz(view, "wizLiq0").message === "Not a percentage (for example 120).", 1000)
            wz(view, "wizLiq0").field.text = "120"
            // The least collateral of a vault: an amount of the token, 0 for none.
            compare(wz(view, "wizMin0").field.text, "1000")
            wz(view, "wizMin0").field.text = "lots"
            tryVerify(() => wz(view, "wizMin0").message === "An amount of LGO (0 for none).", 1000)
            wz(view, "wizMin0").field.text = ""
            tryVerify(() => wz(view, "wizMin0").message === "Give the least collateral a vault registers with: an amount of LGO (0 for none).", 1000)
            wz(view, "wizMin0").field.text = "0"
            tryVerify(() => wz(view, "wizMin0").message === "", 1000)
            wz(view, "wizMin0").field.text = "1000"
            tryVerify(() => w.canGoOn, 1000)
            goNext(w)
            // A stake that is nothing.
            compare(w.stepDef.extra, "stake")
            wz(view, "wizStake").field.text = "0"
            w.tried = true
            tryVerify(() => wz(view, "wizStake").message !== "", 1000)
            tryCompare(w.reasonItem, "text", "Needed before going on: stake.")
            wz(view, "wizStake").field.text = "50"
            // A parameter that does not read, said in its own step.
            advanceTo(view, w, stepAt(w, "periods"))
            wz(view, "wiz_p_timelock").field.text = "soon"
            w.tried = true
            tryVerify(() => wz(view, "wiz_p_timelock").message !== "", 1000)
            tryVerify(() => /market timelock/i.test(w.reasonItem.text), 1000)
            wz(view, "wiz_p_timelock").field.text = "10"
            tryVerify(() => w.canGoOn, 1000)
            closeDialog(w)
        }

        // What the program refuses of the whole is said where the last of its parameters is asked:
        // a curator fee (the fees' step) over the highest bond (the bonds') stops the bonds' step.
        function test_wizard_a_refusal_of_the_whole_is_said_where_its_last_parameter_is() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            advanceTo(view, w, stepAt(w, "fees"))
            wz(view, "wiz_p_curator_fee_bps").field.text = "20"
            tryVerify(() => w.canGoOn, 1000)
            advanceTo(view, w, stepAt(w, "bonds"))
            tryVerify(() => !w.canGoOn, 2000)
            w.tried = true
            tryVerify(() => /curator fee is at most the highest bond/.test(wz(view, "wizParamsProblem").text), 1000)
            wz(view, "wiz_p_max_bond_bps").field.text = "20"
            wz(view, "wizStake").field.text = "50"
            tryVerify(() => w.canGoOn, 1000)
            closeDialog(w)
        }

        // The attestations that exist are listed, found on chain (the markets', and the one this node relays for):
        // by address (base58, as the LEZ App shows it), with the image id, the build and who relays or names it.
        // With exactly one known it is the choice; "Use another…" pastes one, base58 or hex, and shows base58.
        function test_wizard_attestation_choice() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            tryVerify(() => w.attSection.mode === "one", 2000)
            compare(wz(view, "wizAtt0").text, "9hTN7U…DwXo")
            compare(wz(view, "wizAtt0").checked, true)
            compare(wz(view, "wizAttFacts0").text, "Image id b29814…65ff72 · Monero Mainnet")
            compare(wz(view, "wizAttBuild0").text, "The reviewed build, verified on chain, immutable.")
            compare(wz(view, "wizAttRelay0").text, "Your node relays for this one.")
            compare(wz(view, "wizAttUsed0").text, "Named by markets 1, 5, 6 and 8.")
            verify(!wz(view, "wizAttNone").visible)
            verify(!wz(view, "wizAttPaste").visible)
            // Nothing in the wizard says the attestation is Settings'.
            verify(!/Settings/.test(JSON.stringify(w.attSection)))
            // Another one: pasted, as an address or as hex; the address is shown whichever was typed.
            wz(view, "wizAttOther").activated("")
            tryVerify(() => w.draft.att.other, 1000)
            tryVerify(() => wz(view, "wizAttPaste").visible, 2000)
            tryVerify(() => wz(view, "wizAttBack").visible, 2000)
            wz(view, "wizAttProgram").field.text = "zz"
            tryVerify(() => /Needed before going on: attestation address/.test(w.reasonItem.text), 2000)
            w.tried = true
            tryVerify(() => /about 44 letters and digits/.test(wz(view, "wizAttProgram").message), 1000)
            wz(view, "wizAttProgram").field.text = "ef".repeat(32)
            tryVerify(() => w.attSection.pasted === "H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x", 2000)
            verify(wz(view, "wizAttPasted").visible)
            compare(wz(view, "wizAttPasted").text, "As an address: H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x")
            wz(view, "wizAttProgram").field.text = "H9ceCyJSLGz9LdnJFPxbYDTKLxH6yC5yYXHpvqiBZd5x"
            tryVerify(() => w.attSection.effective.program === "ef".repeat(32), 2000)
            verify(!wz(view, "wizAttPasted").visible)
            wz(view, "wizAttImage").field.text = "cd".repeat(32)
            wz(view, "wizAttNetwork").field.text = "Fakenet"
            tryVerify(() => /Mainnet, Stagenet or Testnet/.test(w.problems.map(p => p.message).join(" ")), 1000)
            wz(view, "wizAttNetwork").field.text = "Stagenet"
            tryVerify(() => w.canGoOn, 1000)
            // Back to the ones found: the known one is chosen again.
            wz(view, "wizAttBack").activated("")
            tryVerify(() => !w.draft.att.other, 1000)
            tryVerify(() => w.attSection.effective.program === "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2", 2000)
            closeDialog(w)
        }

        // Several attestations known (the node relays for one the markets do not name): none is chosen
        // for the person, who picks; Next says so until they do.
        function test_wizard_attestation_pick() {
            const f = fixtureFor("curate")
            f.modules.monero_attestation_module.get_config.attestation = "ee".repeat(32)
            const view = loaded(f)
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.attSection.mode === "pick", 2000)
            compare(w.attSection.known.length, 2)
            compare(w.attSection.selected, "")
            compare(wz(view, "wizAtt0").checked, false)
            compare(wz(view, "wizAtt1").checked, false)
            compare(wz(view, "wizAttRelay0").text, "Your node relays for this one.")
            compare(wz(view, "wizAttRelay1").text, "")
            tryVerify(() => /Needed before going on: the attestation the market trusts/.test(w.reasonItem.text), 2000)
            verify(!w.nextButton.enabled)
            wz(view, "wizAtt1").clicked()
            tryVerify(() => w.attSection.selected === w.attSection.known[1].key, 2000)
            compare(w.attSection.effective.program, "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2")
            tryVerify(() => w.canGoOn, 2000)
            closeDialog(w)
        }

        // TokenField: the native token or a token of the token program, its details loaded, and what
        // is said of an account that is no token.
        function test_token_field() {
            const view = loaded(fixtureFor("curate"))
            const tf = createTemporaryObject(tokenFieldComponent, view, { client: view.client, objectName: "tf" })
            verify(tf)
            // Native: nothing to load.
            compare(tf.kind, 0)
            compare(tf.tokenId, "0".repeat(64))
            verify(tf.loaded)
            compare(tf.display, "LGO (native)")
            compare(tf.problem, "")
            compare(findChild(tf, "tfDecimals").text, "9")
            // A token of the token program, with no address yet; its account is pasted here.
            tf.kind = 1
            tf.other = true
            verify(!tf.loaded)
            compare(tf.problem, "Enter the token's definition account.")
            verify(!tf.loadButton.enabled)
            compare(findChild(tf, "tfLoadReason").text, "Paste the token's address first.")
            tf.setAddress("zz")
            // Until the module has read what was typed (address_of), and then in its words.
            compare(tf.problem, "A token is its definition account: an address of about 44 letters and digits.")
            tryCompare(tf, "problem", "That is not an address: a LEZ address is about 44 letters and digits (base58); 64 hexadecimal digits work too.", 2000)
            tf.visited = true
            verify(tf.shows)
            verify(findChild(tf, "tfProblem").visible)
            // An account that holds no token definition: the call's answer, said.
            tf.setAddress("ab".repeat(32))
            tryVerify(() => tf.infoFresh, 2000)
            verify(!tf.loaded)
            compare(tf.problem, "that account holds no token definition")
            verify(tf.shows)
            verify(!findChild(tf, "tfDetails").visible)
            // A token: its name, no decimals in the definition, supply and authority.
            tf.setAddress("fc5d9b3ae8d9074cd4a182f4b5ece4d766044fe0f43a2b5adfbbc3e8eb8fbb1a")
            tryVerify(() => tf.loaded, 2000)
            compare(tf.problem, "")
            compare(tf.symbol, "USDL")
            compare(findChild(tf, "tfName").text, "USDL")
            compare(findChild(tf, "tfDecimals").text, "None in the definition: amounts are in base units")
            compare(findChild(tf, "tfSupply").text, "1,000,000,000,000,000 base units")
            // The authority is an address, as the LEZ App shows it, cut as it cuts it.
            compare(findChild(tf, "tfAuthority").text, "2AisVx…QxJU")
            verify(findChild(tf, "tfDetails").visible)
            // Back to the native token.
            tf.kind = 0
            verify(tf.loaded)
            compare(tf.tokenId, "0".repeat(64))
        }

        // A token's account is typed as the LEZ App shows it (base58), or as hex: the module reads it, and the id it names is what
        // the rest of the app reads. The address typed stays in the field.
        function test_token_field_takes_an_address_or_hex() {
            const view = loaded(fixtureFor("curate"))
            const tf = createTemporaryObject(tokenFieldComponent, view, { client: view.client, objectName: "tf" })
            verify(tf)
            tf.kind = 1
            tf.other = true
            const id = "fc5d9b3ae8d9074cd4a182f4b5ece4d766044fe0f43a2b5adfbbc3e8eb8fbb1a"
            tf.setAddress("Hz8XVjMmnUjMGWcba3gWGK5CoK3boV11WUqEzhqh3dHT")
            tryCompare(tf, "tokenId", id, 2000)
            tryVerify(() => tf.loaded, 2000)
            compare(tf.symbol, "USDL")
            compare(tf.addressField.text, "Hz8XVjMmnUjMGWcba3gWGK5CoK3boV11WUqEzhqh3dHT")
            // What was typed is what is kept (the wizard and the calls take an address as they take hex); the id is the module's reading.
            compare(tf.address, "Hz8XVjMmnUjMGWcba3gWGK5CoK3boV11WUqEzhqh3dHT")
            compare(tf.addressId, id)
            compare(tf.problem, "")
            // As hex, it is the same token, shown as its address once the module has said it.
            tf.setAddress("ab".repeat(32))
            tryVerify(() => tf.infoFresh, 2000)
            tf.setAddress(id)
            tryCompare(tf, "tokenId", id, 2000)
            tryCompare(tf.addressField, "text", "Hz8XVjMmnUjMGWcba3gWGK5CoK3boV11WUqEzhqh3dHT", 2000)
            compare(tf.address, id)
            compare(tf.addressId, id)
        }

        // TokenField lists the tokens the app knows by symbol, and pasting an account is the last choice.
        function test_token_field_lists_known_tokens() {
            const view = loaded(fixtureFor("curate"))
            const tf = createTemporaryObject(tokenFieldComponent, view, { client: view.client, objectName: "tf" })
            verify(tf)
            const labels = tf.known.map(t => t.label)
            compare(labels[0], "LGO (native)")
            // Two tokens share the symbol USDL: told apart by their short id.
            const usdl = labels.filter(l => l.indexOf("USDL") === 0)
            compare(usdl.length, 2)
            verify(usdl.every(l => l.indexOf(" · ") > 0))
            const box = findChild(tf, "tfKind")
            compare(box.model[box.model.length - 1], "Another token (paste its account)")
            verify(!tf.addressField.visible)
            const id = "fc5d9b3ae8d9074cd4a182f4b5ece4d766044fe0f43a2b5adfbbc3e8eb8fbb1a"
            box.activated(tf.known.findIndex(t => t.id === id))
            compare(tf.kind, 1)
            compare(tf.address, id)
            verify(!tf.typing)
            verify(!tf.addressField.visible)
            tryVerify(() => tf.loaded, 2000)
            compare(tf.symbol, "USDL")
            // Another token: its account is pasted.
            box.activated(box.model.length - 1)
            verify(tf.typing)
            verify(tf.addressField.visible)
            compare(tf.address, "")
            // Back to the native token.
            box.activated(0)
            compare(tf.kind, 0)
            compare(tf.tokenId, "0".repeat(64))
            verify(!tf.addressField.visible)
        }

        // A token no feed prices: the wizard says so and links to Relay → Oracle, the draft kept.
        function test_wizard_links_to_the_oracle_when_no_feed_matches() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            verify(!wz(view, "wizNoFeed0").visible)
            w.addRow()
            tryVerify(() => wz(view, "wizToken1"), 1000)
            const tf = wz(view, "wizToken1")
            tf.kind = 1
            tf.setAddress("ab".repeat(32))
            tryVerify(() => wz(view, "wizNoFeed1").visible, 1000)
            verify(wz(view, "wizNoFeed1").text.indexOf("No price feed values XMR in this token yet") === 0)
            let asked = 0
            w.oracleRequested.connect(() => asked++)
            wz(view, "wizNoFeed1").linked()
            compare(asked, 1)
            tryVerify(() => !w.opened, 2000)
            verify(view.client.marketDraft !== null)
            compare(view.role, 3)
            compare(findChild(page, "openMarket").text, "Continue opening a market")
        }

        // The steps are the module's: small, each parameter in one, each with its link; the stepper
        // counts them, and the review lists every group.
        function test_wizard_stepper_steps_and_review_of_the_rules() {
            const view = loaded(fixtureFor("curate"))
            view.show("curate")
            const page = findChild(view, "curateDashboardPage")
            page.openButton.clicked()
            const w = page.wizard
            tryVerify(() => w.opened && w.draft !== null, 2000)
            verify(wz(view, "wizSteps").visible)
            compare(w.meta.wizardSteps, ["Collaterals", "Rates and fees", "Collateral ratios", "Bonds and stake", "Penalties",
                                         "Amounts (XMR)", "Time periods", "Monero confirmations"])
            compare(w.stepDefs.length, 8)
            compare(w.reviewStep, 8)
            // Every parameter is in exactly one step, with a link to its page by its key.
            const seen = []
            for (const d of w.stepDefs) for (const f of d.items) {
                verify(seen.indexOf(f.key) < 0, f.key + " twice")
                seen.push(f.key)
                compare(f.doc, "https://github.com/marclawclaw/zxmr/blob/master/docs/market-parameters.md#" + f.key)
                const field = wz(view, "wiz_p_" + f.key)
                compare(field.doc, f.doc)
                verify(field.doc !== "", f.key)
            }
            compare(seen.length, 23)
            for (const g of w.meta.params) for (const f of g.items) verify(seen.indexOf(f.key) >= 0, f.key)
            pickFeed(view, 0, nativeFeed(view))
            tryVerify(() => w.canGoOn, 2000)
            // A step shows its own fields.
            advanceTo(view, w, stepAt(w, "fees"))
            verify(wz(view, "wizStepBox1").visible)
            verify(!wz(view, "wizStepBox3").visible)
            // Its field has the link, "How this works", opening its page by its key.
            verify(wz(view, "wiz_p_curator_fee_bps").docLink.visible)
            verify(wz(view, "wiz_p_curator_fee_bps").docLink.text.indexOf("How this works") === 0)
            verify(wz(view, "wizStepText").text.indexOf("What you earn on each deposit") === 0)
            advanceTo(view, w, stepAt(w, "ratios"))
            verify(wz(view, "wizSecure0").visible)
            // The bonds' step shows the balance of the stake token.
            advanceTo(view, w, stepAt(w, "bonds"))
            tryVerify(() => wz(view, "wizStakeBalance").text.indexOf("Your balance: 500.00 LGO.") === 0, 3000)
            // A stake the account cannot pay stops here, before anything is sent.
            wz(view, "wizStake").field.text = "600"
            tryVerify(() => wz(view, "wizStakeBalance").text.indexOf("That is more than you hold.") > 0, 1000)
            tryVerify(() => wz(view, "wizReason").text === "Needed before going on: a stake the account can pay.", 1000)
            verify(!w.canGoOn)
            w.advance()
            compare(wz(view, "wizStake").message, "You hold 500.00 LGO: lock less, or fund the curator's account.")
            wz(view, "wizStake").field.text = "50"
            tryVerify(() => w.canGoOn, 1000)
            // The last step's primary action is Review.
            advanceTo(view, w, stepAt(w, "confirmations"))
            compare(w.nextButton.text, "Review")
            goNext(w)
            tryVerify(() => w.step === w.reviewStep, 2000)
            // The review lists every collateral and every group, a label on the left and its value on the right.
            verify(wz(view, "wizRulesSummary").visible)
            const g0 = wz(view, "wizRulesGroup0")
            verify(g0 !== null && g0.visible)
            verify(allText(g0).indexOf("Collateral 1 \u00b7 LGO (native)") >= 0, allText(g0))
            verify(allText(g0).indexOf("Secure at") >= 0 && allText(g0).indexOf("150%") >= 0, allText(g0))
            verify(allText(g0).indexOf("Liquidated below") >= 0 && allText(g0).indexOf("120%") >= 0, allText(g0))
            const titles = []
            for (let i = 0; i < 8; ++i) {
                const g = wz(view, "wizRulesGroup" + i)
                if (g !== null) titles.push(allText(g))
            }
            compare(titles.length, 6)
            verify(titles[1].indexOf("Fees and bonds") >= 0 && titles[1].indexOf("Curator fee") >= 0)
            verify(titles[4].indexOf("Periods") >= 0 && titles[4].indexOf("Time to pay a deposit 10 min") >= 0, titles[4])
            verify(titles[5].indexOf("Confirmations and sizes") >= 0 && titles[5].indexOf("Monero confirmations 3") >= 0, titles[5])
            compare(w.sendButton.text, "Open a market")
            closeDialog(w)
        }

        function test_curate_names_no_other_role() {
            const others = /\b(UseView|OperateView|RelayView|MarketsPage|MarketPage|DepositPage|RedeemPage|TokensPage|SettingsPage)\b/
            for (const file of ["CurateView", "CurateDashboardPage", "CurateParametersPage", "CurateBalancesPage", "CuratePage", "CurateOperatorsPage", "CurateDialog", "MarketWizard", "PlanSummary", "WizField", "TokenField", "CuratePendingCard", "OperatorsList", "CurateMarketPicker"]) {
                const text = top.readFile(Qt.resolvedUrl("../qml/" + file + ".qml"))
                verify(text.length > 100, file)
                verify(!others.test(text.replace(/^\s*\/\/.*$/gm, "")), file + " names another role's view")
            }
        }

        function init() {
            failOnWarning(/.*/)
        }
    }
    // The Deploy page: which programs are on LEZ, what each can do now and
    // why not, and the calls its buttons make. A page of its own under
    // Settings, outside the four roles.
    TestCase {
        name: "Deploy"
        when: windowShown

        function findChild(item, name) {
            if (item.objectName === name) return item
            for (let i = 0; i < item.children.length; ++i) {
                const r = findChild(item.children[i], name)
                if (r) return r
            }
            return null
        }

        // A fixture whose programs are in `states` ({ name: { ...fields } }),
        // the rest not deployed.
        function fixtureWith(states, ready) {
            const f = top.loadFixture()
            const base = f.calls.deploy_status
            const labels = { zxmr: "zXMR bridge", attestation: "Monero attestation", token: "Token program", ata: "Associated token account program" }
            base.ready = ready || { ok: true, reason: "" }
            base.programs = ["zxmr", "attestation", "token", "ata"].map(n => Object.assign({
                name: n, label: labels[n], state: "not_deployed", program: null, segments: null, path: null,
                elapsedMs: null, error: null, readError: null, check: null, initialized: null
            }, states[n] || {}))
            return f
        }

        function deployed(program, extra) {
            return Object.assign({ state: "deployed", program: program, segments: 15,
                                   check: { ok: true, code: "ok", imageId: "ab".repeat(32), immutable: true }, initialized: false }, extra || {})
        }

        function opened(fx) {
            const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            view.show("deploy")
            const page = findChild(view, "deployPage")
            tryVerify(() => page.status !== null, 2000)
            return { view: view, page: page }
        }

        function row(o, name) { return findChild(o.page, "deployRow_" + name) }
        function button(o, name, which) { return findChild(row(o, name), which) }

        // The button's two clicks: what it asks, and its confirmation.
        function press(o, name, which) { top.confirmClick(row(o, name), which) }

        function record(o) {
            const calls = []
            o.view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            return calls
        }

        function test_lists_the_four_programs_under_settings() {
            const o = opened(fixtureWith({}))
            compare(findChild(o.view, "screens").currentIndex, 5)
            verify(findChild(o.view, "sideSettings").current)
            compare(o.page.programs.map(p => p.name), ["zxmr", "attestation", "token", "ata"])
            for (const n of ["zxmr", "attestation", "token", "ata"]) verify(row(o, n) !== null, n)
            // Only the two with state start.
            verify(button(o, "zxmr", "initializeButton").visible)
            verify(button(o, "attestation", "initializeButton").visible)
            verify(!button(o, "token", "initializeButton").visible)
            verify(!button(o, "ata", "useButton").visible)
        }

        function test_settings_opens_it_and_saves_without_a_bridge() {
            const f = fixtureWith({})
            f.calls.get_config.programId = ""
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            // No bridge yet: Settings is the page, and it saves with an account alone.
            verify(view.settingsShown)
            const save = findChild(view, "settingsPage")
            verify(save.visible)
            // Deploy is under Advanced.
            const adv = findChild(view, "advanced")
            verify(!adv.expanded)
            findChild(view, "advancedToggle").activate()
            const deploy = findChild(view, "openDeployButton")
            tryVerify(() => deploy.visible, 1000)
            // Scrolled to, as it may stand below the test window.
            const flick = save.flickable.contentItem
            flick.contentY = Math.max(0, deploy.mapToItem(flick.contentItem, 0, 0).y - 100)
            mouseClick(deploy)
            verify(view.deployShown)
            compare(findChild(view, "screens").currentIndex, 5)
            // Settings in the sidebar takes the app back to it.
            mouseClick(findChild(view, "sideSettings"))
            verify(!view.deployShown)
        }

        function test_deploy_needs_the_folder_the_account_and_one_upload_at_a_time() {
            const o = opened(fixtureWith({ token: deployed("b1".repeat(32)) }))
            const b = name => button(o, name, "deployButton")
            compare(b("zxmr").reason, "Enter the folder with the program binaries.")
            compare(b("token").reason, "Already deployed.")
            findChild(o.page, "deployFolderField").text = "/guests/"
            compare(b("zxmr").reason, "")
            compare(b("ata").reason, "")
            verify(b("zxmr").possible)
            compare(b("token").reason, "Already deployed.")
            // Another program is uploading.
            o.view.client.fixture.calls.deploy_status.programs[3] = { name: "ata", label: "Associated token account program", state: "deploying",
                program: "b2".repeat(32), segments: 2, elapsedMs: 4500, error: null, readError: null, check: null, initialized: null }
            o.page.read()
            tryVerify(() => o.page.anyDeploying, 2000)
            compare(b("zxmr").reason, "A program is uploading: one at a time.")
            compare(findChild(row(o, "ata"), "deployProgress").text.indexOf("Uploading, 5 s so far") === 0, true)
            // No funds, no wallet: the module's reason.
            const no = opened(fixtureWith({}, { ok: false, reason: "The curator's account holds no LGO to pay fees with. Fund it first." }))
            findChild(no.page, "deployFolderField").text = "/guests"
            compare(button(no, "zxmr", "deployButton").reason, "The curator's account holds no LGO to pay fees with. Fund it first.")
            compare(findChild(no.page, "deployReady").text, "The curator's account holds no LGO to pay fees with. Fund it first.")
        }

        // What the file or the account stops is said in the question, where Confirm is greyed out.
        function test_deploy_is_not_confirmed_for_a_file_or_an_account_that_cannot_data() {
            const fund = "The curator's account has 1 LGO; this needs about 12 LGO for fees. Fund it first."
            return [
                { tag: "file", plan: { error: "The file /guests/ata.bin can't be read. Check the folder." }, why: "The file /guests/ata.bin can't be read. Check the folder." },
                { tag: "funds", plan: { segments: 2, transactions: 3, text: "It goes up in 2 parts.", reason: fund }, why: fund }
            ]
        }
        function test_deploy_is_not_confirmed_for_a_file_or_an_account_that_cannot(d) {
            const f = fixtureWith({})
            const good = f.calls.deploy_plan
            f.calls.deploy_plan = d.plan
            const o = opened(f)
            findChild(o.page, "deployFolderField").text = "/guests"
            const b = name => findChild(row(o, "ata"), "deployButton" + name)
            b("Ask").clicked()
            tryCompare(b("Detail"), "text", d.why, 2000)
            verify(!b("Confirm").enabled)
            // Cancel, and Deploy again reads it again.
            o.view.client.fixture.calls.deploy_plan = good
            b("Cancel").clicked()
            verify(b("Ask").enabled)
            b("Ask").clicked()
            tryVerify(() => b("Confirm").enabled, 2000)
            verify(b("Detail").text.indexOf("It goes up in 2 parts") > 0)
        }

        // The attestation is started by the relayer's account, the bridge by the curator's.
        function test_each_start_waits_for_the_account_that_signs_it() {
            const cfg = top.loadFixture().calls.get_config
            const att = top.loadFixture().modules.monero_attestation_module.get_config.attestation
            const states = { zxmr: deployed(cfg.programId), attestation: deployed(att), token: deployed("b1".repeat(32)), ata: deployed("b2".repeat(32)) }
            const curator = "Select the curator's account first (Curate, top of the page).", relayer = "Select the relayer's account first (Relay, top of the page)."
            const f = fixtureWith(states, { ok: false, reason: curator })
            const o = opened(f)
            compare(button(o, "zxmr", "initializeButton").reason, curator)
            compare(button(o, "attestation", "initializeButton").reason, "")
            const g = fixtureWith(states)
            g.calls.deploy_status.relayerReady = { ok: false, reason: relayer }
            const p = opened(g)
            compare(button(p, "zxmr", "initializeButton").reason, "")
            compare(button(p, "attestation", "initializeButton").reason, relayer)
            // Nothing is started while a program uploads: lez_core serves nothing else meanwhile.
            p.view.client.fixture.calls.deploy_status.programs[3].state = "deploying"
            p.page.read()
            tryVerify(() => p.page.anyDeploying, 2000)
            compare(button(p, "zxmr", "initializeButton").reason, "A program is uploading: start this once it is done.")
        }

        function test_deploy_sends_the_programs_file() {
            const o = opened(fixtureWith({}))
            const calls = record(o)
            findChild(o.page, "deployFolderField").text = "/guests/"
            const b = button(o, "ata", "deployButton")
            verify(b.possible)
            press(o, "ata", "deployButton")
            tryVerify(() => calls.some(c => c.m === "deploy"), 2000)
            const d = calls.find(c => c.m === "deploy")
            compare(d.a, ["ata", "/guests/ata.bin"])
            tryVerify(() => findChild(o.page, "deployMessage").visible, 2000)
            compare(findChild(o.page, "deployMessage").title, "Associated token account program: uploading 2 segments.")
            // A failed deploy is offered again, and says why.
            o.view.client.fixture.calls.deploy_status.programs[0] = { name: "zxmr", label: "zXMR bridge", state: "failed", program: "c1".repeat(32),
                segments: 40, elapsedMs: null, error: "lez_core: no answer", readError: null, check: null, initialized: null }
            o.page.read()
            tryVerify(() => button(o, "zxmr", "deployButton").text === "Deploy again", 2000)
            verify(button(o, "zxmr", "deployButton").possible)
            compare(findChild(row(o, "zxmr"), "deployState").text, "Failed")
        }

        function test_a_deploy_error_is_shown() {
            const f = fixtureWith({})
            f.calls.deploy = { error: "ata: cannot read /guests/ata.bin: No such file or directory" }
            const o = opened(f)
            findChild(o.page, "deployFolderField").text = "/guests"
            press(o, "ata", "deployButton")
            tryVerify(() => findChild(o.page, "deployError").visible, 2000)
            compare(findChild(o.page, "deployError").message, "ata: cannot read /guests/ata.bin: No such file or directory")
            verify(!findChild(o.page, "deployMessage").visible)
        }

        function test_initialize_waits_for_what_it_needs() {
            const cfg = top.loadFixture().calls.get_config
            const o = opened(fixtureWith({ zxmr: deployed(cfg.programId) }))
            const init = () => button(o, "zxmr", "initializeButton")
            compare(init().reason, "Deploy the token and associated token programs first: the bridge calls them.")
            // The programs are there, but Settings holds another bridge.
            const f = fixtureWith({ zxmr: deployed("c1".repeat(32)), token: deployed("b1".repeat(32)), ata: deployed("b2".repeat(32)) })
            const p = opened(f)
            compare(button(p, "zxmr", "initializeButton").reason, "Use it in Settings first: the bridge in Settings is the one that is started.")
            compare(button(p, "zxmr", "useButton").reason, "")
            // Settings hold it: it starts, with the programs this module deployed.
            const q = opened(fixtureWith({ zxmr: deployed(cfg.programId), token: deployed("b1".repeat(32)), ata: deployed("b2".repeat(32)) }))
            const calls = record(q)
            compare(button(q, "zxmr", "initializeButton").reason, "")
            compare(button(q, "zxmr", "useButton").reason, "Settings already hold it.")
            press(q, "zxmr", "initializeButton")
            tryVerify(() => calls.some(c => c.m === "initialize"), 2000)
            compare(calls.find(c => c.m === "initialize").a, ["", ""])
            tryVerify(() => findChild(q.page, "deployMessage").visible, 2000)
            compare(findChild(q.page, "deployMessage").title, "zXMR bridge is started.")
            // Started already.
            const r = opened(fixtureWith({ zxmr: Object.assign(deployed(cfg.programId), { initialized: true }), token: deployed("b1".repeat(32)), ata: deployed("b2".repeat(32)) }))
            compare(button(r, "zxmr", "initializeButton").reason, "Already started.")
            compare(row(r, "zxmr").subtitle, "Deployed and started.")
        }

        function test_the_attestation_starts_from_a_checkpoint() {
            const cfg = top.loadFixture().modules.monero_attestation_module.get_config
            const o = opened(fixtureWith({ attestation: deployed(cfg.attestation) }))
            const calls = record(o)
            const card = findChild(o.page, "attestationStart")
            verify(card.visible)
            compare(button(o, "attestation", "initializeButton").reason, "")
            press(o, "attestation", "initializeButton")
            tryVerify(() => calls.some(c => c.m === "monero_attestation_module.initialize"), 2000)
            compare(calls.find(c => c.m === "monero_attestation_module.initialize").a, ["", "unchecked"])
            tryVerify(() => findChild(o.page, "deployMessage").visible, 2000)
            // Fraud proofs need their parameters as JSON.
            findChild(o.page, "powMode").currentIndex = 1
            compare(button(o, "attestation", "initializeButton").reason, "The fraud-proof parameters are not JSON.")
            findChild(o.page, "powJson").text = "{ \"FraudProof\": {} }"
            compare(button(o, "attestation", "initializeButton").reason, "")
            findChild(o.page, "checkpointField").text = " 0a0b "
            press(o, "attestation", "initializeButton")
            tryVerify(() => calls.filter(c => c.m === "monero_attestation_module.initialize").length === 2, 2000)
            compare(calls.filter(c => c.m === "monero_attestation_module.initialize")[1].a, ["0a0b", "{ \"FraudProof\": {} }"])
            // Started: no card.
            const done = opened(fixtureWith({ attestation: deployed(cfg.attestation, { initialized: true }) }))
            verify(!findChild(done.page, "attestationStart").visible)
            // Not the attestation Settings hold.
            const other = opened(fixtureWith({ attestation: deployed("d1".repeat(32)) }))
            compare(button(other, "attestation", "initializeButton").reason, "Use it in Settings first: the attestation in Settings is the one that is started.")
        }

        // A build that passes because Settings name its image id is the network's own, not the reviewed one.
        function test_a_build_accepted_by_settings_is_not_called_reviewed() {
            const check = from => ({ check: { ok: true, code: "ok", imageId: "ab".repeat(32), immutable: true, expectedFrom: from } })
            const o = opened(fixtureWith({ zxmr: deployed("c1".repeat(32), check("override")), attestation: deployed("d1".repeat(32), check("shipped")) }))
            compare(o.page.checkLine(o.page.byName("zxmr")), { text: "This network's own build, not the reviewed one", tone: "wait" })
            compare(o.page.checkLine(o.page.byName("attestation")), { text: "The reviewed build", tone: "ok" })
        }

        // A devnet's own build is used under its own image id, which Settings then hold.
        function test_use_in_settings_takes_a_devnets_own_image_id() {
            const own = { check: { ok: false, code: "wrong_image_id", imageId: "9f".repeat(32), immutable: true, expected: "ab".repeat(32) } }
            const o = opened(fixtureWith({ zxmr: deployed("c1".repeat(32), own), attestation: deployed("d1".repeat(32), own) }))
            const calls = record(o)
            compare(row(o, "zxmr").subtitle, "Deployed.")
            verify(o.page.checkLine(o.page.byName("zxmr")).text.indexOf("Not the reviewed build: a devnet's own, image id 9f9f9f") === 0)
            button(o, "zxmr", "useButton").clicked()
            tryVerify(() => calls.some(c => c.m === "configure"), 2000)
            const z = JSON.parse(calls.find(c => c.m === "configure").a[0])
            compare(z.programId, "c1".repeat(32))
            compare(z.expectedImageId, "9f".repeat(32))
            tryVerify(() => calls.some(c => c.m === "monero_attestation_module.configure"), 2000)
            button(o, "attestation", "useButton").clicked()
            tryVerify(() => calls.filter(c => c.m === "monero_attestation_module.configure").length === 2, 2000)
            const a = JSON.parse(calls.filter(c => c.m === "monero_attestation_module.configure")[1].a[0])
            compare(a.attestation, "d1".repeat(32))
            compare(a.expectedImageId, "9f".repeat(32))
        }

        // The id of a program whose upload this page followed to the end goes to Settings by itself.
        function test_a_finished_upload_fills_settings() {
            const f = fixtureWith({ zxmr: { state: "deploying", program: "c1".repeat(32), segments: 40, elapsedMs: 1000 } })
            const o = opened(f)
            const calls = record(o)
            verify(o.page.anyDeploying)
            o.view.client.fixture.calls.deploy_status.programs[0] = Object.assign({ name: "zxmr", label: "zXMR bridge" }, deployed("c1".repeat(32), { check: { ok: false, code: "wrong_image_id", imageId: "9f".repeat(32), immutable: true } }))
            o.page.read()
            tryVerify(() => calls.some(c => c.m === "configure"), 3000)
            const z = JSON.parse(calls.find(c => c.m === "configure").a[0])
            compare([z.programId, z.expectedImageId], ["c1".repeat(32), "9f".repeat(32)])
            // A program that was deployed before the page opened is not touched.
            const p = opened(fixtureWith({ zxmr: deployed("c2".repeat(32)) }))
            const more = record(p)
            p.page.read()
            wait(300)
            compare(more.filter(c => c.m === "configure").length, 0)
        }

        // The page is its own component: no other view, no role's page.
        function test_deploy_names_no_role() {
            const code = top.readFile(Qt.resolvedUrl("../qml/DeployPage.qml")).replace(/^\s*\/\/.*$/gm, "")
            verify(code.length > 1000)
            verify(!/\b(UseView|OperateView|CurateView|RelayView|MarketsPage|MarketPage|DepositPage|RedeemPage|TokensPage|SettingsPage)\b/.test(code))
        }

        // ---- the wizard's "Copy link" next to "How this works" ----
        Component { id: wizFieldComp; WizField { objectName: "cl"; label: "x"; doc: "https://example.org/docs/p.md#k" } }
        TextEdit { id: pasteHelper; visible: false }

        function test_wiz_field_copy_link_copies_the_doc_url_and_says_copied() {
            const f = createTemporaryObject(wizFieldComp, top, { width: 400 })
            verify(f)
            const copy = findChild(f, "clCopyDoc")
            verify(copy && copy.visible)
            compare(copy.text, "Copy link")
            verify(f.docLink.visible)
            compare(f.docLink.text.indexOf("How this works"), 0)
            const w = copy.width
            copy.activate()
            compare(copy.text, "Copied")
            compare(copy.width, w)
            pasteHelper.text = ""
            pasteHelper.paste()
            if (pasteHelper.text !== "") compare(pasteHelper.text, "https://example.org/docs/p.md#k")
            tryVerify(() => copy.text === "Copy link", 4000)
            compare(copy.width, w)
        }

        // At touch density LogosLink pads by the width of its text: the width holds there too.
        function test_wiz_field_copy_link_keeps_its_width_at_touch() {
            Theme.viewWidth = 390
            const f = createTemporaryObject(wizFieldComp, top, { width: 390 })
            const copy = findChild(f, "clCopyDoc")
            const touch = Theme.touch
            const w = copy.width
            copy.activate()
            const after = copy.width
            wait(50)
            const settled = copy.width
            Theme.viewWidth = 0
            verify(touch)
            verify(w >= Theme.size.touchTarget)
            compare([after, settled], [w, w])
        }

        function test_wiz_field_without_a_doc_has_no_copy_link() {
            const f = createTemporaryObject(wizFieldComp, top, { width: 400, doc: "" })
            verify(!findChild(f, "clCopyDoc").visible)
        }

        function init() {
            failOnWarning(/.*/)
        }
    }

    // What zXMR spends from the person's LEZ account: each click that sends says so first, with what it
    // costs, and sends nothing before it is confirmed; the switches that send from then on ask too.
    TestCase {
        name: "Spending"
        when: windowShown

        readonly property string fee: "About 0.027 LGO in LEZ fees at the current price."
        readonly property string you: "you · 3eHkM3…11jV"

        function find(item, name) { return top.findIn(item, name) }

        function opened(f, screen) {
            const view = createTemporaryObject(mainComponent, top, { fixture: f, width: 1280, height: 1600 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const calls = []
            view.client.calling.connect((m, a) => calls.push({ m: m, a: a }))
            view.show(screen)
            return { view: view, calls: calls, count: m => calls.filter(c => c.m === m).length, args: m => calls.find(c => c.m === m).a }
        }

        // On a FraudProof attestation, as a staked relayer with `pending` headers not final yet.
        function relayer(pending) {
            const f = top.fraudFixture()
            f.modules.monero_attestation_module.relayer = { relayer: "27", staked: true, amount: "3200000000", status: "active",
                                                            pending: pending, claimed: 5, finalized: 3, actsFor: null }
            return f
        }

        // The button `name` asks: it reads the fee of `spend` once and says it under `says`, sends nothing
        // (`send` is the call that would) on Cancel, and sends once when confirmed.
        function asksFirst(o, name, send, says, spend) {
            const ask = find(o.view, name + "Ask"), detail = find(o.view, name + "Detail"), line = find(o.view, name + "Fee")
            tryVerify(() => ask.enabled, 2000, name + ": " + find(o.view, name).why)
            const before = o.count("spend_estimate")
            verify(!line.visible)
            ask.clicked()
            verify(detail.visible && line.visible)
            for (const words of says) verify(detail.text.indexOf(words) >= 0, detail.text)
            tryCompare(line, "text", fee, 2000)
            compare(o.count("spend_estimate"), before + 1, "read once")
            compare(JSON.parse(o.calls.filter(c => c.m === "spend_estimate")[before].a[0]).items, spend)
            find(o.view, name + "Cancel").clicked()
            verify(!detail.visible && !line.visible)
            compare(o.count(send), 0, "nothing is sent before it is confirmed")
            ask.clicked()
            find(o.view, name + "Confirm").clicked()
            tryVerify(() => o.count(send) === 1, 2000)
        }

        function test_push_missing_headers() {
            const o = opened(relayer(0), "headers")
            tryVerify(() => o.view.client.standing !== null, 2000)
            asksFirst(o, "pushButton", "monero_attestation_module.push_headers",
                      ["Your node sends 1 LEZ transaction, signed by " + you, "puts 4 headers on LEZ, up to height 3,412,090", "another fee"],
                      [{ spend: "claim_batch", count: 1 }, { spend: "claim_header", count: 4 }])
        }

        // The card's own Cancel stops a push that runs: it is not beside the question's.
        function test_one_cancel_at_a_time() {
            const o = opened(top.loadFixture(), "headers")
            tryVerify(() => find(o.view, "pushButtonAsk").enabled, 2000)
            verify(find(o.view, "pushCancelButton").visible)
            find(o.view, "pushButtonAsk").clicked()
            verify(!find(o.view, "pushCancelButton").visible)
            find(o.view, "pushButtonCancel").clicked()
            verify(find(o.view, "pushCancelButton").visible)
        }

        // On an Unchecked attestation each header is a transaction, and final at once.
        function test_push_missing_headers_unchecked() {
            const o = opened(top.loadFixture(), "headers")
            asksFirst(o, "pushButton", "monero_attestation_module.push_headers", ["4 LEZ transactions", "4 headers"],
                      [{ spend: "submit_header", count: 4 }])
            verify(!find(o.view, "finalizeButton").visible)
        }

        // The price of LEZ's fees is not read: the confirmation says there is a fee, and still goes on.
        function test_a_fee_that_is_not_known_is_said() {
            const f = top.loadFixture()
            f.calls.spend_estimate = { error: "zxmr_module did not answer (timeout)" }
            const o = opened(f, "headers")
            tryVerify(() => find(o.view, "pushButtonAsk").enabled, 2000)
            find(o.view, "pushButtonAsk").clicked()
            tryCompare(find(o.view, "pushButtonFee"), "text", "LEZ charges a fee for this. The current price could not be read.", 2000)
            verify(find(o.view, "pushButtonConfirm").enabled)
        }

        // The switch stays where it is until the person turned it on in the dialog, which says what the
        // node then sends, how often, from which account and until when.
        function test_automatic_pushing_asks_first() {
            const f = relayer(0)
            f.calls.spend_estimate.answers[JSON.stringify({ items: [{ spend: "claim_batch", count: 720 }, { spend: "claim_header", count: 720 },
                { spend: "finalize_batch", count: 720 }, { spend: "finalize_header", count: 720 }] })] = { fee: "19000000000", amount: "19 LGO", text: "" }
            const o = opened(f, "headers")
            tryVerify(() => o.view.client.standing !== null && find(o.view, "pushCard").missing === 4, 2000)
            const sw = find(o.view, "autoRelaySwitch"), dialog = find(o.view, "pushCard").autoDialog
            tryVerify(() => sw.enabled, 2000)
            compare(o.count("spend_estimate"), 0)
            sw.toggle()
            sw.toggled()
            tryVerify(() => dialog.opened, 2000)
            verify(!sw.checked)
            compare(o.count("monero_attestation_module.configure"), 0)
            verify(/claims the header of each new Monero block on LEZ, and finalizes each one/.test(dialog.message), dialog.message)
            verify(/about 720 blocks a day/.test(dialog.message), dialog.message)
            tryCompare(find(dialog.body, "autoRelayDailyFee"), "text", "That is about 19 LGO a day in LEZ fees at the current price.", 2000)
            tryCompare(find(dialog.body, "autoRelayCatchUpFee"), "text", "First it catches up: 4 headers are missing now, about 0.027 LGO in fees.", 2000)
            const hot = find(dialog.body, "confirmAutoRelayHot").text
            for (const words of [you, "without asking you", "hot wallet", "after a restart"]) verify(hot.indexOf(words) >= 0, hot)
            dialog.leftActions[0].clicked()
            tryVerify(() => !dialog.visible, 2000)
            verify(!sw.checked)
            compare(o.count("monero_attestation_module.configure"), 0, "Cancel changes nothing")
            sw.toggle()
            sw.toggled()
            dialog.rightActions[0].clicked()
            tryVerify(() => sw.checked && !dialog.visible, 2000)
            compare(JSON.parse(o.args("monero_attestation_module.configure")[0]).autoRelay, true)
            // Off again at once, with no question.
            sw.toggle()
            sw.toggled()
            verify(!dialog.visible)
            tryVerify(() => o.count("monero_attestation_module.configure") === 2 && !sw.checked, 2000)
        }

        // Headers pushed by hand are finalized by hand.
        function test_finalize_ready_headers() {
            const f = relayer(3)
            const spend = [{ spend: "finalize_batch", count: 1 }, { spend: "finalize_header", count: 2 }]
            f.calls.finalize_ready = { pending: 3, ready: 2, transactions: 1, spend: spend, button: "Finalize 2 ready headers", reason: "", nextAt: null }
            const o = opened(f, "headers")
            const button = find(o.view, "finalizeButton")
            tryVerify(() => button.visible, 2000)
            compare(find(o.view, "finalizeButtonAsk").text, "Finalize 2 ready headers")
            asksFirst(o, "finalizeButton", "finalize_headers", ["1 LEZ transaction, signed by " + you, "Your stake can be withdrawn"], spend)
            tryVerify(() => /Finalized 2 headers\./.test(find(o.view, "pushDone").text), 2000)
            // Automatic pushing finalizes them itself.
            o.view.client.attestationConfig = Object.assign({}, o.view.client.attestationConfig, { autoRelay: true })
            tryVerify(() => !button.visible, 2000)
        }

        function test_finalize_waits_for_the_window() {
            const f = relayer(3)
            f.calls.finalize_ready = { pending: 3, ready: 0, transactions: 0, spend: [], button: "Finalize ready headers",
                                       reason: "The first is ready in 3 min.", nextAt: 1797040980000 }
            const o = opened(f, "headers")
            tryVerify(() => find(o.view, "finalizeButton").visible, 2000)
            verify(!find(o.view, "finalizeButtonAsk").enabled)
            compare(find(o.view, "finalizeButtonReason").text, "The first is ready in 3 min.")
        }

        // The same for a page whose question is a dialog: `open` is the button, `says` its message.
        function dialogAsksFirst(o, open, dialog, line, send, says, spend) {
            open()
            tryVerify(() => dialog.opened, 2000)
            for (const words of says) verify(dialog.message.indexOf(words) >= 0, dialog.message)
            tryCompare(find(dialog.body, line), "text", fee, 2000)
            compare(o.count("spend_estimate"), 1, "read once")
            compare(JSON.parse(o.args("spend_estimate")[0]).items, spend)
            dialog.leftActions[0].clicked()
            tryVerify(() => !dialog.visible, 2000)
            compare(o.count(send), 0, "nothing is sent before it is confirmed")
            open()
            tryVerify(() => dialog.opened, 2000)
            dialog.rightActions[0].clicked()
            tryVerify(() => o.count(send) === 1, 2000)
        }

        function test_stakes_data() {
            const since = 1797069600000 - 30 * 3600 * 1000
            return [
                { tag: "stake", relayer: { staked: false }, says: ["3.2 LGO move from your account " + you] },
                { tag: "unstake", relayer: { status: "active" }, says: ["Your stake of 3.2 LGO", you] },
                { tag: "withdraw", relayer: { status: "leaving", since: since }, says: ["3.2 LGO move from the attestation back to your account " + you] }
            ]
        }

        function test_stakes(row) {
            const f = relayer(0)
            Object.assign(f.modules.monero_attestation_module.relayer, row.relayer)
            const o = opened(f, "stakes")
            const button = find(o.view, row.tag + "Button")
            tryVerify(() => button.possible, 2000, button.why)
            const dialog = find(o.view, "relayView").stakesPage[row.tag + "Dialog"]
            dialogAsksFirst(o, () => button.clicked(), dialog, dialog.objectName + "Fee", "monero_attestation_module." + row.tag, row.says, [{ spend: row.tag }])
        }

        readonly property string poster: "Account EWaw · EWawNE…HDBY"

        function oracle(tweak) {
            const f = top.loadFixture()
            top.asAll(f, f.personas.feed)
            if (tweak) tweak(f)
            const o = opened(f, "oracle")
            tryVerify(() => find(o.view, "oraclePage").feeds.length === 5, 2000)
            return o
        }

        function test_create_a_feed() {
            const o = opened(top.loadFixture(), "oracle")
            asksFirst(o, "oracleCreate", "feed_create", ["a feed of the price of XMR in LGO (native)", "signed by " + you], [{ spend: "feed_create" }])
        }

        function test_post_a_price() {
            const o = oracle()
            const page = find(o.view, "oraclePage")
            dialogAsksFirst(o, () => find(o.view, "oraclePost0").clicked(), page.postDialog, "confirmOraclePostFee", "feed_post",
                            ["signed from your account " + poster], [{ spend: "feed_post" }])
        }

        // Keep fresh automatically: on only once the dialog said what it posts, how often and for how much.
        function test_keeping_a_feed_fresh_asks_first() {
            const o = oracle(function (f) {
                f.calls.oracle_status.feeds[0].refreshAfterMs = 1800000
                f.calls.spend_estimate.answers[JSON.stringify({ items: [{ spend: "feed_post", count: 48 }] })] = { fee: "1300000000", amount: "1.3 LGO", text: "" }
            })
            const sw = find(o.view, "oracleKeep0"), dialog = find(o.view, "oraclePage").keepDialog
            find(o.view, "oraclePrice0").text = "171"
            sw.checked = true
            sw.toggled()
            tryVerify(() => dialog.opened, 2000)
            verify(!sw.checked)
            for (const words of ["each time it is 30 min old", "It posts 171 USDL"]) verify(dialog.message.indexOf(words) >= 0, dialog.message)
            tryCompare(find(dialog.body, "oracleKeepFee"), "text", "Each post costs about 0.027 LGO in LEZ fees at the current price.", 2000)
            tryCompare(find(dialog.body, "oracleKeepDailyFee"), "text", "That is about 48 posts a day, 1.3 LGO in all.", 2000)
            const hot = find(dialog.body, "confirmOracleKeepHot").text
            for (const words of [poster, "without asking you", "after a restart"]) verify(hot.indexOf(words) >= 0, hot)
            dialog.leftActions[0].clicked()
            tryVerify(() => !dialog.visible, 2000)
            verify(!sw.checked)
            compare(o.count("oracle_keep_fresh"), 0, "Cancel changes nothing")
            // Refused: the reason is in the dialog, and the switch stays.
            o.view.client.fixture.calls.oracle_keep_fresh = { error: "the feed is not yours" }
            sw.checked = true
            sw.toggled()
            tryVerify(() => dialog.opened, 2000)
            dialog.rightActions[0].clicked()
            tryCompare(find(dialog.body, "confirmOracleKeepError"), "text", "the feed is not yours", 2000)
            verify(dialog.opened && !sw.checked)
        }

        // What the node posted by itself, in the module's words; nothing where it posted nothing.
        function test_what_the_node_posted_is_said() {
            const said = "Posted 14 times since your node started, last 12 min ago. Fees: 0.021 LGO."
            const o = oracle(f => f.calls.oracle_status.feeds[1].autoPosted = { count: 14, lastAt: f.now - 720000, text: said })
            tryVerify(() => find(o.view, "oracleAutoPosted1").visible, 2000)
            compare(find(o.view, "oracleAutoPosted1").text, said)
            verify(!find(o.view, "oracleAutoPosted0").visible)
        }

        // The Deploy page with the four programs in `states`, the rest of each as the demo has it.
        function deploying(states) {
            const f = top.loadFixture()
            f.calls.deploy_status.ready = { ok: true, reason: "" }
            f.calls.deploy_status.programs = ["zxmr", "attestation", "token", "ata"].map(n => Object.assign({
                name: n, label: n, state: "not_deployed", program: null, segments: null, path: null,
                elapsedMs: null, error: null, readError: null, check: null, initialized: null }, states[n] || {}))
            const o = opened(f, "deploy")
            tryVerify(() => find(o.view, "deployPage").status !== null, 2000)
            return o
        }

        // It says how many transactions the file is, and prices its segments.
        function test_deploy() {
            const o = deploying({})
            find(o.view, "deployFolderField").text = "/guests"
            const row = find(o.view, "deployRow_ata")
            tryVerify(() => find(row, "deployButtonAsk").enabled, 2000)
            compare(o.count("deploy_plan"), 0)
            find(row, "deployButtonAsk").clicked()
            const detail = find(row, "deployButtonDetail")
            tryVerify(() => detail.text.indexOf("in 3 LEZ transactions: one for each part and one that finishes it") >= 0, 2000, detail.text)
            verify(detail.text.indexOf("signed by " + you) >= 0, detail.text)
            compare(o.args("deploy_plan"), ["/guests/ata.bin"])
            tryVerify(() => o.count("spend_estimate") > 0, 2000)
            compare(JSON.parse(o.args("spend_estimate")[0]).items, [{ spend: "deploy_segment", count: 2 }])
            verify(find(row, "deployButtonFee").visible)
            find(row, "deployButtonCancel").clicked()
            verify(!detail.visible)
            compare(o.count("deploy"), 0, "nothing is sent before it is confirmed")
            top.confirmClick(row, "deployButton")
            tryVerify(() => o.count("deploy") === 1, 2000)
        }

        function test_start_a_program_data() {
            return [
                { tag: "zxmr", send: "initialize", spend: "start_bridge" },
                { tag: "attestation", send: "monero_attestation_module.initialize", spend: "start_attestation" }
            ]
        }

        function test_start_a_program(data) {
            const f = top.loadFixture(), on = id => ({ state: "deployed", program: id, check: { ok: true, code: "ok" }, initialized: false })
            const o = deploying({ zxmr: on(f.calls.get_config.programId), attestation: on(f.modules.monero_attestation_module.get_config.attestation),
                                  token: on("b1".repeat(32)), ata: on("b2".repeat(32)) })
            asksFirst({ view: find(o.view, "deployRow_" + data.tag), calls: o.calls, count: o.count }, "initializeButton", data.send,
                      ["one LEZ transaction", "signed by " + you], [{ spend: data.spend }])
        }

        // Each click of Use that sends to LEZ, or that goes on to a proof there.
        function test_use_data() {
            const paid = "b3b6".repeat(16)
            const type = fields => view => { for (const k of Object.keys(fields)) find(view, k).text = fields[k] }
            // Past every deadline, as the module then says.
            const late = view => {
                view.client.fixture.curateCalls.use_view["[{}]"].claims = { deposits: { "15": { reason: "" } }, redemptions: { "19": { reason: "" } } }
                view.client.now = 5000000000000
            }
            return [
                { tag: "reserve", screen: "market/1", name: "reserveButton", send: "submit", spend: "request_deposit",
                  says: ["bond of 20.73 USDL is locked now, out of " + you] },
                { tag: "pay from the wallet", screen: "deposit/17", name: "payWalletButton", send: "zxmr_ui.payDeposit", spend: "prove_deposit",
                  says: ["exactly 2.5 XMR", "proves it on LEZ, signed by " + you + ", without asking again"] },
                { tag: "prove", screen: "deposit/17", name: "proveButton", send: "zxmr_ui.proveWithKey", spend: "prove_deposit", says: ["signed by " + you],
                  set: type({ txidField: paid, txKeyField: "ab".repeat(32) }) },
                { tag: "ask for the key", screen: "deposit/17", name: "askKeyButton", send: "zxmr_ui.proveTxid", spend: "prove_deposit",
                  says: ["proves the payment on LEZ, signed by " + you + ", without asking again"], set: type({ txidField: paid }) },
                { tag: "prove again", screen: "deposit/17", name: "proveAgainButton", send: "zxmr_ui.prove", spend: "prove_deposit", says: ["signed by " + you],
                  set: view => view.client.backend.proofsJson = JSON.stringify({ 17: { deposit: 17, step: "prove", state: "failed", wallet: "main", requestId: "s4",
                                                                              txid: paid, error: "3 confirmations, 10 needed", keyHeld: true } }) },
                { tag: "a deposit's collateral", screen: "deposit/15", name: "takeCollateralButton", send: "submit", spend: "claim_deposit_default",
                  says: ["instead of receiving", "signed by " + you], set: late },
                { tag: "a redemption's collateral", screen: "redeem", name: "takeCollateral", send: "submit", spend: "claim_redemption_default",
                  says: ["instead of in XMR", "signed by " + you], set: late },
                { tag: "burn", screen: "redeem", name: "burnButton", send: "submit", spend: "request_redemption", says: ["for good"] }
            ]
        }

        function test_use(row) {
            const o = opened(top.loadFixture(), row.screen)
            if (row.set) row.set(o.view)
            let name = row.name
            if (name === "takeCollateral") name += o.view.client.mine(o.view.client.redemptions, "user").find(r => Z.tag(r.status) === "Pending").id
            asksFirst(o, name, row.send, row.says, [{ spend: row.spend }])
        }

        // The questions that were there already say the fee as well: an operator's, a curator's, a challenger's.
        function test_an_operators_question_says_the_fee() {
            const f = top.loadFixture()
            top.asAll(f, f.personas.operate)
            const o = opened(f, "operate")
            o.view.show("operate/parameters")
            tryVerify(() => find(o.view, "toggleAcceptingAsk") !== null, 2000)
            asksFirst(o, "toggleAccepting", "submit", ["New deposits"], [{ spend: "set_accepting_deposits" }])
        }

        function test_a_challenge_says_the_fee() {
            const f = top.fraudFixture()
            const o = opened(f, "disputes")
            tryVerify(() => find(o.view, "challengeButton0") !== null && find(o.view, "challengeButton0").enabled, 2000)
            dialogAsksFirst(o, () => find(o.view, "challengeButton0").clicked(), find(o.view, "relayView").challengeDialog, "confirmChallengeFee",
                            "monero_attestation_module.challenge", ["5.2 LGO"], [{ spend: "challenge" }])
        }

        function init() { failOnWarning(/.*/) }
    }
}
