import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Curate · Balances: the first-loss stake (add to it at once, take it out on
// the timelock) and the fees the market has paid the curator.
CuratePage {
    id: page

    readonly property var fees: view ? view.fees : []
    readonly property var stakeHealth: view ? view.health.stake : null
    // What the account holds of the stake's token, in raw units; "" until it is read.
    readonly property string held: {
        const c = market ? client.curatorCollaterals[market.id + "/" + market.stake_index] : undefined
        return c && c.balance !== undefined && c.balance !== null ? String(c.balance) : ""
    }
    // The fee of adding stake, which comes out of the same LGO when that is the stake's token.
    property string addFee: ""

    title: qsTr("Balances")
    subtitle: market ? qsTr("%1: what you have locked in the market, and what it has paid you.").arg(marketName) : qsTr("Markets this account curates.")

    function addStake() {
        client.feeOf("add_stake", fee => page.addFee = fee)
        ask({
            title: qsTr("Add to the first-loss stake"),
            intro: qsTr("Locks the amount from your account in the market's escrow, at once. It counts towards the stake minimum straight away."),
            fields: [{ key: "amount", label: qsTr("Amount"), hint: unitsHint(market.stake_index), suffix: client.collateralName(market, market.stake_index) }],
            request: v => {
                const q = page.planRequest("add_stake", page.held === "" ? { amount: v.amount } : { amount: v.amount, held: page.held })
                if (page.addFee !== "") q.env = { fee: page.addFee }
                return q
            }
        })
    }

    function unstake() {
        ask({
            title: qsTr("Withdraw first-loss stake"),
            intro: qsTr("Stake leaves only through the timelock (%1), and never below the minimum while the market has supply.").arg(Z.duration(market.params.timelock)),
            fields: [{ key: "amount", label: qsTr("Amount"), hint: unitsHint(market.stake_index), suffix: client.collateralName(market, market.stake_index) }],
            request: v => page.planRequest("unstake", { amount: v.amount })
        })
    }

    // ── What is waiting, first ──────────────────────────────────────────
    CuratePendingCard {
        objectName: "stakeChanges"
        hideWhenEmpty: true
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        kinds: ["Unstake"]
        title: qsTr("Withdrawals waiting on the timelock")
        subtitle: qsTr("A withdrawal is proposed now and can be executed once its timelock has passed; the minimum is checked again then.")
        onAct: spec => page.ask(spec)
    }

    // ── Stake ───────────────────────────────────────────────────────────
    Card {
        objectName: "stakeCard"
        visible: page.market !== null
        title: qsTr("First-loss stake")
        subtitle: qsTr("What you lock in the market: it pays holders first when a liquidation falls short. Adding applies at once; taking stake out waits out the timelock.")

        EditRow {
            objectName: "stakeRow"
            label: qsTr("Stake")
            value: page.market ? page.client.collateral(page.market, page.market.stake_index, page.market.stake) : ""
            help: page.market ? qsTr("Minimum %1 of supply (set under Parameters).").arg(Z.bps(page.market.params.min_stake_bps)) : ""
            showEdit: true
            actionText: qsTr("Add stake")
            editReason: page.held === "0" ? qsTr("You hold no %1 here. Fund this account first.").arg(page.client.collateralName(page.market, page.market.stake_index)) : ""
            sharedReason: page.curatorReason
            showAlso: true
            alsoText: qsTr("Withdraw")
            alsoReason: page.market && Z.num(page.market.stake) === 0 ? qsTr("There is no stake to withdraw.") : page.curatorReason === "" ? page.proposeReason : ""
            onEdit: page.addStake()
            onAlso: page.unstake()
        }
        EditRow {
            objectName: "stakeCover"
            visible: page.market !== null
            label: qsTr("Covers the minimum")
            readonly property var s: page.stakeHealth
            value: !s ? "" : s.state === "none" ? qsTr("Nothing to cover yet: no supply, so all of it may be withdrawn once the timelock has passed")
                 : s.state === "noprice" ? qsTr("No price for the stake's token: the minimum cannot be checked, so a withdrawal waits for one")
                 : s.state === "ok" ? qsTr("Yes: %1 of the %2 needed for the supply. Only what is above that may be withdrawn.").arg(s.haveText).arg(s.neededText)
                 : qsTr("No: %1 of %2. The market takes no deposits until it is added to, and none may be withdrawn.").arg(s.haveText).arg(s.neededText)
            tone: !s ? "" : s.state === "short" ? "bad" : s.state === "noprice" ? "wait" : ""
        }
    }

    // ── Fees ────────────────────────────────────────────────────────────
    Card {
        objectName: "feesCard"
        visible: page.market !== null
        title: qsTr("Fees earned")
        subtitle: page.market ? qsTr("The curator fee is %1 of each deposit's value. It is paid straight to your account when the deposit is minted, so no balance builds up in the market to withdraw.").arg(Z.bps(page.market.params.curator_fee_bps)) : ""

        LogosText {
            visible: page.view !== null && page.fees.length === 0
            text: qsTr("No deposit has been minted yet, so no fee has been paid.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.fees
            delegate: EditRow {
                required property var modelData
                objectName: "fees_" + modelData.index
                label: page.client.collateralName(page.market, modelData.index)
                value: modelData.text
                help: Z.num(modelData.deposits) === 1 ? qsTr("From 1 minted deposit.") : qsTr("From %1 minted deposits.").arg(modelData.deposits)
            }
        }
    }
}
