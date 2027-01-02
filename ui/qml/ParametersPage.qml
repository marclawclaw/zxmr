import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Operate · Parameters: the vault's settings. What the operator may change
// (deposit terms, whether it takes deposits) is changed here, each after a
// confirmation; what the program fixes at opening, or only the curator may
// change, is shown greyed out with the reason. Leaving and closing the vault.
Page {
    id: page

    required property ZxmrClient client
    property var vaults: []
    property var vault: null
    property var market: null
    signal vaultPicked(int id)

    title: vault ? qsTr("Parameters · vault %1").arg(vault.id) : qsTr("Parameters")
    subtitle: qsTr("The vault's settings as the bridge holds them. Changes are signed here, on this device, not by your node.")

    readonly property bool active: vault !== null && Z.tag(vault.status) === "Active"
    readonly property bool exiting: vault !== null && vault.exit !== null && vault.exit !== undefined
    readonly property var feeBps: Z.percentToBps(feeField.text)
    readonly property var bondBps: Z.percentToBps(bondField.text)
    readonly property string termsProblem: market ? Z.termsProblem(bondBps, feeBps, market) : ""
    property string error: ""
    property bool busy: false
    readonly property string inactive: vault === null ? qsTr("No vault.")
        : !active ? qsTr("The vault is %1: nothing can change.").arg(Z.tag(vault.status).toLowerCase()) : ""

    // What zxmr_module says of this vault when it winds down or is liquidated (operate_view, exits.rs):
    // the words, the times and why an action cannot be used. null until read.
    OperateQuery {
        id: operate
        client: page.client
        followsClock: true
        request: page.vault ? { method: "operate_view", args: [{ account: page.client.operatorAccount }] } : null
    }
    readonly property var exitView: page.vault && operate.result && operate.result.vaults && operate.result.vaults[page.vault.id]
                                    ? operate.result.vaults[page.vault.id].exit : null
    readonly property var liquidatedView: page.vault && operate.result && operate.result.liquidated
                                          ? (operate.result.liquidated[page.vault.id] || null) : null

    function bpsText(b) { return String(Z.num(b) / 100) }
    // The form follows the vault the page shows.
    readonly property string termsKey: vault ? vault.id + ":" + vault.terms.bond_bps + ":" + vault.terms.operator_fee_bps : ""
    onTermsKeyChanged: if (vault) { feeField.text = bpsText(vault.terms.operator_fee_bps); bondField.text = bpsText(vault.terms.bond_bps) }

    function send(what, ix) {
        busy = true
        error = ""
        client.submit(what, ix, [], function (err) {
            busy = false
            if (err) error = err
        })
    }

    VaultPicker { objectName: "parametersPicker"; vaults: page.vaults; current: page.vault; onPicked: id => page.vaultPicked(id) }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 220
        visible: page.vault === null
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.emptyTitle(qsTr("This account operates no vault"))
        message: page.client.unread ? "" : qsTr("Its settings show here once it opens one.")
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.vault !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            Layout.preferredWidth: 100
            spacing: Theme.spacing.large

            Card {
                objectName: "termsCard"
                Layout.alignment: Qt.AlignTop
                title: qsTr("Deposit terms")
                subtitle: qsTr("What new deposits pay. Deposits already requested keep the terms they were requested under.")
                LogosText { text: qsTr("Fee on each deposit (%)"); color: Theme.palette.textSecondary }
                LogosTextField { id: feeField; objectName: "paramFeeField"; Layout.fillWidth: true }
                LogosText { text: qsTr("Bond on each deposit (%)"); color: Theme.palette.textSecondary }
                LogosTextField { id: bondField; objectName: "paramBondField"; Layout.fillWidth: true }
                LogosText {
                    Layout.fillWidth: true
                    text: page.termsProblem !== "" ? page.termsProblem
                          : page.market ? qsTr("The bond covers your fee and the curator's %1, and is at most %2.").arg(Z.bps(page.market.params.curator_fee_bps)).arg(Z.bps(page.market.params.max_bond_bps)) : ""
                    color: page.termsProblem !== "" ? Theme.palette.error : Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                ConfirmButton {
                    objectName: "saveTerms"
                    client: page.client
                    spend: [{ spend: "set_deposit_terms" }]
                    text: qsTr("Save the terms")
                    confirmText: qsTr("Save")
                    primary: true
                    busy: page.busy
                    detail: qsTr("Sets new deposits' fee to %1 and bond to %2.").arg(Z.bps(page.feeBps)).arg(Z.bps(page.bondBps))
                    reason: page.inactive !== "" ? page.inactive : page.termsProblem !== "" ? page.termsProblem
                          : page.vault && page.feeBps === Z.num(page.vault.terms.operator_fee_bps) && page.bondBps === Z.num(page.vault.terms.bond_bps) ? qsTr("These are the terms already.") : ""
                    onConfirmed: page.send("set_deposit_terms", { op: "set_deposit_terms", vault: Z.num(page.vault.id),
                                                                   terms: { bond_bps: page.bondBps, operator_fee_bps: page.feeBps } })
                }
            }

            Card {
                objectName: "acceptingCard"
                Layout.alignment: Qt.AlignTop
                title: qsTr("Deposits")
                Field { label: qsTr("Taking deposits"); labelWidth: 150
                        value: !page.vault ? "" : !page.vault.accepting_deposits ? qsTr("No")
                               : page.market && !Z.approved(page.market, page.vault.operator) ? qsTr("Once the curator approves you") : qsTr("Yes") }
                ConfirmButton {
                    objectName: "toggleAccepting"
                    client: page.client
                    spend: [{ spend: "set_accepting_deposits" }]
                    text: page.vault && page.vault.accepting_deposits ? qsTr("Close to deposits") : qsTr("Open to deposits")
                    confirmText: qsTr("Confirm")
                    busy: page.busy
                    detail: page.vault && page.vault.accepting_deposits ? qsTr("New deposits are refused until you open it again. What is in progress continues.")
                                                                          : qsTr("New deposits are taken at your terms, up to the market's limit per operator.")
                    reason: page.inactive !== "" ? page.inactive
                          : page.exiting && !page.vault.accepting_deposits ? qsTr("A vault that is winding down cannot reopen.") : ""
                    onConfirmed: page.send("set_accepting_deposits", { op: "set_accepting_deposits", vault: Z.num(page.vault.id), accepting: !page.vault.accepting_deposits })
                }
            }

            Card {
                objectName: "liquidatedCard"
                Layout.alignment: Qt.AlignTop
                visible: page.liquidatedView !== null
                title: qsTr("Liquidated")
                subtitle: page.liquidatedView ? page.liquidatedView.line : ""
                LogosText {
                    objectName: "payoutsText"
                    Layout.fillWidth: true
                    text: page.liquidatedView ? page.liquidatedView.payouts.text : ""
                    wrapMode: Text.Wrap
                }
                LogosText {
                    objectName: "reserveWarning"
                    Layout.fillWidth: true
                    visible: page.liquidatedView !== null && page.liquidatedView.warning !== ""
                    text: page.liquidatedView ? page.liquidatedView.warning : ""
                    color: Theme.palette.warning
                    wrapMode: Text.Wrap
                }
                ConfirmButton {
                    objectName: "sweepVault"
                    client: page.client
                    spend: [{ spend: "sweep_liquidated" }]
                    text: page.liquidatedView ? page.liquidatedView.sweep.text : ""
                    busy: page.busy
                    detail: page.liquidatedView ? page.liquidatedView.sweep.detail : ""
                    reason: page.liquidatedView ? page.liquidatedView.sweep.reason : ""
                    onConfirmed: page.send("sweep_liquidated", { op: "sweep_liquidated", vault: Z.num(page.vault.id) })
                }
            }

            Card {
                objectName: "exitCard"
                Layout.alignment: Qt.AlignTop
                title: qsTr("Leave or close")
                subtitle: page.exiting && page.vault.exit.settling ? qsTr("Settlement announced: anyone may settle it at a later price, with no penalty.")
                                       : page.exiting ? qsTr("Winding down: it must owe nothing by %1, or anyone may liquidate it.").arg(page.client.momentText(page.vault.exit.deadline))
                                       : qsTr("Leaving stops deposits and handovers, and gives holders %1 to redeem; then you close the vault and take the collateral back.").arg(page.market ? Z.duration(page.market.params.removal_notice) : "")
                ConfirmButton {
                    objectName: "leaveVault"
                    client: page.client
                    spend: [{ spend: "leave" }]
                    text: qsTr("Leave the market")
                    busy: page.busy
                    detail: qsTr("The vault takes no more deposits and stays frozen on today's rules. It must owe nothing within %1 or it can be liquidated.").arg(page.market ? Z.duration(page.market.params.removal_notice) : "")
                    reason: page.inactive !== "" ? page.inactive : page.exiting ? qsTr("The vault is already winding down.") : ""
                    onConfirmed: page.send("leave", { op: "leave", vault: Z.num(page.vault.id) })
                }
                // What a vault that winds down does next, in the module's words (exits.rs).
                LogosText {
                    objectName: "exitLine"
                    Layout.fillWidth: true
                    visible: page.exitView !== null
                    text: page.exitView ? page.exitView.line : ""
                    color: page.exitView && page.exitView.tone === "bad" ? Theme.palette.error : Theme.palette.text
                    wrapMode: Text.Wrap
                }
                Repeater {
                    model: page.exitView ? page.exitView.next : []
                    delegate: LogosText {
                        required property var modelData
                        required property int index
                        objectName: "exitNext" + index
                        Layout.fillWidth: true
                        text: modelData
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                }
                ConfirmButton {
                    objectName: "announceSettlement"
                    client: page.client
                    spend: [{ spend: "announce_settlement" }]
                    visible: page.exiting
                    text: page.exitView ? page.exitView.announce.text : qsTr("Announce settlement")
                    confirmText: qsTr("Announce, for good")
                    busy: page.busy
                    detail: page.exitView ? page.exitView.announce.detail : ""
                    reason: page.exitView ? page.exitView.announce.reason : qsTr("Not read yet.")
                    onConfirmed: page.send("announce_settlement", { op: "announce_settlement", vault: Z.num(page.vault.id) })
                }
                ConfirmButton {
                    objectName: "settleExit"
                    client: page.client
                    spend: [{ spend: "settle_exit" }]
                    visible: page.exiting
                    text: page.exitView ? page.exitView.settle.text : qsTr("Settle the vault")
                    busy: page.busy
                    detail: page.exitView ? page.exitView.settle.detail : ""
                    reason: page.exitView ? page.exitView.settle.reason : qsTr("Not read yet.")
                    onConfirmed: page.send("settle_exit", { op: "settle_exit", vault: Z.num(page.vault.id), as: "operator" })
                }
                ConfirmButton {
                    objectName: "closeVault"
                    client: page.client
                    spend: [{ spend: "close_vault" }]
                    text: qsTr("Close the vault")
                    busy: page.busy
                    detail: qsTr("All its collateral comes back to your account, its outputs are released and the reserve's key is freed. This cannot be undone.")
                    reason: page.inactive !== "" ? page.inactive
                          : page.vault && Z.vaultCommitted(page.vault) + Z.num(page.vault.handing_over) > 0 ? qsTr("It still owes %1 XMR (issued, in progress or handed over): holders redeem, or hand it over, first.").arg(Z.xmr(Z.vaultCommitted(page.vault) + Z.num(page.vault.handing_over), 4))
                          : page.vault && Z.num(page.vault.open_challenges) > 0 ? qsTr("%1 reported spends are still to justify.").arg(page.vault.open_challenges) : ""
                    onConfirmed: page.send("close_vault", { op: "close_vault", vault: Z.num(page.vault.id) })
                }
            }
        }

        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true
            Layout.preferredWidth: 100
            spacing: Theme.spacing.large

            Card {
                id: pendingCard
                objectName: "pendingCard"
                Layout.alignment: Qt.AlignTop
                title: qsTr("Pending changes")
                subtitle: page.exiting ? qsTr("The vault is winding down: the market's rules are frozen for it, so none of these reach it.")
                                       : qsTr("The curator's changes waiting on the timelock. You can leave before they apply.")
                readonly property var rows: page.market ? Object.keys(page.market.pending || {}).map(k => ({ id: k, p: page.market.pending[k] })) : []
                LogosText {
                    objectName: "noPending"
                    visible: pendingCard.rows.length === 0
                    text: qsTr("None proposed.")
                    color: Theme.palette.textTertiary
                }
                Repeater {
                    model: pendingCard.rows
                    delegate: RowLayout {
                        required property var modelData
                        Layout.fillWidth: true
                        LogosText { Layout.fillWidth: true; wrapMode: Text.Wrap; text: Z.changeText(modelData.p.change, page.client.names, page.market, page.client.tokenMeta) }
                        LogosText {
                            Layout.alignment: Qt.AlignTop
                            text: page.client.now >= Z.num(modelData.p.executable_at) ? qsTr("due now") : qsTr("takes effect %1").arg(Z.relative(modelData.p.executable_at, page.client.now))
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                }
            }

            Card {
                objectName: "fixedCard"
                Layout.alignment: Qt.AlignTop
                title: qsTr("Fixed")
                subtitle: qsTr("What the bridge does not let the operator change.")
                Field { label: qsTr("Market"); labelWidth: 150; value: page.vault ? qsTr("%1 · curated by %2").arg(page.vault.market).arg(page.market ? page.client.nameOf(page.market.curator, page.market.curatorAddress) : "") : "" }
                Field { label: qsTr("Collateral"); labelWidth: 150
                        value: page.vault && page.market ? Z.tokenLabel(page.market.collaterals[page.vault.collateral_index].spec.token, page.client.tokenMeta, page.market.collaterals[page.vault.collateral_index].spec.tokenAddress) : "" }
                Field {
                    objectName: "reserveField"
                    label: qsTr("Reserve"); labelWidth: 150; mono: true; copyable: true
                    readonly property string full: page.vault && page.market ? Z.addressString(page.vault.reserve_address, page.market.source.network) : ""
                    value: Z.short(full, 8)
                    copyValue: full
                }
                LogosText {
                    Layout.fillWidth: true
                    text: qsTr("A reserve's spend key belongs to one vault for good. To use another reserve, close this vault and open a new one in a market where you are approved.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
                Field {
                    objectName: "capField2"
                    label: qsTr("Most it may back"); labelWidth: 150
                    value: page.market && page.vault && Z.approved(page.market, page.vault.operator)
                           ? qsTr("%1 XMR, the market's limit for every operator").arg(Z.xmr(page.market.params.max_per_operator, 2))
                           : qsTr("Not approved")
                }
                LogosText {
                    objectName: "capReason"
                    Layout.fillWidth: true
                    text: qsTr("The most one operator may back is a parameter of the market: only the curator changes it, on the timelock. Ask them: there is no request to send from the app.")
                    color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText; wrapMode: Text.Wrap
                }
            }
        }
    }

    LogosText {
        objectName: "paramError"
        Layout.fillWidth: true
        visible: page.error !== ""
        text: page.error
        color: Theme.palette.error
        wrapMode: Text.Wrap
    }
}
