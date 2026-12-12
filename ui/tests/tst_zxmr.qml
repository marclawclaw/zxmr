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
                { tag: "mainnet standard (crates/zxmr-monero/tests/payment.rs)", network: "Mainnet", sub: false,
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
            compare(calls.slice(0, 4), ["get_config", "state", "attestation", "records"])
            compare(calls.slice(4).sort(), ["token 1 ", "token 5 ", "token 6 ", "token 8 "])
            compare(c.tokenOfMarket(1).definition, "5f238b312814571bd90648320265180153341962aeea2fec41ac4148c2e4767a")
            verify(c.tokenOfMarket(1).holdingExists)
            compare(Z.xmr(c.tokenOfMarket(1).balance, 2), "4.75")
            // Records as the module writes them: hex accounts, amounts above
            // 2^53 exact as strings.
            compare(typeof c.vaults[0].operator, "string")
            compare(typeof c.vaults[0].collateral, "string")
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

        function test_every_screen_loads() {
            const f = top.loadFixture()
            for (const persona of [null, "operate", "curate"]) {
                const fx = JSON.parse(JSON.stringify(f))
                if (persona) fx.calls.get_config.account = fx.personas[persona]
                const view = createTemporaryObject(mainComponent, top, { fixture: fx, width: 1280, height: 1000 })
                tryVerify(() => view.client.refreshedAt > 0 && !view.client.loading, 5000)
                for (const s of ["markets", "market/1", "market/8", "deposits", "deposit/14", "deposit/15", "redeem", "tokens", "operate", "curate", "relay", "settings"]) {
                    view.show(s)
                    wait(20)
                }
            }
        }

        function init() {
            failOnWarning(/.*/)
        }
    }
}
