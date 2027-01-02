import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · zXMR Balances: balances, and each market's token as another wallet adds it.
Page {
    id: page

    required property ZxmrClient client

    title: qsTr("zXMR Balances")
    subtitle: qsTr("Each market's zXMR is its own LEZ token. To see it in another wallet, add it by its token id, under Technical details: names can be copied, ids can't.")

    property int picked: 0
    readonly property var markets: client.markets
    readonly property var market: markets.length > 0 ? markets[Math.min(picked, markets.length - 1)] : null
    readonly property var token: market ? client.tokenOfMarket(market.id) : null
    readonly property string unknown: qsTr("could not be read")
    // An id of the token's record as its address (zxmr_module made it: `definitionAddress` beside `definition`), whole or short.
    function addressOf(field) { return token && token[field + "Address"] ? token[field + "Address"] : null }
    function shortOf(field) { const a = addressOf(field); return a ? a.short : "" }
    function fullOf(field) { const a = addressOf(field); return a ? a.address : null }

    // What another wallet needs, as JSON. Unknown fields are null, never guessed.
    readonly property string detailsJson: market ? JSON.stringify({
        token_id: fullOf("definition"),
        token_program: fullOf("tokenProgram"),
        name: "zXMR market " + market.id,
        symbol: client.symbolOf(market.id),
        decimals: 12,
        supply: Z.xmrExact(token && token.supply !== null && token.supply !== undefined ? token.supply : market.supply).replace(/,/g, ""),
        bridge_program: client.config.programIdAddress ? client.config.programIdAddress.address : null,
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
            note: page.client.tokensError !== "" ? qsTr("Some balances could not be read: %1").arg(page.client.tokensError) : ""

            Repeater {
                model: page.markets
                delegate: LogosListRow {
                    objectName: "marketBalance" + index
                    required property var modelData
                    required property int index
                    readonly property var t: page.client.tokenOfMarket(modelData.id)
                    Layout.fillWidth: true
                    title: page.client.symbolOf(modelData.id)
                    subtitle: page.client.userPrivate
                        ? qsTr("Market %1 · the amount is public, held by your private account").arg(modelData.id)
                        : qsTr("Market %1 · %2").arg(modelData.id).arg(page.client.nameOf(modelData.curator, modelData.curatorAddress))
                    value: t && typeof t.balance === "string" ? Z.xmr(t.balance, 6) : "—"
                    selected: index === page.picked
                    onClicked: page.picked = index
                }
            }

            // What the wallet's private accounts hold in their own state, which only they see.
            LogosText {
                visible: page.client.privateHoldings.length > 0
                text: qsTr("Private")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                font.weight: Theme.typography.weightMedium
            }
            Repeater {
                model: page.client.privateHoldings
                delegate: LogosListRow {
                    objectName: "privateHolding" + index
                    required property var modelData
                    required property int index
                    Layout.fillWidth: true
                    title: page.client.symbolOf(modelData.market)
                    subtitle: qsTr("Private · %1").arg(page.client.nameOf(modelData.account, modelData.accountAddress))
                    value: Z.xmr(modelData.balance, 6)
                }
            }
        }

        Card {
            objectName: "tokenDetails"
            Layout.alignment: Qt.AlignTop
            title: page.market ? qsTr("%1 token details").arg(page.client.symbolOf(page.market.id)) : ""
            subtitle: page.market ? qsTr("Minted by the zXMR bridge for market %1, curated by %2").arg(page.market.id).arg(page.client.nameOf(page.market.curator, page.market.curatorAddress)) : ""
            note: page.market ? qsTr("Other markets can't use this id: a token called %1 with a different id is not this market's zXMR and cannot be redeemed here.").arg(page.client.symbolOf(page.market.id)) : ""

            Field { label: qsTr("Name on LEZ"); value: page.market ? "zXMR market " + page.market.id : "" }
            Field { label: qsTr("Symbol"); value: page.market ? page.client.symbolOf(page.market.id) : "" }
            Field { label: qsTr("Decimals"); value: qsTr("12, as XMR") }
            Field { label: qsTr("Supply"); value: page.market ? Z.xmr(page.token && page.token.supply !== null && page.token.supply !== undefined ? page.token.supply : page.market.supply, 12) + " " + page.client.symbolOf(page.market.id) : "" }

            // Ids, for whoever adds the token to another wallet or checks it.
            Details {
                objectName: "tokenIds"
                Field { label: qsTr("Token id"); mono: !!page.token; copyable: !!page.token
                        value: page.token ? page.shortOf("definition") : page.unknown
                        copyValue: page.fullOf("definition") || ""
                        valueColor: page.token ? Theme.palette.text : Theme.palette.textTertiary }
                Field { label: qsTr("Token program"); mono: !!page.token; copyable: !!page.token
                        value: page.token ? page.shortOf("tokenProgram") : page.unknown
                        copyValue: page.fullOf("tokenProgram") || ""
                        valueColor: page.token ? Theme.palette.text : Theme.palette.textTertiary }
                Field { objectName: "holdingField"; label: qsTr("Your holding account"); mono: !!(page.token && page.token.holding); copyable: !!(page.token && page.token.holding)
                        value: page.token && !page.token.holding ? qsTr("no account selected") : page.token ? (page.token.holdingExists ? page.shortOf("holding") : qsTr("%1 (created on your first zXMR)").arg(page.shortOf("holding"))) : page.unknown
                        copyValue: page.fullOf("holding") || ""
                        valueColor: page.token && page.token.holding ? Theme.palette.text : Theme.palette.textTertiary }
                Field { label: qsTr("Bridge program"); mono: true; copyable: true; value: page.client.config.programIdAddress ? page.client.config.programIdAddress.short : ""; copyValue: page.client.config.programIdAddress ? page.client.config.programIdAddress.address : "" }
            }

            // What another wallet needs, all at once: not the page's main action.
            LogosCopyButton { id: jsonCopy; visible: false; value: page.detailsJson }
            Details {
                objectName: "tokenMore"
                title: qsTr("More")
                ActionRow {
                    ActionButton {
                        objectName: "copyJson"
                        text: jsonCopy.recentlyCopied ? qsTr("Copied") : holdText
                        holdText: qsTr("Copy details as JSON")
                        onClicked: jsonCopy.copy()
                    }
                }
            }
        }
    }

}
