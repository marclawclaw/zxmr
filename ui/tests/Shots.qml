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

    // Every screen at a desktop width beside the sidebar, and at a phone's
    // (390, the switcher over the content); a few at a tablet's (700). `setup`
    // renders with no config stored, `noAttestation` with none configured.
    readonly property var screens: [
        { name: "use-markets", screen: "markets", height: 900 },
        { name: "use-market", screen: "market/1", height: 1000 },
        { name: "use-deposit", screen: "deposit/17", height: 1000 },
        { name: "use-deposits", screen: "deposits", height: 700 },
        { name: "use-redeem", screen: "redeem", height: 1000 },
        { name: "use-tokens", screen: "tokens", height: 900 },
        { name: "operate", screen: "operate", persona: "operate", height: 1300 },
        { name: "curate", screen: "curate", persona: "curate", height: 1400 },
        { name: "relay", screen: "relay", height: 1100 },
        { name: "relay-unset", screen: "relay", noAttestation: true, height: 700 },
        { name: "settings", screen: "settings", height: 900 },
        { name: "setup", screen: "markets", setup: true, height: 900 },
        { name: "use-markets-tablet", screen: "markets", height: 1300, width: 700 },
        { name: "operate-tablet", screen: "operate", persona: "operate", height: 2000, width: 700 },
        { name: "use-markets-phone", screen: "markets", height: 1700, width: 390 },
        { name: "use-market-phone", screen: "market/1", height: 2300, width: 390 },
        { name: "use-deposit-phone", screen: "deposit/17", height: 2000, width: 390 },
        { name: "use-deposits-phone", screen: "deposits", height: 1000, width: 390 },
        { name: "use-redeem-phone", screen: "redeem", height: 1900, width: 390 },
        { name: "use-tokens-phone", screen: "tokens", height: 1800, width: 390 },
        { name: "operate-phone", screen: "operate", persona: "operate", height: 2600, width: 390 },
        { name: "curate-phone", screen: "curate", persona: "curate", height: 3000, width: 390 },
        { name: "relay-phone", screen: "relay", height: 2000, width: 390 },
        { name: "settings-phone", screen: "settings", height: 1300, width: 390 },
        { name: "setup-phone", screen: "markets", setup: true, height: 1300, width: 390 }
    ]
    property var fixture: null
    property int index: -1
    property bool gaps: false
    property int failures: 0
    property var view: null

    function load() {
        const xhr = new XMLHttpRequest()
        xhr.open("GET", Qt.resolvedUrl("file://" + fixturePath), false)
        xhr.send()
        fixture = JSON.parse(xhr.responseText)
    }

    function fixtureFor(s) {
        const f = JSON.parse(JSON.stringify(fixture))
        if (s.persona) f.calls.get_config.account = f.personas[s.persona]
        if (s.setup) f.calls.get_config = { network: "regtest", programId: "", stateAccount: "", account: "" }
        if (s.noAttestation) {
            const att = f.modules.monero_attestation_module
            att.get_config.attestation = ""
            att.attestation = { error: "no attestation program configured" }
        }
        if (gaps) delete f.extras
        return f
    }

    Component { id: mainComponent; Main {} }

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
            grab.restart()
        }
    }

    Timer {
        id: grab
        interval: 500
        onTriggered: {
            const s = win.screens[win.index]
            const path = win.outDir + (win.gaps ? "/gaps/" : "/") + s.name + ".png"
            win.view.grabToImage(function (result) {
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
