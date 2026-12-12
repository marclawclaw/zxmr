import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Curate.js" as C

// Open a market, in three steps and a review:
//   1 Collaterals: each a token (TokenField) and the price feed that prices XMR in it,
//     which collateral holds the first-loss stake, the attestation the market trusts;
//   2 Rates and fees: each collateral's ratios and the market's parameters, prefilled;
//   3 The first-loss stake and the attestation's exposure cap, with what they come to
//     in XMR and in the collateral at the stake token's feed price;
//   Review: what will be sent (zxmr_module.create_token, then open_market), and Send.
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
    // 0..2 the steps, 3 the review, 4 sent.
    property int step: 0
    property bool tried: false
    property var touched: ({})
    property bool resolving: false
    property bool sending: false
    property string sendError: ""
    property string sentNote: ""
    property var frozen: null
    property var rowIds: []

    readonly property var attestation: client.attestation
    readonly property var attCheck: client.attestationCheck
    // The attestation of Settings, as the form would take it.
    readonly property var settingsAtt: ({
        program: client.attestationProgram,
        image: attCheck && attCheck.imageId ? attCheck.imageId : "",
        network: attestation && attestation.chain ? attestation.chain.network : "" })
    readonly property var env: {
        rev
        const d = draft
        const source = d && Z.hex(effectiveAtt().program) === client.attestationProgram ? C.sourceOf(client.attestation) : null
        return { now: client.now, names: client.names, meta: d ? C.wizardMeta(d, client.tokenMeta) : client.tokenMeta,
                 oracle: client.oracle, source: source }
    }
    readonly property var problems: {
        rev
        if (!draft) return []
        return step === 0 ? C.wizardStep1(effective(), env) : step === 1 ? C.wizardStep2(draft, env) : step === 2 ? C.wizardStep3(draft, env) : []
    }
    readonly property string reason: C.wizardReason(problems)
    readonly property bool canGoOn: draft !== null && problems.length === 0 && !resolving
    readonly property string stepName: step < 3 ? C.WIZARD_STEPS[step] : qsTr("Review")
    // For tests.
    readonly property alias nextButton: next
    readonly property alias backButton: back
    readonly property alias sendButton: send
    readonly property alias resetButton: reset
    readonly property alias reasonItem: reasonText
    readonly property alias summaryItem: summaryView

    // The draft, with the attestation as chosen.
    function effectiveAtt() {
        const a = draft.att
        return a.custom ? a : settingsAtt
    }
    function effective() {
        const d = Object.assign({}, draft)
        d.att = effectiveAtt()
        return d
    }

    function begin() {
        if (!client.marketDraft) client.marketDraft = C.wizardDraft()
        draft = client.marketDraft
        step = Math.min(draft.step || 0, 2)
        tried = false
        touched = ({})
        sendError = ""
        sentNote = ""
        frozen = null
        sending = false
        resolving = false
        syncRows()
        draft.rows.forEach(r => checkFeed(r))
        open()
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
        rev
        if (!draft || !(tried || touched[field])) return ""
        for (const p of problems) if (p.field === field) return p.message
        return ""
    }
    function go(to) {
        draft.step = Math.min(to, 2)
        step = to
        tried = false
        sendError = ""
        changed()
    }
    function addRow() {
        const r = C.wizardRow(draft.nextId++)
        draft.rows.push(r)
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
    function resetStep() {
        C.wizardReset(draft, step)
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

    // Whether the feed of a row prices XMR in its token: the program says so too.
    function checkFeed(r) {
        const ts = Z.tokenState(r.kind, r.address, r.info, r.infoError)
        const feed = Z.hex(r.feed)
        if (feed === "" || ts.id === "") return
        const f = Z.feedAt(client.oracle, feed)
        if (!f || Z.feedQuote(f) !== ts.id) return
        const key = C.wizardCheckKey(r)
        if (r.check && r.check.key === key) return
        client.feedCheck(feed, ts.id, function (err, res) {
            if (C.wizardCheckKey(r) !== key) return
            r.check = err ? { key: key, ok: false, code: "error", reason: err } : { key: key, ok: !!res.ok, code: res.code || "", reason: res.reason || "" }
            wiz.changed()
        })
    }
    function feedOptions(r) {
        const ts = Z.tokenState(r.kind, r.address, r.info, r.infoError)
        const feeds = ts.id === "" ? [] : Z.feedsFor(client.oracle, ts.id)
        const opts = [{ value: "", label: ts.id === "" ? qsTr("Choose the token first")
                         : feeds.length === 0 ? qsTr("No feed prices XMR in this token yet") : qsTr("Choose a price feed") }]
        let has = Z.hex(r.feed) === ""
        for (const f of feeds) {
            opts.push({ value: f.account, label: Z.feedLabel(f, env.meta) })
            if (Z.hex(f.account) === Z.hex(r.feed)) has = true
        }
        if (!has) {
            const f = Z.feedAt(client.oracle, r.feed)
            opts.push({ value: Z.hex(r.feed), label: f ? Z.feedLabel(f, env.meta) : Z.short(r.feed, 6) })
        }
        return opts
    }

    // Review: the attestation's config hash is read first, then the plan is frozen.
    function review() {
        if (!canGoOn || resolving) return
        const d = effective()
        const cap = String(d.cap || "").trim()
        resolving = true
        sendError = ""
        client.attestationChoice(Z.hex(d.att.program), Z.hex(d.att.image), cap === "" ? "" : Z.parseXmr(cap), function (err, choice) {
            resolving = false
            if (err) { sendError = err; return }
            const e = Object.assign({}, env)
            frozen = C.planOpenMarket(C.wizardValues(d), e, choice)
            go(3)
        })
    }
    function advance() {
        if (!canGoOn) { tried = true; return }
        if (step < 2) go(step + 1)
        else review()
    }
    function sendNow() {
        if (sending || !frozen || frozen.error !== undefined) return
        sending = true
        sendError = ""
        client.sendPlan(frozen, function (err, note) {
            sending = false
            if (err) { sendError = err; return }
            sentNote = note
            step = 4
            client.marketDraft = null
        })
    }

    // What the stake and the cap come to, at the stake token's feed price.
    function stakeRow() { return C.wizardStakeRow(draft) }
    function stakePrice() { return C.feedPrice(env, stakeRow().feed) }
    function stakeMeta() { return C.wizardStakeMeta(draft) }
    function stakeSymbol() { const m = stakeMeta(); return m && m.symbol ? m.symbol : qsTr("the stake token") }
    function stakeAsXmr() {
        rev
        const base = C.parseUnits(draft.stake, stakeMeta())
        if (base === null || base === "0") return ""
        const p = stakePrice()
        if (p === null) return qsTr("No price yet on the stake token's feed: it cannot be shown in XMR.")
        return qsTr("About %1 at the feed's price.").arg(C.approxXmr(C.quoteToXmr(base, p)))
    }
    function capAsStake() {
        rev
        const cap = String(draft.cap || "").trim()
        if (cap === "" || Z.parseXmr(cap) === null) return ""
        const p = stakePrice()
        if (p === null) return qsTr("No price yet on the stake token's feed: it cannot be shown in %1.").arg(stakeSymbol())
        return qsTr("About %1 at the feed's price.").arg(C.approxUnits(C.xmrToQuote(cap, p), stakeMeta()))
    }
    // What the stake covers: the market's minimum stake is a share of the supply.
    function stakeCovers() {
        rev
        const base = C.parseUnits(draft.stake, stakeMeta())
        const p = stakePrice()
        let bps = null
        for (const g of C.PARAMS) for (const f of g.items) if (f.key === "min_stake_bps") { const r = C.parseParam(f, draft.params[f.key]); if (r.error === undefined) bps = Number(r.value) }
        if (base === null || base === "0" || p === null || !bps) return ""
        return qsTr("At the minimum stake of %1 of the supply, it covers up to %2 of zXMR.").arg(Z.bps(bps)).arg(C.approxXmr(C.quoteToXmr(base, p) * 10000 / bps))
    }

    title: qsTr("Open a market · %1").arg(stepName)
    preferredWidth: 640
    fullPage: true

    body: ColumnLayout {
        spacing: Theme.spacing.medium

        // Where the person is.
        LogosText {
            objectName: "wizSteps"
            Layout.fillWidth: true
            visible: wiz.step < 4
            text: {
                const names = C.WIZARD_STEPS.concat([qsTr("Review")])
                return names.map((n, i) => (i === wiz.step ? "● " : i < wiz.step ? "✓ " : "○ ") + (i + 1) + " " + n).join("    ")
            }
            color: Theme.palette.textSecondary
            wrapMode: Text.Wrap
        }
        LogosText {
            Layout.fillWidth: true
            visible: wiz.step < 3
            text: wiz.step === 0 ? qsTr("You become the curator. Choose what the market takes as collateral, the feed that prices each collateral, and the attestation it trusts. Your entries are kept until you open the market or discard the draft.")
                : wiz.step === 1 ? qsTr("Each collateral's ratios and the market's rates, fees and timings. They are prefilled with sensible defaults; the parameters can be changed later, on the timelock.")
                : qsTr("The first-loss stake you lock when the market opens, and the exposure cap of the attestation.")
            color: Theme.palette.textSecondary
            wrapMode: Text.Wrap
        }

        // ── Step 1 ──────────────────────────────────────────────────────
        ColumnLayout {
            objectName: "wizStep1"
            Layout.fillWidth: true
            visible: wiz.step === 0 && wiz.draft !== null
            spacing: Theme.spacing.medium

            Repeater {
                model: wiz.rowIds
                delegate: ColumnLayout {
                    id: rowItem
                    required property int modelData
                    required property int index
                    readonly property var r: wiz.draft ? wiz.row(modelData) : null
                    readonly property int n: index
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
                            wiz.checkFeed(r)
                            wiz.changed()
                        }
                    }

                    LogosText { text: qsTr("Price feed"); color: Theme.palette.textSecondary }
                    LogosComboBox {
                        id: feedBox
                        objectName: "wizFeed" + rowItem.n
                        Layout.fillWidth: true
                        readonly property var options: { wiz.rev; return rowItem.r ? wiz.feedOptions(rowItem.r) : [] }
                        model: options
                        textRole: "label"
                        currentIndex: {
                            for (let i = 0; i < options.length; ++i) if (Z.hex(options[i].value) === Z.hex(rowItem.r.feed)) return i
                            return 0
                        }
                        onActivated: index => {
                            rowItem.r.feed = options[index].value
                            rowItem.r.check = null
                            wiz.touch("feed" + rowItem.modelData)
                            wiz.checkFeed(rowItem.r)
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
                        text: { wiz.rev; return rowItem.r ? C.feedLine(wiz.env, rowItem.r.feed) : "" }
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        Layout.fillWidth: true
                        text: qsTr("Only feeds of XMR in this token are listed (compared by the token's account, not its name). The program checks the pick too.")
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
                reason: wiz.rowIds.length >= C.MAX_COLLATERALS ? qsTr("A market lists at most %1 collaterals.").arg(C.MAX_COLLATERALS) : ""
                onClicked: wiz.addRow()
            }

            LogosText { text: qsTr("The attestation the market trusts"); font.weight: Theme.typography.weightBold }
            LogosComboBox {
                id: attBox
                objectName: "wizAttKind"
                Layout.fillWidth: true
                model: [qsTr("The attestation set in Settings"), qsTr("Another attestation")]
                currentIndex: { wiz.rev; return wiz.draft && wiz.draft.att.custom ? 1 : 0 }
                onActivated: index => {
                    if (index === 1 && !wiz.draft.att.custom) wiz.draft.att = Object.assign({}, wiz.settingsAtt, { custom: true })
                    else if (index === 0) wiz.draft.att = { custom: false, program: "", image: "", network: "" }
                    wiz.changed()
                }
            }
            LogosText {
                objectName: "wizAttNote"
                Layout.fillWidth: true
                visible: wiz.draft !== null && !wiz.draft.att.custom
                text: {
                    wiz.rev
                    const c = wiz.attCheck
                    if (wiz.settingsAtt.program === "") return qsTr("No attestation program is set in Settings: choose another attestation, or set one there first.")
                    return qsTr("Program %1, image id %2, Monero network %3. %4")
                        .arg(Z.short(wiz.settingsAtt.program, 6)).arg(wiz.settingsAtt.image !== "" ? Z.short(wiz.settingsAtt.image, 6) : qsTr("unknown"))
                        .arg(wiz.settingsAtt.network !== "" ? wiz.settingsAtt.network : qsTr("unknown"))
                        .arg(!c ? qsTr("No program check has been read for it.") : c.ok ? qsTr("Program check: verified, the reviewed build, immutable.") : qsTr("Program check: %1").arg(c.reason || c.code))
                }
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            ColumnLayout {
                Layout.fillWidth: true
                visible: wiz.draft !== null && wiz.draft.att.custom
                WizField {
                    objectName: "wizAttProgram"
                    label: qsTr("Attestation program (64 hex digits)")
                    text: { wiz.rev; return wiz.draft ? wiz.draft.att.program : "" }
                    message: wiz.message("attProgram")
                    onEdited: t => { wiz.draft.att.program = t; wiz.changed() }
                    onBlurred: wiz.touch("attProgram")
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
                    label: qsTr("Monero network")
                    help: qsTr("Mainnet, Stagenet or Testnet: the attestation's own.")
                    text: { wiz.rev; return wiz.draft ? wiz.draft.att.network : "" }
                    message: wiz.message("attNetwork")
                    onEdited: t => { wiz.draft.att.network = t; wiz.changed() }
                    onBlurred: wiz.touch("attNetwork")
                }
            }
            LogosText {
                objectName: "wizAttProblem"
                Layout.fillWidth: true
                visible: text !== "" && !wiz.draft.att.custom
                text: wiz.message("attProgram") || wiz.message("attImage") || wiz.message("attNetwork")
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }

        // ── Step 2 ──────────────────────────────────────────────────────
        ColumnLayout {
            objectName: "wizStep2"
            Layout.fillWidth: true
            visible: wiz.step === 1 && wiz.draft !== null
            spacing: Theme.spacing.small

            Repeater {
                model: wiz.rowIds
                delegate: ColumnLayout {
                    id: ratio
                    required property int modelData
                    required property int index
                    readonly property var r: wiz.draft ? wiz.row(modelData) : null
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText {
                        Layout.fillWidth: true
                        Layout.topMargin: Theme.spacing.small
                        text: { wiz.rev; return qsTr("Collateral %1 · %2").arg(ratio.index + 1).arg(ratio.r ? Z.tokenState(ratio.r.kind, ratio.r.address, ratio.r.info, ratio.r.infoError).display : "") }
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
                }
            }

            Repeater {
                model: C.PARAMS
                delegate: ColumnLayout {
                    id: group
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    LogosText { Layout.topMargin: Theme.spacing.small; text: group.modelData.group; font.weight: Theme.typography.weightBold }
                    Repeater {
                        model: group.modelData.items
                        delegate: WizField {
                            required property var modelData
                            objectName: "wiz_p_" + modelData.key
                            label: modelData.label
                            suffix: C.paramSuffix(modelData)
                            help: modelData.help
                            text: { wiz.rev; return wiz.draft ? wiz.draft.params[modelData.key] : "" }
                            message: wiz.message("p_" + modelData.key)
                            onEdited: t => { wiz.draft.params[modelData.key] = t; wiz.changed() }
                            onBlurred: wiz.touch("p_" + modelData.key)
                        }
                    }
                }
            }
            LogosText {
                objectName: "wizParamsProblem"
                Layout.fillWidth: true
                visible: text !== ""
                text: wiz.message("params")
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }

        // ── Step 3 ──────────────────────────────────────────────────────
        ColumnLayout {
            objectName: "wizStep3"
            Layout.fillWidth: true
            visible: wiz.step === 2 && wiz.draft !== null
            spacing: Theme.spacing.medium

            WizField {
                objectName: "wizStake"
                label: qsTr("First-loss stake")
                suffix: { wiz.rev; return wiz.draft ? wiz.stakeSymbol() : "" }
                help: qsTr("Locked from your account when the market opens, in the stake token chosen in step 1. It is the first to absorb a loss.")
                text: { wiz.rev; return wiz.draft ? wiz.draft.stake : "" }
                message: wiz.message("stake")
                onEdited: t => { wiz.draft.stake = t; wiz.changed() }
                onBlurred: wiz.touch("stake")
            }
            LogosText {
                objectName: "wizStakeXmr"
                Layout.fillWidth: true
                visible: text !== ""
                text: wiz.draft ? wiz.stakeAsXmr() : ""
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "wizStakeCovers"
                Layout.fillWidth: true
                visible: text !== ""
                text: wiz.draft ? wiz.stakeCovers() : ""
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            WizField {
                objectName: "wizCap"
                label: qsTr("Attestation exposure cap"); suffix: "XMR"
                help: qsTr("The most zXMR all markets relying on this attestation may back together. Not this market's mint limit (that comes from operators' caps and collateral). Empty for none. Fixed for the market's life.")
                text: { wiz.rev; return wiz.draft ? wiz.draft.cap : "" }
                message: wiz.message("cap")
                onEdited: t => { wiz.draft.cap = t; wiz.changed() }
                onBlurred: wiz.touch("cap")
            }
            LogosText {
                objectName: "wizCapStake"
                Layout.fillWidth: true
                visible: text !== ""
                text: wiz.draft ? wiz.capAsStake() : ""
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
        }

        // ── Review and sent ─────────────────────────────────────────────
        PlanSummary {
            id: summaryView
            objectName: "wizSummary"
            Layout.fillWidth: true
            visible: wiz.step >= 3
            client: wiz.client
            plan: wiz.frozen
            confirming: wiz.step === 3
            instruction: wiz.frozen && wiz.frozen.error === undefined ? C.json(wiz.frozen) : ""
            sendError: wiz.step >= 3 ? wiz.sendError : ""
            sentNote: wiz.step === 4 ? wiz.sentNote : ""
        }
        LogosText {
            objectName: "wizResolveError"
            Layout.fillWidth: true
            visible: wiz.step < 3 && wiz.sendError !== ""
            text: wiz.sendError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }

        // Why the button is greyed out.
        LogosText {
            id: reasonText
            objectName: "wizReason"
            Layout.fillWidth: true
            visible: wiz.step < 3 && wiz.reason !== ""
            text: wiz.reason
            color: Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }
        LogosText {
            objectName: "wizSendReason"
            Layout.fillWidth: true
            visible: wiz.step === 3 && (wiz.frozen === null || wiz.frozen.error !== undefined)
            text: wiz.frozen && wiz.frozen.error !== undefined ? qsTr("Cannot send: %1").arg(wiz.frozen.error) : qsTr("Cannot send: nothing is ready to send.")
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
    }

    leftActions: [
        LogosButton {
            id: cancel
            objectName: "wizCancel"
            visible: wiz.step < 4
            text: qsTr("Close")
            onClicked: wiz.close()
        },
        LogosButton {
            id: discard
            objectName: "wizDiscard"
            visible: wiz.step < 4
            text: qsTr("Discard draft")
            onClicked: wiz.discard()
        },
        LogosButton {
            id: reset
            objectName: "wizReset"
            visible: wiz.step < 3
            text: qsTr("Reset to defaults")
            onClicked: wiz.resetStep()
        },
        LogosButton {
            id: back
            objectName: "wizBack"
            visible: wiz.step >= 1 && wiz.step <= 3
            enabled: !wiz.sending
            text: qsTr("Back")
            onClicked: wiz.go(wiz.step - 1)
        }
    ]
    rightActions: [
        // A greyed button still answers a press: the fields to fix are marked.
        Item {
            id: nextWrap
            visible: wiz.step < 3
            implicitWidth: next.implicitWidth
            implicitHeight: next.implicitHeight
            LogosButton {
                id: next
                objectName: "wizNext"
                anchors.fill: parent
                variant: LogosButton.Variant.Primary
                enabled: wiz.canGoOn
                text: wiz.resolving ? qsTr("Reading…") : wiz.step === 2 ? qsTr("Review") : qsTr("Next")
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
            visible: wiz.step === 3
            variant: LogosButton.Variant.Primary
            enabled: wiz.frozen !== null && wiz.frozen.error === undefined && !wiz.sending
            text: wiz.sending ? qsTr("Sending…") : qsTr("Send")
            onClicked: wiz.sendNow()
        },
        LogosButton {
            id: done
            objectName: "wizDone"
            visible: wiz.step === 4
            variant: LogosButton.Variant.Primary
            text: qsTr("Close")
            onClicked: wiz.close()
        }
    ]
}
