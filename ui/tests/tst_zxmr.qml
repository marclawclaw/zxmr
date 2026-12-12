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

        function test_header_rows() {
            const tip = { height: 10, hash: "aa", prev: "99", timestamp: 1000 }
            const headers = [8, 9, 10, 11, 12, 7].map(h => ({ height: h, hash: h === 9 ? "99" : h === 10 ? "aa" : "h" + h, timestamp: 900 + h }))
            const placed = { "8": { blockHash: "h8" }, "7": { error: "the attestation does not place it: UnknownBlock" } }
            const suspicious = [{ kind: "header", height: 12, blockHash: "ff", claimHash: "c1", challengeClaim: "c1", reason: "invalid_pow", windowEndsAt: 5000 },
                                { kind: "cache", height: null, claimHash: "c2" }]
            const rows = Z.headerRows(headers, tip, 7000, placed, suspicious, true)
            compare(rows.map(r => r.height), [12, 11, 10, 9, 8, 7])
            compare(rows.map(r => r.state), ["flagged", "pending", "match", "match", "match", "differs"])
            compare(rows[0].attestedHash, "ff")
            compare(rows[0].claim, "c1")
            compare(rows[2].attestedAt, 7000)
            compare(rows[2].mined, 910000)
            // A tip that is not Monero's block at its height.
            compare(Z.headerRows([{ height: 10, hash: "bb", timestamp: 1 }], tip, 0, {}, [], false)[0].state, "differs")
            // place could not be asked: not read, never "match".
            compare(Z.headerRows([{ height: 5, hash: "h5", timestamp: 1 }], tip, 0, { "5": { error: "lez_core: timeout" } }, [], false)[0].state, "unread")
            compare(Z.headerRange(3412091, 10), { start_height: 3412081, end_height: 3412090 })
            compare(Z.headerRange(3, 10), { start_height: 0, end_height: 2 })
            compare(Z.headerRange(0, 10), null)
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
            // The attestation from monero_attestation_module, as it is
            // configured, then what zxmr_module verified.
            compare(calls.slice(0, 6), ["get_config", "state", "monero_attestation_module.get_config",
                                        "monero_attestation_module.attestation ", "verification", "records"])
            compare(calls.slice(6, 10).sort(), ["token 1 ", "token 5 ", "token 6 ", "token 8 "])
            // Then each listed collateral as this account holds it.
            compare(calls.slice(10).sort(), ["collateral 1 0 ", "collateral 1 1 ", "collateral 5 0 ",
                                             "collateral 6 0 ", "collateral 8 0 "])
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
            compare(JSON.parse(calls[0][1][0]), cfg)
            compare(calls[1][0], "monero_attestation_module.configure")
            compare(JSON.parse(calls[1][1][0]), {
                network: "stagenet",
                account: "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0",
                attestation: "ef".repeat(32),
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
            property var fixture: null
            property var sent: []
            // Answer at once, or keep the calls for the test to answer.
            property bool answering: true
            readonly property var allowed: [
                "zxmr_module.get_config", "zxmr_module.state", "zxmr_module.records", "zxmr_module.token", "zxmr_module.collateral",
                "zxmr_module.wallet_automation", "zxmr_module.verification", "zxmr_module.configure", "zxmr_module.submit", "zxmr_module.prove_deposit",
                "monero_attestation_module.get_config", "monero_attestation_module.attestation",
                "monero_attestation_module.suspicious_headers", "monero_attestation_module.disputes",
                "monero_attestation_module.configure", "monero_attestation_module.challenge", "monero_attestation_module.place",
                "monero_node_module.get_node_config", "monero_node_module.set_node_config", "monero_node_module.get_info",
                "monero_node_module.raw_json_rpc"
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
                if (v && v.byArg !== undefined && v.answers) v = v.answers[String(args[v.byArg])]
                if (method === "configure") v = null
                if (v === undefined) return JSON.stringify({ ok: false, error: "not in the fixture" })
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
            const sent = relay.sent.map(s => s.module + "." + s.method)
            compare(sent.slice(0, 4), ["zxmr_module.get_config", "zxmr_module.state", "monero_attestation_module.get_config",
                                       "monero_attestation_module.attestation"])
            verify(sent.indexOf("zxmr_module.records") > 0)
            const token = relay.sent.find(s => s.method === "token" && s.args[0] === 1)
            compare(token.args, [1, ""])
            compare(token.timeoutMs, 60000)
            const collateral = relay.sent.find(s => s.method === "collateral" && s.args[0] === 1 && s.args[1] === 1)
            compare(collateral.args, [1, 1, ""])
            compare(c.collaterals["1/1"].asset.kind, "native")
            // Ids are unique, one answer each.
            compare(new Set(relay.sent.map(s => s.id)).size, relay.sent.length)
            compare(Object.keys(c.relayed).length, 0)
        }

        // A submission waits as long as it takes: 0, and no deadline of the view's.
        function test_submit_has_no_deadline() {
            const relay = createTemporaryObject(relayComponent, top, { fixture: top.loadFixture(), answering: false })
            const c = bridged(relay)
            let done = null
            c.submit("deposit", { op: "request_deposit", vault: 4, amount: "1" }, ["amount"], (e, r) => done = { e: e, r: r })
            compare(relay.sent.length, 1)
            compare(relay.sent[0].method, "submit")
            compare(relay.sent[0].timeoutMs, 0)
            compare(relay.sent[0].args, ['{"op":"request_deposit","vault":4,"amount":1}'])
            compare(c.relayed[relay.sent[0].id].timer, null)
            wait(100)
            compare(done, null)
            relay.answered(relay.sent[0].id, JSON.stringify({ ok: true, result: { id: 19 } }))
            tryVerify(() => done !== null, 1000)
            compare(done.e, null)
            compare(done.r.id, 19)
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
            compare(answers[0], "zxmr_module.state did not answer in time.")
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
            compare(answers, ["zXMR's backend stopped before it answered."])
            c.backendReady = true
            compare(relay.sent.map(s => s.method), ["records", "state"])
        }

        // Without Basecamp and without a fixture, nothing goes out.
        function test_no_backend() {
            const c = createTemporaryObject(clientComponent, top, {})
            let done = null
            c.call("state", [], e => done = e)
            tryVerify(() => done !== null, 1000)
            verify(/^Not running in Basecamp/.test(done))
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
                    for (const s of ["markets", "market/1", "market/8", "deposits", "deposit/14", "deposit/15", "redeem", "tokens", "operate", "curate", "relay", "disputes", "settings"]) {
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
            compare(view.pages.map(p => p.title), ["Headers", "Disputes"])
            tryVerify(() => findChild(view, "sidePage2") === null, 1000)
            clickPage(view, "sidePage1")
            compare(view.page, 1)
            verify(findChild(view, "disputesState").visible)
            clickPage(view, "sidePage0")
            compare(view.page, 0)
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

        // The checks the modules make: the attestation program on Relay, the
        // market's attestation in its header; verified, or why not.
        function test_program_checks() {
            let view = loaded(top.loadFixture())
            view.show("relay")
            compare(findChild(view, "attestationCheck").value, "Verified: reviewed build, immutable")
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
            view = loaded(f)
            view.show("relay")
            compare(findChild(view, "attestationCheck").value, "Not verified: " + c.reason)
            view.show("market/1")
            compare(findChild(view, "marketCheck").text, "Unverified: " + f.calls.verification.markets[0].reason)

            // A module without the call: not checked, never "verified".
            const old = top.loadFixture()
            delete old.calls.verification
            delete old.modules.monero_attestation_module.attestation.programCheck
            view = loaded(old)
            view.show("market/1")
            compare(findChild(view, "marketCheck").text, "Not checked yet")
        }

        // The fixture's attestation as a FraudProof one: the module's
        // suspicious headers and this account's disputes.
        function fraudFixture() {
            const f = top.loadFixture()
            const att = f.modules.monero_attestation_module
            att.attestation.config.pow = f.fraudProof.pow
            att.suspicious_headers = f.fraudProof.suspicious_headers
            att.disputes = f.fraudProof.disputes
            att.challenge = f.fraudProof.disputes[0]
            return f
        }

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
                    "Proof of work isn't verified on this test attestation; production attestations verify it with fraud proofs.")
            view.show("disputes")
            const state = findChild(view, "disputesState")
            tryVerify(() => state.visible, 1000)
            compare(state.title, "Devnet mode")
            verify(state.message.indexOf("production attestations verify it with fraud proofs") >= 0, state.message)
        }

        // Headers: Monero's tip from the node, the attested tip and when it
        // moved on LEZ, and the last ten heights side by side.
        function test_headers_page() {
            const calls = []
            const view = loaded(top.loadFixture())
            view.client.calling.connect((m, a) => calls.push([m, a]))
            view.show("relay")
            tryVerify(() => view.client.moneroHeaders.length === 10, 2000)
            tryVerify(() => Object.keys(view.client.placed).length === 4, 2000)
            const range = calls.find(c => c[0] === "monero_node_module.raw_json_rpc")
            compare(range[1].slice(0, 2), ["regtest", "get_block_headers_range"])
            compare(JSON.parse(range[1][2]), { start_height: 3412081, end_height: 3412090 })
            // place for the blocks below the tip's parent only, by their miner transactions.
            compare(calls.filter(c => c[0] === "monero_attestation_module.place").length, 4)

            const line = text => findChild(findChild(view, text), "lineText").text
            compare(line("moneroTipLine"), "Monero chain tip: 3,412,090, mined ")
            compare(findChild(view, "moneroTipLine").when, "33 s ago")
            compare(line("attestedTipLine"), "Attested tip: 3,412,086, included ")
            compare(findChild(view, "attestedTipLine").when, "4 min ago")
            verify(findChild(view, "attestedTipLine").caption.indexOf("4 blocks behind Monero.") === 0)

            const rows = findChild(view, "headersTable").model
            compare(rows.count, 10)
            compare(rows.get(0).height, "3,412,090")
            const states = []
            for (let i = 0; i < rows.count; ++i) states.push(rows.get(i).state)
            compare(states, ["pending", "pending", "pending", "pending", "match", "match", "match", "match", "match", "match"])
            compare(rows.get(0).stateText, "Not attested yet")
            compare(rows.get(4).attested, "4 min ago")
            compare(rows.get(5).attested, "Final")

            compare(line("forkDepthLine"), "Deepest reorg followed: 60 blocks")
            verify(findChild(view, "forkDepthLine").caption.indexOf("more than 60 blocks below the attested tip is never followed") > 0)
            verify(findChild(view, "relayGapsCard").visible)
        }

        // Rows the attestation, or a pending claim, disagrees with: red, and
        // a link to the claim's entry on Disputes.
        function test_headers_flag_what_differs() {
            const f = fraudFixture()
            // The attestation holds another block at 3,412,082.
            const h82 = f.modules.monero_node_module.raw_json_rpc.headers.find(h => h.height === 3412082)
            f.modules.monero_attestation_module.place.answers[h82.miner_tx_hash] = { error: "the attestation does not place it: UnknownBlock" }
            f.modules.monero_attestation_module.attestation.stalls.stalls = []
            const view = loaded(f)
            view.show("headers")
            tryVerify(() => Object.keys(view.client.placed).length === 4, 2000)
            const rows = findChild(view, "headersTable").model
            const at = height => { for (let i = 0; i < rows.count; ++i) if (rows.get(i).height === Z.group(String(height))) return rows.get(i) }
            compare(at(3412082).state, "differs")
            compare(at(3412082).attestedHash, "another block")
            compare(at(3412088).state, "flagged")
            compare(at(3412088).stateText, "Forged claim")
            compare(at(3412088).claim, "d0975590938948772dec85018bcf2ba21a9615bc0bcbad3bf8d2aa51f8c538b6")
            compare(at(3412089).stateText, "Claim off Monero's chain")
            compare(at(3412090).stateText, "Not final yet")
            compare(findChild(view, "verificationLine").children[0].text, "Verified optimistically, by fraud proofs")
            verify(findChild(view, "verificationText").text.indexOf("Challenge window 1 h") === 0)
            // No gaps recorded: the section is not shown.
            verify(!findChild(view, "relayGapsCard").visible)
            compare(view.pages[1].title, "Disputes · 3")

            // A flagged row opens its claim on Disputes.
            findChild(view, "headersTable").rowClicked(0, at(3412088))
            compare(view.role, 3)
            compare(view.page, 1)
            const entry = findChild(view, "suspicious0")
            tryVerify(() => entry.visible && entry.focused, 1000)
            verify(!findChild(view, "suspicious1").focused)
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
            compare(forged.text, "Challenge · bond 5,200,000,000")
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
            verify(dialog.message.indexOf("5,200,000,000") >= 0, dialog.message)
            verify(dialog.message.indexOf("you lose the bond") >= 0, dialog.message)
            verify(dialog.message.indexOf("within 30 min") >= 0, dialog.message)
            compare(calls.length, 0, "nothing is sent before the person confirms")
            dialog.rightActions[0].clicked()
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.challenge"), 2000)
            const sent = calls.filter(c => c[0] === "monero_attestation_module.challenge")[0]
            compare(sent[1], ["", "d0975590938948772dec85018bcf2ba21a9615bc0bcbad3bf8d2aa51f8c538b6"])
            tryVerify(() => !dialog.visible, 2000)
            // Then the disputes are read again.
            tryVerify(() => calls.some(c => c[0] === "monero_attestation_module.disputes"), 2000)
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
            view.client.backend.payJson = p ? JSON.stringify(p) : ""
        }

        function flow(step, state, extra) {
            return Object.assign({ deposit: 17, step: step, state: state, wallet: "main", requestId: "s4", txid: "", error: "", keyHeld: false }, extra || {})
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
            tryVerify(() => button.visible && button.enabled, 2000)
            compare(button.text, "Pay from my Monero wallet")
            verify(!findChild(view, "paySteps").visible)
            press(button)
            const sent = calls.filter(c => c.m === "zxmr_ui.payDeposit")
            compare(sent.length, 1)
            compare(JSON.parse(sent[0].a[0]), { deposit: 17, reserve: view.client.vault(4).reserve_address,
                                                 amount: "2500000000000", network: "regtest", wallet: "" })
            const secret = findAll(view, i => i.echoMode === TextInput.Password || /password/i.test(String(i.placeholderText || "")), [])
            compare(secret.length, 0)
        }

        // Each state of the flow: its steps, what it says, and what the person
        // can do next (the wallet README's rule: `failed` is no proof nothing
        // was sent, so an uncertain payment offers a check, never a payment).
        function test_pay_states_data() {
            const rows = [
                { tag: "unlock", pay: flow("unlock", "waiting"), rows: ["wait", "todo", "todo", "todo", "todo"], notice: "", next: "", payBtn: false },
                { tag: "review", pay: flow("review", "waiting"), rows: ["done", "done", "wait", "todo", "todo"], notice: "", next: "", payBtn: false },
                { tag: "cancelled", pay: flow("review", "cancelled", { error: "cancelled" }), rows: ["done", "done", "failed", "todo", "todo"],
                  notice: "Cancelled: nothing was sent", next: "", payBtn: true },
                { tag: "not paid", pay: flow("prepare", "failed", { error: "the wallet is moving to Tor: pay again in a moment" }),
                  rows: ["done", "failed", "todo", "todo", "todo"], notice: "Not paid: nothing was sent", next: "", payBtn: true },
                { tag: "needs wallet", pay: flow("unlock", "needs_wallet", { wallet: "", error: "2 regtest wallets to choose from" }),
                  rows: ["failed", "todo", "todo", "todo", "todo"], notice: "Open a wallet to pay from", next: "", payBtn: true },
                { tag: "uncertain", pay: flow("review", "uncertain", { error: "the send is committing" }), rows: ["done", "done", "failed", "todo", "todo"],
                  notice: "The payment may have gone out", next: "Check the payment again", call: "zxmr_ui.checkSend", payBtn: false },
                { tag: "key declined", pay: flow("txkey", "cancelled", { txid: paidTx, error: "cancelled" }), rows: ["done", "done", "done", "failed", "todo"],
                  notice: "Paid, not proven yet", next: "Ask my wallet for the key again", call: "zxmr_ui.askTxKey", payBtn: false },
                { tag: "proof refused", pay: flow("prove", "failed", { txid: paidTx, keyHeld: true, error: "3 confirmations, 10 needed" }),
                  rows: ["done", "done", "done", "done", "failed"], notice: "Paid, not proven yet", next: "Prove again", call: "zxmr_ui.prove", payBtn: false },
                { tag: "proving", pay: flow("prove", "working", { txid: paidTx, keyHeld: true }), rows: ["done", "done", "done", "done", "now"],
                  notice: "", next: "", payBtn: false },
                { tag: "proven", pay: flow("done", "ok", { txid: paidTx, keyHeld: true }), rows: ["done", "done", "done", "done", "done"],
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
            compare(Z.payRows(view.client.pay).map(r => r.state), row.rows)
            const steps = findChild(view, "paySteps")
            tryVerify(() => steps.visible, 1000)
            const notice = findChild(view, "payNotice")
            compare(notice.visible, row.notice !== "")
            if (row.notice !== "") compare(notice.title, row.notice)
            const next = findChild(view, "payNextButton")
            compare(next.visible, row.next !== "")
            if (row.next !== "") {
                compare(next.text, row.next)
                press(next)
                compare(calls.filter(c => c.m === row.call).length, 1)
            }
            if (row.payBtn !== undefined) {
                const pay = findChild(view, "payWalletButton")
                compare(pay.visible, row.payBtn)
                if (row.payBtn) compare(pay.text, "Pay again from my Monero wallet")
            }
            // A proof that landed reads the bridge again.
            if (row.pay.state === "ok") verify(calls.some(c => c.m === "get_config"))
        }

        // Another deposit's flow running: this one waits its turn.
        function test_one_payment_at_a_time() {
            const view = loaded(top.loadFixture(), 1280, "deposit/17")
            setPay(view, Object.assign(flow("review", "waiting"), { deposit: 18 }))
            const pay = findChild(view, "payWalletButton")
            tryVerify(() => pay.visible, 1000)
            verify(!pay.enabled)
            verify(!findChild(view, "paySteps").visible)
        }

        // Paid from another wallet: the txid and key go to prove_deposit with
        // the password left empty; with the txid alone, the wallet app is
        // asked for the key.
        function test_paid_elsewhere_data() { return widths_data() }
        function test_paid_elsewhere(row) {
            const view = loaded(top.loadFixture(), row.width, "deposit/17")
            const calls = record(view)
            const txid = findChild(view, "txidField"), key = findChild(view, "txKeyField")
            const prove = findChild(view, "proveButton"), ask = findChild(view, "askKeyButton")
            tryVerify(() => txid.visible, 1000)
            txid.text = paidTx
            verify(!prove.enabled)
            verify(ask.enabled)
            press(ask)
            const asked = calls.filter(c => c.m === "zxmr_ui.proveTxid")
            compare(asked.length, 1)
            compare(JSON.parse(asked[0].a[0]).deposit, 17)
            compare(asked[0].a[1], paidTx)
            key.text = "ab".repeat(32)
            tryVerify(() => prove.enabled, 1000)
            press(prove)
            const proved = calls.filter(c => c.m === "prove_deposit")
            compare(proved.length, 1)
            compare(proved[0].a, [17, paidTx, view.client.vault(4).reserve_address, "ab".repeat(32), ""])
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
            tryVerify(() => button.visible && button.enabled, 1000)
            press(button)
            const asked = calls.filter(c => c.m === "zxmr_ui.chooseAddress")
            compare(asked.length, 1)
            compare(asked[0].a, ["zXMR redemption"])
            verify(!button.enabled)
            view.client.backend.addressJson = JSON.stringify(row.answer)
            const note = findChild(view, "walletAddressNote")
            tryVerify(() => note.visible, 1000)
            compare(note.text, row.note)
            compare(findChild(view, "addressField").text, row.filled ? regtestSub : "")
            verify(button.enabled)
            // Pasting stays possible, and an answer nobody asked for here is not used.
            findChild(view, "addressField").text = "pasted"
            view.client.backend.addressJson = JSON.stringify({ state: "ok", address: regtestSub, network: "regtest", wallet: "w" })
            compare(findChild(view, "addressField").text, "pasted")
        }

        // Operate: the reserve wallet's grant, as wallet_automation reports
        // it, and the wallet app to grant or revoke there.
        function test_automation_data() {
            const rows = [
                { tag: "hot", a: null, badge: "Hot · automated by zxmr_module", lead: "Your node does the reserve's duties on reserve-north, without your password.",
                  unavailable: false, button: "Revoke in the Monero wallet app" },
                { tag: "not granted", a: { available: true, module: "zxmr_module", grants: [], wallet: null, error: "no grant" },
                  badge: "Not automated", lead: "Not automated: duties need you.", unavailable: false, button: "Grant in the Monero wallet app" },
                { tag: "no automation", a: { available: false, module: "zxmr_module", grants: [], wallet: null, error: "monero_wallet_backend: not loaded" },
                  badge: "Not automated", lead: "Not automated: duties need you.", unavailable: true, button: "Grant in the Monero wallet app" },
                { tag: "granted, closed", a: { available: true, module: "zxmr_module", wallet: null, error: "not open",
                                               grants: [{ wallet: "reserve-north", module: "zxmr_module", scope: "duties+payouts", grantedAt: 1, expiresAt: null, hot: true, open: false }] },
                  badge: "Hot · automated by zxmr_module", lead: "Your node does the reserve's duties on reserve-north, without your password.",
                  unavailable: false, button: "Revoke in the Monero wallet app" }
            ]
            const out = []
            for (const w of widths_data())
                for (const r of rows) out.push(Object.assign({}, r, { tag: r.tag + " · " + w.tag, width: w.width }))
            return out
        }

        function test_automation(row) {
            const f = top.loadFixture()
            f.calls.get_config.account = f.personas.operate
            if (row.a) f.calls.wallet_automation = row.a
            const view = loaded(f, row.width, "operate")
            const calls = record(view)
            const badge = findChild(view, "automationBadge")
            tryVerify(() => badge.visible, 1000)
            compare(badge.text, row.badge)
            compare(findChild(view, "automationLead").text, row.lead)
            compare(findChild(view, "automationUnavailable").visible, row.unavailable)
            if (row.tag.startsWith("not granted"))
                verify(/key image is due 12 h after a deposit is proven, each redemption 24 h/.test(findChild(view, "automationText").text))
            const manage = findChild(view, "manageWalletButton")
            compare(manage.text, row.button)
            press(manage)
            compare(calls.filter(c => c.m === "zxmr_ui.manageWallets").length, 1)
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
            verify(save.enabled)
            press(save)
            tryVerify(() => calls.some(c => c.m === "monero_node_module.set_node_config"), 2000)
            const set = calls.find(c => c.m === "monero_node_module.set_node_config")
            compare(set.a[0], "regtest")
            compare(JSON.parse(set.a[1]), { url: "http://127.0.0.1:28081" })
            field.text = "127.0.0.1"
            verify(!save.enabled)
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

        // wallet_automation is read for an operator only.
        function test_automation_read_for_operators_only() {
            for (const persona of [null, "operate"]) {
                const f = top.loadFixture()
                if (persona) f.calls.get_config.account = f.personas[persona]
                const c = createTemporaryObject(clientComponent, top, { fixture: f })
                const calls = []
                c.calling.connect(m => calls.push(m))
                c.refresh()
                tryVerify(() => !c.loading && c.refreshedAt > 0, 5000)
                compare(calls.indexOf("wallet_automation") >= 0, persona === "operate")
                compare(c.automation !== null, persona === "operate")
            }
        }

        function init() {
            failOnWarning(/.*/)
        }
    }
}
