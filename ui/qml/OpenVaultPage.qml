import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Open a vault: become an operator in a market. The account registers first, and
// the curator approves it after: its vault is opened with collateral locked in escrow (at
// least the market's minimum for the token, which the curator sets), the reserve's Monero
// address, the deposit terms, and the reserve wallet's signature of a fixed message with its
// spend key (register_vault), so nobody can claim an address it does not control. Until the
// curator approves the account the vault takes no deposit, and the account can close it and
// take all its collateral back at once (the Dashboard says where it stands). What the market
// asks and whether what is typed may be registered is zxmr_module's (operate_view).
//
// The reserve wallet is a wallet of the Monero wallet app. No intent of that
// app signs a message yet, so zxmr_module makes the signature through
// phi_monero_wallet_backend's automation: the wallet is granted to zxmr_module in
// the wallet app (it is then hot), and zXMR never asks for a password. The
// calls to the wallet app go through zxmr_ui's backend (openVault).
//
// One column, in the order it is done: market, collateral and terms, reserve
// wallet, confirm.
Page {
    id: page

    // A radio whose label wraps instead of running off the card.
    component WrapRadio: LogosRadioButton {
        id: wr
        Layout.fillWidth: true
        contentItem: LogosText {
            leftPadding: wr.indicator.width + wr.spacing
            verticalAlignment: Text.AlignVCenter
            text: wr.text
            wrapMode: Text.Wrap
            color: wr.enabled ? Theme.palette.text : Theme.palette.textMuted
        }
    }

    required property ZxmrClient client
    signal vaultOpened()

    canGoBack: true
    backText: qsTr("Dashboard")
    objectName: "openVaultPage"
    title: qsTr("Open a vault")
    subtitle: qsTr("Become an operator: lock collateral in a market, and prove with your reserve wallet that the reserve address is yours. The curator approves you after; until then the vault takes no deposit and you can close it and take your collateral back.")

    // ── What is chosen ──────────────────────────────────────────────────

    readonly property var markets: client.markets
        property int pickedMarket: -1
    readonly property var market: {
        if (markets.length === 0) return null
        for (const m of markets) if (Z.num(m.id) === pickedMarket) return m
        return markets[0]
    }

    // What zxmr_module says of the markets' minimums and of what is typed (operate_view): null until
    // its answer is in. `register` is for the market, collateral and amount shown.
    OperateQuery {
        id: operate
        client: page.client
        followsClock: page.opened
        request: page.markets.length > 0 && page.market && page.client.hasRole("operator")
                 ? { method: "operate_view", args: [Object.assign({ account: page.client.operatorAccount, market: Z.num(page.market.id),
                                                                    collateral: page.option ? page.option.index : null, amount: amountField.text },
                                                                  page.funds)] }
                 : null
    }
    // The LEZ fee of opening a vault (raw units of LGO), "" until it is read: it comes out of the same balance
    // as LGO collateral, so the form counts it.
    property string fee: ""
    function readFee() {
        client.call("spend_estimate", [JSON.stringify({ items: [{ spend: "register_vault" }] })], function (err, r) {
            if (!err && r && r.fee) page.fee = String(r.fee)
        })
    }
    // What the module checks the amount against, once both are read: only LGO collateral shares its balance with the fee.
    readonly property var funds: option && held && Z.isNative(option.c.spec.token) && fee !== "" ? { held: String(held.balance), fee: fee } : {}
    readonly property var answer: operate.result
    readonly property var register: answer ? answer.register : null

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
    // What the vault may owe, from zxmr_module (operate_view): the least of the market's limit per
    // operator and what the collateral typed covers; with a soft warning when the collateral covers more.
    readonly property var limit: register ? register.limit : null

    readonly property var feeBps: Z.percentToBps(feeField.text)
    readonly property var bondBps: Z.percentToBps(bondField.text)
    readonly property string termsProblem: market ? Z.termsProblem(bondBps, feeBps, market) : ""

    // The Monero Reserve Account: the one the person picked in the Monero wallet app (the backend's
    // reservePick), and nothing before. No wallet is preselected, however many the app lists: the
    // address is known only from the pick.
    readonly property var walletList: client.reserves && client.reserves.wallets ? client.reserves.wallets : []
    readonly property var pick: client.reservePick
    readonly property bool picking: pick !== null && pick.state === "asking"
    readonly property bool picked: pick !== null && pick.state === "ok"
    readonly property var wallet: {
        if (!picked) return null
        // Open when the wallet app said so, unless the list says it has been closed since.
        const listed = walletList.find(w => w.name === pick.wallet)
        return { name: pick.wallet, address: pick.address, open: listed ? listed.open : true }
    }
    readonly property string reserve: wallet ? wallet.address : ""
    readonly property var reserveParsed: reserve !== "" && market ? Z.parseAddress(reserve, market.source.network) : null
    readonly property bool granted: wallet !== null && client.automation !== null && client.automation.grants !== undefined
                                    && client.automation.grants.some(g => g.wallet === wallet.name && g.open)
    readonly property bool grantedClosed: wallet !== null && !granted && client.automation !== null && client.automation.grants !== undefined
                                          && client.automation.grants.some(g => g.wallet === wallet.name)

    // How the end of this wallet's access reads, in zxmr_module's words ("until 12 Jan 2027, 14:05 UTC (in 60 days)", "no end date").
    readonly property string grantUntil: {
        if (wallet === null || client.automation === null || client.automation.grants === undefined) return ""
        const g = client.automation.grants.find(x => x.wallet === wallet.name)
        return g && g.until ? g.until : ""
    }

    // Letting zxmr_module use this wallet (monero.wallet.automate): what the wallet app and the status said.
    readonly property var automate: client.automate
    readonly property bool automating: automate !== null && automate.state === "asking"
    // The wallet app has no such intent: the grant is made by hand there.
    readonly property bool manualGrant: automate !== null && automate.fallback === true
    // Access that the status shows (the wallet app's own, read by the backend after each answer, or the module's).
    readonly property bool shownGranted: granted || grantedClosed || (automate !== null && automate.state === "granted")
    // A request that failed or was not shown by the status must be checked before it is asked again.
    readonly property bool mustCheck: automate !== null && automate.canAsk === false && !automating

    readonly property var flow: client.vaultFlow
    readonly property bool flowBusy: flow !== null && (flow.state === "working" || flow.state === "waiting")
    property bool confirming: false
    onConfirmingChanged: if (confirming) reveal(actionCard)
    property string message: ""
    property string messageError: ""

    // The reason this account cannot send the opening yet, "" when it can.
    readonly property string blocker: {
        if (!client.backendReady) return qsTr("The app cannot reach the Monero wallet app right now.")
        if (flowBusy) return qsTr("A vault is being opened: one at a time.")
        if (!client.hasRole("operator")) return client.roleReason("operator")
        if (!market) return qsTr("There is no market yet: a curator opens one first.")
        const check = client.marketCheck(market.id)
        if (check && !check.ok) return qsTr("Market %1 is not verified (%2): its operators are not trusted here.").arg(market.id).arg(check.reason || check.code)
        if (!option) return qsTr("Market %1 lists no collateral to post.").arg(market.id)
        if (operate.error !== "") return qsTr("What the market asks could not be read (%1).").arg(operate.error)
        if (register === null) return qsTr("Reading what the market asks…")
        if (register.reason !== "") return register.reason
        if (amountRaw === "") return Z.decimalComma(amountField.text) || qsTr("Give the collateral to lock, in %1.").arg(symbol)
        if (held && Z.num(amountRaw) > Z.num(held.balance))
            return qsTr("You hold %1; that is more.").arg(client.collateral(market, option.index, held.balance))
        if (termsProblem !== "") return termsProblem
        if (picking) return qsTr("Waiting for you to pick the reserve account in the Monero wallet app.")
        if (!wallet) return qsTr("Select the reserve account in the Monero wallet app.")
        if (!wallet.open) return qsTr("Open %1 in the Monero wallet app.").arg(wallet.name)
        if (reserveParsed === null || reserveParsed.error !== undefined)
            return qsTr("%1's address cannot be a reserve (%2).").arg(wallet.name).arg(reserveParsed ? reserveParsed.error : "")
        if (reserveParsed.subaddress) return qsTr("A reserve is a wallet's primary address, not a subaddress.")
        if (client.automation === null) return qsTr("Checking whether your node may sign for the reserve wallet…")
        if (!granted)
            return grantedClosed ? qsTr("Your node's access to %1 is not in force: open %1 in the Monero wallet app.").arg(wallet.name)
                                 : qsTr("Your node may not sign for %1 yet: grant it signing access in the Monero wallet app.").arg(wallet.name)
        return ""
    }

    function order() {
        return { market: Z.num(market.id), index: option.index, reserve: reserve, collateral: amountRaw,
                 bondBps: bondBps, feeBps: feeBps, wallet: wallet.name }
    }

    // The page shows: what may have changed while it did not.
    function enter() {
        refreshWallets()
        readFee()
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
    onVisibleChanged: if (visible) enter()
    Component.onCompleted: if (visible) enter()
    // The person is in the Monero wallet app, opening the account or granting access: what they did
    // is read as soon as it is done, so the page needs no "read again".
    readonly property alias refresher: refreshTimer
    Timer {
        id: refreshTimer
        interval: 3000
        repeat: true
        running: page.visible && page.client.backendReady && page.picked && (!page.granted || !page.wallet.open)
        onTriggered: page.refreshWallets()
    }

    // A flow that ended with the vault opened: the bridge is read again.
    readonly property bool opened: flow !== null && flow.state === "ok"
    onOpenedChanged: if (opened) {
        confirming = false
        amountField.text = ""
        // A read that is under way may have missed the vault.
        if (client.loading) client.refreshAgain = true
        else client.refresh()
    }
    // The vault it opened (a reserve backs one), null until the records are read again. Once it is open the
    // form is done: the page shows the vault in its place, until Back or See my vault.
    readonly property var newVault: opened ? client.vaults.find(v => Z.tag(v.status) === "Active"
        && Z.addressString(v.reserve_address, client.config.network) === flow.reserve) || null : null
    readonly property var newMarket: newVault ? client.market(newVault.market) : null
    readonly property var newStanding: newVault && answer ? answer.vaults[newVault.id] || null : null
    onBackRequested: if (opened) client.dismissVault()

    function stepText(step, state) {
        const w = flow && flow.wallet ? flow.wallet : qsTr("the reserve wallet")
        switch (step) {
        case "unlock":
            return state === "wait" ? qsTr("Unlock %1 in the Monero wallet app.").arg(w)
                 : state === "done" ? qsTr("%1 is open.").arg(w) : qsTr("Open %1 in the Monero wallet app.").arg(w)
        case "grant":
            return state === "done" ? qsTr("Your node may sign for %1.").arg(w)
                                    : qsTr("Check that your node may sign for %1.").arg(w)
        case "sign":
            return state === "now" ? qsTr("Signing the reserve message with %1's spend key…").arg(w)
                 : state === "done" ? qsTr("%1 signed the reserve message.").arg(w)
                                    : qsTr("Sign the reserve message with %1.").arg(w)
        case "send":
            return state === "now" ? qsTr("Registering the vault on LEZ and locking its collateral…")
                 : state === "done" ? qsTr("The vault is registered on LEZ and its collateral is locked.")
                                    : qsTr("Register the vault on LEZ and lock its collateral.")
        }
        return step
    }

    readonly property var stepRows: {
        const steps = ["unlock", "grant", "sign", "send"]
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
        title: page.client.emptyTitle(qsTr("No market yet"))
        message: page.client.unread ? "" : qsTr("A curator opens a market, then approves operators. Once this account is approved in one, it opens its vault here.")
    }

    ColumnLayout {
        Layout.fillWidth: true
        Layout.maximumWidth: 760
        visible: page.markets.length > 0
        spacing: Theme.spacing.large

        Card {
            objectName: "marketCard"
            visible: !page.opened
            title: qsTr("1 · Market")
            subtitle: qsTr("Each market's curator sets the least collateral a vault registers with, for each token. You register the vault first; the curator approves you after (yes or no), and the vault then takes deposits, up to what the market lets one operator back.")
            Repeater {
                model: page.markets
                // Chosen: an accent border and a filled mark. A market that has not approved this
                // account is no less a choice: it says so, and choosing it asks its curator (below).
                delegate: MarketRow {
                    required property var modelData
                    required property int index
                    readonly property var info: page.answer ? page.answer.markets[modelData.id] : null
                    objectName: "marketRow" + modelData.id
                    selected: page.market !== null && Z.num(page.market.id) === Z.num(modelData.id)
                    title: qsTr("Market %1 · curated by %2").arg(modelData.id).arg(page.client.nameOf(modelData.curator, modelData.curatorAddress))
                    subtitle: info ? info.minimumsText : ""
                    status: info ? info.line : ""
                    statusTone: "info"
                    onClicked: page.pickedMarket = Z.num(modelData.id)
                }
            }
        }

        Card {
            objectName: "openTermsCard"
            visible: !page.opened
            title: qsTr("2 · Collateral and terms")
            subtitle: qsTr("Locked in the market's escrow from your account until the vault owes nothing and you leave. Until the curator approves you, you can close the vault and take all of it back at once.")

            LogosText { text: qsTr("Collateral"); color: Theme.palette.textSecondary }
            Repeater {
                model: page.options
                delegate: WrapRadio {
                    required property var modelData
                    objectName: "collateralOption" + modelData.index
                    checked: page.option !== null && page.option.index === modelData.index
                    onClicked: page.pickedCollateral = modelData.index
                    text: Z.tokenLabel(modelData.c.spec.token, page.client.tokenMeta, modelData.c.spec.tokenAddress)
                          + qsTr(" · secure %1, liquidation %2").arg(Z.bps(modelData.c.spec.secure_ratio_bps)).arg(Z.bps(modelData.c.spec.liquidation_ratio_bps))
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.medium
                LogosText { Layout.fillWidth: true; wrapMode: Text.Wrap; text: qsTr("Amount to lock (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
                LogosText {
                    objectName: "heldText"
                    visible: page.held !== undefined && page.held !== null
                    text: page.held ? qsTr("You hold %1").arg(page.client.collateral(page.market, page.option.index, page.held.balance)) : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
            }
            LogosTextField { id: amountField; objectName: "vaultAmountField"; Layout.fillWidth: true; placeholderText: "100"
                             text: page.client.fixtureMode && page.client.extras.collateralAmount ? page.client.extras.collateralAmount : "" }
            // What the curator asks at least, from the module; red once what is typed is below it.
            LogosText {
                objectName: "minimumText"
                Layout.fillWidth: true
                visible: page.register !== null
                text: page.register ? qsTr("The curator's minimum for this token: %1.").arg(page.register.minimumText) : ""
                color: page.register && page.amountRaw !== "" && Z.num(page.amountRaw) < Z.num(page.register.minimum) ? Theme.palette.error : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosText {
                objectName: "limitText"
                Layout.fillWidth: true
                visible: page.limit !== null
                text: page.limit ? page.limit.text : ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            // Not a refusal: the extra collateral only keeps the vault further from liquidation.
            LogosText {
                objectName: "limitWarning"
                Layout.fillWidth: true
                visible: page.limit !== null && page.limit.warning !== ""
                text: page.limit ? page.limit.warning : ""
                color: Theme.palette.warning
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

        Card {
            objectName: "reserveCard"
            visible: !page.opened
            title: qsTr("3 · Monero Reserve Account")
            subtitle: qsTr("Where Monero deposits are paid by users, to mint zXMR tokens. You pick the account in the Monero wallet app, and your node is allowed to sign for it.")

            // Nothing is selected until the person picks: what the pick did, in words.
            LogosText {
                objectName: "pickNote"
                Layout.fillWidth: true
                visible: page.pick !== null && page.pick.state !== "ok"
                wrapMode: Text.Wrap
                text: !page.pick ? "" : page.pick.state === "asking" ? qsTr("Waiting for you to pick an account in the Monero wallet app…")
                      : page.pick.state === "cancelled" ? qsTr("No account was picked.")
                      : qsTr("The account was not picked: %1").arg(page.pick.error)
                color: page.pick && page.pick.state === "failed" ? Theme.palette.error : Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            Field {
                objectName: "reserveFieldWallet"
                visible: page.picked
                label: qsTr("Account"); labelWidth: 120
                value: page.wallet ? page.wallet.name : ""
            }
            Field {
                objectName: "reserveFieldAddress"
                visible: page.picked
                label: qsTr("Reserve address"); labelWidth: 120; mono: true; copyable: true
                value: page.reserve !== "" ? Z.short(page.reserve, 8) : ""
                copyValue: page.reserve
            }

            // Why access, which kind is asked for, and what it is not: said once the account is picked, before the click.
            LogosText {
                objectName: "grantWhy"
                Layout.fillWidth: true
                visible: page.picked
                wrapMode: Text.Wrap
                text: page.granted
                      ? qsTr("Your node may sign for this account: it proves the address is yours, and registers each deposit's key image by itself while the account is open. Your LEZ operator account pays the fees. You pay and prove redemptions yourself.")
                      : qsTr("Asked for: duties only. Your node proves the address is yours, and registers each deposit's key image by itself while the account is open. Your LEZ operator account pays the fees. You pay and prove each redemption yourself.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            // What each of those registrations costs: nobody is asked again before one is sent.
            SpendLine {
                objectName: "grantFee"
                Layout.fillWidth: true
                visible: page.picked
                client: page.client
                spend: [{ spend: "register_deposit_key_image" }]
                asked: page.picked
                words: amount => amount && qsTr("Each key image costs about %1 in LEZ fees at the current price.").arg(amount)
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            // The hot-wallet warning, once access is asked for or in force.
            Tone {
                objectName: "grantNote"
                Layout.fillWidth: true
                visible: page.picked
                wrapMode: Text.Wrap
                text: page.granted ? qsTr("Hot wallet while access stands: keep in it only what the reserve needs (testnet only).")
                    : page.grantedClosed ? qsTr("Your node has access to this account, but the wallet is locked: unlock it in the Monero wallet app.")
                    : qsTr("Granting access makes this a hot wallet: keep in it only what the reserve needs (testnet only).")
                tone: page.granted ? "info" : "wait"
            }
            // Until when the access stands, once there is one; the wallet app's answer below says it too right after a grant.
            LogosText {
                objectName: "grantUntil"
                Layout.fillWidth: true
                visible: page.picked && page.shownGranted && page.grantUntil !== ""
                         && !(page.automate !== null && page.automate.state === "granted" && page.automate.wallet === page.wallet.name)
                wrapMode: Text.Wrap
                text: qsTr("Access: %1.").arg(page.grantUntil)
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
            }
            // What the wallet app answered, in words: allowed, declined, refused, failed. Only what its status shows is
            // called granted.
            Tone {
                objectName: "grantText"
                Layout.fillWidth: true
                visible: page.automate !== null && page.automate.text !== "" && page.picked
                wrapMode: Text.Wrap
                text: page.automate ? page.automate.text : ""
                tone: !page.automate ? "info" : page.automate.state === "granted" ? "info"
                      : page.automate.state === "failed" || page.automate.state === "refused" ? "bad" : "wait"
            }

            // One next action at a time; the others are greyed, with why.
            ActionRow {
                reason: page.client.backendReady ? "" : qsTr("The app cannot reach the Monero wallet app right now.")
                ActionButton {
                    objectName: "selectReserveButton"
                    primary: !page.picked
                    text: page.picked ? qsTr("Select another account") : qsTr("Select reserve account in Monero wallet")
                    reason: page.flowBusy ? qsTr("A vault is being opened: one at a time.")
                          : page.picking ? qsTr("Waiting for the Monero wallet app.") : ""
                    onClicked: page.client.chooseReserve()
                }
                ActionButton {
                    objectName: "unlockWalletButton"
                    visible: page.wallet !== null && !page.wallet.open
                    primary: true
                    text: page.wallet ? qsTr("Open %1 in the Monero wallet app").arg(page.wallet.name) : ""
                    reason: page.flowBusy ? qsTr("A vault is being opened: one at a time.") : ""
                    onClicked: page.client.unlockReserve(page.wallet.name)
                }
                // The wallet app opens the account itself, so this needs no "open the account first".
                ActionButton {
                    objectName: "grantAccessButton"
                    primary: page.picked && !page.shownGranted
                    text: page.shownGranted ? qsTr("Manage access in the Monero wallet app")
                          : page.manualGrant ? qsTr("Grant in the Monero wallet app")
                          : page.automate !== null && page.automate.state !== "asking" ? qsTr("Ask again")
                          : qsTr("Grant your node signing access")
                    reason: !page.picked ? qsTr("Select the reserve account first.")
                          : page.automating ? qsTr("Waiting for you in the Monero wallet app.")
                          : page.mustCheck ? qsTr("Check first whether the last request went through.")
                          : page.flowBusy ? qsTr("A vault is being opened: one at a time.") : ""
                    onClicked: page.shownGranted || page.manualGrant ? page.client.manageWallets() : page.client.automateWallet(page.wallet.name)
                }
                ActionButton {
                    objectName: "checkGrantButton"
                    visible: page.automate !== null && (page.automate.state === "failed" || page.automate.state === "unconfirmed") && !page.granted
                    text: qsTr("Check access again")
                    onClicked: page.client.checkAutomation(page.automate.wallet)
                }
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.client.walletApp && page.client.walletApp.state === "failed"
                text: page.client.walletApp ? qsTr("The Monero wallet app did not open (%1).").arg(page.client.walletApp.error) : ""
                color: Theme.palette.error
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Details {
                objectName: "messageDetails"
                title: qsTr("What the reserve wallet signs")
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("A short fixed text that names this market and this account.")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                Field {
                    objectName: "reserveMessage"
                    label: qsTr("Message"); labelWidth: 100; mono: true; copyable: true
                    value: page.message !== "" ? page.message : page.messageError !== "" ? qsTr("not read: %1").arg(page.messageError) : qsTr("reading…")
                    valueColor: page.messageError !== "" ? Theme.palette.error : Theme.palette.text
                }
            }
        }

        Card {
            objectName: "confirmCard"
            visible: page.confirming && page.blocker === "" || page.flow !== null
            title: !page.opened ? qsTr("4 · Confirm")
                 : page.newVault ? qsTr("Vault %1 · market %2").arg(page.newVault.id).arg(page.newVault.market) : qsTr("Market %1").arg(page.flow.market)
            Field { visible: page.flow === null && page.market !== null; label: qsTr("Market"); labelWidth: 120
                    value: page.market ? qsTr("%1 · curated by %2").arg(page.market.id).arg(page.client.nameOf(page.market.curator, page.market.curatorAddress)) : "" }
            Field { visible: page.flow === null && page.option !== null; label: qsTr("Locks"); labelWidth: 120
                    value: page.option && page.amountRaw !== "" ? qsTr("%1 from your account").arg(page.client.collateral(page.market, page.option.index, page.amountRaw)) : "" }
            Field { visible: page.flow === null; label: qsTr("Terms"); labelWidth: 120
                    value: qsTr("fee %1 · bond %2").arg(Z.bps(page.feeBps)).arg(Z.bps(page.bondBps)) }
            Field { visible: page.flow === null && page.wallet !== null; label: qsTr("Reserve"); labelWidth: 120; mono: true
                    value: page.wallet ? page.wallet.name + " · " + Z.short(page.reserve, 8) : "" }
            SpendLine {
                objectName: "openVaultFee"
                Layout.fillWidth: true
                visible: page.flow === null
                client: page.client
                spend: [{ spend: "register_vault" }]
                asked: page.confirming
            }

            ColumnLayout {
                objectName: "vaultSteps"
                Layout.fillWidth: true
                visible: page.flow !== null && !page.opened
                spacing: Theme.spacing.small
                Repeater {
                    model: page.flow ? page.stepRows : []
                    delegate: StepRow {
                        required property var modelData
                        stepState: modelData.state
                        text: page.stepText(modelData.step, modelData.state)
                    }
                }
            }
            // What zxmr_module's background job says it is doing while the vault is signed and sent.
            LogosText {
                objectName: "vaultNote"
                Layout.fillWidth: true
                visible: page.flow !== null && page.flow.state === "working" && !!page.flow.note
                text: page.flow && page.flow.note ? page.flow.note : ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosNotice {
                objectName: "vaultNotice"
                Layout.fillWidth: true
                visible: page.flow !== null && page.flowNotice.title !== ""
                severity: page.flowNotice.severity
                title: page.flowNotice.title
                message: page.flowNotice.text
            }
            Tone {
                objectName: "openedStanding"
                Layout.fillWidth: true
                visible: page.newStanding !== null
                wrapMode: Text.Wrap
                text: page.newStanding ? page.newStanding.line : ""
                tone: page.newStanding ? page.newStanding.tone : "info"
            }
            Field { objectName: "openedCollateral"; visible: page.newMarket !== null; label: qsTr("Locked"); labelWidth: 120
                    value: page.newMarket ? page.client.collateral(page.newMarket, page.newVault.collateral_index, page.newVault.collateral) : "" }
            Field { objectName: "openedTerms"; visible: page.newVault !== null; label: qsTr("Terms"); labelWidth: 120
                    value: page.newVault ? qsTr("fee %1 · bond %2").arg(Z.bps(page.newVault.terms.operator_fee_bps)).arg(Z.bps(page.newVault.terms.bond_bps)) : "" }
            Field { objectName: "openedReserve"; visible: page.opened; label: qsTr("Reserve"); labelWidth: 120; mono: true
                    value: page.opened ? page.flow.wallet + " · " + Z.short(page.flow.reserve, 8) : "" }
            Details {
                objectName: "vaultTechnical"
                visible: page.refusal !== null
                LogosSelectableText {
                    objectName: "vaultTechnicalText"
                    Layout.fillWidth: true
                    text: page.refusal ? page.refusal.technical : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: TextEdit.Wrap
                }
            }
            ActionRow {
                visible: page.opened || (page.flow !== null && !page.flowBusy)
                ActionButton {
                    objectName: "seeVaultButton"
                    visible: page.opened
                    primary: true
                    text: qsTr("See my vault")
                    onClicked: { page.client.dismissVault(); page.vaultOpened() }
                }
                ActionButton {
                    objectName: "dismissVaultButton"
                    visible: page.flow !== null && !page.flowBusy && !page.opened
                    primary: page.shortOfFunds
                    text: page.shortOfFunds ? qsTr("Lock less") : qsTr("Back to the form")
                    onClicked: {
                        // What the form knew of the balance was not enough to stop this.
                        if (page.shortOfFunds) { page.confirming = false; page.client.refresh(); page.readFee() }
                        page.client.dismissVault()
                    }
                }
                ActionButton {
                    objectName: "addFundsButton"
                    visible: page.shortOfFunds
                    text: qsTr("Add LGO in the LEZ App")
                    onClicked: page.client.openLezWallet()
                }
            }
        }

        Card {
            id: actionCard
            objectName: "actionCard"
            visible: page.flow === null
            ActionRow {
                ActionButton {
                    objectName: "reviewButton"
                    visible: !page.confirming
                    primary: true
                    text: qsTr("Review")
                    reasonWidth: 560
                    reason: page.blocker
                    onClicked: page.confirming = true
                }
                ActionButton {
                    objectName: "sendButton"
                    visible: page.confirming
                    primary: true
                    text: qsTr("Open the vault")
                    reasonWidth: 560
                    reason: page.blocker
                    onClicked: page.client.openVault(page.order())
                }
                ActionButton {
                    objectName: "editButton"
                    visible: page.confirming
                    text: qsTr("Change something")
                    onClicked: page.confirming = false
                }
            }
        }
    }

    // Why the vault's transaction was not sent ({ kind, cause, text, technical }), when that is what stopped it.
    readonly property var refusal: flow !== null && flow.state === "failed" && flow.refusal ? flow.refusal : null
    readonly property bool shortOfFunds: refusal !== null && refusal.kind === "funds"

    // What the flow's state means, said once.
    readonly property var flowNotice: {
        const f = flow
        if (!f || f.state === "working" || f.state === "waiting") return { title: "", text: "", severity: LogosNotice.Info }
        const err = f.error || ""
        if (f.state === "ok")
            // The LEZ transaction's state first (the module says it: "Included in LEZ block 1234").
            return { severity: LogosNotice.Success, title: qsTr("Vault opened"),
                     text: f.note ? qsTr("%1. Activities shows what the vault owes and by when: look there often.").arg(f.note)
                                  : qsTr("Activities shows what the vault owes and by when: look there often.") }
        if (f.state === "needs_grant")
            return { severity: LogosNotice.Warning, title: qsTr("Nothing was signed or sent"),
                     text: qsTr("%1. Grant it in the Monero wallet app, then open the vault again.").arg(err) }
        if (f.state === "needs_wallet")
            return { severity: LogosNotice.Info, title: qsTr("Open the reserve wallet first"),
                     text: qsTr("%1. The Monero wallet app is where you create or restore it.").arg(err) }
        if (f.state === "cancelled")
            return { severity: LogosNotice.Info, title: qsTr("Cancelled: nothing was signed or sent"), text: qsTr("You can open the vault again.") }
        if (refusal !== null)
            return { severity: LogosNotice.Error, title: qsTr("Vault not opened: %1").arg(refusal.cause), text: refusal.text }
        if (f.unsure)
            return { severity: LogosNotice.Warning, title: qsTr("The vault may not be open"),
                     text: qsTr("%1. If the answer was lost, the bridge may have taken it: read it again (your vault then shows on the Dashboard) before trying twice.").arg(err.replace(/\.$/, "")) }
        // Said whole by the module: refused before it was sent, or in its block.
        if (f.step === "send") return { severity: LogosNotice.Error, title: qsTr("Not opened"), text: err }
        return { severity: LogosNotice.Error, title: qsTr("Not opened: nothing was sent"), text: qsTr("%1.").arg(err.replace(/\.$/, "")) }
    }
}
