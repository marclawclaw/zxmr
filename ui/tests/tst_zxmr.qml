import QtQuick
import QtTest

import "../qml"
import "../qml/Zxmr.js" as Z

// The view against a fixture in place of zxmr_module, and the arithmetic and
// encodings it does itself. Run with qmltestrunner (tests/run.sh).
Item {
    id: top
    width: 1280
    height: 1000

    function loadFixture() {
        const xhr = new XMLHttpRequest()
        xhr.open("GET", Qt.resolvedUrl("fixtures/demo.json"), false)
        xhr.send()
        return JSON.parse(xhr.responseText)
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

        // The mock's numbers: 2.5 XMR at 165.80 USDL, bond 5%, fees 0.3% and 0.1%.
        function test_deposit_quote() {
            const f = top.loadFixture()
            const m = f.calls.records.market.find(r => r.id === 1), v = f.calls.records.vault.find(r => r.id === 4)
            const q = Z.depositQuote("2500000000000", v, m)
            compare(q.bond, 20725000)          // 20.725 USDL, rounded up
            compare(q.fee, 1243500)
            compare(q.curatorFee, 414500)
            verify(Math.abs(Z.vaultRatio(v, m) - 1.762) < 0.001)
        }
    }

    Component { id: clientComponent; ZxmrClient {} }
    Component { id: mainComponent; Main {} }

    TestCase {
        name: "ZxmrClient"
        when: windowShown

        function test_refresh_reads_every_record() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            const calls = []
            c.calling.connect((m, a) => calls.push(m + (a.length ? " " + a.join(" ") : "")))
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            compare(c.error, "")
            compare(c.markets.map(m => m.id), [1, 5, 6, 8])
            compare(c.vaults.length, 9)
            compare(c.deposits.map(d => d.id), [14, 15, 17, 18])
            compare(c.redemptions.length, 4)
            compare(c.mine(c.deposits, "user").length, 3)
            // One call lists every record; then each market's token.
            // The attestation from monero_attestation_module, as it is configured.
            compare(calls.slice(0, 5), ["get_config", "state", "monero_attestation_module.get_config",
                                        "monero_attestation_module.attestation ", "records"])
            compare(calls.slice(5).sort(), ["token 1 ", "token 5 ", "token 6 ", "token 8 "])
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
        // monero_attestation_module, keeping that module's relaying account.
        function test_configure_sets_both_modules() {
            const c = createTemporaryObject(clientComponent, top, { fixture: top.loadFixture() })
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            const calls = []
            c.calling.connect((m, a) => calls.push([m, a]))
            let done = null
            const cfg = { network: "stagenet", programId: "ab".repeat(32), stateAccount: "", account: "cd".repeat(32) }
            c.configure(cfg, "ef".repeat(32), e => done = e)
            tryVerify(() => done !== null, 5000)
            compare(done, "")
            compare(calls[0][0], "configure")
            compare(JSON.parse(calls[0][1][0]), cfg)
            compare(calls[1][0], "monero_attestation_module.configure")
            compare(JSON.parse(calls[1][1][0]), {
                network: "stagenet",
                account: "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0",
                attestation: "ef".repeat(32)
            })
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

        function test_unconfigured_reads_nothing_more() {
            const f = top.loadFixture()
            f.calls.get_config = { network: "regtest", programId: "", account: "" }
            const c = createTemporaryObject(clientComponent, top, { fixture: f })
            const calls = []
            c.calling.connect(m => calls.push(m))
            c.refresh()
            tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
            verify(!c.configured)
            compare(calls, ["get_config"])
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

        function test_mint_submits_request_deposit() {
            const view = createTemporaryObject(mainComponent, top, { fixture: top.loadFixture(), width: 1280, height: 1000 })
            tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
            const sent = []
            view.client.calling.connect((m, a) => { if (m === "submit") sent.push(a[0]) })
            view.show("market/1")
            const button = findChild(view, "reserveButton")
            verify(button)
            tryVerify(() => button.visible && button.enabled, 2000)
            mouseClick(button)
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
            const button = findChild(view, "burnButton")
            verify(button)
            tryVerify(() => button.visible && button.enabled, 2000)
            mouseClick(button)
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
                for (const persona of [null, "operate", "curate"]) {
                    const fx = JSON.parse(JSON.stringify(f))
                    if (persona) fx.calls.get_config.account = fx.personas[persona]
                    const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: width, height: 1000 })
                    tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
                    compare(view.sideShown, width === 1280)
                    compare(findChild(view, "sidebar").visible, width === 1280)
                    compare(findChild(view, "switcher").visible, width !== 1280)
                    for (const s of ["markets", "market/1", "market/8", "deposits", "deposit/14", "deposit/15", "redeem", "tokens", "operate", "curate", "relay", "settings"]) {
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
            compare(view.pages.length, 1)
            tryVerify(() => findChild(view, "sidePage1") === null, 1000)
            mouseClick(findChild(view, "sideSettings"))
            compare(screens.currentIndex, 4)
            verify(!findChild(view, "sidePage0").current)
            clickPage(view, "sidePage0")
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
            // One page: no row of pages.
            verify(!findChild(view, "topPage0").parent.visible)
            mouseClick(findChild(view, "topSettings"))
            compare(screens.currentIndex, 4)
            mouseClick(findChild(view, "topSettings"))
            compare(screens.currentIndex, 2)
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
            verify(findChild(view, row.prefix + "SetupNote").visible)
            if (row.prefix === "side") {
                verify(!findChild(view, "sidePage1").enabled)
                verify(findChild(view, "sideSettings").current)
            }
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
}
