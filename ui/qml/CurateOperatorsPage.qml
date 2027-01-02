import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Curate · Operators: one list of the market's operators, grouped by where each stands (an operator
// registers a vault first, then the curator approves it), with the actions of each
// (OperatorsList). Approving waits out the market's timelock; after it, the curator presses
// Execute, whenever after that: nothing executes it by itself, and it does not expire. Removing an
// operator applies at once, and each action says so before it is sent. An account that has not
// registered a vault may be approved first: a quiet link under the list.
CuratePage {
    id: page

    readonly property alias list: operators

    title: qsTr("Operators")
    subtitle: market ? (canAct ? qsTr("%1: operators register a vault first, then you approve them. An approval waits out the %2 timelock; then press Execute.")
                                   .arg(marketName).arg(Z.duration(market.params.timelock))
                             : qsTr("%1: its operators and their vaults, as the market holds them.").arg(marketName))
                     : qsTr("The operators of the markets on this bridge.")

    // An account that has no vault yet: its address is typed. An approval is yes or no: it carries no cap.
    function approveAccount() {
        ask({
            title: qsTr("Approve an account that has no vault yet"),
            intro: qsTr("The account registers a vault itself, later, with its own reserve and collateral; the vault takes deposits once the approval is executed. The approval waits out the market's timelock (%1), and you press Execute after it.").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "operator", label: qsTr("Account"), placeholder: qsTr("The operator's address"),
                  hint: qsTr("About 44 letters and digits, as the LEZ wallet shows it.") }
            ],
            request: v => page.planRequest("approve", { operator: v.operator })
        })
    }

    OperatorsList {
        id: operators
        objectName: "operatorsList"
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        visible: page.market !== null
        onAct: spec => page.ask(spec)
    }

    // A second approval proposed for an operator is not in its row (which shows the first): listed here, so
    // every pending change can be executed or cancelled.
    CuratePendingCard {
        objectName: "extraApprovals"
        hideWhenEmpty: true
        extrasOnly: true
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        kinds: ["ApproveOperator"]
        title: qsTr("More approvals waiting on the timelock")
        subtitle: qsTr("A further approval proposed for an operator that has one waiting already. Executing one changes nothing for the rest; cancel those you no longer want.")
        onAct: spec => page.ask(spec)
    }

    // Quiet, under the list: the common path is a waiting operator's row.
    LogosLink {
        objectName: "approveAccount"
        visible: page.market !== null
        enabled: page.proposeReason === ""
        text: qsTr("Approve an account that has no vault yet…")
        onActivated: page.approveAccount()
    }
    Reason {
        objectName: "approveAccountReason"
        Layout.fillWidth: true
        // (the account's own reason is said at the top of the page)
        text: page.market !== null && page.curatorReason === "" ? page.proposeReason : ""
    }
}
