import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Balances: the vault's collateral (add, or withdraw what the secure
// ratio does not need), the fees it earned, and the XMR in its reserve, as the
// program has registered it and as the wallet reports it.
Page {
    id: page

    required property ZxmrClient client
    property var vaults: []
    property var vault: null
    property var market: null
    signal vaultPicked(int id)

    title: vault ? qsTr("Balances · vault %1").arg(vault.id) : qsTr("Balances")
    subtitle: qsTr("Collateral, fees and the reserve's XMR.")

    readonly property int index: vault ? Z.num(vault.collateral_index) : 0
    readonly property var meta: market && vault ? client.tokenOf(market.collaterals[index].spec.token) : null
    readonly property int decimals: meta && meta.decimals !== undefined ? meta.decimals : 0
    readonly property string symbol: meta && meta.symbol ? meta.symbol : qsTr("units")
    readonly property var held: market && vault ? client.collaterals[Z.num(market.id) + "/" + index] : undefined
    readonly property string addRaw: Z.parseUnits(addField.text, decimals) || ""
    readonly property string takeRaw: Z.parseUnits(takeField.text, decimals) || ""
    readonly property var required: vault && market ? Z.vaultRequired(vault, market) : null
    readonly property bool active: vault !== null && Z.tag(vault.status) === "Active"
    property string error: ""
    property bool busy: false

    // What zxmr_module says may be added and withdrawn (operate_view), null until read. LGO collateral shares its
    // balance with the fee, so the module is given both.
    OperateQuery {
        id: operate
        client: page.client
        followsClock: true
        request: page.vault ? { method: "operate_view", args: [Object.assign({ account: page.client.operatorAccount }, page.funds)] } : null
    }
    property string fee: ""
    readonly property var funds: market && vault && held && fee !== "" && Z.isNative(market.collaterals[index].spec.token)
                                 ? { held: String(held.balance), fee: fee } : {}
    readonly property var says: vault && operate.result && operate.result.vaults ? operate.result.vaults[vault.id] || null : null
    readonly property var add: says ? says.add : null
    readonly property var withdraw: says ? says.withdraw : null

    // The wallet the reserve belongs to: the one of the wallet app whose primary address it is.
    readonly property string reserveAddress: vault && market ? Z.addressString(vault.reserve_address, market.source.network) : ""
    readonly property var wallet: client.walletOfReserve(reserveAddress)
    readonly property string reserveWallet: wallet ? wallet.name : ""
    readonly property var balance: client.reserveBalance

    function units(raw) { return market && vault ? client.collateral(market, index, raw) : "" }
    function send(what, ix) {
        busy = true
        error = ""
        client.submit(what, ix, [], function (err) {
            busy = false
            if (err) error = err
            else { addField.text = ""; takeField.text = "" }
        })
    }
    function refreshWallet() {
        client.listReserveWallets()
        client.readAutomation()
        if (reserveWallet !== "") client.readReserveBalance(reserveWallet)
    }
    onVisibleChanged: if (visible) { refreshWallet(); client.feeOf("add_collateral", fee => page.fee = fee) }
    onReserveWalletChanged: if (visible && reserveWallet !== "") client.readReserveBalance(reserveWallet)
    // The person opens the wallet in its own app: seen here soon after.
    Timer {
        interval: 3000
        repeat: true
        running: page.visible && page.vault !== null && page.client.backendReady && !page.client.fixtureMode && !(page.wallet && page.wallet.open)
        onTriggered: page.client.listReserveWallets()
    }

    VaultPicker { objectName: "balancesPicker"; vaults: page.vaults; current: page.vault; onPicked: id => page.vaultPicked(id) }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 220
        visible: page.vault === null
        title: qsTr("This account operates no vault")
        message: qsTr("Its balances show here once it opens one.")
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.vault !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            objectName: "collateralCard"
            Layout.alignment: Qt.AlignTop
            title: qsTr("Collateral")
            subtitle: qsTr("Held in the market's escrow for this vault.")
            Field { label: qsTr("In the vault"); labelWidth: 160; objectName: "collateralNow"; value: page.vault ? page.units(page.vault.collateral) : "" }
            Field { label: qsTr("The secure ratio needs"); labelWidth: 160; objectName: "collateralNeeded"
                    value: page.required === null ? qsTr("not known: no price") : page.units(page.required) }
            Field { label: qsTr("You may withdraw"); labelWidth: 160; objectName: "collateralFree"
                    value: !page.active ? page.units("0") : page.withdraw === null ? qsTr("not read yet")
                         : page.withdraw.most === null ? qsTr("not known: no fresh price") : page.units(page.withdraw.most) }
            Field { label: qsTr("In your account"); labelWidth: 160; value: page.held ? page.units(page.held.balance) : qsTr("not read") }

            LogosText { text: qsTr("Add (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
            LogosTextField { id: addField; objectName: "addField"; Layout.fillWidth: true; placeholderText: "10" }
            ConfirmButton {
                objectName: "addCollateral"
                client: page.client
                role: "operator"
                spend: [{ spend: "add_collateral" }]
                text: qsTr("Add collateral")
                confirmText: qsTr("Add")
                primary: true
                busy: page.busy
                detail: qsTr("Locks %1 more from your account in the market's escrow.").arg(page.units(page.addRaw))
                reason: !page.active ? qsTr("The vault is not active.")
                      : page.addRaw === "" ? qsTr("Give an amount in %1.").arg(page.symbol)
                      : page.add ? (Z.num(page.addRaw) > Z.num(page.add.most) ? page.add.over : "")
                      : page.held && Z.num(page.addRaw) > Z.num(page.held.balance) ? qsTr("Your account holds %1.").arg(page.units(page.held.balance)) : ""
                onConfirmed: page.send("add_collateral", { op: "add_collateral", vault: Z.num(page.vault.id), amount: page.addRaw })
            }

            LogosText { text: qsTr("Withdraw (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
            LogosTextField { id: takeField; objectName: "takeField"; Layout.fillWidth: true; placeholderText: "10" }
            ConfirmButton {
                objectName: "withdrawCollateral"
                client: page.client
                role: "operator"
                spend: [{ spend: "withdraw_collateral" }]
                text: qsTr("Withdraw collateral")
                confirmText: qsTr("Withdraw")
                busy: page.busy
                detail: qsTr("Pays %1 of the vault's collateral to your account.").arg(page.units(page.takeRaw))
                reason: !page.active ? qsTr("The vault is not active.")
                      : page.withdraw === null ? qsTr("Not read yet.")
                      : page.withdraw.reason !== "" ? page.withdraw.reason
                      : page.takeRaw === "" ? qsTr("Give an amount in %1.").arg(page.symbol)
                      : Z.num(page.takeRaw) > Z.num(page.withdraw.most) ? page.withdraw.over : ""
                onConfirmed: page.send("withdraw_collateral", { op: "withdraw_collateral", vault: Z.num(page.vault.id), amount: page.takeRaw })
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            spacing: Theme.spacing.large

            Card {
                objectName: "vaultFeesCard"
                title: qsTr("Fees")
                Field { objectName: "feesEarned"; label: qsTr("Earned so far"); labelWidth: 160
                        value: page.vault ? page.units(String(Z.feesEarned(page.vault, page.client.deposits))) : "" }
                LogosText {
                    objectName: "withdrawFeesReason"
                    Layout.fillWidth: true
                    text: qsTr("Each deposit's fee is paid to your account when its zXMR is minted, so there is nothing to withdraw.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "reserveBalanceCard"
                title: qsTr("Reserve")
                Field { label: qsTr("Address"); labelWidth: 160; mono: true; copyable: true; value: Z.short(page.reserveAddress, 8); copyValue: page.reserveAddress }
                Field { objectName: "reserveRegistered"; label: qsTr("Counted by the bridge"); labelWidth: 160
                        value: page.vault ? qsTr("%1 in %2 outputs").arg(Z.xmrAmount(page.vault.held, 4)).arg(page.vault.live_outputs.length) : "" }
                Field {
                    objectName: "reserveReported"
                    label: qsTr("Reported by the wallet"); labelWidth: 160
                    value: page.balance && page.balance.state === "ok" && page.balance.wallet === page.reserveWallet
                           ? qsTr("%1 XMR (%2 spendable) in %3").arg(page.balance.balanceXmr).arg(page.balance.unlockedXmr).arg(page.balance.wallet)
                           : page.reserveWallet === "" ? qsTr("not known: the wallet app's wallet for this reserve is not found")
                           : page.balance && page.balance.wallet === page.reserveWallet && page.balance.error ? qsTr("not read: %1").arg(page.balance.error)
                           : qsTr("not read yet")
                }
                ActionButton {
                    objectName: "readReserveBalance"
                    text: qsTr("Read it from the Monero wallet")
                    reasonWidth: 480
                    reason: !page.client.backendReady ? qsTr("The app cannot reach the Monero wallet app right now.")
                          : page.reserveWallet === "" ? qsTr("None of the Monero wallet app's wallets has this reserve as its primary address.")
                          : !page.wallet.open ? qsTr("Open %1 in the Monero wallet app first.").arg(page.reserveWallet) : ""
                    onClicked: page.client.readReserveBalance(page.reserveWallet)
                }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("The wallet app reports only while the wallet is unlocked there. The bridge counts only the outputs your node has registered with a key image.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
            }
        }
    }

    LogosText {
        objectName: "balanceError"
        Layout.fillWidth: true
        visible: page.error !== ""
        text: page.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
}
