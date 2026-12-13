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
// account needs a stake first: claims are optimistic, and the stake answers
// for them. Staking is managed on Stakes (Stakes.qml's page); until the
// account is ready the controls here are greyed out, with why and a link
// there.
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
    subtitle: fraud ? qsTr("Your node claims Monero's headers on LEZ as your account. Each claim is final once its challenge window passes; your stake answers for it until then.")
                    : qsTr("Your node submits Monero's headers to the attestation as your account.")

    // Why pushing by hand is not offered now, or "".
    readonly property string blocked: client.autoRelay ? qsTr("Automatic pushing is on: your node pushes the headers itself.")
        : !ready.ok ? ready.text
        : moneroHeight < 0 ? qsTr("Monero's tip is not read yet.")
        : ""
    // Why automatic pushing cannot be turned on now, or "": turning it off is always possible.
    readonly property string autoBlocked: client.autoRelay || ready.ok ? "" : ready.text
    // What the greyed controls point at: Stakes, or Settings for a missing account.
    readonly property string pointer: (blocked !== "" && !client.autoRelay && ready.action) || (autoBlocked !== "" && ready.action) || ""

    function push() {
        card.error = ""
        card.done = ""
        const to = parseInt(heightField.text.replace(/,/g, ""), 10)
        if (!(to > card.attested)) { card.error = qsTr("Give a height above the attested tip (%1).").arg(Z.group(String(card.attested))); return }
        pushTo(to)
    }

    function pushTo(to) {
        client.pushHeaders(to, function (err, r) {
            if (err) { card.error = Z.busyText(err); return }
            const n = r ? Z.num(r.to) - Z.num(r.from) : 0
            card.done = n === 0 ? qsTr("Nothing to push up to %1.").arg(Z.group(String(to)))
                      : card.fraud ? qsTr("Claimed %1 headers, %2 to %3: final once their window passes.").arg(n).arg(Z.group(String(r.from))).arg(Z.group(String(Z.num(r.to) - 1)))
                      : qsTr("Submitted %1 headers, %2 to %3.").arg(n).arg(Z.group(String(r.from))).arg(Z.group(String(Z.num(r.to) - 1)))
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
    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small
        LogosText {
            objectName: "hotText"
            Layout.fillWidth: true
            text: card.fraud ? qsTr("This is a hot wallet: account %1 signs on its own in your node. Its stake is at risk if a header it claims is proven false, or if it stops defending a challenged claim in time.").arg(Z.short(card.account))
                             : qsTr("This is a hot wallet: account %1 signs on its own in your node, and pays each header's fee.").arg(Z.short(card.account))
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
        }
    }

    Field {
        objectName: "stakeField"
        visible: card.fraud !== null
        label: qsTr("Stake")
        value: !card.standing ? qsTr("not read")
             : !card.standing.staked ? qsTr("not staked: %1 to stake before the first claim").arg(S.lgo(card.fraud ? card.fraud.stake : 0))
             : qsTr("%1, %2; %3 claims pending, %4 final")
                   .arg(S.lgo(card.standing.amount)).arg(card.standing.status)
                   .arg(Z.num(card.standing.pending)).arg(Z.num(card.standing.finalized))
        valueColor: card.standing && card.standing.status === "slashed" ? Theme.palette.error : Theme.palette.text
    }
    Field {
        objectName: "missingField"
        label: qsTr("Behind Monero")
        value: card.moneroHeight < 0 ? qsTr("not read")
             : card.missing === 0 ? qsTr("nothing: the attested tip is Monero's")
             : qsTr("%1 blocks (attested %2, Monero %3)").arg(card.missing).arg(Z.group(String(card.attested))).arg(Z.group(String(card.moneroHeight)))
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosText { text: qsTr("Up to height") }
        LogosTextField {
            id: heightField
            objectName: "pushHeightField"
            Layout.preferredWidth: 160
            enabled: card.blocked === "" && !card.client.pushing
            validator: RegularExpressionValidator { regularExpression: /^[0-9,]*$/ }
            // Monero's latest height until edited.
            property bool edited: false
            Connections { target: heightField.textInput; function onTextEdited() { heightField.edited = true } }
            Binding on text { when: !heightField.edited && card.moneroHeight >= 0; value: Z.count(card.moneroHeight) }
        }
        LogosButton {
            objectName: "pushButton"
            enabled: card.blocked === "" && !card.client.pushing
            text: card.client.pushing ? qsTr("Pushing…") : qsTr("Push missing headers")
            onClicked: card.push()
        }
        Item { Layout.fillWidth: true }
    }
    // Why the controls above are greyed out, and where to go about it.
    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small
        visible: card.blocked !== "" || card.autoBlocked !== ""
        LogosText {
            objectName: "pushBlocked"
            Layout.fillWidth: true
            text: card.blocked !== "" ? card.blocked : card.autoBlocked
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        LogosLink {
            objectName: "goToStakesLink"
            visible: card.pointer === "stakes"
            text: qsTr("Go to Stakes ›")
            onActivated: card.stakesRequested()
        }
        LogosLink {
            objectName: "pushSettingsLink"
            visible: card.pointer === "settings"
            text: qsTr("Open Settings ›")
            onActivated: card.settingsRequested()
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosSwitch {
            objectName: "autoRelaySwitch"
            checked: card.client.autoRelay
            enabled: card.account !== "" && card.autoBlocked === ""
            onToggled: { const on = checked; checked = Qt.binding(() => card.client.autoRelay); card.setAutoRelay(on) }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            LogosText { text: qsTr("Automatically push headers"); font.weight: Theme.typography.weightBold }
            LogosText {
                Layout.fillWidth: true
                text: card.fraud ? qsTr("Your node claims each new Monero block, finalizes its claims once their windows pass, and defends them if challenged. Keep it running while it relays.")
                                 : qsTr("Your node submits each new Monero block.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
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
