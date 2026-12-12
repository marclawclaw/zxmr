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
    readonly property var limit: vault && market ? Z.maxWithdraw(vault, market) : 0
    readonly property var required: vault && market ? Z.vaultRequired(vault, market) : null
    readonly property bool active: vault !== null && Z.tag(vault.status) === "Active"
    property string error: ""
    property bool busy: false

    // The wallet the reserve belongs to: the one of the wallet app whose primary address it is.
    readonly property string reserveAddress: vault && market ? Z.addressString(vault.reserve_address, market.source.network) : ""
    readonly property string reserveWallet: {
        const list = client.reserves && client.reserves.wallets ? client.reserves.wallets : []
        for (const w of list) if (w.address === reserveAddress) return w.name
        return ""
    }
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
    onVisibleChanged: if (visible) refreshWallet()
    onReserveWalletChanged: if (visible && reserveWallet !== "") client.readReserveBalance(reserveWallet)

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
                    value: page.limit === null ? qsTr("not known: no price") : page.units(String(Math.floor(page.limit))) }
            Field { label: qsTr("In your account"); labelWidth: 160; value: page.held ? page.units(page.held.balance) : qsTr("not read") }

            LogosText { text: qsTr("Add (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
            LogosTextField { id: addField; objectName: "addField"; Layout.fillWidth: true; placeholderText: "10" }
            ConfirmButton {
                objectName: "addCollateral"
                text: qsTr("Add collateral")
                confirmText: qsTr("Add")
                primary: true
                busy: page.busy
                detail: qsTr("Locks %1 more from your account in the market's escrow.").arg(page.units(page.addRaw))
                reason: !page.active ? qsTr("The vault is not active.")
                      : page.addRaw === "" ? qsTr("Give an amount in %1.").arg(page.symbol)
                      : page.held && Z.num(page.addRaw) > Z.num(page.held.balance) ? qsTr("Your account holds %1.").arg(page.units(page.held.balance)) : ""
                onConfirmed: page.send("add_collateral", { op: "add_collateral", vault: Z.num(page.vault.id), amount: page.addRaw })
            }

            LogosText { text: qsTr("Withdraw (%1)").arg(page.symbol); color: Theme.palette.textSecondary }
            LogosTextField { id: takeField; objectName: "takeField"; Layout.fillWidth: true; placeholderText: "10" }
            ConfirmButton {
                objectName: "withdrawCollateral"
                text: qsTr("Withdraw collateral")
                confirmText: qsTr("Withdraw")
                busy: page.busy
                detail: qsTr("Pays %1 of the vault's collateral to your account.").arg(page.units(page.takeRaw))
                reason: !page.active ? qsTr("The vault is not active.")
                      : vault && Z.num(vault.open_challenges) > 0 ? qsTr("A reported spend is open: justify it first.")
                      : page.takeRaw === "" ? qsTr("Give an amount in %1.").arg(page.symbol)
                      : page.limit === null ? qsTr("The vault owes XMR and its collateral has no price: the program cannot judge the ratio.")
                      : Z.num(page.takeRaw) > Z.num(vault.collateral) ? qsTr("The vault holds %1.").arg(page.units(vault.collateral))
                      : Z.num(page.takeRaw) > page.limit ? qsTr("The secure ratio (%1) needs %2 for what the vault may owe: at most %3 can leave.")
                            .arg(market ? Z.bps(market.collaterals[page.index].spec.secure_ratio_bps) : "").arg(page.units(page.required)).arg(page.units(String(Math.floor(page.limit)))) : ""
                onConfirmed: page.send("withdraw_collateral", { op: "withdraw_collateral", vault: Z.num(page.vault.id), amount: page.takeRaw })
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            spacing: Theme.spacing.large

            Card {
                objectName: "feesCard"
                title: qsTr("Fees")
                Field { objectName: "feesEarned"; label: qsTr("Earned so far"); labelWidth: 160
                        value: page.vault ? page.units(String(Z.feesEarned(page.vault, page.client.deposits))) : "" }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("The sum of the fees of the deposits this vault minted.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
                LogosButton {
                    objectName: "withdrawFees"
                    Layout.fillWidth: true
                    text: qsTr("Withdraw fees")
                    enabled: false
                }
                LogosText {
                    objectName: "withdrawFeesReason"
                    Layout.fillWidth: true
                    text: qsTr("There is nothing to withdraw: the program pays each deposit's fee to your LEZ account when its zXMR is minted.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
            }

            Card {
                objectName: "reserveBalanceCard"
                title: qsTr("Reserve")
                Field { label: qsTr("Address"); labelWidth: 160; mono: true; copyable: true; value: page.reserveAddress }
                Field { objectName: "reserveRegistered"; label: qsTr("Registered in zXMR"); labelWidth: 160
                        value: page.vault ? qsTr("%1 XMR in %2 outputs").arg(Z.xmr(page.vault.held, 4)).arg(page.vault.live_outputs.length) : "" }
                Field {
                    objectName: "reserveReported"
                    label: qsTr("Reported by the wallet"); labelWidth: 160
                    value: page.balance && page.balance.state === "ok" && page.balance.wallet === page.reserveWallet
                           ? qsTr("%1 XMR (%2 spendable) in %3").arg(page.balance.balanceXmr).arg(page.balance.unlockedXmr).arg(page.balance.wallet)
                           : page.reserveWallet === "" ? qsTr("not known: the wallet app's wallet for this reserve is not found")
                           : page.balance && page.balance.wallet === page.reserveWallet && page.balance.error ? qsTr("not read: %1").arg(page.balance.error)
                           : qsTr("not read yet")
                }
                LogosButton {
                    objectName: "readReserveBalance"
                    Layout.fillWidth: true
                    text: qsTr("Read it from the Monero wallet")
                    enabled: page.client.backendReady && page.reserveWallet !== ""
                    onClicked: page.client.readReserveBalance(page.reserveWallet)
                }
                LogosText {
                    objectName: "readBalanceReason"
                    Layout.fillWidth: true
                    visible: !page.client.backendReady || page.reserveWallet === ""
                    text: !page.client.backendReady ? qsTr("zXMR's backend module is not running.")
                          : qsTr("None of the Monero wallet app's wallets has this reserve as its primary address.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("The wallet reports only while it is open in the Monero wallet app; the program counts only outputs registered with a key image.")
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
