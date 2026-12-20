import QtQuick
import QtQuick.Layouts

import "Zxmr.js" as Z

// Operate: for an operator. Four pages, chosen in the sidebar (`picked`):
// Dashboard (its vaults, and Open a vault), Activities (what is due, and what
// happened), Parameters (the vault's settings, and leaving) and Balances
// (collateral, fees, the reserve's XMR). Pages after the first show one vault,
// `vault`, chosen in a picker when the account has several.
//
// Nothing here imports another role's view: the role is its own app's to lift
// out (README, "Roles"); it shares only components (Card, Field, Tone, Page,
// ConfirmButton, VaultPicker), ZxmrClient and Zxmr.js.
Item {
    id: view

    required property ZxmrClient client
    property int picked: 0
    // Open a vault, a screen of the Dashboard.
    property bool opening: false

    readonly property var mine: client.mine(client.vaults, "operator")
    property int vaultId: -1
    readonly property var vault: {
        for (const v of mine) if (Z.num(v.id) === vaultId) return v
        return mine.length > 0 ? mine[0] : null
    }
    readonly property var market: vault ? client.market(vault.market) : null

    AccountSelect {
        id: roleBar
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: implicitHeight
        objectName: "roleAccountBar"
        client: view.client
        role: "operator"
        purpose: qsTr("It opens vaults, locks their collateral and does their duties.")
    }

    // When the node's access to the reserve wallet ends, on every page.
    ExpiryBanner {
        id: expiry
        objectName: "operateExpiry"
        anchors.top: roleBar.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        client: view.client
    }

    StackLayout {
        anchors.top: expiry.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        currentIndex: Math.max(0, Math.min(view.picked, 3))

        DashboardPage {
            client: view.client
            mine: view.mine
            opening: view.opening
            onOpeningRequested: on => view.opening = on
            onVaultOpened: { view.opening = false; view.vaultId = -1 }
        }
        ActivitiesPage { client: view.client; vaults: view.mine; vault: view.vault; market: view.market; onVaultPicked: id => view.vaultId = id }
        ParametersPage { client: view.client; vaults: view.mine; vault: view.vault; market: view.market; onVaultPicked: id => view.vaultId = id }
        BalancesPage { client: view.client; vaults: view.mine; vault: view.vault; market: view.market; onVaultPicked: id => view.vaultId = id }
    }
}
