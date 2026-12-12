import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Use · Markets: every market, with what minting there costs.
Page {
    id: page

    required property ZxmrClient client
    signal marketOpened(int id)

    title: qsTr("Markets")
    subtitle: qsTr("Each market mints its own zXMR, backed by its vaults' collateral and its curator's first-loss stake. Pick a market, then an operator.")

    readonly property var head: client.attestation
    readonly property string chainLine: {
        if (!head || !head.chain) return client.attestationError !== "" && client.attestationNeeds === "" ? qsTr("Monero headers: %1").arg(client.attestationError) : ""
        const pow = head.config ? head.config.pow : null
        const fraud = Z.tag(pow) === "FraudProof" ? Z.body(pow) : null
        const window = fraud ? qsTr("verified optimistically by fraud proofs, challenge window %1").arg(Z.duration(client.attestationMs(fraud.challenge_window)))
                             : qsTr("devnet mode: proof of work isn't verified on this test attestation")
        return qsTr("Monero headers to height %1, %2").arg(Z.group(String(head.chain.tip.height))).arg(window)
    }

    ListModel { id: rows }

    function rebuild() {
        rows.clear()
        const relaying = client.extras.relaying || {}
        for (const m of client.markets) {
            const vs = client.marketVaults(m.id)
            const fees = Z.operatorFees(vs)
            const backing = Z.marketBacking(m, vs)
            const secure = Math.min.apply(null, m.collaterals.map(c => Z.num(c.spec.secure_ratio_bps) / 10000))
            let capacity = 0
            for (const v of vs) if (Z.vaultOpen(v)) capacity += Z.vaultCapacity(v, m)
            const r = relaying[String(m.id)]
            rows.append({
                marketId: Z.num(m.id),
                name: qsTr("Market %1").arg(m.id),
                curator: qsTr("curated by %1").arg(client.nameOf(m.curator)),
                supply: Z.xmr(m.supply, 1),
                symbol: client.symbolOf(m.id),
                collateral: m.collaterals.filter(c => !c.retired).map(c => Z.tokenLabel(c.spec.token, client.tokenMeta)).join(", "),
                backing: backing === null ? qsTr("No price") : Z.ratioText(backing),
                backingTone: backing === null ? "bad" : backing < secure ? "bad" : backing < secure * 1.1 ? "wait" : "ok",
                curatorFee: Z.bps(m.params.curator_fee_bps),
                opFees: fees.text,
                ops: fees.count === 1 ? qsTr("1 operator") : qsTr("%1 operators").arg(fees.count),
                capacity: fees.count > 0 ? Z.xmr(capacity, 1) + " XMR" : qsTr("Closed"),
                open: fees.count > 0,
                relay: r ? r.mode : "—",
                relayStat: r ? r.stat : qsTr("not on chain yet")
            })
        }
    }

    Connections {
        target: page.client
        function onMarketsChanged() { page.rebuild() }
        function onVaultsChanged() { page.rebuild() }
    }
    Component.onCompleted: rebuild()

    headerTrailing: LogosText {
        Layout.maximumWidth: 360
        visible: page.chainLine !== ""
        text: page.chainLine
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    component TwoLines: Item {
        property string first: ""
        property string second: ""
        property color firstColor: Theme.palette.text
        implicitWidth: Math.max(a.implicitWidth, b.implicitWidth)
        implicitHeight: col.implicitHeight
        ColumnLayout {
            id: col
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            spacing: 2
            LogosText { id: a; Layout.fillWidth: true; text: first; color: firstColor; elide: Text.ElideRight }
            LogosText {
                id: b; Layout.fillWidth: true; text: second; elide: Text.ElideRight
                color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText
            }
        }
    }

    LogosStateView {
        objectName: "marketsEmpty"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: rows.count === 0
        kind: page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.client.loading ? qsTr("Reading the bridge")
                                   : qsTr("No markets yet")
        message: page.client.loading ? "" : qsTr("A curator opens a market with OpenMarket; it appears here once it is on LEZ.")
    }

    LogosTable {
        id: table
        objectName: "marketsTable"
        Layout.fillWidth: true
        Layout.preferredHeight: headerHeight + rows.count * rowHeight + 2
        visible: rows.count > 0
        model: rows
        rowHeight: 64
        rowsOpen: true
        phoneCards: true
        onRowClicked: (index, row) => page.marketOpened(row.marketId)
        columns: [
            LogosTableColumn {
                title: qsTr("Market"); role: "name"; minWidth: 150; preferredWidth: 200
                cellDelegate: TwoLines { first: rowItem ? rowItem.name : ""; second: rowItem ? rowItem.curator : "" }
            },
            LogosTableColumn {
                title: qsTr("Supply"); role: "supply"; minWidth: 100
                cellDelegate: TwoLines { first: rowItem ? rowItem.supply : ""; second: rowItem ? rowItem.symbol : "" }
            },
            LogosTableColumn { title: qsTr("Collateral"); role: "collateral"; minWidth: 110; priority: 3 },
            LogosTableColumn {
                title: qsTr("Backing"); role: "backing"; minWidth: 80
                cellDelegate: LogosText {
                    text: rowItem ? rowItem.backing : ""
                    verticalAlignment: Text.AlignVCenter
                    color: !rowItem ? Theme.palette.text : rowItem.backingTone === "bad" ? Theme.palette.error
                         : rowItem.backingTone === "wait" ? Theme.palette.warning : Theme.palette.success
                }
            },
            LogosTableColumn { title: qsTr("Curator fee"); role: "curatorFee"; minWidth: 90 },
            LogosTableColumn {
                title: qsTr("Operator fees"); role: "opFees"; minWidth: 110
                cellDelegate: TwoLines { first: rowItem ? rowItem.opFees : ""; second: rowItem ? rowItem.ops : "" }
            },
            LogosTableColumn { title: qsTr("Free capacity"); role: "capacity"; minWidth: 100; priority: 1 },
            LogosTableColumn {
                title: qsTr("Relaying"); role: "relay"; minWidth: 130; preferredWidth: 170; fillWidth: true; priority: 2
                cellDelegate: TwoLines { first: rowItem ? rowItem.relay : ""; second: rowItem ? rowItem.relayStat : "" }
            },
            LogosTableColumn {
                title: ""; role: "marketId"; minWidth: 150; card: "hidden"
                cellDelegate: Item {
                    implicitWidth: pick.implicitWidth
                    LogosButton {
                        id: pick
                        anchors.verticalCenter: parent.verticalCenter
                        visible: rowItem ? rowItem.open : false
                        text: qsTr("Choose operator")
                        compact: true
                        variant: LogosButton.Variant.Primary
                        onClicked: page.marketOpened(rowItem.marketId)
                    }
                }
            }
        ]
    }

    LogosText {
        Layout.fillWidth: true
        text: qsTr("Curator fee: set by the market, the same at every vault. Operator fee: set by each operator for its own vault. Both are kept from your bond when the zXMR is minted. Free capacity counts each open vault's cap and collateral at the market's price; the market's stake and exposure cap can lower it.")
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
        wrapMode: Text.Wrap
    }

    Gap {
        visible: !page.client.extras.relaying && rows.count > 0
        message: qsTr("Who relays Monero headers for each market, and how many, is not recorded on chain yet: the Relaying column stays empty.")
    }
}
