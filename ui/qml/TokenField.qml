import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Where a token is entered, anywhere in the app: a choice between LEZ's native
// token ("LGO (native)": nobody types 64 zeros for it) and a token of the token
// program, whose definition account is typed and whose details (`token_info`:
// name, decimals, total supply, authority) are loaded for a look before it is
// relied on. An address that is not a token definition says so, clearly.
//
// Shared by every role: the market wizard, Curate's "list a token", the oracle's
// "create a feed". It holds what was chosen in `kind`, `address` and `info`, so a
// form that leaves and returns can keep them (`edited()` says they changed).
//
// What the rest reads: `tokenId` (64 hex digits, "" while there is none), `meta`
// (`{ symbol, decimals }` as the view knows the token, or null), `problem` (why
// the token cannot be used yet, "" if it can) and `loaded` (its details are in).
ColumnLayout {
    id: root

    required property ZxmrClient client

    // 0: LEZ's native token; 1: a token of the token program.
    property int kind: 0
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

    readonly property bool native_: kind === 0
    readonly property var choice: Z.tokenState(kind, address, info, infoError)
    readonly property string tokenId: choice.id
    // The details belong to the address now typed.
    readonly property bool infoFresh: choice.fresh
    readonly property bool loaded: choice.loaded
    readonly property var meta: choice.meta
    readonly property string symbol: choice.symbol
    // The token as a person reads it: "LGO (native)", its name, or its short id.
    readonly property string display: choice.display
    readonly property string problem: choice.problem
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

    LogosText {
        visible: root.label !== ""
        text: root.label
        color: Theme.palette.textSecondary
    }

    LogosComboBox {
        id: kindBox
        objectName: root.objectName + "Kind"
        Layout.fillWidth: true
        model: root.nativeAllowed ? [qsTr("LGO (native)"), qsTr("A token program token")] : [qsTr("A token program token")]
        currentIndex: root.nativeAllowed ? root.kind : 0
        onActivated: index => {
            root.kind = root.nativeAllowed ? index : 1
            root.edited()
        }
    }

    RowLayout {
        Layout.fillWidth: true
        visible: !root.native_
        spacing: Theme.spacing.small
        LogosTextField {
            id: addressField
            objectName: root.objectName + "Address"
            Layout.fillWidth: true
            placeholderText: qsTr("The token definition's account, 64 hexadecimal digits")
            text: root.address
            onTextChanged: {
                if (text !== root.address) root.address = text.trim()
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
        visible: root.native_ || root.loaded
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
            text: root.info && root.info.authority ? Z.short(root.info.authority, 6) : qsTr("None")
            font.family: Theme.typography.mono
            font.pixelSize: Theme.typography.secondaryText
        }
    }
}
