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
    signal depositOpened(int id)
    signal marketsRequested()

    readonly property var mine: client.mine(client.deposits, "user").slice().reverse()
    readonly property var deposit: depositId >= 0 ? client.deposit(depositId) : null
    readonly property var vault: deposit ? client.vault(deposit.vault) : null
    readonly property var market: vault ? client.market(vault.market) : null
    readonly property string state: deposit ? Z.tag(deposit.status) : ""
    readonly property var info: deposit ? Z.body(deposit.status) : ({})
    readonly property bool overdue: state === "AwaitingKeyImage" && client.now > Z.num(info.deadline)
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

    // The time left counts down while the person pays; the wallets may be opened or closed in the wallet app meanwhile.
    Timer {
        interval: 15000
        repeat: true
        running: page.visible && !page.client.fixtureMode && page.state === "AwaitingPayment"
        onTriggered: { page.client.now = Date.now(); page.readWallets() }
    }

    // Paying from the Monero wallet app (zxmr_ui's backend), if it is this deposit being paid.
    readonly property var flow: deposit ? client.payFlow(deposit.id) : null
    readonly property bool paying: flow !== null && client.payBusy
    readonly property bool otherPaying: client.payBusy && flow === null
    readonly property bool otherUncertain: flow === null && client.pay !== null && client.pay.state === "uncertain"
    readonly property string payNext: Z.payNext(flow)
    readonly property bool late: client.now > Z.num(info.deadline)
    readonly property string amountText: deposit ? Z.xmrExact(deposit.requested).replace(/,/g, "").replace(/\.?0+$/, "") + " XMR" : ""

    // The wallet to pay from: the person's choice for this deposit, never made for them.
    property string pickedWallet: ""
    readonly property string chosenWallet: pickedWallet !== "" ? pickedWallet : flow && flow.wallet ? flow.wallet : ""
    readonly property var payWallets: client.payWallets && client.payWallets.state === "ok" ? client.payWallets.wallets : []
    readonly property var chosen: payWallets.find(w => w.name === chosenWallet && w.reason === "") || null
    readonly property string closing: chosen !== null && chosen.closes ? chosen.closes : ""
    readonly property bool wantsWallets: visible && state === "AwaitingPayment" && proof === null && reserve !== "" && client.backendReady
    onWantsWalletsChanged: readWallets()
    onDepositIdChanged: { pickedWallet = ""; readWallets() }
    function readWallets() { if (wantsWallets && !client.payBusy) client.listPayWallets(reserve) }

    // The payment made, until it is proven: its confirmations, then the proof.
    readonly property var proof: deposit ? client.paymentProof(deposit.id) : null
    readonly property string knownTxid: proof ? proof.txid : ""
    readonly property bool proving: proof !== null && proof.step === "prove" && proof.state === "working"
    readonly property bool sharing: proof !== null && proof.step === "key" && proof.state === "waiting"
    // A proof that ended, either way, may have changed the deposit: read it once.
    readonly property string proofEnd: proof && (proof.state === "ok" || (proof.step === "prove" && proof.state === "failed")) ? proof.state + proof.txid : ""
    onProofEndChanged: if (proofEnd !== "") client.refresh()

    readonly property bool liquidated: vault !== null && Z.tag(vault.status) === "Liquidated"
    // When a liquidated vault's payouts open (use_view, exits.rs): a payment to it cannot be proven before.
    OperateQuery {
        id: use
        client: page.client
        followsClock: true
        request: page.liquidated && page.state === "AwaitingPayment" ? { method: "use_view", args: [{}] } : null
    }
    readonly property string payoutsWait: {
        if (!liquidated || use.error !== "") return ""
        if (!use.result) return qsTr("Reading when this liquidated vault's payouts open…")
        const p = (use.result.payouts || {})[String(vault.id)]
        return p && p.state === "reports_open" ? p.text : ""
    }

    function payStepText(row) {
        const wallet = page.flow && page.flow.wallet ? page.flow.wallet : qsTr("your wallet")
        switch (row.step) {
        case "unlock":
            return row.state === "wait" && closing !== "" ? qsTr("In the Monero wallet app, close %1 and open %2, then come back here.").arg(closing).arg(wallet)
                 : row.state === "wait" ? qsTr("Unlock %1 in the Monero wallet app.").arg(wallet)
                 : row.state === "done" ? qsTr("%1 is open.").arg(wallet) : qsTr("Open %1.").arg(wallet)
        case "prepare":
            return row.state === "now" ? qsTr("Preparing exactly %1 to the reserve…").arg(page.amountText)
                                       : qsTr("Prepare exactly %1 to the reserve.").arg(page.amountText)
        case "review":
            return row.state === "wait" ? qsTr("Review and send it in the Monero wallet app: one transaction for exactly %1, the fee on top.").arg(page.amountText)
                                        : qsTr("Review and send it in the Monero wallet app.")
        }
        return row.step
    }

    readonly property var noNotice: ({ text: "", title: "", severity: LogosNotice.Info })
    // How paying ended, said once.
    readonly property var payNotice: {
        const f = flow
        if (!f || f.state === "working" || f.state === "waiting") return noNotice
        if (f.state === "ok")
            return { severity: LogosNotice.Info, title: qsTr("%1 is open").arg(f.wallet), text: qsTr("Pay from it now: the Monero wallet app shows the payment to review.") }
        if (f.state === "uncertain")
            return { severity: LogosNotice.Warning, title: qsTr("The payment may have gone out"),
                     text: qsTr("The wallet could not say whether it was sent (%1). Check its activity before paying again: paying twice pays twice.").arg(f.error) }
        return { severity: f.state === "cancelled" ? LogosNotice.Info : LogosNotice.Error,
                 title: f.state === "cancelled" ? qsTr("Cancelled: nothing was sent") : qsTr("Not paid: nothing was sent"),
                 text: f.state === "cancelled" ? qsTr("You can pay again.") : qsTr("%1. You can pay again.").arg((f.error.charAt(0).toUpperCase() + f.error.slice(1)).replace(/\.$/, "")) }
    }
    readonly property var proofNotice: {
        const p = proof
        if (!p) return noNotice
        if (p.state === "ok")
            // The LEZ transaction's state first (the module says it: "Included in LEZ block 1234").
            return { severity: LogosNotice.Success, title: qsTr("Proven"),
                     text: (p.note ? qsTr("%1: your payment is proven.").arg(p.note) : qsTr("Your payment is proven.")) + " "
                         + (page.liquidated ? qsTr("The vault was liquidated, so you are paid from its collateral.") : qsTr("The operator registers the output next.")) }
        if (p.state !== "failed" && p.state !== "cancelled") return noNotice
        return { severity: LogosNotice.Warning, title: qsTr("Paid, not proven yet"),
                 text: p.step !== "key" ? qsTr("The proof was refused: %1. You can prove it again.").arg(p.error.replace(/\.$/, ""))
                     : p.state === "cancelled" ? qsTr("The transaction's key was not shared. It is what proves the payment: prove it again when you are ready.")
                     : qsTr("The transaction's key was not shared: %1. You can also enter it yourself below.").arg(p.error) }
    }
    // The deadline is for paying. After it, and the market's grace, anyone may cancel a deposit that is not proven.
    readonly property string proveBy: !market || !late ? qsTr("Paid in time: prove whenever it's ready.")
        : qsTr("Prove it before %1: after that, anyone may cancel the deposit.").arg(when(Z.num(info.deadline) + Z.num(market.params.payment_grace)))

    canGoBack: deposit !== null
    backText: qsTr("Mint")
    onBackRequested: depositOpened(-1)
    title: deposit ? qsTr("Deposit #%1 · %2 XMR into %3").arg(deposit.id).arg(Z.xmr(deposit.requested, 12)).arg(vault ? symbol : "?")
                   : qsTr("Mint")
    subtitle: !deposit ? qsTr("Mint zXMR in a market, then follow each deposit here, from reserving an operator's capacity to your zXMR arriving.")
            : vault ? qsTr("Vault %1, operated by %2.%3").arg(vault.id).arg(client.nameOf(vault.operator, vault.operatorAddress))
                      .arg(state === "AwaitingPayment" && proof === null ? qsTr(" Capacity is held for you until %1.").arg(when(info.deadline)) : "")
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
        title: qsTr("No deposits yet")
        message: qsTr("Mint zXMR: pick a market, then an operator to deposit through.")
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
            if (client.paymentProof(d.id)) return qsTr("Paid, not proven yet")
            if (client.now > Z.num(b.deadline)) return qsTr("Not paid in time")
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
        const sent = s === "AwaitingPayment" && proof !== null ? Z.short(proof.txid, 8) : ""
        const nowIdx = s === "AwaitingPayment" ? (sent !== "" ? 2 : 1) : s === "AwaitingKeyImage" ? 3 : s === "Minted" ? 5 : 3
        const fees = market && vault ? client.collateral(market, vault.collateral_index, Z.num(deposit.fee) + Z.num(deposit.curator_fee)) : ""
        const bond = market && vault ? client.collateral(market, vault.collateral_index, deposit.bond) : ""
        const confirmations = market ? Z.num(market.params.min_confirmations) : 0
        const operator = vault ? client.nameOf(vault.operator, vault.operatorAddress) : qsTr("the operator")
        return [
            { state: "done", title: qsTr("Capacity reserved"),
              body: qsTr("Bond of %1 locked. It comes back, less %2 in fees, once your payment is proven.").arg(bond).arg(fees) },
            { state: mark(1, nowIdx), title: qsTr("Pay %1 XMR to the reserve").arg(Z.xmr(deposit.requested, 12)),
              body: sent !== "" ? qsTr("Sent in %1.").arg(sent)
                  : s === "AwaitingPayment" && page.liquidated ? qsTr("This vault was liquidated: don't pay it.")
                  : s === "AwaitingPayment" && page.late ? qsTr("The time to pay is over: don't pay it now.")
                  : s === "AwaitingPayment" ? qsTr("Waiting for your payment. %1 left. Pay all of it: for each part you do not pay, your bond's share for it goes to the operator, and only what you paid is credited.").arg(Z.duration(Z.num(info.deadline) - client.now))
                                            : s === "Cancelled" ? qsTr("Cancelled before a payment was proven.") : qsTr("Paid.") },
            { state: proven ? "done" : sent !== "" ? "now" : "todo", title: qsTr("Prove the payment on LEZ"),
              body: proven ? qsTr("Proven: %1 XMR credited.").arg(Z.xmr(info.credit, 12))
                  : sent !== "" ? qsTr("Once zXMR counts %1 confirmations.").arg(confirmations)
                           : qsTr("Once your payment is %1 blocks deep and the attestation has those blocks. Your Monero wallet is then asked for the transaction's key.").arg(confirmations) },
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
                visible: page.state === "AwaitingPayment" && (page.proof === null || page.paying)
                title: qsTr("Pay the reserve")
                subtitle: qsTr("Exactly this amount, in one transaction, the fee on top.")
                Field { label: qsTr("Amount"); value: page.deposit ? Z.xmr(page.deposit.requested, 12) + " XMR" : ""; labelWidth: 120; copyable: true
                        copyValue: page.deposit ? Z.xmrExact(page.deposit.requested).replace(/,/g, "") : "" }
                Field { objectName: "reserveAddress"; label: qsTr("Reserve address"); value: page.reserve; mono: true; copyable: true; labelWidth: 120 }

                LogosText {
                    Layout.fillWidth: true
                    visible: page.payNext === "pay" && page.payWallets.length > 0
                    text: qsTr("Pay from")
                    font.weight: Theme.typography.weightMedium
                }
                Repeater {
                    model: page.payNext === "pay" ? page.payWallets : []
                    delegate: ColumnLayout {
                        id: walletRow
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 0
                        LogosRadioButton {
                            objectName: "payWallet_" + walletRow.modelData.name
                            Layout.fillWidth: true
                            autoExclusive: false
                            enabled: walletRow.modelData.reason === ""
                            checked: page.chosen !== null && page.chosen.name === walletRow.modelData.name
                            text: [walletRow.modelData.name, walletRow.modelData.label, walletRow.modelData.open ? qsTr("open") : "",
                                   walletRow.modelData.last ? qsTr("used last time") : ""].filter(t => t).join(" · ")
                            onClicked: {
                                page.pickedWallet = walletRow.modelData.name
                                checked = Qt.binding(() => page.chosen !== null && page.chosen.name === walletRow.modelData.name)
                            }
                        }
                        LogosText {
                            objectName: "payWalletReason_" + walletRow.modelData.name
                            Layout.fillWidth: true
                            visible: walletRow.modelData.reason !== ""
                            text: walletRow.modelData.reason
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
                LogosText {
                    objectName: "payOpening"
                    Layout.fillWidth: true
                    visible: page.payNext === "pay" && page.chosen !== null && page.chosen.opening !== ""
                    text: page.chosen ? page.chosen.opening : ""
                    color: Theme.palette.warning
                    wrapMode: Text.Wrap
                }
                // Opening a wallet and reviewing the payment are a click each: Basecamp opens one request a click.
                ActionButton {
                    objectName: "payWalletButton"
                    visible: page.payNext === "pay"
                    primary: true
                    text: page.chosen === null ? qsTr("Pay from my Monero wallet")
                        : page.chosen.open ? qsTr("Pay from %1").arg(page.chosen.name)
                        : page.chosen.closes ? qsTr("Switch to %1").arg(page.chosen.name) : qsTr("Open %1").arg(page.chosen.name)
                    readonly property bool noWallet: page.client.payWallets !== null && page.client.payWallets.state === "ok" && page.payWallets.length === 0
                    reason: page.liquidated ? qsTr("This vault was liquidated: don't pay it. Reserve with another operator.")
                          : page.late ? qsTr("The time to pay is over: anyone may soon cancel this deposit, and a payment would be lost. Reserve again.")
                          : page.otherUncertain ? qsTr("The payment of deposit #%1 may have gone out. Check it there first.").arg(page.client.pay.deposit)
                          : page.otherPaying ? qsTr("Deposit #%1 is being paid from your wallet: one payment at a time.").arg(page.client.pay.deposit)
                          : page.client.payoutBusy ? qsTr("A redemption is being paid from your wallet. Wait for it to finish.")
                          : !page.client.backendReady ? qsTr("The Monero wallet app can't be reached from here. Pay from any wallet, then prove it below.")
                          : page.reserve === "" ? qsTr("The reserve address could not be read yet.")
                          : page.client.payWallets === null ? qsTr("Reading your Monero wallets…")
                          : page.client.payWallets.state !== "ok" ? qsTr("The Monero wallet app did not answer (%1).").arg(page.client.payWallets.error)
                          : noWallet ? qsTr("The Monero wallet app has no %1 wallet that can spend.").arg(page.client.config.network)
                          : page.chosen === null ? qsTr("Choose the wallet to pay from.") : ""
                    linkText: noWallet ? qsTr("Open the Monero wallet app ›") : ""
                    onLinked: page.client.manageWallets()
                    onClicked: page.client.payDeposit(page.deposit.id, page.reserve, page.deposit.requested, page.chosen.name)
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

                LogosButton {
                    objectName: "cancelPayButton"
                    compact: true
                    visible: page.flow !== null && page.flow.state === "waiting"
                    text: qsTr("Cancel")
                    onClicked: page.client.cancelPay()
                }

                LogosNotice {
                    objectName: "payNotice"
                    Layout.fillWidth: true
                    visible: page.payNotice.text !== ""
                    severity: page.payNotice.severity
                    title: page.payNotice.title
                    message: page.payNotice.text
                }

                LogosButton {
                    objectName: "checkSendButton"
                    compact: true
                    visible: page.payNext === "check"
                    variant: LogosButton.Variant.Primary
                    text: qsTr("Check the payment again")
                    onClicked: page.client.checkSend()
                }
                // The wallet may never be able to say: its activity does.
                ConfirmButton {
                    objectName: "notSentButton"
                    visible: page.payNext === "check"
                    text: qsTr("It was not sent")
                    confirmText: qsTr("Nothing was sent")
                    detail: qsTr("Only if the wallet's activity shows no payment to the reserve: if it does, paying again sends the XMR twice.")
                    onConfirmed: page.client.dismissPay()
                }

                LogosText {
                    objectName: "payAnywhere"
                    // Not once something may have been sent: it would be paid twice.
                    visible: page.payNext === "pay" && !page.liquidated && !page.late
                    Layout.fillWidth: true
                    text: qsTr("Or pay from any wallet: send exactly the amount above to the reserve address, then prove it below with the transaction id and key.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "proofCard"
                visible: page.state === "AwaitingPayment" && page.proof !== null
                title: qsTr("Prove the payment")
                Field { objectName: "onMonero"; label: qsTr("On Monero"); labelWidth: 120
                        value: page.proof ? qsTr("Sent in %1").arg(Z.short(page.proof.txid, 8)) + (page.proof.monero ? " · " + page.proof.monero : "") : ""
                        copyable: true; copyValue: page.proof ? page.proof.txid : "" }
                Field { objectName: "countedByZxmr"; label: qsTr("Counted by zXMR"); labelWidth: 120
                        value: page.proof && page.proof.counted ? page.proof.counted : qsTr("Reading…") }
                LogosText {
                    objectName: "countedHint"
                    Layout.fillWidth: true
                    visible: page.proof !== null && !!page.proof.hint && page.proof.step === "confirm"
                    text: page.proof ? page.proof.hint : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                // Why its confirmations could not be read, or what zxmr_module's background job is doing.
                LogosText {
                    objectName: "proofNote"
                    Layout.fillWidth: true
                    visible: page.proof !== null && page.proof.state !== "ok" && !!page.proof.note
                    text: page.proof && page.proof.note ? page.proof.note : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                LogosText {
                    objectName: "proveBy"
                    Layout.fillWidth: true
                    visible: page.proof !== null && page.proof.state !== "ok"
                    text: page.proveBy
                    wrapMode: Text.Wrap
                }
                LogosNotice {
                    objectName: "proofNotice"
                    Layout.fillWidth: true
                    visible: page.proofNotice.text !== ""
                    severity: page.proofNotice.severity
                    title: page.proofNotice.title
                    message: page.proofNotice.text
                }
                ConfirmButton {
                    objectName: "proveButton"
                    visible: page.proof !== null && page.proof.state !== "ok" && !page.sharing
                    primary: true
                    client: page.client
                    text: qsTr("Prove the payment")
                    confirmText: page.proof && page.proof.hasKey ? qsTr("Prove it on LEZ") : qsTr("Ask for the key and prove")
                    detail: page.proof === null ? ""
                          : (page.proof.hasKey ? "" : qsTr("The Monero wallet app asks you to share the key of transaction %1 with zXMR: if it still shows the payment, press Done there first. ").arg(Z.short(page.proof.txid, 8)))
                            + qsTr("Your node then proves the payment on LEZ, signed by %1.").arg(page.client.nameOf(page.client.userAccount))
                    spend: [{ spend: "prove_deposit" }]
                    reason: !page.client.backendReady ? qsTr("The app cannot reach your node right now.")
                          : page.proving ? qsTr("Proving the payment on LEZ…")
                          : page.payoutsWait !== "" ? page.payoutsWait
                          : page.proof !== null && !page.proof.ready
                            ? (page.proof.counted ? qsTr("Counted by zXMR: %1.").arg(page.proof.counted) : qsTr("Reading the payment's confirmations…")) : ""
                    onConfirmed: page.client.prove(page.deposit.id)
                }
                StepRow {
                    objectName: "sharingStep"
                    visible: page.sharing
                    stepState: "wait"
                    text: page.proof ? qsTr("In the Monero wallet app, share the key of transaction %1.").arg(Z.short(page.proof.txid, 8)) : ""
                }
                LogosButton {
                    objectName: "cancelProveButton"
                    compact: true
                    visible: page.sharing
                    text: qsTr("Cancel")
                    onClicked: page.client.cancelProve(page.deposit.id)
                }
                // A transaction that never comes through (mistyped, or dropped by Monero) does not hold the deposit.
                ConfirmButton {
                    objectName: "forgetProof"
                    visible: page.proof !== null && ((page.proof.step === "confirm" && !!page.proof.note)
                                                      || (page.proof.step === "prove" && page.proof.state === "failed"))
                    text: qsTr("Use another payment")
                    confirmText: qsTr("Forget this transaction")
                    detail: qsTr("Only if this transaction did not pay the deposit: if it did, paying again sends the XMR twice.")
                    onConfirmed: page.client.forgetProof(page.deposit.id)
                }
                LogosText {
                    objectName: "payWaiting"
                    Layout.fillWidth: true
                    visible: page.proof !== null && page.proof.state !== "ok"
                    text: qsTr("If Basecamp closes before this is proven, do not pay again: give this transaction under \"Paid from another wallet?\".")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            // Never held back by what the wallet app was asked: it is the way out when that gets no answer.
            Card {
                objectName: "paymentCard"
                visible: page.state === "AwaitingPayment" && !(page.proof !== null && page.proof.state === "ok")
                title: qsTr("Paid from another wallet?")
                subtitle: qsTr("Give the transaction id and its key (a wallet shows it as the transaction key, or proof). Leave the key empty if your Monero wallet app sent it: zXMR asks it for the key when you prove the payment.")
                LogosTextField { id: txid; objectName: "txidField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction id (hex)") }
                LogosTextField { id: txKey; objectName: "txKeyField"; Layout.fillWidth: true; placeholderText: qsTr("Transaction key (hex)") }
                Connections {
                    target: page
                    function onKnownTxidChanged() { txid.text = page.knownTxid }
                    function onDepositIdChanged() { txid.text = page.knownTxid; txKey.text = "" }
                }
                Component.onCompleted: txid.text = page.knownTxid
                ActionButton {
                    objectName: "usePaymentButton"
                    readonly property string id: txid.text.trim().toLowerCase()
                    readonly property string key: txKey.text.trim()
                    text: qsTr("Use this payment")
                    reason: !page.client.backendReady ? qsTr("The app cannot reach your node right now.")
                          : page.reserve === "" ? qsTr("The reserve address could not be read yet.")
                          : page.proving ? qsTr("Proving the payment on LEZ…")
                          : !/^[0-9a-f]{64}$/.test(id) ? qsTr("Enter the transaction id: 64 hexadecimal digits.")
                          : key !== "" && !/^([0-9a-fA-F]{64})+$/.test(key) ? qsTr("The transaction key is hexadecimal digits, 64 or a multiple of it.")
                          : key === "" && id === page.knownTxid ? qsTr("zXMR follows this payment already. Enter its key if your wallet can't share it.") : ""
                    onClicked: {
                        page.client.usePayment(page.deposit.id, page.reserve, page.deposit.requested, id, key)
                        txKey.text = ""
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
