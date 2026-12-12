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
    id: view

    required property ZxmrClient client

    // 0 Dashboard, 1 Operators, 2 Parameters, 3 Balances.
    property int section: 0
    // Which of the account's markets, when there are several.
    property int picked: 0

    readonly property var mine: client.mine(client.markets, "curator")
    // The markets this account curates first, then the others: a market it
    // does not curate shows as the program holds it, with every action greyed
    // out and why.
    readonly property var choices: mine.concat(client.markets.filter(m => !Z.sameAccount(m.curator, client.account)))
    readonly property var market: choices.length > 0 ? choices[Math.min(picked, choices.length - 1)] : null
    readonly property alias dashboardPage: dashboardPage
    readonly property alias operatorsPage: operatorsPage
    readonly property alias parametersPage: parametersPage
    readonly property alias balancesPage: balancesPage

    StackLayout {
        anchors.fill: parent
        currentIndex: view.section

        CurateDashboardPage {
            id: dashboardPage
            objectName: "curateDashboardPage"
            client: view.client
            markets: view.choices
            market: view.market
            picked: view.picked
            onMarketChosen: i => view.picked = i
        }
        CurateOperatorsPage {
            id: operatorsPage
            objectName: "curateOperatorsPage"
            client: view.client
            markets: view.choices
            market: view.market
            picked: view.picked
            onMarketChosen: i => view.picked = i
        }
        CurateParametersPage {
            id: parametersPage
            objectName: "curateParametersPage"
            client: view.client
            markets: view.choices
            market: view.market
            picked: view.picked
            onMarketChosen: i => view.picked = i
        }
        CurateBalancesPage {
            id: balancesPage
            objectName: "curateBalancesPage"
            client: view.client
            markets: view.choices
            market: view.market
            picked: view.picked
            onMarketChosen: i => view.picked = i
        }
    }
}
