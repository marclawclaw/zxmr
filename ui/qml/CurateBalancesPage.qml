import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Curate.js" as C

// Curate · Balances: the first-loss stake (add to it at once, take it out on
// the timelock) and the fees the market has paid the curator.
CuratePage {
    id: page

    readonly property var fees: market ? C.feesEarned(market, vaults, client.deposits) : []
    readonly property var stakeHealth: market ? C.health(market, vaults, client.now).stake : null

    title: market ? qsTr("Balances · market %1").arg(market.id) : qsTr("Balances")
    subtitle: market ? qsTr("What you have locked in the market, and what it has paid you.") : qsTr("Markets this account curates.")

    function addStake() {
        ask({
            title: qsTr("Add to the first-loss stake"),
            intro: qsTr("Locks the amount from your account in the market's escrow, at once. It counts towards the stake minimum straight away."),
            fields: [{ key: "amount", label: qsTr("Amount"), hint: unitsHint(market.stake_index), suffix: client.collateralName(market, market.stake_index) }],
            plan: (v, env) => C.planAddStake(page.market, v.amount, env)
        })
    }

    function unstake() {
        ask({
            title: qsTr("Withdraw first-loss stake"),
            intro: qsTr("Stake leaves only through the timelock (%1), and never below the minimum while the market has supply.").arg(Z.duration(market.params.timelock)),
            fields: [{ key: "amount", label: qsTr("Amount"), hint: unitsHint(market.stake_index), suffix: client.collateralName(market, market.stake_index) }],
            plan: (v, env) => C.planUnstake(page.market, v.amount, env)
        })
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
            pendingText: {
                if (!page.market) return ""
                const found = C.pending(page.market, page.client.now).filter(p => p.kind === "Unstake" && p.state !== "expired")
                return found.map(p => qsTr("Pending: withdraw %1 (change #%2), %3.").arg(page.client.collateral(page.market, page.market.stake_index, Z.body(p.change).amount)).arg(p.id)
                                      .arg(p.state === "due" ? qsTr("due now") : qsTr("effective %1").arg(C.whenWithin(p.executableAt, page.client.now)))).join(" ")
            }
            showEdit: true
            actionText: qsTr("Add stake")
            editReason: page.curatorReason
            showAlso: true
            alsoText: qsTr("Withdraw")
            alsoReason: page.curatorReason !== "" ? page.curatorReason
                      : page.market && Z.num(page.market.stake) === 0 ? qsTr("There is no stake to withdraw.") : ""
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
                 : s.state === "ok" ? qsTr("Yes: %1 of the %2 needed for the supply. Only what is above that may be withdrawn.").arg(page.client.collateral(page.market, page.market.stake_index, s.have)).arg(page.client.collateral(page.market, page.market.stake_index, s.needed))
                 : qsTr("No: %1 of %2. The market takes no deposits until it is added to, and none may be withdrawn.").arg(page.client.collateral(page.market, page.market.stake_index, s.have)).arg(page.client.collateral(page.market, page.market.stake_index, s.needed))
            tone: !s ? "" : s.state === "ok" || s.state === "none" ? "ok" : s.state === "short" ? "bad" : "wait"
        }
    }

    CuratePendingCard {
        objectName: "stakeChanges"
        visible: page.market !== null
        client: page.client
        market: page.market
        curatorReason: page.curatorReason
        kinds: ["Unstake"]
        title: qsTr("Withdrawals on the timelock")
        subtitle: qsTr("A withdrawal is proposed now and executes from when its timelock has passed; the program checks the minimum again then.")
        onAct: spec => page.ask(spec)
    }

    // ── Fees ────────────────────────────────────────────────────────────
    Card {
        objectName: "feesCard"
        visible: page.market !== null
        title: qsTr("Fees earned")
        subtitle: qsTr("The curator fee, %1 of each deposit's value, comes out of the depositor's bond and is paid to your account when the deposit is minted.").arg(page.market ? Z.bps(page.market.params.curator_fee_bps) : "")

        LogosText {
            visible: page.fees.length === 0
            text: qsTr("No deposit has been minted yet, so no fee has been paid.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.fees
            delegate: EditRow {
                required property var modelData
                objectName: "fees_" + modelData.index
                label: page.client.collateralName(page.market, modelData.index)
                value: page.client.collateral(page.market, modelData.index, modelData.amount)
                help: qsTr("From %1 minted deposits. Already in your account.").arg(modelData.deposits)
            }
        }
        EditRow {
            objectName: "withdrawFees"
            label: qsTr("Withdraw fees")
            value: qsTr("Nothing to withdraw")
            help: qsTr("Fees are paid straight to your account at each mint, so no balance builds up in the market.")
            showEdit: true
            actionText: qsTr("Withdraw fees")
            editReason: qsTr("The program pays each fee to your account when its deposit is minted, so there is no earned balance left in the market to withdraw.")
        }
    }
}
