import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// What each Curate page shares: the market it shows, whether the configured
// account may act on it (and, if not, the reason every action carries), the
// confirmation dialog, and the notice and empty state. Curate's pages extend
// it; no other role's page does.
Page {
    id: page

    required property ZxmrClient client
    property var markets: []
    property int picked: 0
    property var market: null
    // The curator's account (chosen at the top of the page) is the market's curator: only then actions are offered.
    readonly property bool canAct: market !== null && client.configured && client.hasRole("curator") && Z.sameAccount(market.curator, client.curatorAccount)
    readonly property var vaults: market ? client.marketVaults(market.id) : []
    // What the module derives of the market (curate_view): pending changes, parameters as
    // texts, health, operators, duties, activity, fees. null until its answer is in, and
    // while it is another market's: a page shows nothing rather than another's. CurateView
    // asks it once for its pages.
    property var view: null
    readonly property alias dialog: dlg
    // Why the account can send nothing here, or "": every action is listed, greyed out
    // for it, and the page says why once (the notices at its top, not under each button).
    readonly property string curatorReason: market === null ? ""
        : !client.configured ? qsTr("Set up the bridge first: Settings holds the bridge's program.")
        : canAct || !client.hasRole("curator") ? client.roleReason("curator", ["propose"])
        : qsTr("Only the market's curator, %1, can do this. This account is %2.").arg(client.nameOf(market.curator, market.curatorAddress)).arg(client.nameOf(client.curatorAccount))
    // Why no change may be proposed now (the timelock holds the most it may), or "".
    readonly property string proposeReason: curatorReason !== "" ? curatorReason : view ? view.proposeReason : ""
    // Why a market cannot be opened now, or "".
    readonly property string openReason: !client.configured ? qsTr("Set up the bridge first: Settings holds the bridge's program.")
        : client.roleReason("curator", ["create_token", "open_market"])
    // The market as a page names it: "zXMR-EMB (market 1)".
    readonly property string marketName: market ? qsTr("%1 (market %2)").arg(client.symbolOf(market.id)).arg(market.id) : ""
    // The page has actions on the market (the Dashboard has none).
    property bool acts: true
    // This account curates no market and has not asked to look at another's (CurateView).
    property bool curatesNone: false
    // What the page says with no market.
    property string emptyMessage: qsTr("A curator opens a market, locks a first-loss stake and approves its operators.")

    signal browseRequested()
    signal openMarketRequested()
    signal marketChosen(int index)

    headerTrailing: CurateMarketPicker { client: page.client; markets: page.markets; picked: page.picked; onChoose: i => page.marketChosen(i) }

    CurateDialog { id: dlg; parent: QQC.Overlay.overlay; client: page.client }

    function ask(spec) { dlg.begin(spec) }

    // The question of an instruction (curate_plan) for `action` on this market, with its arguments.
    function planRequest(action, args) { return { method: "curate_plan", args: [action, market.id, args] } }

    // The feeds a form offers for a collateral's price: those of `token` (an id), or every
    // feed without one. The first entry is no choice, so none is taken unasked.
    function feedOptions(token, current, none) {
        const feeds = token === undefined ? client.feeds : token === "" ? [] : Z.feedsFor(client.oracle, token)
        return [{ value: "", label: token === "" && none ? none : feeds.length === 0 ? qsTr("No feed yet: create one on Relay · Oracle") : qsTr("Choose a price feed") }]
            .concat(feeds.map(f => ({ value: Z.hex(f.account), label: Z.feedLabel(f, client.tokenMeta) + (Z.hex(f.account) === Z.hex(current) ? qsTr(" (now)") : "") })))
    }

    function unitsHint(index) {
        const meta = client.tokenOf(market.collaterals[index].spec.token)
        return meta && meta.decimals !== undefined ? qsTr("In %1.").arg(meta.symbol || qsTr("the token")) : qsTr("In the token's smallest units: this app does not know its decimals.")
    }

    function priceText(index) {
        const p = Z.priceOf(market, index)
        if (!p) return qsTr("no price yet")
        return qsTr("%1 per XMR, %2 old").arg(client.collateral(market, index, p.collateral_per_xmr)).arg(Z.duration(client.now - Z.num(p.updated_at)))
    }

    // The one place the page says why its actions are greyed out.
    LogosNotice {
        objectName: "cannotSendNotice"
        Layout.fillWidth: true
        visible: page.acts && page.canAct && page.curatorReason !== ""
        severity: LogosNotice.Warning
        title: qsTr("Nothing can be sent now")
        message: page.curatorReason
    }
    LogosNotice {
        objectName: "notCuratorNotice"
        Layout.fillWidth: true
        visible: page.market !== null && !page.canAct && client.hasRole("curator")
        severity: LogosNotice.Info
        title: qsTr("You don't curate %1").arg(page.marketName)
        message: page.market ? qsTr("%1 does.")
                                   .arg(page.client.nameOf(page.market.curator, page.market.curatorAddress)) : ""
    }

    // An account that curates nothing starts here, not in another curator's market.
    Card {
        objectName: "curatesNoneCard"
        visible: page.curatesNone && !page.client.loading
        title: qsTr("You don't curate a market yet")
        subtitle: qsTr("Open one and you become its curator: you choose what it takes as collateral and the price feeds that value it, lock a first-loss stake, and approve its operators.")
        ActionRow {
            ActionButton {
                objectName: "openFirstMarket"
                text: qsTr("Open a market")
                primary: true
                reason: page.openReason
                onClicked: page.openMarketRequested()
            }
            ActionButton {
                objectName: "browseMarkets"
                text: qsTr("Look at a market someone else curates")
                visible: page.client.markets.length > 0
                onClicked: page.browseRequested()
            }
        }
    }

    LogosStateView {
        objectName: "noMarket"
        Layout.fillWidth: true
        Layout.preferredHeight: 260
        visible: page.market === null && page.client.loading
        kind: LogosStateView.Loading
        title: qsTr("Reading the bridge")
    }
}
