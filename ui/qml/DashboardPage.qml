import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Operate · Dashboard: every vault this account operates with its state,
// ratio, what it owes against its cap, its collateral, fees earned and
// reserve; the markets where this account waits for approval; Open a vault;
// and whether the reserve wallet is automated. The operator's node, on its
// server, does the duties; Activities lists them.
Item {
    id: view

    required property ZxmrClient client
    property var mine: []
    property bool opening: false
    signal openingRequested(bool on)
    signal vaultOpened()

    StackLayout {
        anchors.fill: parent
        currentIndex: view.opening ? 1 : 0

        Page {
            id: page

            readonly property var market: view.mine.length > 0 ? view.client.market(view.mine[0].market) : null
            // The markets where this account is approved or waits for approval, without a vault yet.
            readonly property var waiting: view.client.markets.map(m => ({ market: m, o: Z.opening(m, view.client.vaults, view.client.account, view.client.now) }))
                                              .filter(x => x.o.state === "approved" || x.o.state === "pending")

            title: qsTr("Dashboard")
            subtitle: view.mine.length > 0 ? qsTr("Operated as %1. Your node does the day-to-day work; this page watches your vaults.").arg(view.client.nameOf(view.client.account))
                                           : qsTr("Vaults this account operates.")

            headerTrailing: LogosButton {
                objectName: "openVaultButton"
                visible: view.mine.length > 0 || page.waiting.length > 0
                text: qsTr("Open a vault")
                onClicked: view.openingRequested(true)
            }

            LogosStateView {
                objectName: "noVaultState"
                Layout.fillWidth: true
                Layout.preferredHeight: 260
                visible: view.mine.length === 0
                kind: view.client.loading ? LogosStateView.Loading : LogosStateView.Empty
                title: view.client.loading ? qsTr("Reading the bridge") : qsTr("This account operates no vault")
                message: view.client.loading ? "" : qsTr("A market's curator approves an operator; the operator then locks collateral and proves, with its reserve wallet, that the reserve address is its own. Its node then runs the vault's duties.")
                rightActions: [
                    LogosButton {
                        objectName: "openVaultLink"
                        visible: !view.client.loading
                        variant: LogosButton.Variant.Primary
                        text: qsTr("Open a vault")
                        onClicked: view.openingRequested(true)
                    }
                ]
            }

            Repeater {
                model: view.mine
                delegate: Card {
                    required property var modelData
                    readonly property var market: view.client.market(modelData.market)
                    readonly property var st: Z.vaultState(modelData)
                    readonly property real ratio: market ? (Z.vaultRatio(modelData, market) ?? NaN) : NaN
                    readonly property var spec: market ? market.collaterals[modelData.collateral_index].spec : null
                    readonly property var approval: market ? market.approvals[Z.hex(modelData.operator)] : null
                    objectName: "vaultCard" + modelData.id
                    title: qsTr("Vault %1 · market %2").arg(modelData.id).arg(modelData.market)
                    trailing: Tone { objectName: "vaultState" + modelData.id; text: st.text; tone: st.tone }

                    LogosCardGrid {
                        Layout.fillWidth: true
                        LogosStatCard {
                            label: qsTr("Collateral ratio")
                            value: Z.ratioText(ratio)
                            caption: spec ? qsTr("Secure %1 · liquidation %2").arg(Z.bps(spec.secure_ratio_bps)).arg(Z.bps(spec.liquidation_ratio_bps)) : ""
                            valueColor: isNaN(ratio) || !spec ? Theme.palette.text
                                      : ratio * 10000 < Z.num(spec.liquidation_ratio_bps) ? Theme.palette.error
                                      : ratio * 10000 < Z.num(spec.secure_ratio_bps) ? Theme.palette.warning : Theme.palette.success
                        }
                        LogosStatCard {
                            label: qsTr("Issued / cap")
                            value: Z.xmr(modelData.issued, 2) + " / " + (approval ? Z.xmr(approval.cap, 0) : "—") + " XMR"
                            caption: qsTr("Owes %1 XMR · free %2 XMR").arg(Z.xmr(Z.vaultOwed(modelData), 2)).arg(Z.xmr(Z.vaultCapacity(modelData, market), 2))
                        }
                        LogosStatCard {
                            label: qsTr("Collateral")
                            value: market ? view.client.collateral(market, modelData.collateral_index, modelData.collateral) : ""
                            caption: {
                                const p = Z.priceOf(market, modelData.collateral_index)
                                return p ? qsTr("XMR at %1, price %2 old").arg(view.client.collateral(market, modelData.collateral_index, p.collateral_per_xmr))
                                                                        .arg(Z.duration(view.client.now - Z.num(p.updated_at)))
                                         : qsTr("No price yet")
                            }
                        }
                        LogosStatCard {
                            objectName: "feesStat" + modelData.id
                            label: qsTr("Fees earned")
                            value: market ? view.client.collateral(market, modelData.collateral_index, Z.feesEarned(modelData, view.client.deposits)) : ""
                            caption: qsTr("From the deposits it minted; paid to your account")
                        }
                    }
                    Field { label: qsTr("Reserve"); mono: true; copyable: true; labelWidth: 120
                            value: market ? Z.addressString(modelData.reserve_address, market.source.network) : "" }
                    Field { label: qsTr("Reserve holds"); labelWidth: 120
                            value: qsTr("%1 XMR in %2 registered outputs").arg(Z.xmr(modelData.held, 4)).arg(modelData.live_outputs.length) }
                    Field { objectName: "vaultTerms" + modelData.id; label: qsTr("Deposit terms"); labelWidth: 120
                            value: qsTr("bond %1 · fee %2").arg(Z.bps(modelData.terms.bond_bps)).arg(Z.bps(modelData.terms.operator_fee_bps)) }
                }
            }

            Card {
                objectName: "waitingCard"
                visible: page.waiting.length > 0
                title: qsTr("Waiting to open")
                subtitle: qsTr("Markets whose curator approved this account, or proposed to. A vault opens once the approval is in force.")
                Repeater {
                    model: page.waiting
                    delegate: RowLayout {
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: Theme.spacing.medium
                        Tone {
                            Layout.alignment: Qt.AlignTop
                            text: modelData.o.state === "approved" ? qsTr("Approved") : qsTr("Pending approval")
                            tone: modelData.o.state === "approved" ? "ok" : "wait"
                        }
                        LogosText {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: qsTr("Market %1 · %2").arg(modelData.market.id).arg(Z.openingText(modelData.o, view.client.now))
                        }
                    }
                }
            }

            GridLayout {
                Layout.fillWidth: true
                visible: view.mine.length > 0
                columns: 1
        Card {
            id: auto
            objectName: "automationCard"
            title: qsTr("Reserve wallet")

            // zxmr_module's wallet_automation(): the grant the wallet's owner
            // made in the Monero wallet app (monero_wallet_backend, testnet).
            readonly property var a: view.client.automation
            readonly property var grant: a && a.grants && a.grants.length > 0
                                         ? (a.grants.find(g => g.open) || a.grants[0]) : null
            readonly property bool hot: grant !== null
            readonly property var manage: view.client.walletApp

            trailing: Tone {
                objectName: "automationBadge"
                text: auto.hot ? qsTr("Hot · automated by %1").arg(auto.grant.module) : qsTr("Not automated")
                tone: auto.hot ? (auto.grant.open ? "ok" : "wait") : "bad"
            }

            LogosText {
                objectName: "automationLead"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.weight: Theme.typography.weightMedium
                text: auto.hot ? qsTr("Your node does the reserve's duties on %1, without your password.").arg(auto.grant.wallet)
                               : qsTr("Not automated: duties need you.")
            }
            LogosText {
                objectName: "automationText"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                text: {
                    const p = page.market ? page.market.params : null
                    const ki = p ? Z.duration(p.key_image_period) : "?", red = p ? Z.duration(p.redemption_period) : "?"
                    if (auto.hot) {
                        const what = auto.grant.scope === "duties+payouts"
                            ? qsTr("its duties without your password (view key, transaction keys, outputs and key images, spend-key signatures), and it may send the payouts it builds")
                            : qsTr("its duties without your password: the view key, transaction keys, outputs and key images, and spend-key signatures")
                        return qsTr("Wallet %1 is hot: %2 does %3. Its funds are at risk from that module: testnet only.")
                               .arg(auto.grant.wallet).arg(auto.grant.module).arg(what)
                    }
                    return qsTr("Each key image is due %1 after a deposit is proven, each redemption %2 after it is asked; without automation zxmr_module needs the reserve wallet's password for each, so you do them yourself, in time, or the vault defaults and users are paid from its collateral, with the penalty.")
                           .arg(ki).arg(red)
                }
            }
            Field {
                visible: auto.hot
                label: qsTr("Grant"); labelWidth: 120
                value: !auto.hot ? "" : [auto.grant.open ? qsTr("open now, so it acts") : qsTr("closed: open it in the Monero wallet app, or the node cannot act"),
                                         auto.grant.expiresAt ? qsTr("ends %1").arg(Qt.formatDateTime(new Date(Z.num(auto.grant.expiresAt) * 1000), "ddd d MMM hh:mm")) : qsTr("no end set")].join(" · ")
                valueColor: auto.hot && !auto.grant.open ? Theme.palette.warning : Theme.palette.text
            }
            LogosText {
                objectName: "automationUnavailable"
                Layout.fillWidth: true
                visible: !auto.hot && (view.client.automationError !== "" || (auto.a !== null && !auto.a.available))
                text: view.client.automationError !== ""
                      ? qsTr("zxmr_module could not say (%1).").arg(view.client.automationError)
                      : qsTr("The Monero wallet backend here offers no automation (it needs marclawclaw's fork, branch automation).")
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            LogosButton {
                objectName: "manageWalletButton"
                Layout.fillWidth: true
                text: auto.hot ? qsTr("Revoke in the Monero wallet app") : qsTr("Grant in the Monero wallet app")
                enabled: view.client.backendReady
                onClicked: view.client.manageWallets()
            }
            LogosText {
                Layout.fillWidth: true
                text: auto.manage && auto.manage.state === "failed"
                      ? qsTr("The Monero wallet app did not open (%1).").arg(auto.manage.error)
                      : qsTr("zXMR never grants or revokes automation itself: the wallet app asks you, on the wallet you open there, and shows it as hot.")
                color: auto.manage && auto.manage.state === "failed" ? Theme.palette.error : Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
        }
            }
        }

        OpenVaultPage {
            client: view.client
            onVaultOpened: view.vaultOpened()
            onBackRequested: view.openingRequested(false)
        }
    }
}
