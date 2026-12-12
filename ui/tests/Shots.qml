import QtQuick
import QtQuick.Window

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
        { name: "settings", screen: "settings", height: 900 },
        { name: "use-markets-phone", screen: "markets", height: 1200, width: 420 },
        { name: "use-market-phone", screen: "market/1", height: 1900, width: 420 }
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
        win.width = s.width || 1280
        win.height = s.height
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
