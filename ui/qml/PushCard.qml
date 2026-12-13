import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Stakes.js" as S

// Relay · Headers: pushing Monero's headers to the attestation, as the
// configured account (monero_attestation_module's). "Push missing headers"
// pushes up to a height, then stops (`push_headers`); "Automatically push
// headers" is the module's own loop (`autoRelay`). Under FraudProof the
// account needs a stake first: a header pushed is optimistic, and the stake
// answers for it. Staking is managed on Stakes (Stakes.qml's page); until the
// account is ready the controls here are greyed out, with the one reason
// written above them and a link there.
Card {
    id: card

    required property ZxmrClient client
    readonly property var head: client.attestation
    readonly property var fraud: client.fraudParams
    readonly property var standing: client.standing
    readonly property int attested: head && head.chain ? Z.num(head.chain.tip.height) : -1
    readonly property int moneroHeight: client.moneroTop ? Z.num(client.moneroTop.height) : -1
    readonly property int missing: attested >= 0 && moneroHeight >= 0 ? Math.max(0, moneroHeight - attested) : 0
    readonly property string account: client.attestationConfig.account || ""
    property string error: ""
    property string done: ""
    readonly property var ready: client.pushReady
    // The Stakes page, when staking is what is missing.
    signal stakesRequested()
    signal settingsRequested()

    objectName: "pushCard"
    visible: head !== null
    title: qsTr("Pushing headers")
    subtitle: fraud ? qsTr("Your node puts Monero's headers on LEZ as your account; your stake stands behind each one until it is final.")
                    : qsTr("Your node puts Monero's headers on LEZ as your account.")

    // Why pushing by hand is not offered now, or "".
    readonly property string blocked: client.pushing ? qsTr("Pushing…")
        : client.autoRelay ? qsTr("Automatic pushing is on: your node pushes the headers itself.")
        : !ready.ok ? ready.text
        : moneroHeight < 0 ? qsTr("Monero's tip is not read yet.")
        : missing === 0 ? qsTr("The attested tip is level with Monero: there is nothing to push.")
        : ""
    // Why automatic pushing cannot be turned on now, or "": turning it off is always possible.
    readonly property string autoBlocked: client.autoRelay || ready.ok ? "" : ready.text
    // What the greyed controls point at: Stakes, or Settings for a missing account.
    readonly property string pointer: (blocked !== "" && !client.autoRelay && !client.pushing && !ready.ok && ready.action) || ""

    function push() {
        card.error = ""
        card.done = ""
        const to = parseInt(heightField.text.replace(/,/g, ""), 10)
        if (!(to > card.attested)) { card.error = qsTr("Give a height above the attested tip (%1).").arg(Z.count(card.attested)); return }
        pushTo(to)
    }

    function pushTo(to) {
        client.pushHeaders(to, function (err, r) {
            if (err) { card.error = Z.busyText(err); return }
            const n = r ? Z.num(r.to) - Z.num(r.from) : 0
            card.done = n === 0 ? qsTr("Nothing to push up to %1.").arg(Z.count(to))
                      : card.fraud ? qsTr("Pushed %1 headers, %2 to %3: each is final once its challenge window passes.").arg(n).arg(Z.count(r.from)).arg(Z.count(Z.num(r.to) - 1))
                      : qsTr("Submitted %1 headers, %2 to %3.").arg(n).arg(Z.count(r.from)).arg(Z.count(Z.num(r.to) - 1))
        })
    }

    function setAutoRelay(on) {
        card.error = ""
        card.done = ""
        autoRelay(on)
    }

    function autoRelay(on) {
        client.setAuto({ autoRelay: on }, function (err) { if (err) card.error = Z.busyText(err) })
    }

    // Who signs: the account the module holds the key of, a hot wallet.
    LogosText {
        objectName: "hotText"
        Layout.fillWidth: true
        text: card.fraud ? qsTr("This is a hot wallet: account %1 signs on its own in your node. Its stake is at risk if a header it pushed is proven forged, or if it stops defending a challenged header in time.").arg(Z.short(card.account))
                         : qsTr("This is a hot wallet: account %1 signs on its own in your node, and pays each header's fee.").arg(Z.short(card.account))
        wrapMode: Text.Wrap
        color: Theme.palette.textSecondary
    }

    Field {
        objectName: "stakeField"
        visible: card.fraud !== null
        label: qsTr("Stake")
        value: !card.standing ? qsTr("not read")
             : !card.standing.staked ? qsTr("not staked: stake %1 before the first header").arg(S.lgo(card.fraud ? card.fraud.stake : 0))
             : qsTr("%1 %2; %3 headers waiting out their challenge window, %4 final")
                   .arg(S.lgo(card.standing.amount)).arg(S.statusText(card.standing.status))
                   .arg(Z.num(card.standing.pending)).arg(Z.num(card.standing.finalized))
        valueColor: card.standing && card.standing.status === "slashed" ? Theme.palette.error : Theme.palette.text
    }
    Field {
        objectName: "missingField"
        label: qsTr("Behind Monero")
        value: card.moneroHeight < 0 ? qsTr("not read")
             : card.missing === 0 ? qsTr("nothing: the attested tip is Monero's")
             : qsTr("%1 blocks (attested %2, Monero %3)").arg(Z.count(card.missing)).arg(Z.count(card.attested)).arg(Z.count(card.moneroHeight))
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosText { text: qsTr("Up to height") }
        LogosTextField {
            id: heightField
            objectName: "pushHeightField"
            Layout.preferredWidth: 160
            Layout.maximumWidth: 200
            enabled: card.blocked === "" && !card.client.pushing
            validator: RegularExpressionValidator { regularExpression: /^[0-9,]*$/ }
            // Monero's latest height until edited.
            property bool edited: false
            Connections { target: heightField.textInput; function onTextEdited() { heightField.edited = true } }
            Binding on text { when: !heightField.edited && card.moneroHeight >= 0; value: Z.count(card.moneroHeight) }
        }
        Item { Layout.fillWidth: true }
    }
    // The button, and under the reason it is greyed out, with where to go about it.
    ActionRow {
        objectName: "pushRow"
        reason: card.blocked
        linkText: card.pointer === "stakes" ? qsTr("Go to Stakes ›") : card.pointer === "settings" ? qsTr("Open Settings ›") : ""
        onLinked: card.pointer === "stakes" ? card.stakesRequested() : card.settingsRequested()
        ActionButton {
            objectName: "pushButton"
            primary: true
            text: card.client.pushing ? qsTr("Pushing…") : qsTr("Push missing headers")
            onClicked: card.push()
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosSwitch {
            objectName: "autoRelaySwitch"
            Layout.alignment: Qt.AlignTop
            checked: card.client.autoRelay
            enabled: card.account !== "" && card.autoBlocked === ""
            onToggled: { const on = checked; checked = Qt.binding(() => card.client.autoRelay); card.setAutoRelay(on) }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            LogosText { text: qsTr("Automatically push headers"); font.weight: Theme.typography.weightBold; Layout.fillWidth: true; wrapMode: Text.Wrap }
            LogosText {
                Layout.fillWidth: true
                text: card.fraud ? qsTr("Your node pushes each new Monero block, finalizes each header once its window has passed, and defends it if challenged. Keep it running while it relays.")
                                 : qsTr("Your node pushes each new Monero block.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            // Only when it differs from the reason written above the button.
            Reason {
                objectName: "autoBlocked"
                Layout.fillWidth: true
                text: card.autoBlocked !== card.blocked ? card.autoBlocked : ""
            }
        }
    }

    LogosText {
        objectName: "pushError"
        Layout.fillWidth: true
        visible: card.error !== ""
        text: card.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "pushDone"
        Layout.fillWidth: true
        visible: card.done !== "" && card.error === ""
        text: card.done
        color: Theme.palette.success
        wrapMode: Text.Wrap
    }
}
