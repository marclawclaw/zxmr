import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Use: for anyone holding or minting zXMR. Its pages (Markets, Mint, zXMR
// Balances, Burn & Redeem: the order of the flow) are chosen in the sidebar;
// `section` is the one shown.
Item {
    id: view

    required property ZxmrClient client

    // 0 Markets, 1 Mint, 2 zXMR Balances, 3 Burn & Redeem.
    property int section: 0
    property int openMarket: -1
    property int openDeposit: -1

    // A page by name; `id` opens a market or a deposit, -1 their list.
    function show(screen, id) {
        if (screen === "markets" || screen === "market") {
            section = 0
            openMarket = screen === "market" ? id : -1
        } else if (screen === "tokens") {
            section = 2
        } else if (screen === "deposits" || screen === "deposit") {
            section = 1
            openDeposit = screen === "deposit" ? id : -1
        } else if (screen === "redeem") {
            section = 3
        }
    }

    AccountSelect {
        id: roleBar
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: implicitHeight
        objectName: "roleAccountBar"
        client: view.client
        role: "user"
        purpose: qsTr("It pays for your deposits and redemptions, and holds your zXMR.")
    }

    StackLayout {
        anchors.top: roleBar.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        currentIndex: view.section === 0 && view.openMarket >= 0 ? 4 : view.section

        MarketsPage {
            client: view.client
            onMarketOpened: id => view.openMarket = id
        }
        DepositPage {
            client: view.client
            depositId: view.openDeposit
            onDepositOpened: id => view.openDeposit = id
            onMarketsRequested: view.show("markets", -1)
        }
        TokensPage { client: view.client }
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
