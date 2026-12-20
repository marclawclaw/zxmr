import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Curate: for the account that curates a market. Its pages (Dashboard,
// Operators, Parameters, Balances) are chosen in the sidebar; `section` is the one shown. The
// curator's node watches the vaults, executes due changes and liquidates; what
// the curator's account signs (a change of the rules, an operator's cap or
// removal) is offered here, for that account only, with a confirmation that
// shows what is sent.
Item {
    id: root

    required property ZxmrClient client

    // Making a price feed is on Relay → Oracle: the app takes the person there.
    signal oracleRequested()
    // Opening a market is on the Dashboard: the app shows it (`section` is the app's to set).
    signal dashboardRequested()

    // 0 Dashboard, 1 Operators, 2 Parameters, 3 Balances.
    property int section: 0
    // Which of the account's markets, when there are several.
    property int picked: 0

    // An account that curates nothing is offered to open a market; it looks at
    // another's only when it asks to (`browse`).
    property bool browse: false
    readonly property var mine: client.mine(client.markets, "curator")
    readonly property bool curatesNone: mine.length === 0 && !browse
    // The markets this account curates first, then the others: a market it
    // does not curate shows as the program holds it, with every action greyed
    // out and why.
    readonly property var choices: curatesNone ? [] : mine.concat(client.markets.filter(m => !Z.sameAccount(m.curator, client.curatorAccount)))
    readonly property var market: choices.length > 0 ? choices[Math.min(picked, choices.length - 1)] : null
    // What the module says of the market (curate_view), for every page: null until its answer
    // is in, and while it is another market's. Declared after the pages, so it goes last.
    readonly property var marketView: market && viewQuery.result && Z.num(viewQuery.result.market) === Z.num(market.id) ? viewQuery.result : null
    readonly property alias dashboardPage: dashboardPage
    readonly property alias operatorsPage: operatorsPage
    readonly property alias parametersPage: parametersPage
    readonly property alias balancesPage: balancesPage

    AccountSelect {
        id: roleBar
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: implicitHeight
        objectName: "roleAccountBar"
        client: root.client
        role: "curator"
        purpose: qsTr("It opens markets, locks their stake and approves their operators.")
    }

    // When the node's access to the reserve wallet ends, on every page, named as the operator's.
    ExpiryBanner {
        id: expiry
        objectName: "curateExpiry"
        anchors.top: roleBar.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        client: root.client
        named: true
    }

    StackLayout {
        anchors.top: expiry.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        currentIndex: root.section

        CurateDashboardPage {
            id: dashboardPage
            objectName: "curateDashboardPage"
            client: root.client
            markets: root.choices
            market: root.market
            view: root.marketView
            picked: root.picked
            curatesNone: root.curatesNone
            onMarketChosen: i => root.picked = i
            onBrowseRequested: root.browse = true
            onOpenMarketRequested: { root.dashboardRequested(); dashboardPage.openMarket() }
            onOracleRequested: root.oracleRequested()
        }
        CurateOperatorsPage {
            id: operatorsPage
            objectName: "curateOperatorsPage"
            client: root.client
            markets: root.choices
            market: root.market
            view: root.marketView
            picked: root.picked
            curatesNone: root.curatesNone
            onMarketChosen: i => root.picked = i
            onBrowseRequested: root.browse = true
            onOpenMarketRequested: { root.dashboardRequested(); dashboardPage.openMarket() }
        }
        CurateParametersPage {
            id: parametersPage
            objectName: "curateParametersPage"
            client: root.client
            markets: root.choices
            market: root.market
            view: root.marketView
            picked: root.picked
            curatesNone: root.curatesNone
            onMarketChosen: i => root.picked = i
            onBrowseRequested: root.browse = true
            onOpenMarketRequested: { root.dashboardRequested(); dashboardPage.openMarket() }
        }
        CurateBalancesPage {
            id: balancesPage
            objectName: "curateBalancesPage"
            client: root.client
            markets: root.choices
            market: root.market
            view: root.marketView
            picked: root.picked
            curatesNone: root.curatesNone
            onMarketChosen: i => root.picked = i
            onBrowseRequested: root.browse = true
            onOpenMarketRequested: { root.dashboardRequested(); dashboardPage.openMarket() }
        }
    }

    CurateQuery {
        id: viewQuery
        client: root.client
        request: root.market ? { method: "curate_view", args: [root.market.id] } : null
    }
}
