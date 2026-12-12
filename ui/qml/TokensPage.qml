import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · My zXMR: balances, and each market's token as another wallet adds it.
Page {
    id: page

    required property ZxmrClient client

    title: qsTr("My zXMR")
    subtitle: qsTr("Each market's zXMR is its own LEZ token. To see it in another wallet, add it by its token id: names can be copied, ids can't.")

    property int picked: 0
    readonly property var markets: client.markets
    readonly property var market: markets.length > 0 ? markets[Math.min(picked, markets.length - 1)] : null
    readonly property var token: market ? (client.extras.zxmrTokens || {})[String(market.id)] || null : null
    readonly property string unknown: qsTr("not available from zxmr_module yet")

    // What another wallet needs, as JSON. Unknown fields are null, never guessed.
    readonly property string detailsJson: market ? JSON.stringify({
        token_id: token && token.definition ? token.definition : null,
        token_program: token && token.tokenProgram ? token.tokenProgram : null,
        name: "zXMR market " + market.id,
        symbol: client.symbolOf(market.id),
        decimals: 12,
        supply: Z.xmrExact(typeof market.supply === "string" ? market.supply : Z.num(market.supply)).replace(/,/g, ""),
        bridge_program: client.config.programId || null,
        market: Z.num(market.id),
        monero_network: market.source.network
    }, null, 2) : ""

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.markets.length === 0
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge") : qsTr("No markets, so no zXMR yet")
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.markets.length > 0
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            objectName: "balances"
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: page.width >= 1000 ? 420 : -1
            Layout.maximumWidth: page.width >= 1000 ? 420 : -1
            title: qsTr("Balances")
            note: page.client.extras.zxmrTokens ? "" : qsTr("Balances need your holding of each token, which no zxmr_module call reads yet.")

            Repeater {
                model: page.markets
                delegate: LogosListRow {
                    required property var modelData
                    required property int index
                    readonly property var t: (page.client.extras.zxmrTokens || {})[String(modelData.id)]
                    Layout.fillWidth: true
                    title: page.client.symbolOf(modelData.id)
                    subtitle: qsTr("Market %1 · %2").arg(modelData.id).arg(page.client.nameOf(modelData.curator))
                    value: t && t.balance !== undefined ? Z.xmr(t.balance, 6) : "—"
                    selected: index === page.picked
                    onClicked: page.picked = index
                }
            }
        }

        Card {
            objectName: "tokenDetails"
            Layout.alignment: Qt.AlignTop
            title: page.market ? qsTr("%1 token details").arg(page.client.symbolOf(page.market.id)) : ""
            subtitle: page.market ? qsTr("Minted by the zXMR bridge for market %1, curated by %2").arg(page.market.id).arg(page.client.nameOf(page.market.curator)) : ""
            note: page.market ? qsTr("Other markets can't use this id: a token called %1 with a different id is not this market's zXMR and cannot be redeemed here.").arg(page.client.symbolOf(page.market.id)) : ""

            Field { label: qsTr("Token id"); mono: !!page.token; copyable: !!page.token
                    value: page.token ? page.token.definition : page.unknown
                    valueColor: page.token ? Theme.palette.text : Theme.palette.textTertiary }
            Field { label: qsTr("Token program"); mono: !!page.token; copyable: !!page.token
                    value: page.token ? page.token.tokenProgram : page.unknown
                    valueColor: page.token ? Theme.palette.text : Theme.palette.textTertiary }
            Field { label: qsTr("Name on LEZ"); value: page.market ? "zXMR market " + page.market.id : "" }
            Field { label: qsTr("Symbol"); value: page.market ? page.client.symbolOf(page.market.id) : "" }
            Field { label: qsTr("Decimals"); value: qsTr("12, as XMR") }
            Field { label: qsTr("Supply"); value: page.market ? Z.xmr(page.market.supply, 12) : "" }
            Field { label: qsTr("Your holding account"); mono: !!(page.token && page.token.holding); copyable: !!(page.token && page.token.holding)
                    value: page.token ? (page.token.holding || qsTr("None yet")) : page.unknown
                    valueColor: page.token ? Theme.palette.text : Theme.palette.textTertiary }
            Field { label: qsTr("Bridge program"); mono: true; copyable: true; value: page.client.config.programId || "" }

            LogosCopyButton { id: jsonCopy; visible: false; value: page.detailsJson }
            RowLayout {
                spacing: Theme.spacing.medium
                LogosButton {
                    objectName: "copyJson"
                    text: jsonCopy.recentlyCopied ? qsTr("Copied") : qsTr("Copy all as JSON")
                    variant: LogosButton.Variant.Primary
                    onClicked: jsonCopy.copy()
                }
            }
        }
    }

    Gap {
        visible: page.markets.length > 0 && !page.client.extras.zxmrTokens
        message: qsTr("zxmr_module does not yet say a market's token id, the token program, your holding or its balance. The bridge derives them on LEZ; a call that returns them would fill these in.")
    }
}
