import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Operate · Dashboard: every vault this account operates with its state,
// ratio, what it owes against its cap, its collateral, fees earned and
// reserve; where the curator's approval of each stands (an operator registers
// first and is approved after: "Waiting for the curator's approval", "Approval
// proposed, takes effect at …", "Approved, taking deposits", which zxmr_module
// says: operate_view); "Withdraw and close" for a vault that still waits, which
// gives all its collateral back at once; Open a vault; and whether the reserve
// wallet is automated: your node then registers key images. Activities lists the duties.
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
            // What zxmr_module says of each vault's approval (operate_view), by vault id.
            readonly property var answer: operate.result
            // Why no vault can be opened now.
            readonly property string openReason: view.client.roleReason("operator", ["register_vault"])
            property bool closing: false
            property string closeError: ""

            OperateQuery {
                id: operate
                client: view.client
                followsClock: true
                request: view.mine.length > 0 ? { method: "operate_view", args: [{ account: view.client.operatorAccount }] } : null
            }

            function closeVault(id) {
                closing = true
                closeError = ""
                view.client.submit("close_vault", { op: "close_vault", vault: id }, [], function (err) {
                    closing = false
                    if (err) closeError = err
                })
            }

            title: qsTr("Dashboard")
            subtitle: view.mine.length > 0 ? qsTr("Operated as %1. Your node does the day-to-day work; this page watches your vaults.").arg(view.client.nameOf(view.client.operatorAccount))
                                           : qsTr("Vaults this account operates.")

            headerTrailing: ActionButton {
                objectName: "openVaultButton"
                visible: view.mine.length > 0
                reason: page.openReason
                text: qsTr("Open a vault")
                onClicked: view.openingRequested(true)
            }

            LogosStateView {
                objectName: "noVaultState"
                Layout.fillWidth: true
                Layout.preferredHeight: 260
                visible: view.mine.length === 0
                kind: view.client.loading ? LogosStateView.Loading : LogosStateView.Empty
                title: view.client.loading ? qsTr("Reading the bridge") : view.client.setup === "wallet_closed" ? qsTr("Your LEZ wallet is locked")
                     : qsTr("This account operates no vault")
                message: view.client.loading ? "" : page.openReason !== "" ? page.openReason : qsTr("An operator locks collateral in a market and proves, with its reserve wallet, that the reserve address is its own. The market's curator approves it after; its vault then takes deposits, and its node runs the vault's duties.")
                rightActions: [
                    LogosButton {
                        objectName: "openVaultLink"
                        visible: !view.client.loading
                        enabled: page.openReason === ""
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
                    readonly property bool approved: market ? Z.approved(market, modelData.operator) : false
                    objectName: "vaultCard" + modelData.id
                    title: qsTr("Vault %1 · market %2").arg(modelData.id).arg(modelData.market)
                    // Only a state that needs a look is coloured: "Active" is just said.
                    trailing: Tone { objectName: "vaultState" + modelData.id; text: st.text; tone: st.tone === "ok" ? "info" : st.tone }
                    // Where the curator's approval stands, as the module says it ("" for a vault that winds down).
                    readonly property var ov: page.answer && page.answer.vaults ? (page.answer.vaults[modelData.id] || null) : null

                    // Captions stay short (a card elides one line); the rest is in the rows below.
                    LogosCardGrid {
                        Layout.fillWidth: true
                        LogosStatCard {
                            label: qsTr("Collateral ratio")
                            value: Z.ratioText(ratio)
                            caption: spec ? qsTr("Secure ratio %1").arg(Z.bps(spec.secure_ratio_bps)) : ""
                            valueFontSizeMode: Text.HorizontalFit
                            // Coloured only when it needs a look.
                            valueColor: isNaN(ratio) || !spec ? Theme.palette.text
                                      : ratio * 10000 < Z.num(spec.liquidation_ratio_bps) ? Theme.palette.error
                                      : ratio * 10000 < Z.num(spec.secure_ratio_bps) ? Theme.palette.warning : Theme.palette.text
                        }
                        LogosStatCard {
                            label: qsTr("Issued / most per operator")
                            value: Z.xmr(modelData.issued, 2) + " / " + (approved ? Z.xmr(market.params.max_per_operator, 0) : "—") + " XMR"
                            caption: qsTr("%1 XMR still free").arg(Z.xmr(Z.vaultCapacity(modelData, market), 2))
                            valueFontSizeMode: Text.HorizontalFit
                        }
                        LogosStatCard {
                            label: qsTr("Collateral")
                            value: market ? view.client.collateral(market, modelData.collateral_index, modelData.collateral) : ""
                            caption: {
                                const p = Z.priceOf(market, modelData.collateral_index)
                                return p ? qsTr("Priced %1 ago").arg(Z.duration(view.client.now - Z.num(p.updated_at))) : qsTr("No price yet")
                            }
                            valueFontSizeMode: Text.HorizontalFit
                        }
                        LogosStatCard {
                            objectName: "feesStat" + modelData.id
                            label: qsTr("Fees earned")
                            value: market ? view.client.collateral(market, modelData.collateral_index, Z.feesEarned(modelData, view.client.deposits)) : ""
                            caption: qsTr("Paid to your account")
                            valueFontSizeMode: Text.HorizontalFit
                        }
                    }
                    Tone {
                        objectName: "vaultApproval" + modelData.id
                        Layout.fillWidth: true
                        visible: ov !== null && ov.line !== ""
                        wrapMode: Text.Wrap
                        text: ov ? ov.line : ""
                        tone: ov ? ov.tone : "info"
                    }
                    // A vault that waits for approval has issued nothing: it closes at once and all
                    // its collateral comes back. Listed for every vault, greyed with why where it cannot.
                    ConfirmButton {
                        objectName: "withdrawAndClose" + modelData.id
                        client: view.client
                        role: "operator"
                        spend: [{ spend: "close_vault" }]
                        visible: ov !== null
                        text: ov ? ov.close.text : ""
                        busy: page.closing
                        detail: ov ? ov.close.detail : ""
                        reason: ov ? ov.close.reason : ""
                        onConfirmed: page.closeVault(Z.num(modelData.id))
                    }
                    LogosText {
                        objectName: "closeError" + modelData.id
                        Layout.fillWidth: true
                        visible: page.closeError !== ""
                        text: page.closeError
                        color: Theme.palette.error
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    Field { label: qsTr("Owes"); labelWidth: 120
                            value: qsTr("%1, with deposits in progress").arg(Z.xmrAmount(Z.vaultOwed(modelData), 2)) }
                    Field { label: qsTr("Liquidated"); labelWidth: 120
                            value: spec ? qsTr("below %1").arg(Z.bps(spec.liquidation_ratio_bps)) : "" }
                    Field { label: qsTr("Price"); labelWidth: 120
                            value: {
                                const p = Z.priceOf(market, modelData.collateral_index)
                                return p ? qsTr("1 XMR = %1").arg(view.client.collateral(market, modelData.collateral_index, p.collateral_per_xmr)) : qsTr("No price yet")
                            } }
                    Field { objectName: "vaultReserve" + modelData.id; label: qsTr("Reserve"); mono: true; copyable: true; labelWidth: 120
                            readonly property string full: market ? Z.addressString(modelData.reserve_address, market.source.network) : ""
                            value: Z.short(full, 8)
                            copyValue: full }
                    Field { label: qsTr("Reserve holds"); labelWidth: 120
                            value: qsTr("%1, counted by the bridge in %2 outputs").arg(Z.xmrAmount(modelData.held, 4)).arg(modelData.live_outputs.length) }
                    Field { objectName: "vaultTerms" + modelData.id; label: qsTr("Deposit terms"); labelWidth: 120
                            value: qsTr("bond %1 · fee %2").arg(Z.bps(modelData.terms.bond_bps)).arg(Z.bps(modelData.terms.operator_fee_bps)) }
                }
            }

            Card {
                id: auto
                objectName: "automationCard"
                visible: view.mine.length > 0
                title: qsTr("Reserve wallet")

                // The grant the wallet's owner made in the Monero wallet app.
                readonly property var a: view.client.automation
                readonly property var grant: a && a.grants && a.grants.length > 0
                                             ? (a.grants.find(g => g.open) || a.grants[0]) : null
                readonly property bool hot: grant !== null
                readonly property var manage: view.client.walletApp
                // The reserve this card is about, whose wallet the wallet app is asked to let the node use.
                readonly property string reserve: view.mine.length > 0 && page.market ? Z.addressString(view.mine[0].reserve_address, page.market.source.network) : ""
                readonly property var asked: view.client.automate

                LogosText {
                    objectName: "automationLead"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font.weight: Theme.typography.weightMedium
                    text: auto.hot ? qsTr("Your node registers key images with %1, without your password.").arg(auto.grant.wallet)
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
                        if (auto.hot)
                            return qsTr("It does so for each proven deposit, and your operator account pays the LEZ fee. You pay and prove redemptions in Activities. This is a hot wallet: your node can sign with its keys%1, so its funds are at risk. Keep in it only what the reserve needs; testnet only.")
                                   .arg(auto.grant.scope === "duties+payouts" ? qsTr(" and send the payouts it builds") : "")
                        return qsTr("Each key image is due %1 after a deposit is proven, each redemption %2 after it is asked. Without automation you do them yourself, in time, or the vault defaults and holders are paid from its collateral, with the penalty.")
                               .arg(ki).arg(red)
                    }
                }
                SpendLine {
                    objectName: "automationFee"
                    Layout.fillWidth: true
                    client: view.client
                    spend: [{ spend: "register_deposit_key_image" }]
                    asked: visible
                    words: amount => amount && qsTr("Each key image costs about %1 in LEZ fees at the current price.").arg(amount)
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
                Field {
                    visible: auto.hot
                    label: qsTr("Grant"); labelWidth: 120
                    value: !auto.hot ? "" : [auto.grant.open ? qsTr("open now, so it acts") : qsTr("closed: open it in the Monero wallet app, or your node cannot act"),
                                             auto.grant.until || qsTr("no end date")].join(" · ")
                    valueColor: auto.hot && !auto.grant.open ? Theme.palette.warning : Theme.palette.text
                }
                LogosText {
                    objectName: "automationUnavailable"
                    Layout.fillWidth: true
                    visible: !auto.hot && view.client.automationError !== ""
                    text: qsTr("Your node could not say whether the wallet is automated (%1).").arg(view.client.automationError)
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                // When it ends is the Grant line's, and what that costs the banner's, above: Renew is here too.
                readonly property var expiry: view.client.expiry
                readonly property bool dated: expiry !== null && ["ok", "soon", "urgent", "expired"].indexOf(expiry.state) >= 0
                // What the wallet app answered when asked to let the node use the reserve wallet: only what its status shows is granted.
                Tone {
                    objectName: "automateText"
                    Layout.fillWidth: true
                    visible: auto.asked !== null && auto.asked.text !== ""
                    wrapMode: Text.Wrap
                    text: auto.asked ? auto.asked.text : ""
                    tone: !auto.asked ? "info" : auto.asked.state === "granted" ? "info" : auto.asked.state === "failed" || auto.asked.state === "refused" ? "bad" : "wait"
                }
                ActionRow {
                    reason: view.client.backendReady ? "" : qsTr("The app cannot reach the Monero wallet app right now.")
                    // Granting asks the wallet app for one review (it opens the wallet itself); revoking is its Settings.
                    ActionButton {
                        objectName: "manageWalletButton"
                        primary: !auto.hot
                        text: auto.hot ? qsTr("Revoke in the Monero wallet app")
                              : auto.asked !== null && auto.asked.state !== "asking" && !(auto.asked.fallback === true) ? qsTr("Ask again")
                              : auto.asked !== null && auto.asked.fallback === true ? qsTr("Grant in the Monero wallet app")
                              : qsTr("Let your node use the reserve wallet")
                        reason: auto.hot ? "" : auto.asked !== null && auto.asked.state === "asking" ? qsTr("Waiting for you in the Monero wallet app.")
                              : auto.asked !== null && auto.asked.canAsk === false ? qsTr("Check first whether the last request went through.")
                              : auto.asked !== null && auto.asked.fallback === true ? "" : view.client.cannotAutomate
                        onClicked: auto.hot || (auto.asked !== null && auto.asked.fallback === true) ? view.client.manageWallets() : view.client.automateReserve(auto.reserve)
                    }
                    // Renewing is asking again for the same wallet: the wallet app shows its review, with the end date to choose.
                    ActionButton {
                        objectName: "renewAccessButton"
                        visible: auto.hot && auto.dated && auto.expiry.canRenew
                        text: qsTr("Renew")
                        reason: auto.asked !== null && auto.asked.state === "asking" ? qsTr("Waiting for you in the Monero wallet app.")
                              : auto.asked !== null && auto.asked.canAsk === false ? qsTr("Check first whether the last request went through.") : ""
                        onClicked: view.client.automateWallet(auto.expiry.wallet)
                    }
                    ActionButton {
                        objectName: "reserveCheckGrantButton"
                        visible: !auto.hot && auto.asked !== null && (auto.asked.state === "failed" || auto.asked.state === "unconfirmed")
                        text: qsTr("Check access again")
                        onClicked: view.client.checkAutomation(auto.asked.wallet)
                    }
                }
                LogosText {
                    objectName: "automationAsk"
                    Layout.fillWidth: true
                    visible: !auto.hot
                    text: qsTr("Asked for: duties only. Your node signs what the market asks of an operator. It makes the wallet hot (testnet only).")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                LogosText {
                    Layout.fillWidth: true
                    visible: !!auto.manage && auto.manage.state === "failed"
                    text: auto.manage && auto.manage.state === "failed" ? qsTr("The Monero wallet app did not open (%1).").arg(auto.manage.error) : ""
                    color: Theme.palette.error
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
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
