import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Open a vault: become an operator in a market. The curator approves
// the account first (a cap, after the market's timelock); then the account
// opens its vault: collateral locked in escrow, the reserve's Monero address,
// the deposit terms, and the reserve wallet's signature of a fixed message
// with its spend key (register_vault), so nobody can claim an address it does
// not control.
//
// The reserve wallet is a wallet of the Monero wallet app. No intent of that
// app signs a message yet, so zxmr_module makes the signature through
// monero_wallet_backend's automation: the wallet is granted to zxmr_module in
// the wallet app (it is then hot), and zXMR never asks for a password. The
// calls to the wallet app go through zxmr_ui's backend (openVault).
Page {
    id: page

    required property ZxmrClient client
    signal vaultOpened()

    canGoBack: true
    backText: qsTr("Dashboard")
    objectName: "openVaultPage"
    title: qsTr("Open a vault")
    subtitle: qsTr("Become an operator: lock collateral in a market whose curator approved this account, and prove with your reserve wallet that the reserve address is yours.")

    // ── What is chosen ──────────────────────────────────────────────────

    readonly property var markets: client.markets
        property int pickedMarket: -1
    readonly property var market: {
        if (markets.length === 0) return null
        for (const m of markets) if (Z.num(m.id) === pickedMarket) return m
        // Before a pick: a market that approved this account, then one that will, then the first.
        for (const state of ["approved", "pending"])
            for (const m of markets) if (Z.opening(m, client.vaults, client.account, client.now).state === state) return m
        return markets[0]
    }
    readonly property var op: market ? Z.opening(market, client.vaults, client.account, client.now) : null

    // The market's collaterals that can still be posted.
    readonly property var options: market ? market.collaterals.map((c, i) => ({ index: i, c: c })).filter(o => !o.c.retired) : []
    property int pickedCollateral: -1
    readonly property var option: {
        for (const o of options) if (o.index === pickedCollateral) return o
        return options.length > 0 ? options[0] : null
    }
    readonly property var meta: option ? client.tokenOf(option.c.spec.token) : null
    readonly property int decimals: meta && meta.decimals !== undefined ? meta.decimals : 0
    readonly property string symbol: meta && meta.symbol ? meta.symbol : qsTr("units")
    readonly property var held: option && market ? client.collaterals[Z.num(market.id) + "/" + option.index] : undefined
    readonly property string amountRaw: Z.parseUnits(amountField.text, decimals) || ""
    readonly property var secured: option && amountRaw !== "" ? Z.securedXmr(amountRaw, market, option.index) : null

    readonly property var feeBps: Z.percentToBps(feeField.text)
    readonly property var bondBps: Z.percentToBps(bondField.text)
    readonly property string termsProblem: market ? Z.termsProblem(bondBps, feeBps, market) : ""
    readonly property string capRaw: Z.parseXmr(capField.text) || ""

    // The reserve wallets of the Monero wallet app, and the one chosen.
    readonly property var walletList: client.reserves && client.reserves.wallets ? client.reserves.wallets : []
    property string pickedWallet: ""
    readonly property var wallet: {
        for (const w of walletList) if (w.name === pickedWallet) return w
        for (const w of walletList) if (w.open) return w
        return walletList.length > 0 ? walletList[0] : null
    }
    readonly property string reserve: wallet ? wallet.address : ""
    readonly property var reserveParsed: reserve !== "" && market ? Z.parseAddress(reserve, market.source.network) : null
    readonly property bool granted: wallet !== null && client.automation !== null && client.automation.grants !== undefined
                                    && client.automation.grants.some(g => g.wallet === wallet.name && g.open)
    readonly property bool grantedClosed: wallet !== null && !granted && client.automation !== null && client.automation.grants !== undefined
                                          && client.automation.grants.some(g => g.wallet === wallet.name)

    readonly property var flow: client.vaultFlow
    readonly property bool flowBusy: flow !== null && (flow.state === "working" || flow.state === "waiting")
    property bool confirming: false
    property string message: ""
    property string messageError: ""

    // The reason this account cannot send the opening yet, "" when it can.
    readonly property string blocker: {
        if (!client.backendReady) return qsTr("zXMR's backend module is not running, so it cannot ask the Monero wallet app.")
        if (flowBusy) return qsTr("A vault is being opened: one at a time.")
        if (!market) return qsTr("There is no market yet: a curator opens one first.")
        const op = Z.opening(market, client.vaults, client.account, client.now)
        const check = client.marketCheck(market.id)
        if (check && !check.ok) return qsTr("Market %1 is not verified (%2): its operators are not trusted here.").arg(market.id).arg(check.reason || check.code)
        if (op.state === "has_vault") return qsTr("This account operates vault %1 in market %2: one vault for each operator in a market.").arg(op.vault.id).arg(market.id)
        if (op.state === "pending")
            return qsTr("The curator's approval waits on the timelock: it executes %1.").arg(Z.relative(op.executableAt, client.now))
        if (op.state === "none") return qsTr("The curator of market %1 has not approved this account: send them the request below.").arg(market.id)
        if (!option) return qsTr("Market %1 lists no collateral to post.").arg(market.id)
        if (amountRaw === "") return qsTr("Give the collateral to lock, in %1.").arg(symbol)
        if (held && Z.num(amountRaw) > Z.num(held.balance))
            return qsTr("You hold %1; that is more.").arg(client.collateral(market, option.index, held.balance))
        if (termsProblem !== "") return termsProblem
        if (walletList.length === 0) return qsTr("The Monero wallet app has no %1 wallet to use as the reserve: create or restore one there.").arg(client.config.network || "")
        if (!wallet) return qsTr("Choose the reserve wallet.")
        if (reserve === "") return qsTr("%1's address is read once it is open: open it in the Monero wallet app.").arg(wallet.name)
        if (reserveParsed === null || reserveParsed.error !== undefined)
            return qsTr("%1's address cannot be a reserve (%2).").arg(wallet.name).arg(reserveParsed ? reserveParsed.error : "")
        if (reserveParsed.subaddress) return qsTr("A reserve is a wallet's primary address, not a subaddress.")
        if (client.automation === null) return qsTr("Reading zxmr_module's automation grant…")
        if (!granted)
            return grantedClosed ? qsTr("zxmr_module's grant on %1 is not in force: open %1 in the Monero wallet app.").arg(wallet.name)
                                 : qsTr("zxmr_module has no automation grant on %1: grant it in the Monero wallet app (that makes %1 hot), so it can sign for the reserve without a password.").arg(wallet.name)
        return ""
    }

    function order() {
        return { market: Z.num(market.id), index: option.index, reserve: reserve, collateral: amountRaw,
                 bondBps: bondBps, feeBps: feeBps, wallet: wallet.name }
    }

    function refreshWallets() {
        client.listReserveWallets()
        client.readAutomation()
    }
    function readMessage() {
        message = ""
        messageError = ""
        if (!market) return
        const id = Z.num(market.id)
        client.reserveMessage(id, function (err, text) {
            if (!market || Z.num(market.id) !== id) return
            message = err ? "" : String(text)
            messageError = err || ""
        })
    }

    readonly property int marketId: market ? Z.num(market.id) : -1
    onMarketIdChanged: { confirming = false; pickedCollateral = -1; readMessage() }
    onVisibleChanged: if (visible) refreshWallets()
    Component.onCompleted: if (visible) refreshWallets()

    // A flow that ended with the vault opened: the bridge is read again.
    readonly property bool opened: flow !== null && flow.state === "ok"
    onOpenedChanged: if (opened) { confirming = false; client.refresh() }

    function stepText(step, state) {
        const w = flow && flow.wallet ? flow.wallet : qsTr("the reserve wallet")
        switch (step) {
        case "unlock":
            return state === "wait" ? qsTr("Unlock %1 in the Monero wallet app.").arg(w)
                 : state === "done" ? qsTr("%1 is open.").arg(w) : qsTr("Open %1 in the Monero wallet app.").arg(w)
        case "grant":
            return state === "done" ? qsTr("zxmr_module's grant on %1 is in force.").arg(w)
                                    : qsTr("Check that zxmr_module may sign for %1.").arg(w)
        case "send":
            return state === "now" ? qsTr("Signing the reserve message with %1's spend key and sending RegisterVault…").arg(w)
                 : state === "done" ? qsTr("Signed and sent.") : qsTr("Sign the reserve message and send RegisterVault to LEZ.")
        }
        return step
    }

    readonly property var stepRows: {
        const steps = ["unlock", "grant", "send"]
        const at = flow ? (flow.step === "done" ? steps.length : steps.indexOf(flow.step)) : -1
        return steps.map((s, i) => ({ step: s,
            state: !flow ? "todo" : i < at ? "done" : i > at ? "todo"
                 : flow.state === "waiting" ? "wait" : flow.state === "working" ? "now" : flow.state === "ok" ? "done" : "failed" }))
    }

    // ── The market ──────────────────────────────────────────────────────

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.markets.length === 0
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge") : qsTr("No market yet")
        message: page.client.loading ? "" : qsTr("A curator opens a market, then approves operators. Once this account is approved in one, it opens its vault here.")
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.markets.length > 0
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            spacing: Theme.spacing.large

            Card {
                objectName: "marketCard"
                title: qsTr("1 · Market")
                subtitle: qsTr("The curator approves this account first, with a cap on what its vault may owe, after the market's timelock. Then you open the vault.")
                Repeater {
                    model: page.markets
                    delegate: LogosListRow {
                        required property var modelData
                        required property int index
                        objectName: "marketRow" + modelData.id
                        Layout.fillWidth: true
                        selected: page.market !== null && Z.num(page.market.id) === Z.num(modelData.id)
                        title: qsTr("Market %1 · curated by %2").arg(modelData.id).arg(page.client.nameOf(modelData.curator))
                        subtitle: Z.openingText(Z.opening(modelData, page.client.vaults, page.client.account, page.client.now), page.client.now)
                        subtitleWraps: true
                        onClicked: page.pickedMarket = Z.num(modelData.id)
                    }
                }
            }

            Card {
                objectName: "requestCard"
                visible: page.op !== null && page.op.state !== "approved" && page.op.state !== "has_vault"
                title: page.op && page.op.state === "pending" ? qsTr("Waiting for the curator") : qsTr("Ask the curator")
                subtitle: page.op && page.op.state === "pending"
                          ? qsTr("The approval is proposed and waits on the market's %1 timelock; once it is due anyone can execute it.").arg(page.market ? Z.duration(page.market.params.timelock) : "")
                          : qsTr("The program has no request: the curator proposes the approval (a change on the timelock), then anyone executes it. Send them this.")
                Field {
                    visible: page.op !== null && page.op.state === "pending"
                    label: qsTr("Cap proposed"); labelWidth: 150
                    value: page.op && page.op.cap ? qsTr("%1 XMR · change %2, %3").arg(Z.xmr(page.op.cap, 2)).arg(page.op.change).arg(Z.relative(page.op.executableAt, page.client.now)) : ""
                }
                LogosText { visible: page.op !== null && page.op.state === "none"; text: qsTr("Cap to ask for (XMR)"); color: Theme.palette.textSecondary }
                LogosTextField {
                    id: capField
                    objectName: "capField"
                    Layout.fillWidth: true
                    visible: page.op !== null && page.op.state === "none"
                    placeholderText: "100"
                    text: "100"
                }
                Field {
                    objectName: "requestText"
                    visible: page.op !== null && page.op.state === "none" && page.capRaw !== ""
                    label: qsTr("Request"); labelWidth: 150; copyable: true
                    value: page.market ? qsTr("Please approve operator %1 in market %2 with a cap of %3 XMR.").arg(page.client.account).arg(page.market.id).arg(Z.xmrExact(page.capRaw).replace(/,/g, "").replace(/\.?0+$/, "")) : ""
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: page.op !== null && page.op.state === "none" && page.capRaw === ""
                    text: qsTr("Give the cap as an amount of XMR.")
                    color: Theme.palette.error
                    font.pixelSize: Theme.typography.secondaryText
                }
            }

            Card {
                objectName: "openTermsCard"
                title: qsTr("2 · Collateral and terms")
                subtitle: qsTr("Locked in the market's escrow from your LEZ account until the vault owes nothing and you leave.")

                LogosText { text: qsTr("Collateral"); color: Theme.palette.textSecondary }
                Repeater {
                    model: page.options
                    delegate: LogosRadioButton {
                        required property var modelData
                        objectName: "collateralOption" + modelData.index
                        Layout.fillWidth: true
                        checked: page.option !== null && page.option.index === modelData.index
                        onClicked: page.pickedCollateral = modelData.index
                        text: {
                            const c = page.client.collaterals[Z.num(page.market.id) + "/" + modelData.index]
                            const bal = c ? qsTr(" · you hold %1").arg(page.client.collateral(page.market, modelData.index, c.balance)) : ""
                            const asset = Z.assetOf(modelData.c.spec)
                            return Z.tokenLabel(modelData.c.spec.token, page.client.tokenMeta)
                                   + (asset && asset.kind === "native" ? qsTr(" · LEZ's native token") : qsTr(" · token"))
                                   + qsTr(" · secure %1, liquidation %2").arg(Z.bps(modelData.c.spec.secure_ratio_bps)).arg(Z.bps(modelData.c.spec.liquidation_ratio_bps)) + bal
                        }
                    }
                }

                LogosText { text: qsTr("Amount to lock (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
                LogosTextField { id: amountField; objectName: "vaultAmountField"; Layout.fillWidth: true; placeholderText: "100"
                                 text: page.client.fixtureMode && page.client.extras.collateralAmount ? page.client.extras.collateralAmount : "" }
                LogosText {
                    objectName: "securedText"
                    Layout.fillWidth: true
                    visible: page.amountRaw !== ""
                    text: page.secured !== null ? qsTr("At the market's price and secure ratio, that secures up to %1 XMR.").arg(Z.xmr(page.secured, 2))
                                                : qsTr("This collateral has no price yet: what it secures is not known.")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }

                LogosText { text: qsTr("Fee on each deposit (%)"); color: Theme.palette.textSecondary }
                LogosTextField { id: feeField; objectName: "feeField"; Layout.fillWidth: true; text: "0.3"; placeholderText: "0.3" }
                LogosText { text: qsTr("Bond on each deposit (%)"); color: Theme.palette.textSecondary }
                LogosTextField { id: bondField; objectName: "bondField"; Layout.fillWidth: true; text: "5"; placeholderText: "5" }
                LogosText {
                    objectName: "termsText"
                    Layout.fillWidth: true
                    text: page.termsProblem !== "" ? page.termsProblem
                          : qsTr("Your fee comes from the bond, with the curator's %1; the bond is at most %2. You can change both later.")
                            .arg(page.market ? Z.bps(page.market.params.curator_fee_bps) : "").arg(page.market ? Z.bps(page.market.params.max_bond_bps) : "")
                    color: page.termsProblem !== "" ? Theme.palette.error : Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            Layout.preferredWidth: page.width >= 1000 ? 460 : -1
            Layout.maximumWidth: page.width >= 1000 ? 460 : -1
            spacing: Theme.spacing.large

            Card {
                objectName: "reserveCard"
                title: qsTr("3 · Reserve wallet")
                subtitle: qsTr("A wallet of the Monero wallet app. Its primary address is where deposits are paid, and its spend key signs that the address is yours.")
                trailing: Tone {
                    objectName: "grantBadge"
                    visible: page.wallet !== null
                    text: page.granted ? qsTr("Hot · zxmr_module may sign") : page.grantedClosed ? qsTr("Granted, not open") : qsTr("Not granted")
                    tone: page.granted ? "ok" : page.grantedClosed ? "wait" : "bad"
                }

                LogosText {
                    Layout.fillWidth: true
                    visible: page.walletList.length === 0
                    objectName: "noWallets"
                    text: page.client.reserves && page.client.reserves.state === "failed"
                          ? qsTr("The Monero wallet app did not answer (%1). Is it installed?").arg(page.client.reserves.error)
                          : qsTr("The Monero wallet app has no %1 wallet that can spend. Create or restore one there.").arg(page.client.config.network || "")
                    color: Theme.palette.textTertiary
                    wrapMode: Text.Wrap
                }
                Repeater {
                    model: page.walletList
                    delegate: LogosRadioButton {
                        required property var modelData
                        objectName: "walletOption_" + modelData.name
                        Layout.fillWidth: true
                        checked: page.wallet !== null && page.wallet.name === modelData.name
                        onClicked: page.pickedWallet = modelData.name
                        text: modelData.name + (modelData.label ? " (" + modelData.label + ")" : "")
                              + (modelData.open ? qsTr(" · open") : qsTr(" · closed"))
                    }
                }
                Field {
                    objectName: "reserveFieldAddress"
                    visible: page.wallet !== null
                    label: qsTr("Reserve"); labelWidth: 100; mono: true; copyable: true
                    value: page.reserve !== "" ? page.reserve : qsTr("known once the wallet is open")
                }

                LogosButton {
                    objectName: "unlockWalletButton"
                    Layout.fillWidth: true
                    visible: page.wallet !== null && !page.wallet.open
                    text: page.wallet ? qsTr("Open %1 in the Monero wallet app").arg(page.wallet.name) : ""
                    enabled: page.client.backendReady && !page.flowBusy
                    onClicked: page.client.unlockReserve(page.wallet.name)
                }
                LogosButton {
                    objectName: "walletAppButton"
                    Layout.fillWidth: true
                    text: page.granted ? qsTr("Revoke or manage in the Monero wallet app") : qsTr("Grant zxmr_module, or add a wallet, in the Monero wallet app")
                    enabled: page.client.backendReady
                    onClicked: page.client.manageWallets()
                }
                LogosButton {
                    objectName: "refreshWalletsButton"
                    Layout.fillWidth: true
                    text: qsTr("Read the wallets again")
                    enabled: page.client.backendReady
                    onClicked: page.refreshWallets()
                }
                LogosText {
                    Layout.fillWidth: true
                    text: !page.client.backendReady ? qsTr("These need zXMR's backend module, which is not running.")
                          : page.client.walletApp && page.client.walletApp.state === "failed"
                            ? qsTr("The Monero wallet app did not open (%1).").arg(page.client.walletApp.error)
                            : qsTr("zXMR never asks for a wallet password: the wallet app asks you, in its own sheets. Granting makes the wallet hot (testnet only): keep in it only what the reserve needs.")
                    color: page.client.walletApp && page.client.walletApp.state === "failed" ? Theme.palette.error : Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "messageCard"
                title: qsTr("What the reserve wallet signs")
                subtitle: qsTr("This text, with its spend key, names this market and this account. It moves nothing and costs nothing; the program checks it against the reserve address.")
                Field {
                    objectName: "reserveMessage"
                    label: qsTr("Message"); labelWidth: 100; mono: true; copyable: true
                    value: page.message !== "" ? page.message : page.messageError !== "" ? qsTr("not read: %1").arg(page.messageError) : qsTr("reading…")
                    valueColor: page.messageError !== "" ? Theme.palette.error : Theme.palette.text
                }
                Gap {
                    objectName: "signingGap"
                    message: qsTr("The Monero wallet app has no intent that signs a message yet, so you cannot sign it there yourself. zxmr_module signs it through the grant above; a wallet that is not granted cannot open a vault from here.")
                }
            }

            Card {
                objectName: "confirmCard"
                visible: page.confirming && page.blocker === "" || page.flow !== null
                title: qsTr("4 · Confirm")
                subtitle: page.flow === null ? qsTr("Nothing is sent until you open the vault.") : ""
                Field { visible: page.flow === null && page.market !== null; label: qsTr("Market"); labelWidth: 120
                        value: page.market ? qsTr("%1 · curated by %2").arg(page.market.id).arg(page.client.nameOf(page.market.curator)) : "" }
                Field { visible: page.flow === null && page.option !== null; label: qsTr("Locks"); labelWidth: 120
                        value: page.option && page.amountRaw !== "" ? qsTr("%1 from your account").arg(page.client.collateral(page.market, page.option.index, page.amountRaw)) : "" }
                Field { visible: page.flow === null; label: qsTr("Cap"); labelWidth: 120
                        value: page.op && page.op.cap ? qsTr("%1 XMR, as the curator approved").arg(Z.xmr(page.op.cap, 2)) : "" }
                Field { visible: page.flow === null; label: qsTr("Terms"); labelWidth: 120
                        value: qsTr("fee %1 · bond %2").arg(Z.bps(page.feeBps)).arg(Z.bps(page.bondBps)) }
                Field { visible: page.flow === null && page.wallet !== null; label: qsTr("Reserve"); labelWidth: 120; mono: true
                        value: page.wallet ? page.wallet.name + " · " + Z.short(page.reserve, 8) : "" }

                ColumnLayout {
                    objectName: "vaultSteps"
                    Layout.fillWidth: true
                    visible: page.flow !== null
                    spacing: Theme.spacing.small
                    Repeater {
                        model: page.flow ? page.stepRows : []
                        delegate: RowLayout {
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: Theme.spacing.small
                            Tone {
                                Layout.alignment: Qt.AlignTop
                                text: modelData.state === "done" ? qsTr("Done") : modelData.state === "wait" ? qsTr("You")
                                    : modelData.state === "now" ? qsTr("Now") : modelData.state === "failed" ? qsTr("Stopped") : qsTr("Next")
                                tone: modelData.state === "done" ? "ok" : modelData.state === "wait" ? "wait"
                                    : modelData.state === "failed" ? "bad" : "info"
                            }
                            LogosText {
                                Layout.fillWidth: true
                                text: page.stepText(modelData.step, modelData.state)
                                color: modelData.state === "todo" ? Theme.palette.textSecondary : Theme.palette.text
                                font.pixelSize: Theme.typography.secondaryText
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }
                LogosNotice {
                    objectName: "vaultNotice"
                    Layout.fillWidth: true
                    visible: page.flow !== null && page.flowNotice.title !== ""
                    severity: page.flowNotice.severity
                    title: page.flowNotice.title
                    message: page.flowNotice.text
                }
                LogosButton {
                    objectName: "seeVaultButton"
                    Layout.fillWidth: true
                    visible: page.opened
                    variant: LogosButton.Variant.Primary
                    text: qsTr("See my vault")
                    onClicked: { page.client.dismissVault(); page.vaultOpened() }
                }
                LogosButton {
                    objectName: "dismissVaultButton"
                    Layout.fillWidth: true
                    visible: page.flow !== null && !page.flowBusy && !page.opened
                    text: qsTr("Back to the form")
                    onClicked: page.client.dismissVault()
                }
            }

            Card {
                objectName: "actionCard"
                visible: page.flow === null
                LogosButton {
                    objectName: "reviewButton"
                    Layout.fillWidth: true
                    visible: !page.confirming
                    variant: LogosButton.Variant.Primary
                    text: qsTr("Review")
                    enabled: page.blocker === ""
                    onClicked: page.confirming = true
                }
                LogosButton {
                    objectName: "sendButton"
                    Layout.fillWidth: true
                    visible: page.confirming
                    variant: LogosButton.Variant.Primary
                    text: qsTr("Open the vault")
                    enabled: page.blocker === ""
                    onClicked: page.client.openVault(page.order())
                }
                LogosButton {
                    objectName: "editButton"
                    Layout.fillWidth: true
                    visible: page.confirming
                    text: qsTr("Change something")
                    onClicked: page.confirming = false
                }
                LogosText {
                    objectName: "blockerText"
                    Layout.fillWidth: true
                    visible: page.blocker !== ""
                    text: page.blocker
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
    }

    // What the flow's state means, said once.
    readonly property var flowNotice: {
        const f = flow
        if (!f || f.state === "working" || f.state === "waiting") return { title: "", text: "", severity: LogosNotice.Info }
        const err = f.error || ""
        if (f.state === "ok")
            return { severity: LogosNotice.Success, title: qsTr("Vault opened"),
                     text: qsTr("It is in the list of your vaults, taking deposits at your terms. Your node does its duties from here.") }
        if (f.state === "needs_grant")
            return { severity: LogosNotice.Warning, title: qsTr("Nothing was signed or sent"),
                     text: qsTr("%1. Grant it in the Monero wallet app, then open the vault again.").arg(err) }
        if (f.state === "needs_wallet")
            return { severity: LogosNotice.Info, title: qsTr("Open the reserve wallet first"),
                     text: qsTr("%1. The Monero wallet app is where you create or restore it.").arg(err) }
        if (f.state === "cancelled")
            return { severity: LogosNotice.Info, title: qsTr("Cancelled: nothing was signed or sent"), text: qsTr("You can open the vault again.") }
        if (f.step === "send")
            return { severity: LogosNotice.Error, title: qsTr("Not opened"),
                     text: qsTr("%1. If the answer was lost, the program may have taken it: read the bridge again (your vault then shows on My vault) before trying twice.").arg(err) }
        return { severity: LogosNotice.Error, title: qsTr("Not opened: nothing was sent"), text: qsTr("%1.").arg(err) }
    }
}
