import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Curate.js" as C

// Curate · Dashboard: the market at a glance: supply, backing, the curator's
// stake and what the fee has paid, the market's activity (newest first), its
// health and what is fixed for its life. Opening a market is here too.
CuratePage {
    id: page

    readonly property var backing: market ? Z.marketBacking(market, vaults) : null
    readonly property var hl: market ? C.health(market, vaults, client.now) : null
    readonly property var fees: market ? C.feesEarned(market, vaults, client.deposits) : []
    readonly property var feed: market ? C.activity(market, vaults, client.deposits, client.redemptions, client.now, env) : []
    property bool allActivity: false
    readonly property alias openButton: openButton

    title: market ? qsTr("Dashboard · market %1 · %2").arg(market.id).arg(client.symbolOf(market.id)) : qsTr("Dashboard")
    subtitle: market ? qsTr("The market as the program holds it: what is issued and backing it, your stake, the fees it has paid you, and what happened lately.")
                     : qsTr("Markets this account curates.")

    function feesText() {
        if (!market || fees.length === 0) return qsTr("Nothing yet")
        return fees.map(f => client.collateral(market, f.index, f.amount)).join(" + ")
    }

    function openMarket() {
        const att = client.attestation
        const check = client.attestationCheck
        const network = att && att.chain ? att.chain.network : ""
        const fields = [
            { heading: qsTr("The attestation the market trusts") },
            { key: "program", label: qsTr("Attestation program (64 hex digits)"), value: client.attestationProgram,
              hint: !check ? qsTr("Prefilled from Settings. No program check has been read for it.")
                  : check.ok ? qsTr("Prefilled from Settings. Program check: verified, the reviewed build, immutable.")
                  : qsTr("Prefilled from Settings. Program check: %1").arg(check.reason || check.code) },
            { key: "image", label: qsTr("Its image id (64 hex digits)"), value: check && check.imageId ? check.imageId : "",
              hint: qsTr("As its deployer published it: no program can check it. It is fixed for the market's life.") },
            { key: "network", label: qsTr("Monero network"), value: network, hint: qsTr("Mainnet, Stagenet or Testnet: the attestation's own.") },
            { key: "cap", label: qsTr("Exposure cap"), suffix: "XMR", hint: qsTr("The most zXMR this attestation may back over all its markets. Empty for none. Fixed for the market's life.") },
            { heading: qsTr("Collateral") }
        ]
        for (let n = 1; n <= 2; ++n) {
            fields.push({ key: "c" + n + "_token", label: qsTr("Collateral %1: token (64 hex digits)").arg(n),
                          hint: n === 1 ? qsTr("LEZ's native token is 64 zeros. Collateral 1 is the first-loss stake's token unless you say otherwise below.") : qsTr("Empty for no second collateral.") },
                        { key: "c" + n + "_feed", label: qsTr("Collateral %1: price feed (account, 64 hex digits)").arg(n), value: n === 1 ? client.account : "",
                          hint: n === 1 ? qsTr("Prefilled with your account: only the feed sets the token's price.") : "" },
                        { key: "c" + n + "_secure", label: qsTr("Collateral %1: secure ratio").arg(n), suffix: "%", value: n === 1 ? "150" : "150" },
                        { key: "c" + n + "_liq", label: qsTr("Collateral %1: liquidation ratio").arg(n), suffix: "%", value: "120" })
        }
        fields.push({ heading: qsTr("Your first-loss stake") },
                    { key: "stake_in", label: qsTr("Held in collateral (1 or 2)"), value: "1" },
                    { key: "stake", label: qsTr("Stake"), hint: qsTr("In the token's units: it is locked from your account when the market opens.") })
        C.PARAMS.forEach(g => {
            fields.push({ heading: g.group })
            g.items.forEach(f => fields.push({ key: "p_" + f.key, label: f.label, suffix: C.paramSuffix(f), hint: f.help,
                                                value: C.paramInput(f, C.DEFAULT_PARAMS[f.key]) }))
        })
        ask({
            title: qsTr("Open a market"),
            intro: qsTr("You become its curator. Everything here is fixed or can be changed later: the attestation, its exposure cap and a listing's ratios never change; the parameters change on the timelock."),
            fields: fields,
            plan: (v, e, extra) => C.planOpenMarket(v, Object.assign({}, e, { source: Z.hex(v.program) === client.attestationProgram ? C.sourceOf(client.attestation) : null }), extra || null),
            resolve: (v, done) => {
                const cap = String(v.cap || "").trim()
                client.attestationChoice(Z.hex(v.program), Z.hex(v.image), cap === "" ? "" : Z.parseXmr(cap), (err, choice) => done(err, choice))
            }
        })
    }

    RowLayout {
        Layout.fillWidth: true
        ActionButton {
            id: openButton
            objectName: "openMarket"
            text: qsTr("Open a market")
            reason: !page.client.configured ? qsTr("Set up the bridge first: Settings holds the account that signs.")
                  : page.client.attestationProgram === "" ? qsTr("Set the attestation program in Settings first: a market trusts one.") : ""
            onClicked: page.openMarket()
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Anyone may open a market; whoever does curates it.")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    LogosCardGrid {
        Layout.fillWidth: true
        visible: page.market !== null
        LogosStatCard {
            label: qsTr("Supply")
            value: page.market ? Z.xmr(page.market.supply, 1) : ""
            caption: page.market ? qsTr("%1 across %2 vaults").arg(page.client.symbolOf(page.market.id)).arg(page.vaults.filter(v => Z.tag(v.status) === "Active").length) : ""
        }
        LogosStatCard {
            label: qsTr("Backing")
            value: page.backing === null ? qsTr("No price") : Z.ratioText(page.backing)
            caption: qsTr("Collateral plus your stake")
        }
        LogosStatCard {
            label: qsTr("First-loss stake")
            value: page.market ? page.client.collateral(page.market, page.market.stake_index, page.market.stake) : ""
            caption: page.market ? qsTr("At least %1 of supply").arg(Z.bps(page.market.params.min_stake_bps)) : ""
        }
        LogosStatCard {
            objectName: "feesStat"
            label: qsTr("Fees earned")
            value: page.feesText()
            caption: page.market ? qsTr("Curator fee %1, paid at each mint").arg(Z.bps(page.market.params.curator_fee_bps)) : ""
        }
    }

    Card {
        objectName: "activityCard"
        visible: page.market !== null
        title: qsTr("Activity")
        subtitle: qsTr("What the records hold for this market, newest first: vaults, deposits, redemptions and your changes still on the timelock. An executed or cancelled change is no longer in them.")

        LogosText {
            visible: page.feed.length === 0
            text: qsTr("Nothing yet.")
            color: Theme.palette.textTertiary
        }
        Repeater {
            model: page.allActivity ? page.feed : page.feed.slice(0, 10)
            delegate: RowLayout {
                id: arow
                required property var modelData
                objectName: "activity_" + modelData.id
                Layout.fillWidth: true
                spacing: Theme.spacing.medium
                LogosText {
                    Layout.preferredWidth: 56
                    Layout.alignment: Qt.AlignTop
                    text: "#" + arow.modelData.id
                    color: Theme.palette.textTertiary
                    font.family: Theme.typography.mono
                }
                LogosText {
                    Layout.fillWidth: true
                    text: arow.modelData.text
                    wrapMode: Text.Wrap
                    color: arow.modelData.tone === "bad" ? Theme.palette.error : arow.modelData.tone === "wait" ? Theme.palette.warning : Theme.palette.text
                }
            }
        }
        LogosButton {
            objectName: "moreActivity"
            visible: page.feed.length > 10
            compact: true
            text: page.allActivity ? qsTr("Show the latest 10") : qsTr("Show all %1").arg(page.feed.length)
            onClicked: page.allActivity = !page.allActivity
        }
    }

    // ── Health ──────────────────────────────────────────────────────────
    Card {
        id: health
        objectName: "healthCard"
        visible: page.market !== null
        title: qsTr("Health")
        subtitle: qsTr("Read from the records on LEZ: what would stop deposits, delay a liquidation or make a deadline wait.")

        readonly property var stake: page.hl ? page.hl.stake : null
        readonly property var counts: page.hl ? page.hl.vaults : null
        readonly property var attested: page.market && Z.hex(page.market.source.program) === page.client.attestationProgram
                                        && page.client.attestation && page.client.attestation.chain ? page.client.attestation.chain : null
        readonly property real lag: attested ? page.client.now - Z.num(attested.tip.timestamp) * 1000 : 0
        readonly property bool behind: attested !== null && lag > Z.num(page.market.params.max_chain_lag)
        readonly property var check: page.market ? Z.marketCheckLine(page.client.marketCheck(page.market.id), page.client.attestationCheck) : null

        EditRow {
            objectName: "healthBacking"
            label: qsTr("Backing")
            value: page.backing === null ? qsTr("No price: it cannot be computed") : Z.ratioText(page.backing)
            tone: page.backing === null ? "wait" : page.backing < 1 ? "bad" : "ok"
            help: qsTr("Active vaults' collateral plus your stake, over the supply, at the feeds' prices.")
        }
        EditRow {
            objectName: "healthStake"
            label: qsTr("First-loss stake")
            readonly property var s: health.stake
            value: !s ? "" : s.state === "none" ? qsTr("Nothing to cover yet: no supply")
                 : s.state === "noprice" ? qsTr("No price for the stake's token: the minimum cannot be checked")
                 : s.state === "ok" ? qsTr("Covers the minimum: %1 of %2").arg(page.client.collateral(page.market, page.market.stake_index, s.have)).arg(page.client.collateral(page.market, page.market.stake_index, s.needed))
                 : qsTr("Below the minimum: %1 of %2. The market takes no deposits until it is added to.").arg(page.client.collateral(page.market, page.market.stake_index, s.have)).arg(page.client.collateral(page.market, page.market.stake_index, s.needed))
            tone: !s ? "" : s.state === "ok" ? "ok" : s.state === "short" ? "bad" : s.state === "noprice" ? "wait" : ""
        }
        Repeater {
            model: page.market ? page.hl.prices.filter(p => page.market.collaterals[p.index] && !page.market.collaterals[p.index].retired) : []
            delegate: EditRow {
                required property var modelData
                objectName: "healthPrice" + modelData.index
                label: qsTr("Price of %1").arg(page.client.collateralName(page.market, modelData.index))
                value: modelData.state === "none" ? qsTr("No price yet: its vaults cannot take deposits")
                     : page.priceText(modelData.index) + (modelData.state === "stale" ? qsTr(" · older than the %1 the market accepts: deposits and liquidations wait for a new price").arg(Z.duration(page.market.params.max_price_age)) : "")
                tone: modelData.state === "fresh" ? "ok" : "wait"
            }
        }
        EditRow {
            objectName: "healthVaults"
            label: qsTr("Vaults")
            readonly property var c: health.counts
            value: !c ? "" : qsTr("%1 taking deposits or active · %2 winding down · %3 liquidated").arg(c.active).arg(c.winding).arg(c.liquidated)
        }
        EditRow {
            objectName: "healthRatios"
            label: qsTr("Collateral ratios")
            readonly property var c: health.counts
            value: !c ? "" : c.belowLiquidation > 0 ? qsTr("%1 below the liquidation ratio, %2 below the secure ratio").arg(c.belowLiquidation).arg(c.belowSecure)
                 : c.belowSecure > 0 ? qsTr("%1 below the secure ratio (no deposits, none to liquidate)").arg(c.belowSecure) : qsTr("All at or above the secure ratio")
            tone: !c ? "" : c.belowLiquidation > 0 ? "bad" : c.belowSecure > 0 ? "wait" : "ok"
        }
        EditRow {
            objectName: "healthDue"
            label: qsTr("Duties due")
            readonly property var c: health.counts
            value: !c ? "" : c.due === 0 ? qsTr("None: every vault's next action is still ahead") : qsTr("%1 due now: see the next actions on the Operators page").arg(c.due)
            tone: !c ? "" : c.due > 0 ? "bad" : "ok"
        }
        EditRow {
            objectName: "healthChain"
            visible: health.attested !== null
            label: qsTr("Attestation chain")
            value: health.attested === null ? "" : health.behind
                   ? qsTr("Behind: the tip was mined %1 ago, more than the %2 the market allows. Deadlines that wait for Monero evidence are paused until it catches up.").arg(Z.duration(health.lag)).arg(Z.duration(page.market.params.max_chain_lag))
                   : qsTr("Caught up: the tip was mined %1 ago (it counts as behind after %2).").arg(Z.duration(health.lag)).arg(Z.duration(page.market.params.max_chain_lag))
            tone: health.behind ? "wait" : "ok"
        }
        EditRow {
            objectName: "healthCheck"
            label: qsTr("Verification")
            value: health.check ? health.check.text : ""
            tone: health.check ? health.check.tone : ""
            help: qsTr("Whether the market reads the attestation the app verified: the reviewed build, immutable.")
        }
    }

    // ── Fixed for the market's life ─────────────────────────────────────
    Card {
        id: fixed
        objectName: "fixedCard"
        visible: page.market !== null
        title: qsTr("Fixed for the market's life")
        subtitle: qsTr("The Monero chain state the market trusts and its exposure cap are its trust model: holders and operators rely on them, so no instruction changes them. A market moves to another attestation by being replaced with a new one.")

        readonly property var src: page.market ? page.market.source : null

        Field { label: qsTr("Monero network"); value: fixed.src ? fixed.src.network : "" }
        Field { label: qsTr("Attestation program"); mono: true; copyable: true; value: fixed.src ? Z.hex(fixed.src.program) : "" }
        Field { label: qsTr("Attestation config hash"); mono: true; copyable: true; value: fixed.src ? Z.hex(fixed.src.config) : "" }
        Field { label: qsTr("Attestation image id"); mono: true; copyable: true; value: fixed.src ? Z.hex(fixed.src.image_id) : "" }
        Field { label: qsTr("Proof of work"); value: fixed.src ? Z.tag(fixed.src.pow) : "" }
        Field {
            objectName: "exposureCap"
            label: qsTr("Exposure cap")
            value: !fixed.src ? "" : fixed.src.exposure_cap === null || fixed.src.exposure_cap === undefined ? qsTr("None: the attestation backs as much zXMR as its markets issue")
                 : qsTr("%1 XMR of zXMR on this attestation, over all its markets").arg(Z.xmr(fixed.src.exposure_cap, 2))
        }
        Field { label: qsTr("Fork bound"); value: fixed.src ? qsTr("%1 blocks").arg(fixed.src.max_fork_depth) : "" }
        Field {
            label: qsTr("Evidence kept")
            value: fixed.src ? qsTr("%1 blocks (%2)").arg(fixed.src.retention).arg(Z.duration(Z.num(fixed.src.retention) * Z.num(fixed.src.block_time))) : ""
        }
    }

}
