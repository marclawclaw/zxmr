import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Curate: the markets this account curates. The curator's node watches the
// vaults, executes due changes and liquidates; this screen shows the market
// as the program holds it.
Page {
    id: page

    required property ZxmrClient client

    readonly property var mine: client.mine(client.markets, "curator")
    property int picked: 0
    readonly property var market: mine.length > 0 ? mine[Math.min(picked, mine.length - 1)] : null
    readonly property var vaults: market ? client.marketVaults(market.id) : []
    readonly property var backing: market ? Z.marketBacking(market, vaults) : null

    title: market ? qsTr("Market %1 · curator").arg(market.id) : qsTr("Curate")
    subtitle: market ? qsTr("Your node watches every vault, executes due changes and liquidates when a ratio breaks. Rule changes wait for your curator key.")
                     : qsTr("Markets this account curates.")

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 260
        visible: page.market === null
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge") : qsTr("This account curates no market")
        message: page.client.loading ? "" : qsTr("A curator opens a market with OpenMarket, staking first-loss collateral, and approves its operators.")
    }

    LogosTabBar {
        visible: page.mine.length > 1
        Repeater {
            model: page.mine
            delegate: LogosTabButton { required property var modelData; text: qsTr("Market %1").arg(modelData.id) }
        }
        onCurrentIndexChanged: page.picked = currentIndex
    }

    LogosCardGrid {
        Layout.fillWidth: true
        visible: page.market !== null
        LogosStatCard {
            label: qsTr("Supply")
            value: page.market ? Z.xmr(page.market.supply, 1) : ""
            caption: page.market ? qsTr("%1 across %2 vaults").arg(page.client.symbolOf(page.market.id)).arg(page.vaults.filter(v => Z.tag(v.status) === "Active").length) : ""
        }
        LogosStatCard {
            label: qsTr("Backing")
            value: page.backing === null ? qsTr("No price") : Z.ratioText(page.backing)
            caption: qsTr("Collateral plus your stake")
        }
        LogosStatCard {
            label: qsTr("First-loss stake")
            value: page.market ? page.client.collateral(page.market, page.market.stake_index, page.market.stake) : ""
            caption: page.market ? qsTr("At least %1 of supply").arg(Z.bps(page.market.params.min_stake_bps)) : ""
        }
        LogosStatCard {
            label: qsTr("Curator fee")
            value: page.market ? Z.bps(page.market.params.curator_fee_bps) : ""
            caption: qsTr("Of each deposit's value, from its bond")
        }
    }

    ListModel { id: rows }
    function rebuild() {
        rows.clear()
        if (!market) return
        for (const v of vaults) {
            const spec = market.collaterals[v.collateral_index].spec
            const ratio = Z.vaultRatio(v, market)
            const approval = market.approvals[Z.hex(v.operator)]
            const pend = client.redemptions.filter(r => Z.num(r.vault) === Z.num(v.id) && Z.tag(r.status) === "Pending").length
            const st = Z.tag(v.status)
            const below = ratio !== null && ratio * 10000 < Z.num(spec.liquidation_ratio_bps)
            rows.append({
                name: client.nameOf(v.operator) + qsTr(" · vault %1").arg(v.id),
                owes: Z.xmr(Z.vaultOwed(v), 1) + " / " + (approval ? Z.xmr(approval.cap, 0) : "—"),
                ratio: Z.ratioText(ratio),
                ratioTone: ratio === null ? "info" : below ? "bad" : ratio * 10000 < Z.num(spec.secure_ratio_bps) ? "wait" : "ok",
                duties: st !== "Active" ? st
                      : v.exit ? qsTr("Leaving, %1 of notice left").arg(Z.duration(Z.num(v.exit.deadline) - client.now))
                      : pend > 0 ? (pend === 1 ? qsTr("1 redemption pending") : qsTr("%1 redemptions pending").arg(pend))
                      : Z.num(v.open_challenges) > 0 ? qsTr("%1 spends challenged").arg(v.open_challenges) : qsTr("All on time"),
                plan: st !== "Active" ? qsTr("Nothing")
                    : below ? (v.flagged_at !== null && v.flagged_at !== undefined ? qsTr("Liquidate (flagged)") : qsTr("Flag, then liquidate"))
                    : v.exit ? qsTr("Liquidate at its exit deadline") : qsTr("Nothing")
            })
        }
    }
    onMarketChanged: rebuild()
    Connections {
        target: page.client
        function onVaultsChanged() { page.rebuild() }
        function onRedemptionsChanged() { page.rebuild() }
    }

    Card {
        visible: page.market !== null
        title: qsTr("Vaults")
        LogosTable {
            Layout.fillWidth: true
            Layout.preferredHeight: headerHeight + Math.max(1, rows.count) * rowHeight + 2
            model: rows
            emptyText: qsTr("No vault yet")
            columns: [
                LogosTableColumn { title: qsTr("Operator"); role: "name"; minWidth: 160; preferredWidth: 220; fillWidth: true },
                LogosTableColumn { title: qsTr("Owes / cap (XMR)"); role: "owes"; minWidth: 130 },
                LogosTableColumn {
                    title: qsTr("Ratio"); role: "ratio"; minWidth: 70
                    cellDelegate: LogosText {
                        text: rowItem ? rowItem.ratio : ""
                        verticalAlignment: Text.AlignVCenter
                        color: !rowItem ? Theme.palette.text : rowItem.ratioTone === "bad" ? Theme.palette.error
                             : rowItem.ratioTone === "wait" ? Theme.palette.warning : Theme.palette.success
                    }
                },
                LogosTableColumn { title: qsTr("Duties"); role: "duties"; minWidth: 150; preferredWidth: 240; priority: 1 },
                LogosTableColumn { title: qsTr("By the rules, your node will"); role: "plan"; minWidth: 170; preferredWidth: 230; priority: 2 }
            ]
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Whether each operator's node is online is not known to the program: it needs the node daemons.")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.market !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            id: changes
            Layout.alignment: Qt.AlignTop
            title: qsTr("Changes on the timelock")
            readonly property var items: page.market ? Object.keys(page.market.pending || {}).map(k => ({ id: k, p: page.market.pending[k] })) : []
            LogosText {
                visible: changes.items.length === 0
                text: qsTr("None proposed.")
                color: Theme.palette.textTertiary
            }
            Repeater {
                model: changes.items
                delegate: RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        LogosText { Layout.fillWidth: true; wrapMode: Text.Wrap; text: Z.changeText(modelData.p.change, page.client.names) }
                        LogosText {
                            Layout.fillWidth: true
                            text: qsTr("Change %1. Your node executes it when it is due.").arg(modelData.id)
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                    LogosText {
                        Layout.alignment: Qt.AlignTop
                        text: page.client.now >= Z.num(modelData.p.executable_at) ? qsTr("due now") : qsTr("executes %1").arg(Z.relative(modelData.p.executable_at, page.client.now))
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                }
            }
            LogosText {
                Layout.fillWidth: true
                text: qsTr("Approved operators: %1").arg(page.market ? Object.keys(page.market.approvals).map(k => page.client.nameOf(k) + " (" + Z.xmr(page.market.approvals[k].cap, 0) + " XMR)").join(", ") : "")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
        }

        Card {
            Layout.alignment: Qt.AlignTop
            title: qsTr("Needs your curator key")
            subtitle: qsTr("Signed on this device. Changes that raise risk wait out the %1 timelock. Not in this version.").arg(page.market ? Z.duration(page.market.params.timelock) : "")
            OwnerAction { title: qsTr("Approve an operator") }
            OwnerAction { title: qsTr("Caps and ratios"); value: page.market ? page.market.collaterals.map(c => Z.bps(c.spec.secure_ratio_bps) + " / " + Z.bps(c.spec.liquidation_ratio_bps)).join(", ") : "" }
            OwnerAction { title: qsTr("Collateral tokens and feeds"); value: page.market ? page.market.collaterals.map(c => Z.tokenLabel(c.spec.token, page.client.tokenMeta)).join(", ") : "" }
            OwnerAction { title: qsTr("Remove an operator"); value: page.market ? qsTr("%1 of notice").arg(Z.duration(page.market.params.removal_notice)) : "" }
        }
    }

    Gap {
        visible: page.market !== null
        message: qsTr("Relaying for your market (auto-relay, headers you pushed, what it cost) and curator fees earned over time are not on chain yet, and the curator's node that would report them does not exist yet.")
    }
}
