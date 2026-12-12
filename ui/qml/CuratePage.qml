import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z
import "Curate.js" as C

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
    // The configured account is the market's curator: only then actions are offered.
    readonly property bool canAct: market !== null && client.configured && Z.sameAccount(market.curator, client.account)
    readonly property var vaults: market ? client.marketVaults(market.id) : []
    readonly property var env: ({ now: client.now, names: client.names, meta: client.tokenMeta, oracle: client.oracle })
    readonly property alias dialog: dlg
    // Why the account cannot act here, or "": every action is listed and a
    // greyed-out one says why.
    readonly property string curatorReason: market === null || canAct ? ""
        : !client.configured ? qsTr("Set up the bridge first: Settings holds the account that signs.")
        : qsTr("This app offers it to the market's curator, %1; this account is %2.").arg(Z.short(market.curator)).arg(Z.short(client.account))
    // What the page says with no market.
    property string emptyMessage: qsTr("A curator opens a market with OpenMarket, staking first-loss collateral, and approves its operators.")

    signal marketChosen(int index)

    headerTrailing: CurateMarketPicker { client: page.client; markets: page.markets; picked: page.picked; onChoose: i => page.marketChosen(i) }

    CurateDialog { id: dlg; parent: QQC.Overlay.overlay; client: page.client }

    function ask(spec) { dlg.begin(spec) }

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

    LogosNotice {
        objectName: "notCuratorNotice"
        Layout.fillWidth: true
        visible: page.market !== null && !page.canAct
        severity: LogosNotice.Info
        title: qsTr("This account does not curate market %1").arg(page.market ? page.market.id : "")
        message: page.market ? qsTr("It is curated by %1. Its rules, operators and health are shown as the program holds them; every action is listed, greyed out, and hovering one says why.")
                                   .arg(page.client.nameOf(page.market.curator)) : ""
    }

    LogosStateView {
        objectName: "noMarket"
        Layout.fillWidth: true
        Layout.preferredHeight: 260
        visible: page.market === null
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge") : qsTr("No market on this bridge yet")
        message: page.client.loading ? "" : page.emptyMessage
    }
}
