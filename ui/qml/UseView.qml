import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Use: for anyone holding or minting zXMR.
Item {
    id: view

    required property ZxmrClient client
    signal settingsRequested()

    property int openMarket: -1
    property int openDeposit: -1

    function show(screen, id) {
        if (screen === "markets" || screen === "market") {
            sections.currentIndex = 0
            openMarket = screen === "market" ? id : -1
        } else if (screen === "tokens") {
            sections.currentIndex = 1
        } else if (screen === "deposits" || screen === "deposit") {
            sections.currentIndex = 2
            if (screen === "deposit") openDeposit = id
        } else if (screen === "redeem") {
            sections.currentIndex = 3
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        LogosTabBar {
            id: sections
            objectName: "useTabs"
            Layout.preferredWidth: Math.min(4 * 112, view.width - 2 * Theme.pageMargin(view.width))
            Layout.leftMargin: Theme.pageMargin(view.width)
            Layout.topMargin: Theme.spacing.small
            LogosTabButton { text: qsTr("Markets") }
            LogosTabButton { text: qsTr("My zXMR") }
            LogosTabButton { text: qsTr("My deposits") }
            LogosTabButton { text: qsTr("Redeem") }
        }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: sections.currentIndex === 0 && view.openMarket >= 0 ? 4 : sections.currentIndex

            MarketsPage {
                client: view.client
                onMarketOpened: id => view.openMarket = id
            }
            TokensPage { client: view.client }
            DepositPage {
                client: view.client
                depositId: view.openDeposit
                onDepositOpened: id => view.openDeposit = id
                onMarketsRequested: view.show("markets", -1)
            }
            RedeemPage { client: view.client }
            MarketPage {
                client: view.client
                marketId: view.openMarket
                onBackRequested: view.openMarket = -1
                onDepositRequested: id => {
                    view.openMarket = -1
                    view.show("deposit", id)
                }
            }
        }
    }
}
