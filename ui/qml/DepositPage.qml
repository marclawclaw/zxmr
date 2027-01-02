import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · Mint: each deposit this account requested, and the one open
// as five steps, from capacity reserved to zXMR minted.
Page {
    id: page

    required property ZxmrClient client
    property int depositId: -1
    // What was typed to prove another deposit's payment is not this one's.
    onDepositIdChanged: { txid.text = ""; txKey.text = "" }
    signal depositOpened(int id)
    signal marketsRequested()

    readonly property var mine: client.mine(client.deposits, "user").slice().reverse()
    readonly property var deposit: depositId >= 0 ? client.deposit(depositId) : null
    readonly property var vault: deposit ? client.vault(deposit.vault) : null
    readonly property var market: vault ? client.market(vault.market) : null
    readonly property string state: deposit ? Z.tag(deposit.status) : ""
    readonly property var info: deposit ? Z.body(deposit.status) : ({})
    readonly property bool overdue: state === "AwaitingKeyImage" && client.now > Z.num(info.deadline)
    // Nothing was proven by the deadline. A payment already made can be proven until the deposit is released, which
    // anyone may do from `releasable` on: paying now could lose the XMR.
    readonly property bool expired: state === "AwaitingPayment" && client.now > Z.num(info.deadline)
    // A liquidated vault's is later, once its payouts have started: no time is given then.
    readonly property bool releaseTimed: vault !== null && Z.tag(vault.status) === "Active"
    readonly property real releasable: expired && market ? Z.releasableAt(info.deadline, market) : 0
    readonly property string releaseWhen: releaseTimed ? qsTr(", which anyone may do from %1").arg(when(releasable)) : ""
    readonly property string reserve: vault && market ? Z.addressString(vault.reserve_address, market.source.network) : ""
    readonly property string symbol: market ? client.symbolOf(market.id) : "zXMR"

    property string actionError: ""
    property bool busy: false

    // The operator's node registers the output by itself: read when it did.
    Timer {
        interval: 15000
        repeat: true
        running: page.visible && !page.client.fixtureMode && page.state === "AwaitingKeyImage"
        onTriggered: page.client.refresh()
    }

    // The time left counts down while the person pays or waits for confirmations.
    Timer {
        interval: 15000
        repeat: true
        running: page.visible && !page.client.fixtureMode && page.state === "AwaitingPayment"
        onTriggered: page.client.now = Date.now()
    }

    // Paying from the Monero wallet app (zxmr_ui's backend): its flow, if
    // it is this deposit's.
    readonly property var flow: deposit ? client.payFlow(deposit.id) : null
    readonly property bool flowBusy: client.payBusy
    readonly property bool otherFlowBusy: flowBusy && Z.num(client.pay.deposit) !== Z.num(deposit ? deposit.id : -1)
    readonly property string payNext: Z.payNext(flow)
    // A payment went out, may have, or is being made: not one that stopped before anything was sent.
    readonly property bool maySent: flow !== null && (!!flow.txid || ["uncertain", "working", "waiting"].includes(flow.state))
    readonly property bool payable: !expired && (payNext === "pay" || payNext === "manage")
    readonly property bool txidValid: /^[0-9a-fA-F]{64}$/.test(txid.text.trim())
    readonly property string proveDetail: qsTr("Once the payment is deep enough your node proves it and sends the proof to LEZ, signed by %1, without asking again.").arg(client.nameOf(client.userAccount))
    readonly property string amountText: deposit ? Z.xmrExact(deposit.requested).replace(/,/g, "").replace(/\.?0+$/, "") + " XMR" : ""
    // A proof that ended, either way, may have changed the deposit: read it once.
    readonly property string proofEnd: flow && (flow.state === "ok" || (flow.step === "prove" && flow.state === "failed")) ? flow.state + flow.txid : ""
    onProofEndChanged: if (proofEnd !== "") client.refresh()
    readonly property bool proving: flow !== null && flow.step === "prove" && flow.state === "working"

    function payStepText(row) {
        const f = page.flow
        const wallet = f && f.wallet ? f.wallet : qsTr("your wallet")
        switch (row.step) {
        case "unlock":
            return row.state === "wait" ? qsTr("Unlock %1 in the Monero wallet app.").arg(wallet)
                 : row.state === "done" ? qsTr("%1 is open.").arg(wallet) : qsTr("Open your Monero wallet.")
        case "prepare":
            return row.state === "now" ? qsTr("Preparing exactly %1 to the reserve…").arg(page.amountText)
                                       : qsTr("Prepare exactly %1 to the reserve.").arg(page.amountText)
        case "review":
            return row.state === "wait" ? qsTr("Review and send it in the Monero wallet app: one transaction for exactly %1, the fee on top.").arg(page.amountText)
                 : row.state === "done" && f.txid ? qsTr("Sent in %1.").arg(Z.short(f.txid, 8)) : qsTr("Review and send it in the Monero wallet app.")
        case "txkey":
            return row.state === "wait" ? qsTr("Share its transaction key in the Monero wallet app.")
                                        : qsTr("Share the transaction's key.")
        case "confirm":
            if (row.state !== "now") return qsTr("Wait until LEZ has enough confirmations.")
            return f.confirmations < 0 ? qsTr("Waiting for the payment to be in a Monero block.")
                 : qsTr("LEZ has %1 of the %2 confirmations it needs. New Monero blocks count once their challenge window has passed.").arg(f.confirmations).arg(f.needed)
        case "prove":
            return row.state === "now" ? qsTr("Proving the payment on LEZ…") : qsTr("Prove the payment on LEZ.")
        }
        return row.step
    }

    // What the flow's state means, said once.
    readonly property var payNotice: {
        const f = flow
        if (!f) return { text: "", title: "", severity: LogosNotice.Info }
        const err = f.error ? f.error : ""
        if (f.state === "ok")
            // The LEZ transaction's state first (the module says it: "Included in LEZ block 1234").
            return { severity: LogosNotice.Success, title: qsTr("Proven"),
                     text: f.note ? qsTr("%1: your payment is proven. The operator registers the output next.").arg(f.note)
                                  : qsTr("Your payment is proven. The operator registers the output next.") }
        if (f.state === "uncertain")
            return { severity: LogosNotice.Warning, title: qsTr("The payment may have gone out"),
                     text: qsTr("The wallet could not say whether it was sent (%1). Check its activity before paying again: paying twice pays twice.").arg(err) }
        if (f.state === "needs_wallet")
            return { severity: LogosNotice.Info, title: qsTr("Open a wallet to pay from"),
                     text: qsTr("The Monero wallet app is open: open the wallet to pay from there (%1), then pay again.").arg(err) }
        if (f.state === "working" || f.state === "waiting") return { text: "", title: "", severity: LogosNotice.Info }
        if (f.step === "unlock" || f.step === "prepare" || f.step === "review")
            return { severity: f.state === "cancelled" ? LogosNotice.Info : LogosNotice.Error,
                     title: f.state === "cancelled" ? qsTr("Cancelled: nothing was sent") : qsTr("Not paid: nothing was sent"),
                     text: f.state === "cancelled" ? qsTr("You can pay again.") : qsTr("%1. You can pay again.").arg(Z.shortOfXmr(err, Z.xmr(page.deposit.requested, 12) + " XMR", qsTr("The wallet")) || err) }
        if (f.step === "txkey")
            return { severity: LogosNotice.Warning, title: qsTr("Paid, not proven yet"),
                     text: qsTr("Sent in %1, but its key was not shared (%2). The key is what proves the payment; ask for it again.").arg(Z.short(f.txid, 8)).arg(f.state === "cancelled" ? qsTr("declined") : err) }
        return { severity: LogosNotice.Warning, title: qsTr("Paid, not proven yet"),
                 text: qsTr("Sent in %1. The proof was refused: %2. You can prove it again.").arg(Z.short(f.txid, 8)).arg(err.replace(/\.$/, "")) }
    }

    canGoBack: deposit !== null
    backText: qsTr("Mint")
    onBackRequested: depositOpened(-1)
    title: deposit ? qsTr("Deposit #%1 · %2 XMR into %3").arg(deposit.id).arg(Z.xmr(deposit.requested, 12)).arg(vault ? symbol : "?")
                   : qsTr("Mint")
    subtitle: !deposit ? qsTr("Mint zXMR in a market, then follow each deposit here, from reserving an operator's capacity to your zXMR arriving.")
            : vault ? qsTr("Vault %1, operated by %2.%3").arg(vault.id).arg(client.nameOf(vault.operator, vault.operatorAddress))
                      .arg(state === "AwaitingPayment" ? (expired ? qsTr(" No payment was proven in time.") : qsTr(" Capacity is held for you until %1.").arg(when(info.deadline))) : "")
            : ""

    // A moment, in the time zone of Settings (zxmr_module words it).
    function when(ms) {
        return client.momentText(ms)
    }

    // ── The list ────────────────────────────────────────────────────────

    // Minting starts from a market and an operator; this is the way in.
    headerTrailing: ActionButton {
        objectName: "mintButton"
        visible: !page.deposit
        primary: true
        text: qsTr("Mint zXMR")
        onClicked: page.marketsRequested()
    }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: !page.deposit && page.mine.length === 0
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.emptyTitle(qsTr("No deposits yet"))
        message: page.client.unread ? "" : qsTr("Mint zXMR: pick a market, then an operator to deposit through.")
    }

    Card {
        visible: !page.deposit && page.mine.length > 0
        Repeater {
            model: page.deposit ? [] : page.mine
            delegate: LogosListRow {
                required property var modelData
                Layout.fillWidth: true
                title: qsTr("#%1 · %2 XMR via vault %3").arg(modelData.id).arg(Z.xmr(modelData.requested, 12)).arg(modelData.vault)
                subtitle: page.stateText(modelData)
                showChevron: true
                onClicked: page.depositOpened(Z.num(modelData.id))
            }
        }
    }

    function stateText(d) {
        const b = Z.body(d.status)
        switch (Z.tag(d.status)) {
        case "AwaitingPayment":
            // Paid from the wallet app: the same words as before paying would ask for a second payment.
            const paying = client.payFlow(d.id)
            if (paying && paying.txid) return qsTr("Paid; waiting to be proven on LEZ")
            if (client.now > Z.num(b.deadline)) return qsTr("No payment was proven in time")
            return qsTr("Waiting for your payment, %1 left").arg(Z.duration(Z.num(b.deadline) - client.now))
        case "AwaitingKeyImage": return qsTr("Paid and proven; the operator registers it by %1").arg(when(b.deadline))
        case "Minted": return qsTr("Minted %1 zXMR").arg(Z.xmr(b.credit, 12))
        case "Defaulted": return qsTr("The operator defaulted; you were paid from its collateral")
        case "Cancelled": return qsTr("Cancelled")
        }
        return Z.tag(d.status)
    }

    // ── One deposit ─────────────────────────────────────────────────────

    // The steps: done, now, todo or failed.
    readonly property var steps: {
        if (!deposit) return []
        const s = state
        const proven = s === "AwaitingKeyImage" || s === "Minted"
        const mark = (i, nowIdx) => i < nowIdx ? "done" : i === nowIdx ? "now" : "todo"
        // Sent, as far as the app knows: the same deadline is then the proof's.
        const unpaid = page.expired
        const sent = s === "AwaitingPayment" && flow !== null && flow.txid ? Z.short(flow.txid, 8) : ""
        const nowIdx = s === "AwaitingPayment" ? (sent !== "" ? 2 : 1) : s === "AwaitingKeyImage" ? 3 : s === "Minted" ? 5 : 3
        const fees = market && vault ? client.collateral(market, vault.collateral_index, Z.num(deposit.fee) + Z.num(deposit.curator_fee)) : ""
        const bond = market && vault ? client.collateral(market, vault.collateral_index, deposit.bond) : ""
        const confirmations = market ? Z.num(market.params.min_confirmations) : 0
        const operator = vault ? client.nameOf(vault.operator, vault.operatorAddress) : qsTr("the operator")
        return [
            { state: "done", title: qsTr("Capacity reserved"),
              body: qsTr("Bond of %1 locked. It comes back, less %2 in fees, once your payment is proven.").arg(bond).arg(fees) },
            { state: unpaid && sent === "" ? "failed" : mark(1, nowIdx), title: qsTr("Pay %1 XMR to the reserve").arg(Z.xmr(deposit.requested, 12)),
              body: sent !== "" ? qsTr("Sent in %1.").arg(sent)
                  : unpaid ? qsTr("The time to pay ended on %1. Do not pay now. Your bond goes to the operator once the deposit is released.").arg(when(info.deadline))
                  : s === "AwaitingPayment" ? qsTr("Waiting for your payment. %1 left. Pay all of it: for each part you do not pay, your bond's share for it goes to the operator, and only what you paid is credited.").arg(Z.duration(Z.num(info.deadline) - client.now))
                                            : s === "Cancelled" ? qsTr("Cancelled before a payment was proven.") : qsTr("Paid.") },
            { state: proven ? "done" : sent !== "" ? "now" : "todo", title: qsTr("Prove the payment on LEZ"),
              body: proven ? qsTr("Proven: %1 XMR credited.").arg(Z.xmr(info.credit, 12))
                  : sent !== "" && unpaid ? qsTr("The deadline has passed: it can still be proven until the deposit is released%1. It counts once LEZ has %2 confirmations of it.").arg(releaseWhen).arg(confirmations)
                  : sent !== "" ? qsTr("%1 left to prove it. It counts once LEZ has %2 confirmations of it.").arg(Z.duration(Z.num(info.deadline) - client.now)).arg(confirmations)
                           : qsTr("Once your payment is %1 blocks deep and the attestation has those blocks. Your Monero wallet shares the key for you; from another wallet, give the transaction id and key.").arg(confirmations) },
            { state: s === "Defaulted" ? "failed" : page.overdue ? "failed" : mark(3, nowIdx), title: qsTr("Operator registers the output"),
              body: s === "AwaitingKeyImage" ? (page.overdue ? qsTr("%1 missed its deadline (%2). You can take its collateral instead.").arg(operator).arg(when(info.deadline))
                                                             : qsTr("%1 has until %2. If it misses the deadline, you can take its collateral instead.").arg(operator).arg(when(info.deadline)))
                  : s === "Defaulted" ? qsTr("%1 missed the deadline: you were paid %2 of its collateral.").arg(operator).arg(market && vault ? client.collateral(market, vault.collateral_index, info.paid) : "")
                  : s === "Minted" ? qsTr("Registered.") : qsTr("%1 registers its key image within %2 of the proof.").arg(operator).arg(market ? Z.duration(market.params.key_image_period) : "") },
            { state: s === "Minted" ? "done" : "todo", title: qsTr("%1 %2 minted").arg(Z.xmr(s === "Minted" ? info.credit : deposit.requested, 12)).arg(symbol),
              body: qsTr("Sent to your LEZ account.") }
        ]
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.deposit !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            Layout.alignment: Qt.AlignTop
            Repeater {
                // By place: new words for a step (the time left) leave its row as it is.
                model: page.steps.length
                delegate: RowLayout {
                    required property int index
                    readonly property var step: page.steps[index] || ({ state: "todo", title: "", body: "" })
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    Rectangle {
                        Layout.alignment: Qt.AlignTop
                        implicitWidth: 28
                        implicitHeight: 28
                        radius: 14
                        color: step.state === "done" ? Theme.palette.success
                             : step.state === "now" ? Theme.palette.primary
                             : step.state === "failed" ? Theme.palette.error
                             : Theme.palette.surfaceRecessed
                        LogosText {
                            anchors.centerIn: parent
                            text: step.state === "done" ? "✓" : step.state === "failed" ? "!" : String(index + 1)
                            color: step.state === "todo" ? Theme.palette.textSecondary : Theme.palette.primaryForeground
                            font.weight: Theme.typography.weightBold
                        }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.bottomMargin: Theme.spacing.small
                        spacing: 2
                        LogosText {
                            Layout.fillWidth: true
                            text: step.title
                            font.weight: Theme.typography.weightMedium
                            color: step.state === "todo" ? Theme.palette.textSecondary : Theme.palette.text
                            wrapMode: Text.Wrap
                        }
                        LogosText {
                            Layout.fillWidth: true
                            text: step.body
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: page.width >= 1000 ? 440 : -1
            Layout.maximumWidth: page.width >= 1000 ? 440 : -1
            Layout.fillWidth: page.width < 1000
            spacing: Theme.spacing.large

            Card {
                objectName: "payCard"
                visible: page.state === "AwaitingPayment" && (!page.expired || page.maySent)
                title: qsTr("Pay the reserve")
                subtitle: qsTr("Exactly this amount, in one transaction, the fee on top.")
                Field { label: qsTr("Amount"); value: page.deposit ? Z.xmr(page.deposit.requested, 12) + " XMR" : ""; labelWidth: 120; copyable: true
                        copyValue: page.deposit ? Z.xmrExact(page.deposit.requested).replace(/,/g, "") : "" }
                Field { objectName: "reserveAddress"; label: qsTr("Reserve address"); value: page.reserve; mono: true; copyable: true; labelWidth: 120 }

                // Paying goes on to the proof, which LEZ charges for: both are agreed to here.
                ConfirmButton {
                    objectName: "payWalletButton"
                    visible: page.payable
                    primary: true
                    text: page.flow ? qsTr("Pay again from my Monero wallet") : qsTr("Pay from my Monero wallet")
                    reason: page.otherFlowBusy ? qsTr("Deposit #%1 is being paid from your wallet: one payment at a time.").arg(page.client.pay.deposit)
                          : !page.client.backendReady ? qsTr("The Monero wallet app can't be reached from here. Pay from any wallet, then prove it below.")
                          : page.reserve === "" ? qsTr("The reserve address could not be read yet.") : ""
                    client: page.client
                    confirmText: qsTr("Open the Monero wallet")
                    detail: qsTr("The Monero wallet app shows a payment of exactly %1, to send there. Once it is deep enough your node proves it on LEZ, signed by %2, without asking again.")
                        .arg(page.amountText).arg(page.client.nameOf(page.client.userAccount))
                    spend: [{ spend: "prove_deposit" }]
                    onConfirmed: page.client.payDeposit(page.deposit.id, page.reserve, page.deposit.requested)
                }

                // The flow, a row per step, once it started for this deposit.
                ColumnLayout {
                    objectName: "paySteps"
                    Layout.fillWidth: true
                    visible: page.flow !== null
                    spacing: Theme.spacing.small
                    Repeater {
                        model: page.flow ? Z.payRows(page.flow) : []
                        delegate: StepRow {
                            required property var modelData
                            stepState: modelData.state
                            text: page.payStepText(modelData)
                        }
                    }
                }

                Field {
                    objectName: "paidTxid"
                    visible: page.flow !== null && ["confirm", "prove"].includes(page.flow.step)
                    label: qsTr("Transaction"); value: page.flow ? page.flow.txid : ""; mono: true; copyable: true; labelWidth: 120
                }

                // The proof is signed and paid for later, without another click.
                LogosText {
                    objectName: "payWaiting"
                    Layout.fillWidth: true
                    visible: page.flow !== null && page.flow.step === "confirm"
                    text: qsTr("Keep Basecamp open: zXMR then sends the proof by itself, from your LEZ account, which pays its fee. If Basecamp closes, do not pay again: give this transaction under \"Paid from another wallet?\".")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }

                // Why the payment's depth could not be read, or what zxmr_module's background job says it is
                // doing while the proof is made and sent.
                LogosText {
                    objectName: "payNote"
                    Layout.fillWidth: true
                    visible: page.flow !== null && page.flow.state === "working" && !!page.flow.note
                    text: page.flow && page.flow.note ? page.flow.note : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }

                LogosNotice {
                    objectName: "payNotice"
                    Layout.fillWidth: true
                    visible: page.flow !== null && page.payNotice.text !== ""
                    severity: page.payNotice.severity
                    title: page.payNotice.title
                    message: page.payNotice.text
                }

                RowLayout {
                    Layout.fillWidth: true
                    visible: page.payNext === "check" || page.payNext === "key"
                    spacing: Theme.spacing.small
                    LogosButton {
                        objectName: "payNextButton"
                        compact: true
                        variant: LogosButton.Variant.Primary
                        text: page.payNext === "check" ? qsTr("Check the payment again") : qsTr("Ask my wallet for the key again")
                        onClicked: page.payNext === "check" ? page.client.checkSend() : page.client.askTxKey()
                    }
                }
                ConfirmButton {
                    objectName: "proveAgainButton"
                    visible: page.payNext === "prove"
                    primary: true
                    client: page.client
                    text: qsTr("Prove again")
                    confirmText: qsTr("Prove it on LEZ")
                    detail: page.proveDetail
                    spend: [{ spend: "prove_deposit" }]
                    onConfirmed: page.client.proveAgain(page.deposit.id)
                }

                // A transaction that never comes through (mistyped, or dropped by Monero) does not hold the deposit.
                ConfirmButton {
                    objectName: "forgetProof"
                    visible: page.flow !== null && ((page.flow.step === "confirm" && !!page.flow.note) || (page.flow.step === "prove" && page.flow.state === "failed"))
                    text: qsTr("Use another payment")
                    confirmText: qsTr("Forget this transaction")
                    detail: qsTr("Only if this transaction did not pay the deposit: if it did, paying again sends the XMR twice.")
                    onConfirmed: page.client.forgetProof(page.deposit.id)
                }

                LogosText {
                    objectName: "payAnywhere"
                    // Not once something may have been sent: it would be paid twice.
                    visible: page.payable
                    Layout.fillWidth: true
                    text: qsTr("Or pay from any wallet: send exactly the amount above to the reserve address, then prove it below with the transaction id and key.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "proveCard"
                visible: page.state === "AwaitingPayment"
                title: page.expired ? qsTr("Already paid?") : qsTr("Paid from another wallet?")
                subtitle: (!page.expired ? "" : page.releaseTimed ? qsTr("Prove it now: a proof counts until the deposit is released%1.").arg(page.releaseWhen) + " "
                             : qsTr("This vault was liquidated: once its payouts start, and until the deposit is released, a proof gets you your share of its collateral.") + " ")
                          + qsTr("Give the transaction id and its transaction key (a wallet shows it as the transaction key, or proof). Once LEZ has enough confirmations, your node builds the proof and sends it. Paid from your Monero wallet app, but the key was not shared? Ask it for the key instead.")
                LogosTextField { id: txid; objectName: "txidField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction id (hex)") }
                LogosTextField { id: txKey; objectName: "txKeyField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction key (hex)") }
                ActionRow {
                    ConfirmButton {
                        objectName: "proveButton"
                        width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                        primary: true
                        client: page.client
                        text: qsTr("Prove payment")
                        confirmText: qsTr("Prove it on LEZ")
                        detail: page.proveDetail
                        spend: [{ spend: "prove_deposit" }]
                        reason: page.proving ? qsTr("Proving the payment on LEZ…")
                              : page.flow !== null && page.flow.step === "confirm" && page.flow.txid === txid.text.trim().toLowerCase() ? qsTr("Waiting for its confirmations.")
                              : !page.txidValid ? qsTr("Enter the transaction id: 64 hexadecimal digits.")
                              : !/^([0-9a-fA-F]{64})+$/.test(txKey.text.trim()) ? qsTr("Enter the transaction key: hexadecimal digits.")
                              : !page.client.backendReady ? qsTr("The app cannot reach your node right now.")
                              : page.reserve === "" ? qsTr("The reserve address could not be read yet.") : ""
                        onConfirmed: {
                            page.client.proveWithKey(page.deposit.id, page.reserve, page.deposit.requested, txid.text.trim(), txKey.text.trim())
                            txKey.text = ""
                        }
                    }
                    ConfirmButton {
                        objectName: "askKeyButton"
                        width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                        client: page.client
                        text: qsTr("Ask my Monero wallet for its key")
                        confirmText: qsTr("Ask for the key")
                        detail: qsTr("The Monero wallet app asks you to share the transaction's key. Your node then proves the payment on LEZ, signed by %1, without asking again.").arg(page.client.nameOf(page.client.userAccount))
                        spend: [{ spend: "prove_deposit" }]
                        reason: !page.txidValid ? qsTr("Enter the transaction id first.")
                              : !page.client.backendReady ? qsTr("The Monero wallet app can't be reached from here.")
                              : page.proving ? qsTr("Proving the payment on LEZ…")
                              : page.flowBusy ? qsTr("A payment from your wallet is in progress.")
                              : page.reserve === "" ? qsTr("The reserve address could not be read yet.") : ""
                        onConfirmed: page.client.proveTxid(page.deposit.id, page.reserve, page.deposit.requested, txid.text.trim())
                    }
                }
            }

            Card {
                visible: page.overdue
                title: qsTr("Take the operator's collateral instead")
                subtitle: qsTr("The operator missed its deadline to register your output. Taking its collateral pays your bond back and your credit from it, with the market's penalty.")
                ActionRow {
                    ConfirmButton {
                        objectName: "takeCollateralButton"
                        width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                        primary: true
                        client: page.client
                        text: qsTr("Take the collateral")
                        detail: qsTr("You are paid from the operator's collateral instead of receiving %1, and your bond comes back. Your node asks LEZ for it, signed by %2.").arg(page.symbol).arg(page.client.nameOf(page.client.userAccount))
                        spend: [{ spend: "claim_deposit_default" }]
                        reason: page.busy ? qsTr("Waiting for LEZ…") : ""
                        onConfirmed: {
                            page.busy = true
                            page.client.submit("claim_deposit_default", { op: "claim_deposit_default", deposit: Z.num(page.deposit.id) }, [],
                                               function (err) { page.busy = false; if (err) page.actionError = err })
                        }
                    }
                }
            }

            LogosText {
                Layout.fillWidth: true
                visible: page.actionError !== ""
                text: page.actionError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
        }
    }
}
