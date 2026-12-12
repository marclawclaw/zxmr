import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Curate.js" as C

// A curator's action in two steps: a small form for the value (none for an
// action with nothing to fill in), then a confirmation that says what the
// program will do, when, and the exact instruction `zxmr_module.submit` is
// given. Nothing is sent before Send; the account that signs is the app's.
//
// `begin(spec)` opens it: `{ title, intro, fields: [{ key, label, value,
// suffix, hint } or { heading }], plan: (values, env, extra) => plan,
// resolve: (values, done(err, extra)) }`, the plan being one of Curate.js's
// (or `{ error }` while the input is not an instruction). A spec with
// `resolve` asks for something first when Review is pressed (the attestation's
// config hash, say) and gives it to `plan` as `extra`.
LogosDialog {
    id: dlg
    objectName: "curatorDialog"

    required property ZxmrClient client

    property var spec: null
    // "form", "confirm" or "sent".
    property string step: "form"
    property var values: ({})
    property var frozen: null
    property string sendError: ""
    property bool sending: false
    property bool resolving: false
    property string sentNote: ""

    readonly property var env: ({ now: client.now, names: client.names, meta: client.tokenMeta })
    readonly property var plan: spec && step === "form" ? spec.plan(values, env) : null
    readonly property var shown: step === "form" ? plan : frozen
    readonly property bool planOk: shown !== null && shown !== undefined && shown.error === undefined
    readonly property string instruction: planOk ? C.json(shown) : ""
    // The form's fields hold something, so an error is worth showing.
    readonly property bool touched: Object.keys(values).some(k => String(values[k]) !== "")

    // For tests.
    readonly property alias nextButton: next
    readonly property alias sendButton: send
    readonly property alias backButton: back
    readonly property alias cancelButton: cancel
    readonly property alias doneButton: done
    readonly property alias fieldRepeater: fields
    readonly property alias instructionItem: jsonText
    readonly property alias effectItem: effectText
    function field(key) {
        for (let i = 0; i < fields.count; ++i) {
            const item = fields.itemAt(i)
            if (item && item.key === key) return item.input
        }
        return null
    }

    function begin(s) {
        spec = s
        const v = {}
        for (const f of s.fields || []) if (f.key !== undefined) v[f.key] = f.value === undefined ? "" : String(f.value)
        values = v
        frozen = null
        sendError = ""
        sentNote = ""
        sending = false
        resolving = false
        step = (s.fields || []).length > 0 ? "form" : "confirm"
        if (step === "confirm") frozen = s.plan(v, env)
        open()
    }

    function review() {
        if (!plan || plan.error !== undefined || resolving) return
        if (!spec.resolve) {
            frozen = plan
            step = "confirm"
            return
        }
        resolving = true
        sendError = ""
        const asked = spec
        spec.resolve(values, function (err, extra) {
            if (spec !== asked) return
            resolving = false
            if (err) { sendError = err; return }
            frozen = asked.plan(values, env, extra)
            step = "confirm"
        })
    }

    function sendNow() {
        if (sending || !planOk) return
        sending = true
        sendError = ""
        const p = frozen
        const submit = function (tokenFor) {
            client.submit(p.title, p.ix, p.raw, function (err, result) {
                sending = false
                if (err) {
                    sendError = tokenFor !== null ? qsTr("The token of market %1 is made, but the market is not opened: %2").arg(tokenFor).arg(err) : err
                    return
                }
                sentNote = p.mode === "timelock"
                    ? (result && result.id !== undefined ? qsTr("Change #%1 is on the timelock.").arg(result.id) : qsTr("The change is on the timelock."))
                    : qsTr("It is applied.")
                // The market took another id than the token was made for
                // (someone opened one in between): the token is not its.
                if (tokenFor !== null && result && result.id !== undefined && Z.num(result.id) !== tokenFor)
                    sentNote = qsTr("The market took id %1, but its token was made for market %2: make market %1's token with create_token before it mints.").arg(result.id).arg(tokenFor)
                step = "sent"
            })
        }
        if (!p.createToken) { submit(null); return }
        // A market's token first: it is named by the id the market will take.
        client.createNextToken(function (err, id) {
            if (err) { sending = false; sendError = qsTr("The market's token was not created: %1").arg(err); return }
            submit(id)
        })
    }

    title: spec ? spec.title : ""
    preferredWidth: 560
    fullPage: true

    body: ColumnLayout {
        spacing: Theme.spacing.medium

        LogosText {
            Layout.fillWidth: true
            visible: dlg.step === "form" && dlg.spec !== null && !!dlg.spec.intro
            text: dlg.spec && dlg.spec.intro ? dlg.spec.intro : ""
            color: Theme.palette.textSecondary
            wrapMode: Text.Wrap
        }

        // The form.
        Repeater {
            id: fields
            model: dlg.step === "form" && dlg.spec ? dlg.spec.fields : []
            delegate: ColumnLayout {
                id: f
                required property var modelData
                readonly property string key: modelData.key === undefined ? "" : modelData.key
                readonly property alias input: input
                Layout.fillWidth: true
                spacing: Theme.spacing.tiny
                LogosText {
                    visible: f.modelData.heading !== undefined
                    Layout.topMargin: Theme.spacing.small
                    text: f.modelData.heading !== undefined ? f.modelData.heading : ""
                    font.weight: Theme.typography.weightBold
                }
                LogosText { visible: f.modelData.heading === undefined; text: f.modelData.label === undefined ? "" : f.modelData.suffix ? f.modelData.label + " (" + f.modelData.suffix + ")" : f.modelData.label; color: Theme.palette.textSecondary }
                LogosTextField {
                    id: input
                    visible: f.modelData.heading === undefined
                    objectName: "field_" + f.key
                    Layout.fillWidth: true
                    placeholderText: f.modelData.placeholder || ""
                    text: f.modelData.value === undefined ? "" : String(f.modelData.value)
                    onTextChanged: {
                        if (f.key === "") return
                        const v = Object.assign({}, dlg.values)
                        v[f.key] = text
                        dlg.values = v
                    }
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: !!f.modelData.hint
                    text: f.modelData.hint || ""
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
        LogosText {
            objectName: "formError"
            Layout.fillWidth: true
            visible: dlg.step === "form" && dlg.plan !== null && dlg.plan.error !== undefined && dlg.touched
            text: dlg.plan && dlg.plan.error !== undefined ? dlg.plan.error : ""
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }

        LogosText {
            objectName: "resolveError"
            Layout.fillWidth: true
            visible: dlg.step === "form" && dlg.sendError !== ""
            text: dlg.sendError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }

        // The confirmation.
        ColumnLayout {
            Layout.fillWidth: true
            visible: dlg.step !== "form"
            spacing: Theme.spacing.medium

            LogosText {
                objectName: "summary"
                Layout.fillWidth: true
                visible: dlg.planOk
                text: dlg.planOk ? dlg.shown.summary : ""
                font.weight: Theme.typography.weightBold
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "planError"
                Layout.fillWidth: true
                visible: dlg.step === "confirm" && dlg.shown !== null && dlg.shown !== undefined && dlg.shown.error !== undefined
                text: dlg.shown && dlg.shown.error !== undefined ? dlg.shown.error : ""
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
            LogosText {
                id: effectText
                objectName: "effect"
                Layout.fillWidth: true
                visible: dlg.planOk
                text: dlg.planOk ? dlg.shown.effect : ""
                color: dlg.planOk && dlg.shown.mode === "timelock" ? Theme.palette.warning : Theme.palette.text
                wrapMode: Text.Wrap
            }
            Repeater {
                model: dlg.planOk && dlg.step === "confirm" ? dlg.shown.caveats : []
                delegate: LogosText {
                    required property string modelData
                    Layout.fillWidth: true
                    text: modelData
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            LogosText {
                objectName: "tokenFirst"
                Layout.fillWidth: true
                visible: dlg.step === "confirm" && dlg.planOk && !!dlg.shown.createToken
                text: qsTr("First, zxmr_module.create_token makes the zXMR token of the market that opens next.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosText {
                Layout.fillWidth: true
                visible: dlg.step === "confirm" && dlg.planOk
                text: qsTr("Sent to zxmr_module.submit, signed by %1:").arg(Z.short(dlg.client.account, 6))
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Rectangle {
                Layout.fillWidth: true
                visible: dlg.planOk
                implicitHeight: jsonText.implicitHeight + 2 * Theme.spacing.medium
                radius: Theme.spacing.radiusMedium
                color: Theme.palette.surfaceRaised
                border.width: Theme.size.borderWidth
                border.color: Theme.palette.borderHairline
                LogosText {
                    id: jsonText
                    objectName: "instruction"
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: Theme.spacing.medium
                    text: dlg.planOk ? C.pretty(dlg.instruction) : ""
                    font.family: Theme.typography.mono
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                }
            }

            LogosText {
                objectName: "sendError"
                Layout.fillWidth: true
                visible: dlg.sendError !== ""
                text: dlg.sendError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "sentNote"
                Layout.fillWidth: true
                visible: dlg.step === "sent"
                text: dlg.sentNote
                color: Theme.palette.success
                wrapMode: Text.Wrap
            }
        }
    }

    leftActions: [
        LogosButton {
            id: cancel
            objectName: "dialogCancel"
            visible: dlg.step !== "sent"
            text: qsTr("Cancel")
            onClicked: dlg.close()
        },
        LogosButton {
            id: back
            objectName: "dialogBack"
            visible: dlg.step === "confirm" && dlg.spec !== null && dlg.spec.fields.length > 0 && !dlg.sending
            text: qsTr("Back")
            onClicked: { dlg.sendError = ""; dlg.step = "form" }
        }
    ]
    rightActions: [
        LogosButton {
            id: next
            objectName: "dialogNext"
            visible: dlg.step === "form"
            variant: LogosButton.Variant.Primary
            enabled: dlg.planOk && !dlg.resolving
            text: dlg.resolving ? qsTr("Reading…") : qsTr("Review")
            onClicked: dlg.review()
        },
        LogosButton {
            id: send
            objectName: "dialogSend"
            visible: dlg.step === "confirm"
            variant: LogosButton.Variant.Primary
            enabled: dlg.planOk && !dlg.sending
            text: dlg.sending ? qsTr("Sending…") : qsTr("Send")
            onClicked: dlg.sendNow()
        },
        LogosButton {
            id: done
            objectName: "dialogDone"
            visible: dlg.step === "sent"
            variant: LogosButton.Variant.Primary
            text: qsTr("Close")
            onClicked: dlg.close()
        }
    ]
}
