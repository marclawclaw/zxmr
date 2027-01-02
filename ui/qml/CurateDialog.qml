import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// A curator's action in two steps: a small form for the value (none for an
// action with nothing to fill in), then a confirmation that says what the
// program will do, when, and the exact instruction `zxmr_module.submit` is
// given. Nothing is sent before Send; the account that signs is the app's.
//
// `begin(spec)` opens it: `{ title, intro, cancels (it withdraws a change: the buttons say so), fields: [{ key, label, value,
// suffix, hint, options: [{ value, label }] } or { heading }], request: (values) => ({ method, args }) }`
// (a field with `options` is chosen from them; with `other: "Another … (paste it)"` too,
// the last choice, which opens the text field for a value that is not listed). The
// request is zxmr_module's `curate_plan` for the values (CurateQuery asks it again as
// they change); its answer is the plan, or `{ error, field? }` while the input is not
// an instruction. Review waits for the answer to the values as they stand. A spec
// with no fields asks at `begin`, and its confirmation waits for the answer.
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
    property string sentNote: ""

    // The question of the values as they stand: nothing once sent (the plan shown is frozen).
    readonly property CurateQuery planQuery: CurateQuery {
        client: dlg.client
        request: dlg.spec !== null && dlg.step !== "sent" ? dlg.spec.request(dlg.values) : null
    }
    // The answer so far: the plan, or `{ error }` (also of a call that failed); the last one
    // while the next is asked.
    readonly property var plan: spec && step === "form" ? answer : null
    readonly property var answer: planQuery.result !== null ? planQuery.result : planQuery.error !== "" ? { error: planQuery.error } : null
    readonly property var shown: step === "form" ? plan : frozen
    readonly property bool shownOk: shown !== null && shown !== undefined && shown.error === undefined
    // Review and Send act on an answer to what the form holds now.
    readonly property bool planOk: shownOk && !(step === "form" && planQuery.pending)
    readonly property string instruction: shownOk ? shown.instruction : ""
    // The form's fields hold something, so an error is worth showing.
    readonly property bool touched: Object.keys(values).some(k => String(values[k]) !== "")

    // For tests.
    readonly property alias nextButton: next
    readonly property alias sendButton: send
    readonly property alias backButton: back
    readonly property alias cancelButton: cancel
    readonly property alias doneButton: done
    readonly property alias fieldRepeater: fields
    // The person pressed the greyed Review: the fields to fix are marked.
    property bool tried: false
    readonly property alias reasonItem: reviewReason
    readonly property alias instructionItem: summaryView.instructionItem
    readonly property alias effectItem: summaryView.effectItem
    function field(key) {
        for (let i = 0; i < fields.count; ++i) {
            const item = fields.itemAt(i)
            if (item && item.key === key) return item.input
        }
        return null
    }

    // A spec with no fields has its plan frozen as soon as it is answered.
    readonly property Connections settle: Connections {
        target: dlg.planQuery
        function onPendingChanged() {
            if (dlg.step === "confirm" && dlg.frozen === null && !dlg.planQuery.pending && dlg.answer !== null) dlg.frozen = dlg.answer
        }
    }

    function begin(s) {
        // The last spec's answer goes with it.
        spec = null
        const v = {}
        for (const f of s.fields || []) if (f.key !== undefined) v[f.key] = f.value === undefined ? "" : String(f.value)
        values = v
        frozen = null
        tried = false
        sendError = ""
        sentNote = ""
        sending = false
        step = (s.fields || []).length > 0 ? "form" : "confirm"
        spec = s
        open()
    }

    function review() {
        if (!planOk || step !== "form") return
        frozen = plan
        step = "confirm"
    }

    function sendNow() {
        if (sending || !planOk) return
        sending = true
        sendError = ""
        const asked = spec
        client.sendPlan(frozen, function (err, note) {
            // (another action may have been begun since)
            if (spec !== asked) return
            sending = false
            if (err) { sendError = err; return }
            sentNote = note
            step = "sent"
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
                // A field with options is chosen from them; the text field under it holds the value.
                readonly property var options: f.modelData.optionsFor !== undefined ? f.modelData.optionsFor(dlg.values) : f.modelData.options !== undefined ? f.modelData.options : []
                readonly property bool hasOther: f.modelData.other !== undefined
                readonly property bool picks: options.length > 0 || hasOther
                // The last choice, "Another …", was taken: the value is typed.
                property bool pasting: false
                readonly property var choices: hasOther ? options.concat([{ value: "", label: f.modelData.other, other: true }]) : options
                LogosComboBox {
                    id: choice
                    objectName: "choice_" + f.key
                    visible: f.picks
                    Layout.fillWidth: true
                    model: f.choices
                    textRole: "label"
                    currentIndex: {
                        if (f.pasting) return f.choices.length - 1
                        for (let i = 0; i < f.options.length; ++i) if (f.options[i].value === input.text) return i
                        return -1
                    }
                    onActivated: index => {
                        f.pasting = f.choices[index].other === true
                        input.text = f.pasting ? "" : f.choices[index].value
                    }
                    ErrorFrame { active: dlg.tried && dlg.plan !== null && dlg.plan.error !== undefined && dlg.plan.field === f.key }
                }
                // A token is chosen with its details loaded (TokenField): the field under
                // it holds the id, or nothing while the token is not known to exist.
                readonly property bool isToken: f.modelData.token === true
                TokenField {
                    id: tokenPick
                    objectName: "token_" + f.key
                    visible: f.isToken
                    Layout.fillWidth: true
                    client: dlg.client
                    nativeAllowed: true
                    showErrors: dlg.tried
                    onEdited: if (f.isToken) input.text = loaded ? (native_ ? "native" : tokenId) : ""
                    Component.onCompleted: {
                        if (!f.isToken) return
                        const v = f.modelData.value === undefined ? "" : String(f.modelData.value)
                        if (v === "native" || v === "") kind = 0
                        else { kind = 1; setAddress(v) }
                    }
                }
                LogosTextField {
                    id: input
                    visible: f.modelData.heading === undefined && (!f.picks || f.pasting) && !f.isToken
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
                    // A value the plan refuses, once the field was left or Review tried.
                    property bool blurred: false
                    onActiveFocusChanged: if (!activeFocus && text !== "") blurred = true
                    ErrorFrame { active: (input.blurred || dlg.tried) && dlg.plan !== null && dlg.plan.error !== undefined && dlg.plan.field === f.key }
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
        // Why Review is greyed out: always said, in red once the form was filled or Review pressed.
        LogosText {
            id: reviewReason
            objectName: "formError"
            Layout.fillWidth: true
            visible: dlg.step === "form" && dlg.plan !== null && dlg.plan.error !== undefined
            text: dlg.plan && dlg.plan.error !== undefined ? dlg.plan.error : ""
            color: dlg.touched || dlg.tried ? Theme.palette.error : Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }

        // The confirmation.
        PlanSummary {
            id: summaryView
            Layout.fillWidth: true
            visible: dlg.step !== "form"
            client: dlg.client
            plan: dlg.shown
            confirming: dlg.step === "confirm"
            sendError: dlg.sendError
            sentNote: dlg.step === "sent" ? dlg.sentNote : ""
        }
    }

    leftActions: [
        LogosButton {
            id: cancel
            objectName: "dialogCancel"
            visible: dlg.step !== "sent"
            // Beside an action that cancels something, "Cancel" would say both.
            text: dlg.spec && dlg.spec.cancels ? qsTr("Keep it") : qsTr("Cancel")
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
        // A greyed Review still answers a press: the fields to fix are marked.
        Item {
            visible: dlg.step === "form"
            implicitWidth: next.implicitWidth
            implicitHeight: next.implicitHeight
            LogosButton {
                id: next
                objectName: "dialogNext"
                anchors.fill: parent
                variant: LogosButton.Variant.Primary
                enabled: dlg.planOk
                text: qsTr("Review")
                onClicked: dlg.review()
            }
            MouseArea { anchors.fill: parent; enabled: !next.enabled; onClicked: dlg.tried = true }
        },
        LogosButton {
            id: send
            objectName: "dialogSend"
            visible: dlg.step === "confirm"
            variant: LogosButton.Variant.Primary
            enabled: dlg.planOk && !dlg.sending
            text: dlg.sending ? qsTr("Sending…") : dlg.frozen === null ? qsTr("Reading…") : dlg.spec && dlg.spec.cancels ? qsTr("Cancel the change") : qsTr("Send")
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
