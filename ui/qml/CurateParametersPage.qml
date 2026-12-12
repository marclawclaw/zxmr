import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Curate.js" as C

// Curate · Parameters: the market's rules and collateral, each with an Edit
// action: a small form, then a confirmation that shows the instruction sent.
// A change that raises risk waits out the market's timelock, and says so,
// with when it takes effect; the changes waiting are listed below.
CuratePage {
    id: page

    title: market ? qsTr("Parameters · market %1").arg(market.id) : qsTr("Parameters")
    subtitle: market ? (canAct ? qsTr("The market's rules and collateral. What you change is signed by %1; changes that raise risk wait out the market's %2 timelock before they take effect.")
                                     .arg(Z.short(client.account)).arg(Z.duration(market.params.timelock))
                               : qsTr("The market's rules and collateral, as the program holds them."))
                     : qsTr("Markets this account curates.")

    // The pending SetParams for a parameter, in words.
    function pendingLine(f) {
        const p = C.pendingParam(market, f.key, client.now)
        if (!p) return ""
        return p.state === "due"
            ? qsTr("Pending: %1 (change #%2), due now. Anyone may execute it until %3.").arg(C.paramText(f, p.value)).arg(p.id).arg(C.whenText(p.expiresAt))
            : qsTr("Pending: %1 (change #%2), effective %3.").arg(C.paramText(f, p.value)).arg(p.id).arg(C.whenWithin(p.executableAt, client.now))
    }

    function editParam(f) {
        const raising = f.key === "min_stake_bps"
        ask({
            title: qsTr("Change %1").arg(f.label.toLowerCase()),
            intro: f.help + " " + qsTr("Now: %1.").arg(C.paramText(f, market.params[f.key])) + " "
                   + (raising ? qsTr("Raising it applies at once; lowering it waits out the timelock (%1).").arg(Z.duration(market.params.timelock))
                              : qsTr("The change waits out the timelock (%1) before it takes effect.").arg(Z.duration(market.params.timelock))),
            fields: [{ key: "value", label: f.label, suffix: C.paramSuffix(f), value: C.paramInput(f, market.params[f.key]) }],
            plan: (v, env) => C.planParam(page.market, f.key, v.value, env)
        })
    }

    function listToken() {
        ask({
            title: qsTr("List a collateral token"),
            intro: qsTr("A listing's ratios are fixed once it is listed. To change a token's ratios, retire its listing and list it again with the new ratios: listing waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "token", label: qsTr("Token (account, 64 hex digits)"), hint: qsTr("LEZ's native token is 64 zeros.") },
                { key: "feed", label: qsTr("Price feed (account, 64 hex digits)") },
                { key: "secure", label: qsTr("Secure ratio"), suffix: "%", value: "150", hint: qsTr("Collateral value over obligations a vault needs to take deposits or withdraw.") },
                { key: "liquidation", label: qsTr("Liquidation ratio"), suffix: "%", value: "120", hint: qsTr("Below this anyone may liquidate the vault.") }
            ],
            plan: (v, env) => C.planList(page.market, v.token, v.feed, v.secure, v.liquidation, env)
        })
    }

    function changeFeed(index) {
        ask({
            title: qsTr("Change the price feed of %1").arg(client.collateralName(market, index)),
            intro: qsTr("Points the token at another feed, for instance when its feed has stopped. It waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [{ key: "feed", label: qsTr("New price feed (account, 64 hex digits)"), value: Z.hex(market.collaterals[index].spec.feed) }],
            plan: (v, env) => C.planFeed(page.market, index, v.feed, env)
        })
    }

    function setPrice(index) {
        ask({
            title: qsTr("Set the price of %1").arg(client.collateralName(market, index)),
            intro: qsTr("Only the token's price feed sets its price. Liquidations and deposits read it; it counts as fresh for %1.").arg(Z.duration(market.params.max_price_age)),
            fields: [{ key: "price", label: qsTr("Price of 1 XMR"), hint: unitsHint(index), suffix: client.collateralName(market, index) }],
            plan: (v, env) => C.planSetPrice(page.market, index, v.price, env)
        })
    }

    function retire(index) {
        ask({
            title: qsTr("Retire %1").arg(client.collateralName(market, index)),
            fields: [],
            plan: (v, env) => C.planRetire(page.market, index, env)
        })
    }

    // ── Rules ───────────────────────────────────────────────────────────
    Card {
        objectName: "rulesCard"
        visible: page.market !== null
        title: qsTr("Rules")
        subtitle: page.market ? qsTr("Your changes to the rules wait out the market's timelock of %1, so holders and operators can leave first; raising the stake minimum applies at once. A change shows as pending until it executes.").arg(Z.duration(page.market.params.timelock)) : ""

        Repeater {
            model: page.market ? C.PARAMS : []
            delegate: ColumnLayout {
                id: group
                required property var modelData
                Layout.fillWidth: true
                spacing: Theme.spacing.medium
                LogosText {
                    text: group.modelData.group
                    font.weight: Theme.typography.weightBold
                    color: Theme.palette.textSecondary
                }
                Repeater {
                    model: group.modelData.items
                    delegate: EditRow {
                        id: prow
                        required property var modelData
                        objectName: "param_" + modelData.key
                        label: modelData.label
                        value: C.paramText(modelData, page.market.params[modelData.key])
                        help: modelData.help
                        pendingText: page.pendingLine(modelData)
                        showEdit: true
                        editReason: page.curatorReason
                        onEdit: page.editParam(modelData)
                    }
                }
            }
        }
    }

    // ── Collateral ──────────────────────────────────────────────────────
    Card {
        objectName: "collateralCard"
        visible: page.market !== null
        title: qsTr("Collateral")
        subtitle: qsTr("The tokens vaults may post, each with its price feed and ratios. A listing's ratios are fixed once it is listed: to change them, retire the listing and list the token again with new ratios.")
        trailing: ActionButton {
            objectName: "listToken"
            text: qsTr("List a token")
            reason: page.curatorReason !== "" ? page.curatorReason
                  : page.market && page.market.collaterals.length >= C.MAX_COLLATERALS ? qsTr("The market lists %1 tokens, the most it may.").arg(C.MAX_COLLATERALS) : ""
            onClicked: page.listToken()
        }

        Repeater {
            model: page.market ? page.market.collaterals.map((c, i) => i) : []
            delegate: EditRow {
                id: crow
                required property int modelData
                readonly property var c: page.market.collaterals[modelData]
                readonly property bool isStake: modelData === Z.num(page.market.stake_index)
                readonly property var feedChange: {
                    const found = C.pending(page.market, page.client.now).filter(p => p.kind === "SetFeed" && Z.num(Z.body(p.change).index) === crow.modelData && p.state !== "expired")
                    return found.length > 0 ? found[found.length - 1] : null
                }
                objectName: "collateral" + modelData
                label: page.client.collateralName(page.market, modelData) + (isStake ? qsTr(" · the stake's token") : "") + (c.retired ? qsTr(" · retired") : "")
                value: qsTr("Secure at %1, liquidated below %2").arg(Z.bps(c.spec.secure_ratio_bps)).arg(Z.bps(c.spec.liquidation_ratio_bps))
                help: qsTr("Price: %1 · feed %2 · %3 vaults").arg(page.priceText(modelData)).arg(Z.short(c.spec.feed))
                      .arg(page.vaults.filter(v => Z.num(v.collateral_index) === crow.modelData && Z.tag(v.status) === "Active").length)
                      + (c.retired ? qsTr(" · takes no new deposits or vaults") : "")
                pendingText: feedChange === null ? "" : qsTr("Pending: price feed %1 (change #%2), %3.").arg(Z.short(Z.body(feedChange.change).feed)).arg(feedChange.id)
                                 .arg(feedChange.state === "due" ? qsTr("due now") : qsTr("effective %1").arg(C.whenWithin(feedChange.executableAt, page.client.now)))
                showEdit: true
                actionText: qsTr("Change feed")
                editReason: page.curatorReason
                showAlso: true
                alsoText: qsTr("Retire")
                alsoReason: page.curatorReason !== "" ? page.curatorReason
                          : c.retired ? qsTr("Already retired.")
                          : isStake ? qsTr("The stake's token cannot be retired: the stake is held in it.") : ""
                showThird: true
                thirdText: qsTr("Set price")
                thirdReason: C.priceSetter(page.market, modelData, page.client.account)
                onEdit: page.changeFeed(modelData)
                onAlso: page.retire(modelData)
                onThird: page.setPrice(modelData)
            }
        }
    }

    // ── Changes on the timelock ─────────────────────────────────────────
    CuratePendingCard {
        objectName: "marketChanges"
        visible: page.market !== null
        client: page.client
        market: page.market
        curatorReason: page.curatorReason
        kinds: ["SetParams", "ListCollateral", "SetFeed"]
        title: qsTr("Changes on the timelock")
        subtitle: qsTr("Proposed, not applied. Your node executes each when it is due; it expires a timelock later if nobody does. Approvals are on the Operators page, stake withdrawals on Balances.")
        onAct: spec => page.ask(spec)
    }
}
