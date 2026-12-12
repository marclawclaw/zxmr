import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Operate: the vaults this account operates. The operator's node, on its
// server, pays redemptions, justifies spends and registers key images; this
// screen shows what the program says of the vault and what is due.
Page {
    id: page

    required property ZxmrClient client

    readonly property var mine: client.mine(client.vaults, "operator")
    property int picked: 0
    readonly property var vault: mine.length > 0 ? mine[Math.min(picked, mine.length - 1)] : null
    readonly property var market: vault ? client.market(vault.market) : null
    readonly property var spec: market && vault ? market.collaterals[vault.collateral_index].spec : null
    readonly property real ratio: vault && market ? (Z.vaultRatio(vault, market) ?? NaN) : NaN

    title: vault ? qsTr("Vault %1 · market %2").arg(vault.id).arg(vault.market) : qsTr("Operate")
    subtitle: vault ? qsTr("Operated as %1. Your node does the day-to-day work; this screen watches the vault and holds the decisions only you can sign.").arg(client.nameOf(vault.operator))
                    : qsTr("Vaults this account operates.")

    headerTrailing: Tone {
        visible: page.vault !== null
        text: !page.vault ? "" : Z.tag(page.vault.status) === "Active"
              ? (page.vault.exit ? qsTr("Leaving") : page.vault.accepting_deposits ? qsTr("Active, taking deposits") : qsTr("Active, closed to deposits"))
              : Z.tag(page.vault.status)
        tone: page.vault && Z.tag(page.vault.status) === "Active" ? (page.vault.exit ? "wait" : "ok") : "bad"
    }

    LogosStateView {
        Layout.fillWidth: true
        Layout.preferredHeight: 260
        visible: page.vault === null
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge") : qsTr("This account operates no vault")
        message: page.client.loading ? "" : qsTr("An operator approved by a market's curator opens a vault with register_vault, signed by its reserve wallet. Its node then runs the vault's duties.")
    }

    LogosTabBar {
        visible: page.mine.length > 1
        Repeater {
            model: page.mine
            delegate: LogosTabButton { required property var modelData; text: qsTr("Vault %1").arg(modelData.id) }
        }
        onCurrentIndexChanged: page.picked = currentIndex
    }

    LogosCardGrid {
        Layout.fillWidth: true
        visible: page.vault !== null
        LogosStatCard {
            label: qsTr("Collateral ratio")
            value: Z.ratioText(page.ratio)
            caption: page.spec ? qsTr("Secure %1 · liquidation %2").arg(Z.bps(page.spec.secure_ratio_bps)).arg(Z.bps(page.spec.liquidation_ratio_bps)) : ""
            valueColor: isNaN(page.ratio) || !page.spec ? Theme.palette.text
                      : page.ratio * 10000 < Z.num(page.spec.liquidation_ratio_bps) ? Theme.palette.error
                      : page.ratio * 10000 < Z.num(page.spec.secure_ratio_bps) ? Theme.palette.warning : Theme.palette.success
        }
        LogosStatCard {
            label: qsTr("Owes")
            value: page.vault ? Z.xmr(Z.vaultOwed(page.vault), 2) + " XMR" : ""
            caption: page.vault ? qsTr("Issued %1 · in progress %2").arg(Z.xmr(page.vault.issued, 2)).arg(Z.xmr(Z.num(page.vault.to_be_issued) - Z.num(page.vault.unpaid) + Z.num(page.vault.to_be_redeemed), 2)) : ""
        }
        LogosStatCard {
            label: qsTr("Collateral")
            value: page.vault && page.market ? page.client.collateral(page.market, page.vault.collateral_index, page.vault.collateral) : ""
            caption: {
                const p = page.vault ? Z.priceOf(page.market, page.vault.collateral_index) : null
                return p ? qsTr("XMR at %1, price %2 old").arg(page.client.collateral(page.market, page.vault.collateral_index, p.collateral_per_xmr))
                                                       .arg(Z.duration(page.client.now - Z.num(p.updated_at)))
                         : qsTr("No price yet")
            }
        }
        LogosStatCard {
            label: qsTr("Cap")
            value: {
                const a = page.market && page.vault ? page.market.approvals[Z.hex(page.vault.operator)] : null
                return a ? Z.xmr(a.cap, 2) + " XMR" : qsTr("Not approved")
            }
            caption: page.vault ? qsTr("Free %1 XMR").arg(Z.xmr(Z.vaultCapacity(page.vault, page.market), 2)) : ""
        }
    }

    GridLayout {
        Layout.fillWidth: true
        visible: page.vault !== null
        columns: page.width >= 1000 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            id: due
            objectName: "dutiesCard"
            Layout.alignment: Qt.AlignTop
            Layout.rowSpan: 2
            title: qsTr("Due from the vault, on chain")
            subtitle: qsTr("What the program waits for from this vault. Your node does each; the deadline is the program's.")

            readonly property var items: {
                if (!page.vault) return []
                const out = []
                const id = Z.num(page.vault.id)
                for (const r of page.client.redemptions) {
                    if (Z.num(r.vault) !== id || Z.tag(r.status) !== "Pending") continue
                    const b = Z.body(r.status)
                    out.push({ tag: page.client.now > Z.num(b.deadline) ? qsTr("Overdue") : qsTr("Pay"), tone: page.client.now > Z.num(b.deadline) ? "bad" : "wait",
                               title: qsTr("Redemption #%1 · %2 XMR to %3").arg(r.id).arg(Z.xmr(r.amount, 4))
                                      .arg(Z.short(Z.addressString(r.address, page.market.source.network), 4)),
                               detail: qsTr("Pay it, then justify the spend."), when: Z.relative(b.deadline, page.client.now) })
                }
                for (const d of page.client.deposits) {
                    if (Z.num(d.vault) !== id) continue
                    const b = Z.body(d.status), s = Z.tag(d.status)
                    if (s === "AwaitingKeyImage")
                        out.push({ tag: qsTr("Register"), tone: page.client.now > Z.num(b.deadline) ? "bad" : "wait",
                                   title: qsTr("Key image for deposit #%1 · %2 XMR").arg(d.id).arg(Z.xmr(b.credit, 4)),
                                   detail: qsTr("Proven by the depositor; minting waits for the key image."), when: Z.relative(b.deadline, page.client.now) })
                    else if (s === "AwaitingPayment")
                        out.push({ tag: qsTr("Waiting"), tone: "info",
                                   title: qsTr("Deposit #%1 · %2 XMR requested").arg(d.id).arg(Z.xmr(d.requested, 4)),
                                   detail: qsTr("The depositor pays the reserve; nothing to do until it is proven."), when: Z.relative(b.deadline, page.client.now) })
                }
                for (const h of page.client.handovers) {
                    if (Z.num(h.from) !== id || ["Requested", "Accepted", "Paid"].indexOf(Z.tag(h.status)) < 0) continue
                    out.push({ tag: qsTr("Handover"), tone: "wait", title: qsTr("Handover #%1 · %2 XMR").arg(h.id).arg(Z.xmr(h.amount, 4)),
                               detail: Z.tag(h.status), when: "" })
                }
                if (Z.num(page.vault.open_challenges) > 0)
                    out.push({ tag: qsTr("Challenged"), tone: "bad", title: qsTr("%1 reported spends to justify").arg(page.vault.open_challenges),
                               detail: qsTr("Justify each spend before its deadline or the vault is slashed."), when: "" })
                return out
            }

            LogosText {
                visible: due.items.length === 0
                text: qsTr("Nothing due.")
                color: Theme.palette.textTertiary
            }
            Repeater {
                model: due.items
                delegate: RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    Tone { Layout.alignment: Qt.AlignTop; text: modelData.tag; tone: modelData.tone }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        LogosText { Layout.fillWidth: true; text: modelData.title; wrapMode: Text.Wrap }
                        LogosText { Layout.fillWidth: true; text: modelData.detail; wrapMode: Text.Wrap; color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
                    }
                    LogosText { Layout.alignment: Qt.AlignTop; text: modelData.when; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
                }
            }

            Gap {
                message: qsTr("Your node's own log (what it sent, its fees, when it was last seen) needs the operator node, which does not exist yet; Basecamp cannot reach a server's Logos core either.")
            }
        }

        Card {
            Layout.alignment: Qt.AlignTop
            title: qsTr("Reserve")
            Field { label: qsTr("Address"); mono: true; copyable: true; labelWidth: 120
                    value: page.vault && page.market ? Z.addressString(page.vault.reserve_address, page.market.source.network) : "" }
            Field { label: qsTr("Held"); labelWidth: 120
                    value: page.vault ? qsTr("%1 XMR in %2 registered outputs").arg(Z.xmr(page.vault.held, 4)).arg(page.vault.live_outputs.length) : "" }
            Field { label: qsTr("Deposit terms"); labelWidth: 120
                    value: page.vault ? qsTr("bond %1 · fee %2").arg(Z.bps(page.vault.terms.bond_bps)).arg(Z.bps(page.vault.terms.operator_fee_bps)) : "" }
        }

        Card {
            Layout.alignment: Qt.AlignTop
            title: qsTr("Needs your owner key")
            subtitle: qsTr("Signed on this device, never on the node. Not in this version: use zxmr_module's submit for now.")
            OwnerAction { title: qsTr("Deposit terms"); value: page.vault ? qsTr("bond %1 · fee %2").arg(Z.bps(page.vault.terms.bond_bps)).arg(Z.bps(page.vault.terms.operator_fee_bps)) : "" }
            OwnerAction { title: qsTr("Add or withdraw collateral"); value: page.vault && page.market ? page.client.collateral(page.market, page.vault.collateral_index, page.vault.collateral) : "" }
            OwnerAction { title: qsTr("Close to deposits or leave"); value: page.vault ? (page.vault.accepting_deposits ? qsTr("open") : qsTr("closed")) : "" }
        }
    }
}
