import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Where a token is entered, anywhere in the app: a list of the tokens the app
// knows, by symbol (LEZ's native "LGO (native)" first, then every token a market
// lists as collateral or the view has a symbol for; two tokens with one symbol
// are told apart by their short address), and last "Another token (paste its
// account)", whose definition account is typed (its address, base58 as the LEZ App
// shows it, or 64 hexadecimal digits) and whose details (`token_info`:
// name, decimals, total supply, authority) are loaded for a look before it is
// relied on. A known token's details are loaded as it is chosen. An address that
// is not a token definition says so, clearly.
//
// Shared by every role: the market wizard, Curate's "list a token", the oracle's
// "create a feed". It holds what was chosen in `kind`, `address` and `info`, so a
// form that leaves and returns can keep them (`edited()` says they changed).
//
// What the rest reads: `tokenId` (64 hex digits as the module keeps it, "" while there is none), `meta`
// (`{ symbol, decimals }` as the view knows the token, or null), `problem` (why
// the token cannot be used yet, "" if it can) and `loaded` (its details are in).
ColumnLayout {
    id: root

    required property ZxmrClient client

    // 0: LEZ's native token; 1: a token of the token program.
    property int kind: 0
    // The token's definition account: 64 hex digits once what is typed names one (the module reads it, `typed`),
    // else the text as typed.
    property string address: ""
    // What token_info said of `address` (null until asked), and why it failed.
    property var info: null
    property string infoError: ""
    property bool loading: false
    // The form's person tried to go on: show what is wrong at once.
    property bool showErrors: false
    // Read the details as soon as the address is a whole account.
    property bool autoLoad: true
    // Whether the native token is a choice here.
    property bool nativeAllowed: true
    property string label: ""
    // The address field was left, or its text is not an account: show the message.
    property bool visited: false
    // "Another token (paste its account)" was chosen.
    property bool other: false
    // What the module says of the text typed in the address field (an address, or hex): its id and its address.
    readonly property AddressOf typed: AddressOf {
        client: root.client
        text: addressField.text
    }
    // The address of each token a market lists, by id (hex), as the module said it beside them.
    readonly property var addressOfId: {
        const out = {}
        for (const m of client.markets) for (const c of m.collaterals)
            if (c.spec.tokenAddress) out[Z.hex(c.spec.token)] = c.spec.tokenAddress
        return out
    }
    // The field's text is being replaced by the address of the id it holds: not a new address.
    property bool showingAddress: false
    // `{ address, short }` of the token now chosen, as far as the module has said it.
    readonly property var tokenAddress: {
        const id = Z.isAccountId(address) ? Z.hex(address) : ""
        if (id === "") return null
        if (info && info.idAddress && Z.hex(info.id || "") === id) return info.idAddress
        if (typed.ok && typed.hex === id) return { address: typed.address, short: typed.shortAddress }
        return addressOfId[id] || null
    }

    // The tokens the app knows, `[{ id, label }]`, the native one first.
    readonly property var known: {
        const metas = client.tokenMeta
        const ids = [], seen = {}
        const zx = {}
        for (const m of client.markets) {
            const t = client.tokenOfMarket(m.id)
            if (t && t.definition) zx[Z.hex(t.definition)] = true
        }
        const add = token => {
            const id = Z.hex(token)
            if (!Z.isAccountId(id) || seen[id] || zx[id]) return
            seen[id] = true
            ids.push(id)
        }
        for (const m of client.markets) for (const c of m.collaterals) add(c.spec.token)
        for (const k in metas) add(k)
        const label = id => Z.tokenLabel(id, metas, addressOfId[id])
        const names = {}
        for (const id of ids) { const l = label(id); names[l] = (names[l] || 0) + 1 }
        const addr = id => (addressOfId[id] || {}).short || ""
        const rest = ids.filter(id => !Z.isNative(id)).map(id => ({ id: id, label: names[label(id)] > 1 ? label(id) + " · " + addr(id) : label(id) }))
        rest.sort((a, b) => a.label < b.label ? -1 : a.label > b.label ? 1 : 0)
        const lgo = { id: Z.NATIVE_TOKEN, label: Z.tokenLabel(Z.NATIVE_TOKEN, {}) }
        return nativeAllowed ? [lgo].concat(rest) : rest
    }
    function knownAt(id) {
        const a = Z.hex(id)
        for (let i = 0; i < known.length; ++i) if (known[i].id === a) return i
        return -1
    }
    // The address is typed, not chosen from the list.
    readonly property bool typing: !native_ && (other || knownAt(address) < 0)

    readonly property bool native_: kind === 0
    readonly property var choice: Z.tokenState(kind, address, info, infoError, tokenAddress)
    readonly property string tokenId: choice.id
    // The details belong to the address now typed.
    readonly property bool infoFresh: choice.fresh
    readonly property bool loaded: choice.loaded
    readonly property var meta: choice.meta
    readonly property string symbol: choice.symbol
    // The token as a person reads it: "LGO (native)", its name, or its short id.
    readonly property string display: choice.display
    // Not an address at all: the module says why, in words.
    readonly property string problem: !native_ && typed.error !== "" && !Z.isAccountId(address) ? typed.error : choice.problem
    // Shown once there is something to show: after the field was left, or a try to go on.
    readonly property bool shows: problem !== "" && (showErrors || (visited && address.trim() !== "") || infoError !== "" || (infoFresh && info.exists !== true))

    readonly property alias kindBox: kindBox
    readonly property alias addressField: addressField
    readonly property alias loadButton: loadButton

    signal edited()

    Layout.fillWidth: true
    spacing: Theme.spacing.small

    function setAddress(text) {
        addressField.text = text
        // (a text that did not change leaves the address as it was)
        address = Z.isAccountId(text.trim()) ? Z.hex(text.trim()) : text.trim()
    }

    // Ask token_info for the address typed.
    function load() {
        if (native_ || !Z.isAccountId(address) || loading) return
        // (not the bindings: this runs from onAddressChanged, maybe before they update)
        const asked = Z.tokenState(kind, address, null, "").id
        loading = true
        infoError = ""
        client.tokenInfo(asked, function (err, r) {
            if (asked !== Z.tokenState(root.kind, root.address, null, "").id) { root.loading = false; return }
            root.loading = false
            if (err) { root.infoError = err; root.info = null }
            else { root.infoError = ""; root.info = r }
            root.edited()
        })
    }

    function reset() {
        kind = 0
        other = false
        addressField.text = ""
        info = null
        infoError = ""
        visited = false
        showErrors = false
        edited()
    }

    onAddressChanged: {
        // Nothing of the last address's answer stays.
        if (info !== null && Z.hex(info.id || "") !== tokenId) info = null
        infoError = ""
        if (autoLoad && !native_ && Z.isAccountId(address)
                && !(info !== null && Z.hex(info.id || "") === Z.tokenState(kind, address, null, "").id)) load()
    }

    // A base58 address typed names an id: the rest of the app reads the id (hex), as it always did.
    Connections {
        target: root.typed
        function onAnswerChanged() {
            const t = root.typed
            if (!t.ok || t.typed !== addressField.text.trim()) return
            if (!Z.isAccountId(root.address)) root.address = t.hex
            // A token typed as hex, or restored from the form, is shown as the address the LEZ App shows.
            if (t.address !== addressField.text.trim() && !addressField.activeFocus) {
                root.showingAddress = true
                addressField.text = t.address
                root.showingAddress = false
            }
        }
    }

    LogosText {
        visible: root.label !== ""
        text: root.label
        color: Theme.palette.textSecondary
    }

    LogosComboBox {
        id: kindBox
        objectName: root.objectName + "Kind"
        Layout.fillWidth: true
        model: root.known.map(t => t.label).concat([qsTr("Another token (paste its account)")])
        currentIndex: root.typing ? root.known.length : root.native_ ? 0 : root.knownAt(root.address)
        onActivated: index => {
            if (index >= root.known.length) {
                root.other = true
                root.kind = 1
                if (root.knownAt(root.address) >= 0) root.setAddress("")
            } else {
                root.other = false
                const t = root.known[index]
                if (t.id === Z.NATIVE_TOKEN) { root.kind = 0; root.setAddress("") }
                else { root.kind = 1; root.setAddress(t.id) }
            }
            root.edited()
        }
    }

    RowLayout {
        Layout.fillWidth: true
        visible: root.typing
        spacing: Theme.spacing.small
        LogosTextField {
            id: addressField
            objectName: root.objectName + "Address"
            Layout.fillWidth: true
            placeholderText: qsTr("The token definition's account (its address)")
            onTextChanged: {
                // What names an id is kept as the id; anything else as typed, until the module has read it. (The text
                // replaced by the address of the id it names is the same id.)
                if (!root.showingAddress)
                    root.address = Z.isAccountId(text.trim()) ? Z.hex(text.trim()) : text.trim()
                root.edited()
            }
            onActiveFocusChanged: if (!activeFocus && text !== "") root.visited = true
            ErrorFrame { active: root.shows }
        }
        LogosButton {
            id: loadButton
            objectName: root.objectName + "Load"
            compact: true
            enabled: Z.isAccountId(root.address) && !root.loading
            text: root.loading ? qsTr("Loading…") : root.infoFresh ? qsTr("Reload details") : qsTr("Load details")
            onClicked: root.load()
        }
    }

    LogosText {
        objectName: root.objectName + "Problem"
        Layout.fillWidth: true
        visible: root.shows
        text: root.problem
        color: Theme.palette.error
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    // What the token is.
    GridLayout {
        objectName: root.objectName + "Details"
        Layout.fillWidth: true
        visible: root.typing && root.loaded
        columns: 2
        columnSpacing: Theme.spacing.medium
        rowSpacing: 2
        LogosText { text: qsTr("Name"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
        LogosText {
            objectName: root.objectName + "Name"
            Layout.fillWidth: true
            text: root.native_ ? qsTr("LGO, LEZ's native token") : (root.info && root.info.name ? root.info.name : qsTr("(no name)"))
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText { text: qsTr("Decimals"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
        LogosText {
            objectName: root.objectName + "Decimals"
            Layout.fillWidth: true
            text: root.native_ ? "9"
                : root.meta && root.meta.decimals !== undefined ? String(root.meta.decimals)
                : qsTr("None in the definition: amounts are in base units")
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText { visible: !root.native_; text: qsTr("Total supply"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
        LogosText {
            objectName: root.objectName + "Supply"
            visible: !root.native_
            Layout.fillWidth: true
            text: root.info && root.info.totalSupply !== null && root.info.totalSupply !== undefined ? Z.group(String(root.info.totalSupply)) + (root.meta && root.meta.decimals === undefined ? qsTr(" base units") : "") : "—"
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.WrapAnywhere
        }
        LogosText { visible: !root.native_; text: qsTr("Authority"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
        LogosText {
            objectName: root.objectName + "Authority"
            visible: !root.native_
            Layout.fillWidth: true
            text: root.info && root.info.authority ? (root.info.authorityAddress ? root.info.authorityAddress.short : "") : qsTr("None")
            font.family: Theme.typography.mono
            font.pixelSize: Theme.typography.secondaryText
        }
    }
}
