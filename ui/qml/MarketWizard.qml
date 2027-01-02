import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Open a market, in small steps and a review. The module says the steps
// (curate_meta's wizardStepDefs, curate/wizard.rs): this renders what it is given.
//   Collaterals: each a token (TokenField) and the price feed that prices XMR in it,
//     which collateral holds the first-loss stake, the attestation the market trusts;
//   Rates and fees, Bonds and stake, Penalties, Amounts (XMR), Time periods and Monero
//     confirmations: the market's parameters, prefilled, a few to a step, each with a
//     link to how it works; the bonds' step also takes the first-loss stake, with what
//     it comes to in XMR at the stake token's feed price;
//   Collateral ratios: each collateral's ratios and the least collateral of a vault;
//   There is no exposure cap here: a market opens with none (the attestation's choice
//   carries `exposure_cap: null`). The cap is a property of the attestation's security,
//   and other markets relying on the attestation could use it up, so one curator does not
//   set it for one market; it will be designed at the attestation's level.
//   Review: every collateral and group of parameters as set, what will be sent
//     (zxmr_module.create_token, then open_market), and Send.
//
// The values live in the client's `marketDraft`, so they stay across Back/Next and
// across closing and opening the wizard, until the market is opened or the draft is
// discarded. Each step has "Reset to defaults" for its own fields only. Nothing is
// greyed without its reason written beside the button, and a field that cannot be used
// is outlined in red with a short message, once it was left or the person tried to go on
// (pressing the greyed button counts).
LogosDialog {
    id: wiz
    objectName: "marketWizard"

    required property ZxmrClient client

    // The draft (client.marketDraft), mutated in place: `rev` says it changed.
    property var draft: null
    property int rev: 0
    // 0..reviewStep-1 the steps (meta.wizardStepDefs), then the review, then sent.
    property int step: 0
    property bool tried: false
    property var touched: ({})
    property bool resolving: false
    property bool sending: false
    property string sendError: ""
    property string sentNote: ""
    property var frozen: null
    property var rowIds: []
    // Opened before the module's constants were read: the draft starts when they are.
    property bool starting: false
    // The fee of both transactions (the token, then the market), which comes out of the same LGO as a stake in it.
    property string fee: ""
    // The feed checks asked and not yet answered.
    property var checking: ({})

    // The module's constants (curate_meta): steps, defaults, the parameters' fields.
    readonly property var meta: client.curateMeta || ({})
    // The steps the module gives: { name, intro, kind: collaterals | ratios | params, extra: "" | stake, id, items }.
    readonly property var stepDefs: meta.wizardStepDefs || []
    readonly property int reviewStep: Math.max(stepDefs.length, 1)
    readonly property var stepDef: step < reviewStep && stepDefs.length > step ? stepDefs[step] : null
    readonly property string stepKind: stepDef ? stepDef.kind : ""
    readonly property var attestation: client.attestation
    readonly property var attCheck: client.attestationCheck
    // The attestation this node's relayer pushes headers to and watches (monero_attestation_module's config),
    // as the module is told of it: it is one of the attestations the wizard lists, and the one whose chain
    // facts are known here. It is not what every market uses.
    readonly property var relayed: client.attestationProgram === "" ? null : ({
        program: client.attestationProgram,
        image: attCheck && attCheck.imageId ? attCheck.imageId : "",
        network: attestation && attestation.chain ? attestation.chain.network : "",
        check: attCheck || null,
        source: attestation && attestation.chain && attestation.config
            ? { max_fork_depth: attestation.chain.max_fork_depth, retention: attestation.config.retention, block_time: 120 * Z.num(attestation.config.second),
                // Its challenge window in milliseconds, if it uses fraud proofs: the chain lag must exceed it.
                challenge_window: client.fraudProof ? Math.round(client.attestationMs(client.fraudParams.challenge_window)) : null }
            : null })
    // What the module answers to the draft (curate_wizard): the last answer stays while the next is asked.
    readonly property var answer: ask.result
    // The attestations that exist (the markets' and the relayed one), how to show them, and the one the draft names.
    readonly property var attSection: answer && answer.attestations ? answer.attestations
        : ({ mode: "paste", known: [], selected: "", back: false, pasted: "", effective: null })
    readonly property var stepAnswer: answer && step < reviewStep ? answer.steps[step] : null
    readonly property var problems: stepAnswer ? stepAnswer.problems : []
    readonly property string reason: stepAnswer ? stepAnswer.reason : ""
    readonly property bool canGoOn: draft !== null && stepAnswer !== null && problems.length === 0 && !ask.pending && !resolving
    readonly property string stepName: step < reviewStep ? (meta.wizardSteps || [])[step] || "" : step === reviewStep ? qsTr("Review") : qsTr("Sent")
    // What a step asks that no longer holds on the review ("" when all does): the market's token is not made for a
    // market the program would refuse.
    readonly property string refusal: {
        const s = answer && !sending ? answer.steps.find(s => s.problems.length > 0) : undefined
        return s ? s.problems[0].message : ""
    }
    // For tests.
    readonly property alias nextButton: next
    readonly property alias backButton: back
    readonly property alias sendButton: send
    readonly property alias resetButton: reset
    readonly property alias discardButton: discard
    readonly property alias moreButton: more
    readonly property alias reasonItem: reasonText
    readonly property alias summaryItem: summaryView

    // What the module is asked about the draft (curate_wizard's request): the attestation the draft names
    // (a known one picked, or one typed) with the one this node relays for, what the account holds of the
    // stake token, and for the plan the attestation's choice.
    function question(choice, plan) {
        return { method: "curate_wizard", args: [{
            draft: { rows: draft.rows, stakeId: draft.stakeId, att: draft.att, params: draft.params, stake: draft.stake },
            relayed: relayed, balance: stakeBalance(), choice: choice, plan: plan }], env: fee === "" ? ({}) : ({ fee: fee }) }
    }

    CurateQuery {
        id: ask
        client: wiz.client
        request: { wiz.rev; return wiz.draft !== null && wiz.visible && wiz.step <= wiz.reviewStep ? wiz.question(null, false) : null }
    }
    // Feeds the module wants checked, once each.
    Connections {
        target: ask
        function onResultChanged() { wiz.checkFeeds() }
    }
    Connections {
        target: wiz.client
        function onCurateMetaChanged() { if (wiz.starting) wiz.start() }
    }

    // The person asked for a price feed to be made: the draft stays where it is.
    signal oracleRequested()

    function createFeed() {
        close()
        oracleRequested()
    }

    // What a new collateral, and a new draft, start as.
    function newRow(id) {
        const q = meta.wizardRatios || {}
        return { id: id, kind: 0, address: "", info: null, infoError: "", feed: "", check: null, secure: q.secure, liq: q.liq, min: q.min }
    }
    function newAtt() { return { pick: "", other: false, program: "", image: "", network: "" } }

    function begin() {
        client.readCurateMeta()
        client.feeOf("open_market", market => client.feeOf("create_token", token => { wiz.fee = String(Z.num(market) + Z.num(token)) }))
        starting = true
        if (client.marketDraft || client.curateMeta) start()
        open()
    }
    function start() {
        starting = false
        if (!client.walletAccountsRead) client.readWalletAccounts()
        if (!client.marketDraft)
            client.marketDraft = { rows: [newRow(1)], nextId: 2, stakeId: 1, att: newAtt(), params: Object.assign({}, meta.wizardParams),
                                   stake: "", step: 0 }
        draft = client.marketDraft
        step = Math.min(draft.step || 0, reviewStep - 1)
        tried = false
        touched = ({})
        sendError = ""
        sentNote = ""
        frozen = null
        sending = false
        resolving = false
        checking = ({})
        syncRows()
    }

    function changed() { rev++ }
    function syncRows() { rowIds = draft.rows.map(r => r.id) }
    function touch(field) {
        const t = Object.assign({}, touched)
        t[field] = true
        touched = t
    }
    function row(id) {
        for (const r of draft.rows) if (r.id === id) return r
        return draft.rows[0]
    }
    function index(id) {
        for (let i = 0; i < draft.rows.length; ++i) if (draft.rows[i].id === id) return i
        return 0
    }
    // The message of a field of the step shown, once it was left or the step tried.
    function message(field) {
        if (!draft || !(tried || touched[field])) return ""
        for (const p of problems) if (p.field === field) return p.message
        return ""
    }
    function go(to) {
        draft.step = Math.min(to, reviewStep - 1)
        step = to
        tried = false
        sendError = ""
        changed()
    }
    function addRow() {
        draft.rows.push(newRow(draft.nextId++))
        syncRows()
        changed()
    }
    function removeRow(id) {
        if (draft.rows.length <= 1) return
        draft.rows = draft.rows.filter(r => r.id !== id)
        if (draft.stakeId === id) draft.stakeId = draft.rows[0].id
        syncRows()
        changed()
    }
    // What each step's "Reset to defaults" puts back: its own fields only.
    function resetStep() {
        if (stepKind === "collaterals") {
            draft.rows = [newRow(draft.nextId++)]
            draft.stakeId = draft.rows[0].id
            draft.att = newAtt()
        } else if (stepKind === "ratios") {
            draft.rows.forEach(r => { r.secure = meta.wizardRatios.secure; r.liq = meta.wizardRatios.liq; r.min = meta.wizardRatios.min })
        } else if (stepKind === "params") {
            for (const f of stepDef.items) draft.params[f.key] = meta.wizardParams[f.key]
            if (stepDef.extra === "stake") draft.stake = ""
        }
        touched = ({})
        tried = false
        syncRows()
        changed()
    }
    function discard() {
        client.marketDraft = null
        rowIds = []
        draft = null
        close()
    }

    // The feeds the module wants checked (that each prices XMR in its row's token), asked once;
    // the answer is kept on the row, and the module asks again about the draft.
    function checkFeeds() {
        const wanted = answer ? answer.checkWanted : {}
        for (const id in wanted) {
            const w = wanted[id], r = draft ? draft.rows.find(x => String(x.id) === id) : undefined, tag = id + "|" + w.key
            if (r === undefined || checking[tag]) continue
            checking[tag] = true
            client.feedCheck(w.feed, w.token, function (err, res) {
                delete checking[tag]
                r.check = err ? { key: w.key, ok: false, code: "error", reason: err } : { key: w.key, ok: !!res.ok, code: res.code || "", reason: res.reason || "" }
                wiz.changed()
            })
        }
    }

    // Review: the attestation's config hash is read first, then the module builds the plan, which is frozen.
    function review() {
        if (!canGoOn) return
        const att = attSection.effective
        resolving = true
        sendError = ""
        client.attestationChoice(att.program, Z.hex(att.image), null, function (err, choice) {
            if (err) { resolving = false; sendError = err; return }
            const q = question(choice, true)
            client.call(q.method, [JSON.stringify(q.args[0]), JSON.stringify(Object.assign({ now: client.now }, client.curateEnv, q.env))], function (err2, r) {
                resolving = false
                if (err2) { sendError = err2; return }
                frozen = r.plan
                go(reviewStep)
            })
        })
    }
    function advance() {
        if (!canGoOn) { tried = true; return }
        if (step < reviewStep - 1) go(step + 1)
        else review()
    }
    function sendNow() {
        if (sending || !frozen || frozen.error !== undefined || summaryView.blocked !== "") return
        sending = true
        sendError = ""
        client.sendPlan(frozen, function (err, note) {
            sending = false
            if (err) { sendError = err; return }
            sentNote = note
            step = reviewStep + 1
            client.marketDraft = null
        })
    }

    // What this account holds of the stake token, in raw units, when the app can read it:
    // LGO from the wallet, a token a market lists from that market's collateral read.
    function stakeBalance() {
        const r = row(draft.stakeId)
        // (the id the module read of the row's address, an address or hex: tokens[row id].id)
        const ts = answer && answer.tokens ? answer.tokens[draft.stakeId] : null
        const id = Number(r.kind) === 0 ? Z.NATIVE_TOKEN : ts ? Z.hex(ts.id) : ""
        if (id === Z.NATIVE_TOKEN) {
            for (const a of client.walletAccounts)
                if (a.id === client.curatorAccount && a.balance !== "") return a.balance
            return null
        }
        for (const m of client.markets)
            for (let i = 0; i < m.collaterals.length; ++i) {
                const c = client.curatorCollaterals[Z.num(m.id) + "/" + i]
                if (c && !m.collaterals[i].retired && Z.hex(m.collaterals[i].spec.token) === id) return String(c.balance)
            }
        return null
    }

    title: qsTr("Open a market · %1").arg(stepName)
    preferredWidth: 640
    fullPage: true

    body: ColumnLayout {
        spacing: Theme.spacing.medium

        // Where the person is: the steps, the review being the end of the last.
        RowLayout {
            objectName: "wizSteps"
            Layout.fillWidth: true
            visible: wiz.step <= wiz.reviewStep
            spacing: Theme.spacing.small
            Repeater {
                model: wiz.meta.wizardSteps || []
                delegate: RowLayout {
                    id: stepItem
                    required property string modelData
                    required property int index
                    readonly property bool done: index < wiz.step
                    readonly property bool current: index === wiz.step
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    Rectangle {
                        Layout.preferredWidth: 24
                        Layout.preferredHeight: 24
                        radius: 12
                        color: stepItem.current ? Theme.palette.primary : "transparent"
                        border.width: stepItem.current ? 0 : Theme.size.borderWidth
                        border.color: stepItem.done ? Theme.palette.success : Theme.palette.borderTertiary
                        LogosText {
                            anchors.centerIn: parent
                            text: stepItem.done ? "✓" : String(stepItem.index + 1)
                            color: stepItem.current ? Theme.palette.primaryForeground : stepItem.done ? Theme.palette.success : Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                    // Only the step the person is at is named (the title has it too): eight names would not fit a line.
                    LogosText {
                        visible: stepItem.current
                        text: stepItem.modelData
                        color: stepItem.current ? Theme.palette.text : Theme.palette.textSecondary
                        font.weight: stepItem.current ? Theme.typography.weightMedium : Theme.typography.weightRegular
                        font.pixelSize: Theme.typography.secondaryText
                        elide: Text.ElideRight
                    }
                    Rectangle {
                        Layout.fillWidth: true
                        visible: stepItem.index < (wiz.meta.wizardSteps || []).length - 1
                        Layout.minimumWidth: 8
                        height: 1
                        color: stepItem.done ? Theme.palette.success : Theme.palette.borderHairline
                    }
                }
            }
        }
        LogosText {
            objectName: "wizStepText"
            Layout.fillWidth: true
            visible: wiz.step < wiz.reviewStep
            text: !wiz.stepDef ? "" : wiz.stepDef.intro
                + (wiz.stepDef.id === "periods" && wiz.answer && wiz.answer.timelockNote ? " " + wiz.answer.timelockNote : "")
            color: Theme.palette.textSecondary
            wrapMode: Text.Wrap
        }

        // ── Step 1 ──────────────────────────────────────────────────────
        ColumnLayout {
            objectName: "wizStep1"
            Layout.fillWidth: true
            visible: wiz.stepKind === "collaterals" && wiz.draft !== null
            spacing: Theme.spacing.medium

            Repeater {
                model: wiz.rowIds
                delegate: ColumnLayout {
                    id: rowItem
                    required property int modelData
                    required property int index
                    readonly property var r: wiz.draft ? wiz.row(modelData) : null
                    readonly property int n: index
                    // What the module says of the token chosen.
                    readonly property var ts: wiz.answer && wiz.answer.tokens[modelData] || null
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small

                    RowLayout {
                        Layout.fillWidth: true
                        LogosText {
                            Layout.fillWidth: true
                            text: qsTr("Collateral %1").arg(rowItem.n + 1)
                            font.weight: Theme.typography.weightBold
                        }
                        ActionButton {
                            objectName: "wizRemove" + rowItem.n
                            text: qsTr("Remove")
                            showReason: true
                            reason: wiz.rowIds.length <= 1 ? qsTr("A market lists at least one collateral.") : ""
                            onClicked: wiz.removeRow(rowItem.modelData)
                        }
                    }

                    TokenField {
                        id: tf
                        objectName: "wizToken" + rowItem.n
                        Layout.fillWidth: true
                        client: wiz.client
                        label: qsTr("Token")
                        showErrors: wiz.tried && wiz.message("token" + rowItem.modelData) !== ""
                        Component.onCompleted: {
                            const r = rowItem.r
                            kind = r.kind
                            info = r.info
                            infoError = r.infoError
                            setAddress(r.address)
                        }
                        onEdited: {
                            const r = rowItem.r
                            r.kind = kind
                            r.address = address
                            r.info = info
                            r.infoError = infoError
                            wiz.changed()
                        }
                    }

                    LogosText { text: qsTr("Price feed"); color: Theme.palette.textSecondary }
                    LogosComboBox {
                        id: feedBox
                        objectName: "wizFeed" + rowItem.n
                        Layout.fillWidth: true
                        readonly property var listed: wiz.answer && wiz.answer.feedOptions[rowItem.modelData] || { none: false, options: [] }
                        readonly property string placeholder: rowItem.ts === null || rowItem.ts.id === "" ? qsTr("Choose the token first")
                            : listed.none ? qsTr("No feed prices XMR in this token yet") : qsTr("Choose a price feed")
                        readonly property var options: [{ value: "", label: placeholder }].concat(listed.options.map(o => ({ value: o.account, label: o.label })))
                        readonly property bool noFeeds: options.length <= 1
                        model: options
                        textRole: "label"
                        // The feed chosen, in the list. The box puts its own index back when the list changes, so it is set after.
                        readonly property int chosen: {
                            for (let i = 0; i < options.length; ++i) if (Z.hex(options[i].value) === Z.hex(rowItem.r.feed)) return i
                            return 0
                        }
                        Binding { target: feedBox; property: "currentIndex"; value: feedBox.chosen; delayed: true; restoreMode: Binding.RestoreNone }
                        onActivated: index => {
                            rowItem.r.feed = options[index].value
                            rowItem.r.check = null
                            wiz.touch("feed" + rowItem.modelData)
                            wiz.changed()
                        }
                        ErrorFrame { active: wiz.message("feed" + rowItem.modelData) !== "" }
                    }
                    LogosText {
                        objectName: "wizFeedProblem" + rowItem.n
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: wiz.message("feed" + rowItem.modelData)
                        color: Theme.palette.error
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizFeedLine" + rowItem.n
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: wiz.answer && wiz.answer.feedLines[rowItem.modelData] || ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    Reason {
                        objectName: "wizNoFeed" + rowItem.n
                        Layout.fillWidth: true
                        readonly property bool none: feedBox.listed.none
                        text: none ? qsTr("No price feed values XMR in this token yet. Your entries are kept while you make one.") : ""
                        linkText: none ? qsTr("Create a feed on Relay → Oracle ›") : ""
                        onLinked: wiz.createFeed()
                    }
                    LogosText {
                        Layout.fillWidth: true
                        visible: !feedBox.noFeeds
                        text: qsTr("Only feeds of XMR in this token are listed.")
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosRadioButton {
                        objectName: "wizStakeIn" + rowItem.n
                        Layout.fillWidth: true
                        text: qsTr("Hold the first-loss stake in this collateral")
                        checked: { wiz.rev; return wiz.draft !== null && wiz.draft.stakeId === rowItem.modelData }
                        onClicked: { wiz.draft.stakeId = rowItem.modelData; wiz.changed() }
                    }
                    Rectangle { Layout.fillWidth: true; height: 1; color: Theme.palette.borderHairline }
                }
            }

            ActionButton {
                objectName: "wizAddCollateral"
                text: qsTr("+ Add a collateral")
                showReason: true
                reason: wiz.rowIds.length >= wiz.meta.maxCollaterals ? qsTr("A market lists at most %1 collaterals.").arg(wiz.meta.maxCollaterals) : ""
                onClicked: wiz.addRow()
            }

            LogosText { text: qsTr("The attestation the market trusts"); font.weight: Theme.typography.weightBold }
            LogosText {
                Layout.fillWidth: true
                text: qsTr("A market names its attestation for life. These are the attestations found on LEZ: those the markets name, and the one your node relays for.")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "wizAttNone"
                Layout.fillWidth: true
                visible: wiz.attSection.known.length === 0
                text: qsTr("No attestation was found: no market names one yet, and your node relays for none. Paste the address of the one to use.")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Repeater {
                model: wiz.attSection.mode === "paste" ? [] : wiz.attSection.known
                delegate: ColumnLayout {
                    id: attItem
                    required property var modelData
                    required property int index
                    Layout.fillWidth: true
                    spacing: Theme.spacing.tiny
                    LogosRadioButton {
                        objectName: "wizAtt" + attItem.index
                        Layout.fillWidth: true
                        text: attItem.modelData.short
                        checked: wiz.attSection.selected === attItem.modelData.key
                        onClicked: { wiz.draft.att.pick = attItem.modelData.key; wiz.draft.att.other = false; wiz.changed() }
                    }
                    LogosText {
                        objectName: "wizAttFacts" + attItem.index
                        Layout.fillWidth: true
                        text: qsTr("Image id %1 · Monero %2").arg(attItem.modelData.imageShort).arg(attItem.modelData.network !== "" ? attItem.modelData.network : qsTr("unknown"))
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizAttBuild" + attItem.index
                        Layout.fillWidth: true
                        text: attItem.modelData.buildText
                        color: attItem.modelData.build === "reviewed" ? Theme.palette.success
                              : attItem.modelData.build === "other" || attItem.modelData.build === "unverified" ? Theme.palette.error
                              : Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizAttRelay" + attItem.index
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: attItem.modelData.relayedText
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizAttUsed" + attItem.index
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: attItem.modelData.usedBy
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
            }
            LogosText {
                objectName: "wizAttProblem"
                Layout.fillWidth: true
                visible: text !== "" && wiz.attSection.mode !== "paste"
                text: wiz.message("attPick")
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
            LogosLink {
                objectName: "wizAttOther"
                visible: wiz.attSection.mode !== "paste"
                text: qsTr("Use another…")
                onActivated: { wiz.draft.att.other = true; wiz.changed() }
            }
            ColumnLayout {
                objectName: "wizAttPaste"
                Layout.fillWidth: true
                visible: wiz.attSection.mode === "paste"
                WizField {
                    objectName: "wizAttProgram"
                    label: qsTr("Attestation address")
                    help: qsTr("A LEZ address, as the LEZ App shows it (letters and digits, about 44 of them). 64 hexadecimal digits work too.")
                    text: { wiz.rev; return wiz.draft ? wiz.draft.att.program : "" }
                    message: wiz.message("attProgram")
                    onEdited: t => { wiz.draft.att.program = t; wiz.changed() }
                    onBlurred: wiz.touch("attProgram")
                }
                LogosText {
                    objectName: "wizAttPasted"
                    Layout.fillWidth: true
                    visible: { wiz.rev; return wiz.draft !== null && wiz.attSection.pasted !== "" && wiz.attSection.pasted !== wiz.draft.att.program.trim() }
                    text: qsTr("As an address: %1").arg(wiz.attSection.pasted)
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                WizField {
                    objectName: "wizAttImage"
                    label: qsTr("Its image id (64 hex digits)")
                    help: qsTr("As its deployer published it: no program can check it. It is fixed for the market's life.")
                    text: { wiz.rev; return wiz.draft ? wiz.draft.att.image : "" }
                    message: wiz.message("attImage")
                    onEdited: t => { wiz.draft.att.image = t; wiz.changed() }
                    onBlurred: wiz.touch("attImage")
                }
                WizField {
                    objectName: "wizAttNetwork"
                    label: qsTr("Monero address format")
                    help: qsTr("Mainnet, Stagenet or Testnet: the format of the addresses the attestation reads. A regtest chain uses Mainnet's.")
                    text: { wiz.rev; return wiz.draft ? wiz.draft.att.network : "" }
                    message: wiz.message("attNetwork")
                    onEdited: t => { wiz.draft.att.network = t; wiz.changed() }
                    onBlurred: wiz.touch("attNetwork")
                }
                LogosLink {
                    objectName: "wizAttBack"
                    visible: wiz.attSection.back
                    text: qsTr("Choose from the attestations found")
                    onActivated: { wiz.draft.att.other = false; wiz.changed() }
                }
            }
        }

        // ── The steps after the collaterals: ratios, parameters, the stake ──
        Repeater {
            model: wiz.stepDefs
            delegate: ColumnLayout {
                id: stepBox
                required property var modelData
                required property int index
                objectName: "wizStepBox" + index
                Layout.fillWidth: true
                visible: wiz.step === index && modelData.kind !== "collaterals" && wiz.draft !== null
                spacing: Theme.spacing.small

                // Each collateral's ratios and its least collateral.
                Repeater {
                    model: stepBox.modelData.kind === "ratios" ? wiz.rowIds : []
                    delegate: ColumnLayout {
                        id: ratio
                        required property int modelData
                        required property int index
                        readonly property var r: wiz.draft ? wiz.row(modelData) : null
                        readonly property var ts: wiz.answer && wiz.answer.tokens[modelData] || null
                        Layout.fillWidth: true
                        spacing: Theme.spacing.small
                        LogosText {
                            Layout.fillWidth: true
                            Layout.topMargin: Theme.spacing.small
                            text: qsTr("Collateral %1 · %2").arg(ratio.index + 1).arg(ratio.ts ? ratio.ts.display : "")
                            font.weight: Theme.typography.weightBold
                        }
                        WizField {
                            objectName: "wizSecure" + ratio.index
                            label: qsTr("Secure ratio"); suffix: "%"
                            help: qsTr("An operator must keep its collateral at this share of the value it may owe (at the feed's price) to take new deposits. At least the liquidation ratio.")
                            text: { wiz.rev; return ratio.r ? ratio.r.secure : "" }
                            message: wiz.message("secure" + ratio.modelData)
                            onEdited: t => { ratio.r.secure = t; wiz.changed() }
                            onBlurred: wiz.touch("secure" + ratio.modelData)
                        }
                        WizField {
                            objectName: "wizLiq" + ratio.index
                            label: qsTr("Liquidation ratio"); suffix: "%"
                            help: qsTr("Below this share of the value it owes, a vault is flagged and, after the liquidation delay, liquidated.")
                            text: { wiz.rev; return ratio.r ? ratio.r.liq : "" }
                            message: wiz.message("liq" + ratio.modelData)
                            onEdited: t => { ratio.r.liq = t; wiz.changed() }
                            onBlurred: wiz.touch("liq" + ratio.modelData)
                        }
                        WizField {
                            objectName: "wizMin" + ratio.index
                            label: qsTr("Least collateral of a vault"); suffix: ratio.ts ? ratio.ts.symbol : ""
                            help: qsTr("An operator registers a vault with at least this much of the token (0 for none). Set it for the token and its price; you can change it later, on the timelock.")
                            text: { wiz.rev; return ratio.r ? ratio.r.min : "" }
                            message: wiz.message("min" + ratio.modelData)
                            onEdited: t => { ratio.r.min = t; wiz.changed() }
                            onBlurred: wiz.touch("min" + ratio.modelData)
                        }
                    }
                }

                // The market's parameters the step asks (the module's items), each with its link.
                Repeater {
                    model: stepBox.modelData.items
                    delegate: WizField {
                        required property var modelData
                        objectName: "wiz_p_" + modelData.key
                        label: modelData.label
                        suffix: modelData.suffix
                        help: modelData.help
                        doc: modelData.doc
                        text: { wiz.rev; return wiz.draft ? wiz.draft.params[modelData.key] : "" }
                        message: wiz.message("p_" + modelData.key)
                        onEdited: t => { wiz.draft.params[modelData.key] = t; wiz.changed() }
                        onBlurred: wiz.touch("p_" + modelData.key)
                    }
                }

                // The first-loss stake, with what it comes to.
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    visible: stepBox.modelData.extra === "stake"
                    WizField {
                        objectName: "wizStake"
                        label: qsTr("First-loss stake")
                        suffix: wiz.answer ? wiz.answer.stakeSymbol : ""
                        help: qsTr("Locked from your account when the market opens, in the stake token chosen in the first step. It is the first to absorb a loss.")
                        text: { wiz.rev; return wiz.draft ? wiz.draft.stake : "" }
                        message: wiz.message("stake")
                        onEdited: t => { wiz.draft.stake = t; wiz.changed() }
                        onBlurred: wiz.touch("stake")
                    }
                    LogosText {
                        objectName: "wizStakeBalance"
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: wiz.answer ? wiz.answer.stakeBalanceText : ""
                        color: wiz.answer && wiz.answer.stakeOverBalance ? Theme.palette.warning : Theme.palette.textSecondary
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizStakeXmr"
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: wiz.answer ? wiz.answer.stakeAsXmr : ""
                        color: Theme.palette.textSecondary
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        objectName: "wizStakeCovers"
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: wiz.answer ? wiz.answer.stakeCovers : ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
        LogosText {
            objectName: "wizParamsProblem"
            Layout.fillWidth: true
            visible: text !== "" && wiz.stepKind === "params"
            text: wiz.message("params")
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }

        // ── Review and sent ─────────────────────────────────────────────
        // What the market starts with, every collateral and every group of parameters as set
        // (the module's rulesGroups): each group a heading over a table of label and value,
        // two pairs a line when there is room.
        ColumnLayout {
            objectName: "wizRulesSummary"
            Layout.fillWidth: true
            visible: wiz.step === wiz.reviewStep
            spacing: Theme.spacing.medium
            Repeater {
                model: wiz.answer && wiz.step === wiz.reviewStep ? (wiz.answer.rulesGroups || []) : []
                delegate: ColumnLayout {
                    id: rulesGroup
                    required property var modelData
                    required property int index
                    objectName: "wizRulesGroup" + index
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText {
                        Layout.fillWidth: true
                        text: rulesGroup.modelData.title
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                    }
                    GridLayout {
                        Layout.fillWidth: true
                        columns: width >= 560 ? 4 : 2
                        columnSpacing: Theme.spacing.large
                        rowSpacing: Theme.spacing.small
                        Repeater {
                            model: rulesGroup.modelData.rows
                            delegate: RowLayout {
                                required property var modelData
                                Layout.columnSpan: 2
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                spacing: Theme.spacing.medium
                                LogosText {
                                    Layout.fillWidth: true
                                    text: modelData.label
                                    color: Theme.palette.textSecondary
                                    wrapMode: Text.Wrap
                                }
                                LogosText {
                                    Layout.alignment: Qt.AlignRight | Qt.AlignTop
                                    text: modelData.value
                                    horizontalAlignment: Text.AlignRight
                                }
                            }
                        }
                    }
                }
            }
        }
        PlanSummary {
            id: summaryView
            objectName: "wizSummary"
            Layout.fillWidth: true
            visible: wiz.step >= wiz.reviewStep
            client: wiz.client
            plan: wiz.frozen
            confirming: wiz.step === wiz.reviewStep
            refusal: wiz.refusal
            sendError: wiz.step >= wiz.reviewStep ? wiz.sendError : ""
            sentNote: wiz.step === wiz.reviewStep + 1 ? wiz.sentNote : ""
        }
        LogosText {
            objectName: "wizResolveError"
            Layout.fillWidth: true
            visible: wiz.step < wiz.reviewStep && text !== ""
            text: wiz.sendError !== "" ? wiz.sendError : ask.error
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }

        // Why the button is greyed out.
        LogosText {
            id: reasonText
            objectName: "wizReason"
            Layout.fillWidth: true
            visible: wiz.step < wiz.reviewStep && wiz.reason !== ""
            text: wiz.reason
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        LogosText {
            objectName: "wizSendReason"
            Layout.fillWidth: true
            visible: wiz.step === wiz.reviewStep && (wiz.frozen === null || wiz.frozen.error !== undefined)
            text: wiz.frozen && wiz.frozen.error !== undefined ? qsTr("Cannot send: %1").arg(wiz.frozen.error) : qsTr("Cannot send: nothing is ready to send.")
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
    }

    leftActions: [
        LogosButton {
            id: cancel
            objectName: "wizCancel"
            visible: wiz.step <= wiz.reviewStep
            text: qsTr("Close")
            onClicked: wiz.close()
        },
        LogosButton {
            id: back
            objectName: "wizBack"
            visible: wiz.step >= 1 && wiz.step <= wiz.reviewStep
            enabled: !wiz.sending
            text: qsTr("Back")
            onClicked: wiz.go(wiz.step - 1)
        },
        LogosButton {
            id: more
            objectName: "wizMore"
            visible: wiz.step <= wiz.reviewStep
            text: qsTr("More ⌄")
            onClicked: moreMenu.popupUnder(more)
            LogosMenu {
                id: moreMenu
                LogosMenuItem {
                    id: reset
                    objectName: "wizReset"
                    text: qsTr("Reset this step to defaults")
                    enabled: wiz.step < wiz.reviewStep
                    onTriggered: wiz.resetStep()
                }
                LogosMenuItem {
                    id: discard
                    objectName: "wizDiscard"
                    text: qsTr("Discard the draft")
                    onTriggered: wiz.discard()
                }
            }
        }
    ]
    rightActions: [
        // A greyed button still answers a press: the fields to fix are marked.
        Item {
            id: nextWrap
            visible: wiz.step < wiz.reviewStep
            implicitWidth: next.implicitWidth
            implicitHeight: next.implicitHeight
            LogosButton {
                id: next
                objectName: "wizNext"
                anchors.fill: parent
                variant: LogosButton.Variant.Primary
                enabled: wiz.canGoOn
                text: wiz.resolving ? qsTr("Reading…") : wiz.step === wiz.reviewStep - 1 ? qsTr("Review") : qsTr("Next")
                onClicked: wiz.advance()
            }
            MouseArea {
                objectName: "wizNextGreyed"
                anchors.fill: parent
                enabled: !next.enabled
                onClicked: wiz.tried = true
            }
        },
        LogosButton {
            id: send
            objectName: "wizSend"
            visible: wiz.step === wiz.reviewStep
            variant: LogosButton.Variant.Primary
            enabled: wiz.frozen !== null && wiz.frozen.error === undefined && summaryView.blocked === "" && !wiz.sending
            text: wiz.sending ? qsTr("Opening…") : qsTr("Open a market")
            onClicked: wiz.sendNow()
        },
        LogosButton {
            id: done
            objectName: "wizDone"
            visible: wiz.step === wiz.reviewStep + 1
            variant: LogosButton.Variant.Primary
            text: qsTr("Close")
            onClicked: wiz.close()
        }
    ]
}
