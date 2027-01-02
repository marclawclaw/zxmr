import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Curate · Parameters: the market's rules and collateral, each with an Edit
// action: a small form, then a confirmation that shows the instruction sent.
// A change that raises risk waits out the market's timelock, and says so,
// with when it takes effect; the changes waiting are listed below.
CuratePage {
    id: page

    title: qsTr("Parameters")
    subtitle: market ? (canAct ? qsTr("%1: its rules and collateral. Changes that raise risk wait out the market's %2 timelock before they take effect.")
                                     .arg(marketName).arg(Z.duration(market.params.timelock))
                               : qsTr("%1: its rules and collateral, as the market holds them.").arg(marketName))
                     : qsTr("Markets this account curates.")

    // The parameters' labels and help (curate_meta), read once.
    Component.onCompleted: client.readCurateMeta()

    function editParam(f) {
        const raising = f.key === "min_stake_bps"
        ask({
            title: qsTr("Change %1").arg(f.label.toLowerCase()),
            intro: f.help + " " + qsTr("Now: %1.").arg(view.params[f.key].text) + " "
                   + (raising ? qsTr("Raising it applies at once; lowering it waits out the timelock (%1).").arg(Z.duration(market.params.timelock))
                              : qsTr("The change waits out the timelock (%1) before it takes effect.").arg(Z.duration(market.params.timelock))),
            fields: [{ key: "value", label: f.label, suffix: view.params[f.key].suffix, value: view.params[f.key].input }],
            request: v => page.planRequest("param", { key: f.key, text: v.value })
        })
    }

    // The cap per operator can also be lowered at once (it only lowers risk): the module says whether
    // and offers the action; the plan it builds names the instruction.
    function lowerNow(f) {
        const p = view.params[f.key]
        ask({
            title: qsTr("Lower %1 now").arg(f.label.toLowerCase()),
            intro: qsTr("Now: %1. Lowering it applies at once, with no timelock, since it only lowers risk. A vault that owes more than the new limit keeps what it owes, but takes no deposits until it owes less. Raising it again waits out the timelock (%2).")
                       .arg(p.text).arg(Z.duration(market.params.timelock)),
            fields: [{ key: "value", label: f.label, suffix: p.suffix, value: p.input }],
            request: v => page.planRequest(p.lowerNow.action, { text: v.value })
        })
    }

    function listToken() {
        ask({
            title: qsTr("List a collateral token"),
            intro: qsTr("A listing's ratios are fixed once it is listed. To change a token's ratios, retire its listing and list it again with the new ratios: listing waits out the timelock (%1). The least collateral of a vault can be changed later.").arg(Z.duration(market.params.timelock)),
            fields: [
                { key: "token", label: qsTr("Token"), value: "native", token: true },
                { key: "feed", label: qsTr("Price feed"),
                  optionsFor: v => feedOptions(Z.tokenId(v.token || ""), undefined, qsTr("Choose the token first")),
                  hint: qsTr("A feed of XMR in this token, made on Relay · Oracle first. Checked against the token when you review.") },
                { key: "secure", label: qsTr("Secure ratio"), suffix: "%", value: "150", hint: qsTr("Collateral value over obligations a vault needs to take deposits or withdraw.") },
                { key: "liquidation", label: qsTr("Liquidation ratio"), suffix: "%", value: "120", hint: qsTr("Below this anyone may liquidate the vault.") },
                { key: "minimum", label: qsTr("Least collateral of a vault"), value: (client.curateMeta && client.curateMeta.wizardRatios ? client.curateMeta.wizardRatios.min : ""),
                  hint: qsTr("In the token's own units (0 for none): an operator registers a vault with at least this much of it.") }
            ],
            request: v => page.planRequest("list", { token: v.token, feed: v.feed, secure: v.secure, liquidation: v.liquidation, minimum: v.minimum })
        })
    }

    function changeFeed(index) {
        ask({
            title: qsTr("Change the price feed of %1").arg(client.collateralName(market, index)),
            intro: qsTr("Points the token at another feed, for instance when its feed has stopped. It waits out the timelock (%1).").arg(Z.duration(market.params.timelock)),
            fields: [{ key: "feed", label: qsTr("New price feed"), value: Z.hex(market.collaterals[index].spec.feed),
                       options: feedOptions(market.collaterals[index].spec.token, market.collaterals[index].spec.feed) }],
            request: v => page.planRequest("feed", { index: index, feed: v.feed })
        })
    }

    function changeMinimum(index) {
        ask({
            title: qsTr("Change the least collateral of %1").arg(client.collateralName(market, index)),
            intro: qsTr("Now %1. An operator registers a vault with at least this much, in the token's own units (0 for none); one that is not approved yet may not withdraw below it, only close its vault. Vaults registered already keep what they posted. It waits out the timelock (%2).")
                       .arg(view.minimum[index].text).arg(Z.duration(market.params.timelock)),
            fields: [{ key: "amount", label: qsTr("Least collateral"), value: "" }],
            request: v => page.planRequest("minimum", { index: index, amount: v.amount })
        })
    }

    function retire(index) {
        ask({
            title: qsTr("Retire %1").arg(client.collateralName(market, index)),
            fields: [],
            request: v => page.planRequest("retire", { index: index })
        })
    }

    // Said once, here: every change that waits out the timelock is greyed out for it.
    LogosNotice {
        objectName: "timelockFullNotice"
        Layout.fillWidth: true
        visible: page.canAct && page.curatorReason === "" && page.proposeReason !== ""
        severity: LogosNotice.Warning
        title: qsTr("No other change can be proposed now")
        message: page.proposeReason
    }

    // ── What is waiting, first ──────────────────────────────────────────
    CuratePendingCard {
        objectName: "marketChanges"
        hideWhenEmpty: true
        client: page.client
        market: page.market
        view: page.view
        curatorReason: page.curatorReason
        kinds: ["SetParams", "ListCollateral", "SetFeed", "SetMinCollateral"]
        title: qsTr("Waiting on the timelock")
        subtitle: qsTr("Proposed, not applied. Press Execute on one once it is due. Approvals of operators are on the Operators page, stake withdrawals on Balances.")
        onAct: spec => page.ask(spec)
    }

    // ── Rules ───────────────────────────────────────────────────────────
    Card {
        objectName: "rulesCard"
        visible: page.market !== null
        title: qsTr("Rules")
        subtitle: page.market ? qsTr("A change waits out the market's timelock of %1, so holders and operators can leave first; raising the stake minimum applies at once. Open a group to edit its rules.").arg(Z.duration(page.market.params.timelock)) : ""

        Repeater {
            model: page.view && page.client.curateMeta ? page.client.curateMeta.params : []
            delegate: ColumnLayout {
                id: group
                required property var modelData
                readonly property alias details: gd
                Layout.fillWidth: true
                spacing: Theme.spacing.small
                Details {
                    id: gd
                    objectName: "group_" + group.modelData.items[0].key
                    title: group.modelData.group + "  (" + group.modelData.items.length + ")"
                    Repeater {
                        model: group.modelData.items
                        delegate: EditRow {
                            id: prow
                            required property var modelData
                            objectName: "param_" + modelData.key
                            label: modelData.label
                            value: page.view ? page.view.params[modelData.key].text : ""
                            help: modelData.help
                            pendingText: page.view ? page.view.params[modelData.key].pending : ""
                            showEdit: true
                            sharedReason: page.curatorReason
                            // (the stake minimum can be raised at once)
                            editShared: modelData.key === "min_stake_bps" ? page.curatorReason : page.proposeReason
                            // Offered by the module, for the parameters that can also be lowered at once.
                            showAlso: page.view !== null && page.view.params[modelData.key].lowerNow !== undefined
                            alsoText: showAlso ? page.view.params[modelData.key].lowerNow.label : ""
                            alsoReason: showAlso ? page.view.params[modelData.key].lowerNow.reason : ""
                            onEdit: page.editParam(modelData)
                            onAlso: page.lowerNow(modelData)
                        }
                    }
                }
                // What the group holds, while it is closed.
                LogosText {
                    objectName: "groupSummary"
                    Layout.fillWidth: true
                    visible: !gd.expanded
                    text: group.modelData.items.map(f => f.label + " " + (page.view ? page.view.params[f.key].text : "")).join("  ·  ")
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
    }

    // ── Collateral ──────────────────────────────────────────────────────
    Card {
        objectName: "collateralCard"
        visible: page.market !== null
        title: qsTr("Collateral")
        subtitle: qsTr("The tokens vaults may post, each with its price feed, ratios and the least collateral a vault registers with. A listing's ratios are fixed: to change them, retire the listing and list the token again; the least collateral and the feed change on the timelock.")
        trailing: ActionButton {
            objectName: "listToken"
            text: qsTr("List a token")
            sharedReason: page.proposeReason
            reason: page.market && page.client.curateMeta && page.market.collaterals.length >= page.client.curateMeta.maxCollaterals ? qsTr("The market lists %1 tokens, the most it may.").arg(page.client.curateMeta.maxCollaterals) : ""
            onClicked: page.listToken()
        }

        Repeater {
            model: page.market ? page.market.collaterals.map((c, i) => i) : []
            delegate: EditRow {
                id: crow
                required property int modelData
                readonly property var c: page.market.collaterals[modelData]
                readonly property bool isStake: modelData === Z.num(page.market.stake_index)
                objectName: "collateral" + modelData
                label: page.client.collateralName(page.market, modelData) + (isStake ? qsTr(" · the stake's token") : "") + (c.retired ? qsTr(" · retired") : "")
                value: qsTr("Secure at %1, liquidated below %2").arg(Z.bps(c.spec.secure_ratio_bps)).arg(Z.bps(c.spec.liquidation_ratio_bps))
                       + (page.view && page.view.minimum[crow.modelData] ? qsTr(" · least collateral of a vault %1").arg(page.view.minimum[crow.modelData].text) : "")
                help: qsTr("Price: %1 · feed %2 · %3 vaults").arg(page.priceText(modelData)).arg(c.spec.feedAddress ? c.spec.feedAddress.short : "")
                      .arg(page.vaults.filter(v => Z.num(v.collateral_index) === crow.modelData && Z.tag(v.status) === "Active").length)
                      + (c.retired ? qsTr(" · takes no new deposits or vaults") : "")
                pendingText: page.view && page.view.collateralPending[crow.modelData] ? page.view.collateralPending[crow.modelData] : ""
                showEdit: true
                actionText: qsTr("Change feed")
                editReason: page.view && page.view.feedReason[modelData] ? page.view.feedReason[modelData] : ""
                sharedReason: page.curatorReason
                editShared: page.proposeReason
                thirdShared: page.proposeReason
                showAlso: true
                alsoText: qsTr("Retire")
                alsoReason: c.retired ? qsTr("Already retired.")
                          : isStake ? qsTr("The stake's token cannot be retired: the stake is held in it.") : ""
                showThird: true
                thirdText: qsTr("Change minimum")
                thirdReason: c.retired ? qsTr("The listing is retired: nothing registers in it.") : ""
                onEdit: page.changeFeed(modelData)
                onAlso: page.retire(modelData)
                onThird: page.changeMinimum(modelData)
            }
        }
    }
}
