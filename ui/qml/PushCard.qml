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
// headers" is the module's own loop (`autoRelay`). Each asks first, with its
// LEZ fees. Under FraudProof the account needs a stake first: a header pushed
// is optimistic, and the stake answers for it. Staking is managed on Stakes
// (Stakes.qml's page); until the account is ready the controls here are greyed
// out, with the one reason written above them and a link there. Headers pushed
// by hand are finalized by hand as well (zxmr_module's `finalize_headers`).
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
    // The height typed, and how many headers a push up to it sends at most.
    readonly property int upTo: parseInt(heightField.text.replace(/,/g, ""), 10) || 0
    readonly property int count: Math.max(0, Math.min(upTo, moneroHeight) - attested)
    property string error: ""
    property string notice: ""
    property string done: ""
    readonly property var ready: client.pushReady
    // A push under way is the module's job (`push_status`, which the client reads every 2 s): how many
    // headers it will push (`total`, null while it reads what is missing), how many of their transactions
    // are sent (one for each header, whatever the attestation), and for how long it has run; what
    // zxmr_module's headers_push_text says of it.
    readonly property var job: client.pushStatus
    property var pushText: null
    // The numbers are read from `job` in one place, so that the words are asked once, for numbers that agree.
    // What the words depend on: how far the push is, whether it waits to try again (after a call that got no
    // answer: `job.retry`), and whether its status is not being answered at all (`client.pushSilent`).
    readonly property string progress: JSON.stringify([job && job.total !== undefined ? job.total : null, job ? job.sent : null,
                                                       job && job.retry ? job.retry.attempt : 0, client.pushSilent, client.autoRelay,
                                                       client.pushAuto])
    onProgressChanged: if (client.pushing) askPushing()
    // A push already under way when the page opens (it outlives the view) is taken up (Component.onCompleted, below).
    function askPushing() {
        const j = card.job
        const count = j && j.total !== null && j.total !== undefined ? Z.num(j.total) : 0
        const sent = j && j.sent !== undefined ? Z.num(j.sent) : null
        // The status is not answered: not "Pushing N headers…" on the strength of an old answer.
        if (client.pushSilent) { askText(withAuto({ stage: "silent", autoRelay: client.autoRelay })); return }
        if (j && j.retry) {
            askText(withAuto({ stage: "retrying", attempt: Z.num(j.retry.attempt), of: Z.num(j.retry.of), nextInMs: Z.num(j.retry.nextInMs),
                              error: String(j.retry.error || ""), count: count, sent: sent === null ? 0 : sent, autoRelay: client.autoRelay }))
            return
        }
        // The module's time left (at its pace of the last minute) and what the last answer made of it: the
        // words, the rounding and the renewal every 10 s are zxmr_module's.
        askText(withAuto({ stage: "pushing", count: count, sent: sent, autoRelay: client.autoRelay,
                          etaMs: client.fixtureMode || !j || j.etaMs === undefined || j.etaMs === null ? null : Z.num(j.etaMs),
                          memo: card.pushText && card.pushText.memo ? card.pushText.memo : null,
                          elapsedMs: client.fixtureMode || !j || !j.elapsedMs ? 0 : Z.num(j.elapsedMs),
                          fraud: fraud !== null, windowMs: fraud ? client.attestationMs(fraud.challenge_window) : 0 }))
    }
    // The last push failed (the tries spent, or a refusal) and nothing here started it, or the view was away:
    // its words, once, until another push begins.
    // An automatic catch-up that failed says so in the line under the switch (what failed and when it tries again).
    readonly property bool lastFailed: job !== null && job.state === "failed" && !client.pushing
                                       && !(job.auto === true && client.autoRelay)
    property string failedText: ""
    onLastFailedChanged: {
        failedText = ""
        if (lastFailed) askFailed(String(job.lastError || ""), job.total, job.sent, function (t) { if (card.lastFailed) card.failedText = t })
    }
    // The push that runs is autoRelay's own catch-up: its words say so (the key is left out otherwise).
    function withAuto(env) {
        if (job !== null && job.auto === true) env.autoJob = true
        return env
    }
    function askFailed(error, total, sent, then) {
        askText(withAuto({ stage: "failed", error: error, count: total !== null && total !== undefined ? Z.num(total) : 0,
                           sent: sent !== undefined && sent !== null ? Z.num(sent) : 0 }),
                function (t) { then(t ? t.line : Z.busyText(error)) })
    }
    // The Stakes page, when staking is what is missing.
    signal stakesRequested()
    signal settingsRequested()

    objectName: "pushCard"
    visible: head !== null
    title: qsTr("Pushing headers")
    subtitle: fraud ? qsTr("Your node puts Monero's headers on LEZ as your account; your stake stands behind each one until it is final.")
                    : qsTr("Your node puts Monero's headers on LEZ as your account.")

    // What automatic pushing is doing (push_status's `autoRelay`, in zxmr_module's words, headers_push_text's stage
    // "auto"): the line under the switch, its tone, and where to go about what it waits for. Asked again whenever
    // what the module says changes; never "pushing" on the strength of the switch alone.
    property var autoText: null
    readonly property string autoSignature: JSON.stringify([client.autoRelay, client.autoStatus])
    onAutoSignatureChanged: askAuto()
    // Whether the module says the claims whose windows ran are not being finalized (push_status.autoRelay.finalize,
    // v0.3.14: null while it works, or nothing is ready, or automatic pushing is off), and its words, which are
    // autoText's `finalize` (`{ line, details: [{ label, value }] }`). `autoRelay.state` says nothing of it.
    readonly property bool finalizeFailing: client.autoRelay && client.autoStatus !== null
                                            && client.autoStatus.finalize !== undefined && client.autoStatus.finalize !== null
    readonly property var finalizeInfo: finalizeFailing && autoText && autoText.finalize ? autoText.finalize : null
    property bool finalizeOpen: false
    onFinalizeFailingChanged: {
        if (!finalizeFailing) finalizeOpen = false
        // What the last push said of when its headers are final does not promise it while finalizing fails.
        if (doneRun !== null && done !== "") askDone()
    }
    // The last push's heights and whether it was stopped, for the line that says what it did.
    property var doneRun: null
    function askDone() {
        const run = card.doneRun
        const env = { stage: "done", from: run.from, to: run.to, fraud: card.fraud !== null,
                      windowMs: card.fraud ? client.attestationMs(card.fraud.challenge_window) : 0 }
        if (card.finalizeFailing) env.finalizeFailing = true
        askText(env, function (t) { if (card.doneRun === run) card.done = t ? (run.cancelled ? qsTr("Stopped. ") : "") + t.line : "" })
    }
    Component.onCompleted: { client.readPush(); askAuto(); readFinalizable() }
    function askAuto() {
        if (!client.autoRelay && !(client.autoStatus && client.autoStatus.why === "stopping")) { card.autoText = null; return }
        const env = { stage: "auto", enabled: client.autoRelay, autoRelay: client.autoStatus, fraud: fraud !== null }
        client.call("headers_push_text", [JSON.stringify(env)], function (err, t) { card.autoText = err ? null : t })
    }
    // Why pushing by hand is not offered now, or "": what stops every send of the relayer's first.
    readonly property string roleBlocked: client.roleReason("relayer")
    readonly property string blocked: roleBlocked !== "" ? roleBlocked
        : client.pushAuto && client.autoRelay && autoText && autoText.blocked ? autoText.blocked
        : client.pushing ? qsTr("Your node is pushing the headers: this is free again when it is done.")
        : client.autoRelay ? (autoText && autoText.blocked ? autoText.blocked : qsTr("Automatic pushing is on: your node pushes the headers itself."))
        : finalizing ? qsTr("Your headers are being finalized. Push once that is done.")
        : !ready.ok ? ready.text
        : moneroHeight < 0 ? qsTr("Monero's tip is not read yet.")
        : missing === 0 ? qsTr("The attested tip is level with Monero: there is nothing to push.")
        : ""
    // Why the account cannot pay for even one transaction of headers, or "".
    readonly property string feeBlocked: client.roleReason("relayer", pushSpend(1, 1).map(s => s.spend))
    // Why automatic pushing cannot be turned on now, or "": turning it off is always possible. A stake not read
    // does not grey it while a push runs (it was read when that began; a read that times out behind the push's
    // transactions must not grey the switch): it takes over when the push is done.
    readonly property string autoBlocked: client.autoRelay ? ""
        : roleBlocked !== "" ? roleBlocked
        : !client.pushing && !ready.ok ? ready.text
        : feeBlocked
    // What the greyed controls point at: Stakes, when staking is what is missing.
    readonly property string pointer: blocked !== "" && blocked === ready.text ? ready.action : ""

    function askText(env, then) {
        client.call("headers_push_text", [JSON.stringify(env)], function (err, t) {
            if (err) { if (then) then(null); return }
            if (["pushing", "retrying", "silent"].indexOf(env.stage) >= 0) card.pushText = t
            if (then) then(t)
        })
    }

    // The headers a ClaimHeaders holds (the attestation module's config: 8 unless it says, 16 at most).
    readonly property int batch: Math.min(Z.num(client.attestationConfig.batch || 0) || 8, 16)
    // What pushing `n` headers sends, `size` to a transaction, as SpendLine takes it: the first item
    // counts the transactions.
    function pushSpend(n, size) {
        return fraud === null ? [{ spend: "submit_header", count: n }]
                              : [{ spend: "claim_batch", count: Math.ceil(n / size) }, { spend: "claim_header", count: n }]
    }
    // Automatic pushing finalizes them too, 6 to a transaction at most.
    function autoSpend(n, size) {
        return fraud === null ? pushSpend(n, size)
                              : pushSpend(n, size).concat([{ spend: "finalize_batch", count: Math.ceil(n / Math.min(size, 6)) },
                                                           { spend: "finalize_header", count: n }])
    }
    function headersText(n) { return n === 1 ? qsTr("1 header") : qsTr("%1 headers").arg(Z.count(n)) }
    function transactionsText(n) { return n === 1 ? qsTr("1 LEZ transaction") : qsTr("%1 LEZ transactions").arg(Z.count(n)) }

    // ── Finalizing by hand ──────────────────────────────────────────────

    // Your headers that are not final yet, while your node does not finalize them itself.
    readonly property int waiting: fraud !== null && !client.autoRelay && account !== "" && standing ? Z.num(standing.pending || 0) : 0
    // What zxmr_module's finalize_ready says of them, while some are pending.
    property var finalizable: null
    property bool finalizing: false
    onWaitingChanged: readFinalizable()
    function readFinalizable() {
        if (waiting === 0) { finalizable = null; return }
        client.call("finalize_ready", [], function (err, r) {
            if (!err) card.finalizable = card.waiting > 0 && r && Z.num(r.pending) > 0 ? r : null
        })
    }
    Connections { target: card.client; function onRefreshedAtChanged() { card.readFinalizable() } }
    function finalize() {
        card.error = ""
        card.done = ""
        card.doneRun = null
        card.finalizing = true
        client.finalizeHeaders(function (err, r, job) {
            card.finalizing = false
            if (err) { card.error = Z.busyText(err); return }
            card.done = Z.sentNote({ outcome: "" }, null, job) + (r && r.text ? " " + r.text : "")
        })
    }

    function push() {
        card.error = ""
        card.notice = ""
        card.failedText = ""
        card.done = ""
        card.doneRun = null
        pushTo(card.upTo)
    }

    function pushTo(to) {
        card.pushText = null
        card.doneRun = null
        // The person sees their headers arrive: the list follows LEZ, at its newest header.
        client.headersFollow = "lez"
        askPushing()
        client.pushHeaders(to, function (err, r) {
            card.pushText = null
            if (String(err).indexOf("auto:") === 0) {
                // autoRelay's catch-up was running: no push of this view's own began; its progress is shown.
                askText({ stage: "refused", error: String(err) }, function (t) { card.notice = t ? t.line : "" })
                return
            }
            if (String(err).indexOf("busy:") === 0) { card.error = Z.busyText(err); return }
            if (err) {
                const j = client.pushStatus
                card.failedText = ""
                askFailed(String(err), j ? j.total : null, j ? j.sent : null, function (t) { card.error = t })
                return
            }
            if (r && r.cancelled && r.to <= r.from) { card.done = qsTr("Stopped: no header was sent."); return }
            card.doneRun = { from: r ? Z.num(r.from) : 0, to: r ? Z.num(r.to) : 0, cancelled: !!(r && r.cancelled) }
            card.askDone()
        })
    }

    // For tests: the confirmation, a popup outside the item tree.
    readonly property alias autoDialog: confirmAuto
    function setAutoRelay(on) {
        card.error = ""
        card.done = ""
        card.doneRun = null
        if (on) { confirmAuto.ask(); return }
        client.setAuto({ autoRelay: false }, function (err) { if (err) card.error = Z.busyText(err) })
    }
    TurnOnDialog {
        id: confirmAuto
        objectName: "confirmAutoRelay"
        client: card.client
        account: card.account
        title: qsTr("Push headers automatically?")
        message: (card.fraud ? qsTr("From now on your node claims the header of each new Monero block on LEZ, and finalizes each one once its challenge window has passed: two transactions a header.")
                             : qsTr("From now on your node submits the header of each new Monero block to LEZ: one transaction a header."))
                 + " " + qsTr("Monero adds about 720 blocks a day.")
        onConfirmed: card.client.setAuto({ autoRelay: true }, confirmAuto.settled)

        SpendLine {
            objectName: "autoRelayDailyFee"
            Layout.fillWidth: true
            client: card.client
            spend: card.autoSpend(720, 1)
            asked: confirmAuto.visible
            words: amount => amount && qsTr("That is about %1 a day in LEZ fees at the current price.").arg(amount)
        }
        SpendLine {
            objectName: "autoRelayCatchUpFee"
            Layout.fillWidth: true
            visible: card.missing > 0
            client: card.client
            spend: card.autoSpend(card.missing, card.batch)
            asked: confirmAuto.visible
            words: amount => (card.missing === 1 ? qsTr("First it catches up: 1 header is missing now")
                                                 : qsTr("First it catches up: %1 headers are missing now").arg(Z.count(card.missing)))
                             + (amount ? qsTr(", about %1 in fees.").arg(amount) : ".")
        }
    }

    // Who signs: the account the module holds the key of. It is a hot wallet only while the node pushes or
    // defends on its own (the same rule as the line at the top of the page); by hand it signs when asked.
    LogosText {
        objectName: "hotText"
        Layout.fillWidth: true
        // Nothing signs with an account that is not chosen.
        visible: card.account !== ""
        readonly property bool alone: card.client.autoRelay || card.client.attestationConfig.autoDefend === true
        readonly property string who: card.client.nameOf(card.account)
        text: (alone ? qsTr("Used as a hot wallet: your node signs with %1 on its own, and pays each header's fee.").arg(who)
                     : qsTr("Your node signs with %1 when you push, and pays each header's fee. With automatic pushing on it signs on its own: a hot wallet.").arg(who))
              + (card.fraud ? " " + (card.client.answers.texts.hot || "") : "")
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
    StakeExplainer {
        visible: card.fraud !== null
        wait: card.fraud ? Z.duration(card.client.attestationMs(card.fraud.withdraw_delay)) : ""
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
        ConfirmButton {
            id: pushButton
            objectName: "pushButton"
            width: asking ? parent.width : Math.min(implicitWidth, parent.width)
            primary: true
            client: card.client
            text: card.client.pushing ? (card.pushText ? card.pushText.button : qsTr("Pushing…")) : qsTr("Push missing headers")
            confirmText: qsTr("Push %1").arg(card.headersText(card.count))
            detail: qsTr("Your node sends %1, signed by %2, which puts %3 on LEZ, up to height %4.")
                        .arg(card.transactionsText(spend[0].count)).arg(card.client.nameOf(card.account))
                        .arg(card.headersText(card.count)).arg(Z.count(card.attested + card.count))
                    + (card.waiting > 0 ? " " + qsTr("Those you pushed already are not sent again.") : "")
                    + (card.fraud ? " " + qsTr("You finalize them here once their challenge window has passed, for another fee.") : "")
            spend: card.pushSpend(card.count, card.batch)
            reason: card.blocked !== "" ? ""
                  : card.count === 0 ? qsTr("Give a height above the attested tip (%1).").arg(Z.count(card.attested))
                  : card.feeBlocked
            onConfirmed: card.push()
        }
    }
    // The headers pushed by hand whose challenge windows have passed: your node finalizes them when asked.
    ConfirmButton {
        id: finalizeButton
        objectName: "finalizeButton"
        visible: card.finalizable !== null
        client: card.client
        role: "relayer"
        busy: card.finalizing
        busyText: ""
        text: card.finalizing ? qsTr("Finalizing…") : card.finalizable ? card.finalizable.button : ""
        confirmText: qsTr("Finalize")
        detail: !card.finalizable ? "" : qsTr("Your node sends %1, signed by %2. Your stake can be withdrawn only once none of your headers is waiting.")
            .arg(card.transactionsText(Z.num(card.finalizable.transactions))).arg(card.client.nameOf(card.account))
        spend: card.finalizable && card.finalizable.spend || []
        reason: card.client.configProblem !== "" ? card.client.configProblem : card.client.pushing ? qsTr("Your node is pushing headers: finalize them once it is done.") : card.finalizable ? card.finalizable.reason : ""
        onConfirmed: card.finalize()
    }
    // The first becomes ready as time passes.
    Timer {
        interval: 30000
        repeat: true
        running: !card.client.fixtureMode && card.visible && !card.finalizing && !card.client.pushing
                 && card.finalizable !== null && card.finalizable.nextAt !== null
        onTriggered: card.readFinalizable()
    }
    // Stops the push after the transaction in flight; what was sent stays sent. Greyed out when nothing runs,
    // and away while a question above shows a Cancel of its own.
    ActionRow {
        objectName: "cancelRow"
        visible: !pushButton.asking && !finalizeButton.asking
        ActionButton {
            objectName: "pushCancelButton"
            text: qsTr("Cancel")
            reason: !card.client.pushing ? qsTr("No push is running.")
                  : card.job && card.job.cancelling ? qsTr("Stopping after the transaction in flight…") : ""
            onClicked: card.client.pushCancel()
        }
    }
    // What Cancel does to the push that runs: for a catch-up of autoRelay's own, that automatic pushing stays on.
    LogosText {
        objectName: "pushCancelNote"
        Layout.fillWidth: true
        visible: card.client.pushing && card.pushText !== null && !!card.pushText.cancel
        text: card.pushText && card.pushText.cancel ? card.pushText.cancel : ""
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "pushNotice"
        Layout.fillWidth: true
        visible: card.notice !== "" && card.client.pushing
        text: card.notice
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }

    // While it pushes: how many header transactions are sent, and about how long is left; and, apart,
    // when the headers become final.
    LogosText {
        objectName: "pushProgress"
        Layout.fillWidth: true
        visible: card.client.pushing && card.pushText !== null
        text: card.pushText ? card.pushText.line : ""
        color: Theme.palette.textSecondary
        wrapMode: Text.Wrap
    }
    LogosText {
        objectName: "pushFinalNote"
        Layout.fillWidth: true
        visible: card.client.pushing && card.pushText !== null && card.pushText.note !== ""
        text: card.pushText ? card.pushText.note : ""
        color: Theme.palette.textTertiary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }
    // The transactions sent come from the module's push_status (read every 2 s); the time left is asked
    // again as the job's elapsed time grows.
    Timer {
        interval: 4000
        repeat: true
        running: !card.client.fixtureMode && card.client.pushing
        onTriggered: card.askPushing()
    }
    // Automatic pushing says what it is doing (push_status, from the module's memory) and may start a catch-up
    // at any time: read it every 5 s while it is on and nothing else reads it (a push's own read does).
    Timer {
        objectName: "autoStatusTimer"
        interval: 5000
        repeat: true
        running: !card.client.fixtureMode && card.visible && card.client.autoRelay && !card.client.pushing
        onTriggered: card.client.readPush()
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.medium
        LogosSwitch {
            objectName: "autoRelaySwitch"
            Layout.alignment: Qt.AlignTop
            checked: card.client.autoRelay
            enabled: card.autoBlocked === ""
            onToggled: { const on = checked; checked = Qt.binding(() => card.client.autoRelay); card.setAutoRelay(on) }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            LogosText { text: qsTr("Automatically push headers"); font.weight: Theme.typography.weightBold; Layout.fillWidth: true; wrapMode: Text.Wrap }
            LogosText {
                Layout.fillWidth: true
                text: card.fraud ? (card.client.answers.texts.autoPush || "") : qsTr("Your node pushes each new Monero block.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            // While a push runs: what the switch does now (zxmr_module's words).
            LogosText {
                objectName: "autoRelayNote"
                Layout.fillWidth: true
                visible: card.client.pushing && card.pushText !== null && !!card.pushText.auto
                text: card.pushText && card.pushText.auto ? card.pushText.auto : ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            // What automatic pushing is doing now, from the module (push_status.autoRelay), and the way out of what it waits for.
            LogosText {
                objectName: "autoRelayState"
                Layout.fillWidth: true
                visible: card.client.autoRelay && card.autoText !== null && card.autoText.line !== ""
                text: card.autoText ? card.autoText.line : ""
                color: !card.autoText ? Theme.palette.textSecondary
                     : card.autoText.tone === "bad" ? Theme.palette.error
                     : card.autoText.tone === "ok" ? Theme.palette.success
                     : card.autoText.tone === "wait" ? Theme.palette.warning : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosLink {
                objectName: "autoRelayLink"
                visible: card.client.autoRelay && card.autoText !== null && ["stakes", "settings", "wallet"].indexOf(card.autoText.action) >= 0
                text: !card.autoText ? "" : card.autoText.action === "stakes" ? qsTr("Go to Stakes ›")
                      : card.autoText.action === "settings" ? qsTr("Open Settings ›") : qsTr("Open the LEZ App ›")
                onActivated: card.autoText.action === "stakes" ? card.stakesRequested()
                           : card.autoText.action === "settings" ? card.settingsRequested() : card.client.openLezWallet()
            }
            // Whether the headers are being finalized, whatever the line above says. One line in a slot of fixed
            // height, kept while automatic pushing is on, so that the page below never moves as this comes and
            // goes; the module's own words are under Details.
            Item {
                objectName: "finalizeSlot"
                Layout.fillWidth: true
                Layout.preferredHeight: finalizeProbe.implicitHeight
                visible: card.client.autoRelay
                LogosText { id: finalizeProbe; visible: false; text: "X"; font.pixelSize: Theme.typography.secondaryText }
                RowLayout {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spacing.small
                    LogosText {
                        objectName: "finalizeLine"
                        Layout.fillWidth: true
                        Layout.minimumWidth: 0
                        visible: card.finalizeInfo !== null
                        text: card.finalizeInfo ? card.finalizeInfo.line : ""
                        color: Theme.palette.warning
                        font.pixelSize: Theme.typography.secondaryText
                        elide: Text.ElideRight
                    }
                    LogosLink {
                        objectName: "finalizeDetailsToggle"
                        visible: card.finalizeInfo !== null
                        text: qsTr("Details") + (card.finalizeOpen ? "  ⌃" : "  ⌄")
                        underline: false
                        onActivated: card.finalizeOpen = !card.finalizeOpen
                        Accessible.description: card.finalizeOpen ? qsTr("Hide") : qsTr("Show")
                    }
                }
            }
            ColumnLayout {
                objectName: "finalizeDetails"
                Layout.fillWidth: true
                visible: card.finalizeOpen && card.finalizeInfo !== null
                spacing: Theme.spacing.small
                Repeater {
                    model: card.finalizeInfo ? card.finalizeInfo.details : []
                    Field {
                        required property var modelData
                        label: modelData.label
                        value: modelData.value
                    }
                }
            }
            // Only when it differs from the reason written at the button.
            Reason {
                objectName: "autoBlocked"
                Layout.fillWidth: true
                text: card.autoBlocked !== card.blocked && card.autoBlocked !== pushButton.reason ? card.autoBlocked : ""
            }
        }
    }

    // Who answers a challenge of the headers pushed: the same switch as on Stakes.
    AnswerSwitch { visible: card.fraud !== null; client: card.client; prefix: "push" }

    LogosText {
        objectName: "pushError"
        Layout.fillWidth: true
        visible: card.error !== ""
        text: card.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
    // A push that failed with nobody to tell (the view was away, or another started it).
    LogosText {
        objectName: "pushFailed"
        Layout.fillWidth: true
        visible: card.failedText !== "" && card.error === "" && !card.client.pushing
        text: card.failedText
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
