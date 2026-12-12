import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Relay · Oracle: a testnet price feed. The account this app acts as is named
// by a curator as the price feed of some market's collateral, and posts that
// collateral's price with `SetPrice`; deposits are refused once the price is
// older than the market's `max_price_age`. zxmr_module's testnet oracle
// (`oracle_status`, `oracle_post`, `oracle_keep_fresh`, `oracle_stop_keeping`)
// does the posting. The price is typed in by the feed's operator: it is not
// a market's.
//
// The oracle is to become an app of its own: this page, its client calls
// (ZxmrClient.qml, "The testnet price oracle") and zxmr_module's oracle.rs
// are all it touches, and it imports none of the other roles' views.
Page {
    id: page
    objectName: "oraclePage"

    required property ZxmrClient client

    readonly property var status: client.oracle
    readonly property var feeds: status && status.feeds ? status.feeds : []
    readonly property bool unread: status === null

    // Read the feeds while this page shows.
    Binding { target: page.client; property: "oracleWanted"; value: page.visible && page.client.configured }

    title: qsTr("Oracle")
    subtitle: qsTr("A price feed for a testnet. Post the price of XMR for the collateral that names your account as its feed, and keep it fresh so deposits are not refused.")

    // For tests: the confirmation, a popup outside the item tree.
    readonly property alias postDialog: confirmPost
    property var postTarget: null
    property string postPrice: ""
    property string postError: ""
    property bool posting: false

    // ── What the view knows of a feed ────────────────────────────────────

    function tokenId(feed) {
        return feed.asset && feed.asset.kind === "token" ? Z.hex(feed.asset.definition) : Z.NATIVE_TOKEN
    }
    function meta(feed) { return page.client.tokenOf(tokenId(feed)) }
    function decimals(feed) {
        const m = meta(feed)
        return m && m.decimals !== undefined ? m.decimals : 0
    }
    // What a price is typed in: the token's units, or its base units.
    function unitName(feed) {
        const m = meta(feed)
        return m && m.symbol ? m.symbol : qsTr("base units")
    }
    function collateralName(feed) { return Z.tokenLabel(tokenId(feed), page.client.tokenMeta) }

    // "165.8" in `decimals` places as base units (a decimal string), more than zero; null if it is not one.
    function toBase(text, decimals) {
        const m = /^([0-9]*)(?:\.([0-9]*))?$/.exec(String(text || "").trim().replace(/,/g, ""))
        if (!m || (m[1] === "" && (m[2] === undefined || m[2] === ""))) return null
        let frac = m[2] || ""
        if (frac.length > decimals) return null
        while (frac.length < decimals) frac += "0"
        const s = ((m[1] || "") + frac).replace(/^0+(?=\d)/, "")
        return /^[1-9][0-9]*$/.test(s) && s.length <= 39 ? s : null
    }
    // Base units (a decimal string) as the token's units, every digit.
    function fromBase(base, decimals) {
        let s = String(base)
        if (!/^[0-9]+$/.test(s)) return "?"
        while (s.length <= decimals) s = "0" + s
        const whole = s.slice(0, s.length - decimals)
        const frac = s.slice(s.length - decimals).replace(/0+$/, "")
        return Z.group(whole) + (frac ? "." + frac : "")
    }
    function priceText(feed) {
        return feed.price === null || feed.price === undefined ? "—" : fromBase(feed.price, decimals(feed)) + " " + unitName(feed)
    }
    function ageText(feed) {
        return feed.ageMs === null || feed.ageMs === undefined ? qsTr("never set") : qsTr("%1 ago").arg(Z.duration(feed.ageMs))
    }
    function stateText(feed) {
        const retired = feed.retired ? qsTr(", retired") : ""
        return feed.state === "fresh" ? qsTr("Fresh") + retired
             : feed.state === "stale" ? qsTr("Stale: deposits refused") + retired
             : qsTr("No price: deposits refused") + retired
    }
    function stateTone(feed) {
        return feed.retired ? "info" : feed.state === "fresh" ? "ok" : "bad"
    }

    ListModel { id: rows }
    function rebuild() {
        rows.clear()
        for (const f of page.feeds) {
            rows.append({
                market: qsTr("Market %1").arg(Z.num(f.market)),
                collateral: collateralName(f),
                price: priceText(f),
                age: ageText(f),
                allowed: Z.duration(f.maxPriceAgeMs),
                stateText: stateText(f),
                tone: stateTone(f),
                keeps: f.keepFresh
            })
        }
    }
    onFeedsChanged: rebuild()
    Component.onCompleted: rebuild()

    // ── Testnet only ─────────────────────────────────────────────────────

    LogosNotice {
        objectName: "oracleBanner"
        Layout.fillWidth: true
        severity: LogosNotice.Warning
        title: qsTr("Testnet only")
        message: qsTr("The prices here are typed in by the feed's operator. They are not market prices, and nothing on this page reads one. A market that holds anything of value needs a real price oracle, and that is still an open question (docs/curated-markets.md, \"Price feeds\").")
    }

    LogosNotice {
        objectName: "oracleError"
        Layout.fillWidth: true
        visible: page.client.oracleError !== ""
        severity: LogosNotice.Error
        title: qsTr("Could not read the oracle")
        message: page.client.oracleError
    }

    // ── This account is no market's feed ─────────────────────────────────

    Card {
        objectName: "oracleNoFeeds"
        visible: !page.unread && page.feeds.length === 0
        title: qsTr("This account is no market's price feed")
        subtitle: qsTr("There is nothing to post. A market's curator names the price feed of each collateral token when it lists the token, and can point one at a new feed later, through the market's timelock. To post prices for a market, give its curator this account to name as the feed.")
        Field { label: qsTr("Your LEZ account"); mono: true; copyable: true; value: page.client.account }
    }

    LogosText {
        objectName: "oracleUnread"
        Layout.fillWidth: true
        visible: page.unread && page.client.oracleError === "" && page.client.setup === ""
        text: page.client.loading ? qsTr("Reading the oracle…") : qsTr("Not read yet: refresh to read it.")
        color: Theme.palette.textTertiary
    }

    // ── The feeds ────────────────────────────────────────────────────────

    Card {
        objectName: "oracleFeedsCard"
        visible: page.feeds.length > 0
        title: qsTr("Feeds this account posts for")
        subtitle: qsTr("Each is a collateral token of a market, with this account named as its feed. A deposit is refused once its price is older than the market allows.")

        LogosTable {
            objectName: "oracleTable"
            Layout.fillWidth: true
            Layout.preferredHeight: showingCards ? implicitHeight : headerHeight + rows.count * rowHeight + 2
            model: rows
            rowHeight: 48
            rowsOpen: true
            phoneCards: true
            columns: [
                LogosTableColumn { title: qsTr("Market"); role: "market"; minWidth: 90; preferredWidth: 110 },
                LogosTableColumn { title: qsTr("Collateral"); role: "collateral"; minWidth: 110; preferredWidth: 140 },
                LogosTableColumn { title: qsTr("Price per XMR"); role: "price"; minWidth: 150; preferredWidth: 190 },
                LogosTableColumn { title: qsTr("Age"); role: "age"; minWidth: 90 },
                LogosTableColumn { title: qsTr("Allowed"); role: "allowed"; minWidth: 80; priority: 2 },
                LogosTableColumn {
                    title: qsTr("Status"); role: "stateText"; minWidth: 230; fillWidth: true
                    cellDelegate: RowLayout {
                        spacing: Theme.spacing.small
                        Tone { text: rowItem ? rowItem.stateText : ""; tone: rowItem ? rowItem.tone : "info" }
                        LogosText {
                            visible: rowItem ? rowItem.keeps : false
                            text: qsTr("kept fresh")
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                }
            ]
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Allowed: the most a price may age before deposits are refused (the market's max_price_age).")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    // ── Post a price, or keep one fresh ──────────────────────────────────

    Card {
        objectName: "oraclePostCard"
        visible: page.feeds.length > 0
        title: qsTr("Post a price")
        subtitle: qsTr("Type the price of 1 XMR in the collateral. It takes effect for the whole market as soon as it is on LEZ, and the program trusts it as it does any feed.")

        Repeater {
            objectName: "oracleFeedList"
            model: page.feeds
            delegate: Rectangle {
                id: entry
                required property var modelData
                required property int index
                objectName: "oracleFeed" + index
                readonly property int places: page.decimals(modelData)
                readonly property string typed: page.toBase(price.text, places) || ""
                property string keepError: ""
                property bool keepBusy: false
                Layout.fillWidth: true
                implicitHeight: entryColumn.implicitHeight + 2 * Theme.spacing.medium
                color: "transparent"
                radius: Theme.spacing.radiusSmall
                border.width: Theme.size.borderWidth
                border.color: Theme.palette.borderHairline

                ColumnLayout {
                    id: entryColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: Theme.spacing.medium
                    spacing: Theme.spacing.small

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.small
                        LogosText {
                            Layout.fillWidth: true
                            text: qsTr("Market %1 · %2").arg(Z.num(entry.modelData.market)).arg(page.collateralName(entry.modelData))
                            font.weight: Theme.typography.weightBold
                            wrapMode: Text.Wrap
                        }
                        Tone { text: page.stateText(entry.modelData); tone: page.stateTone(entry.modelData) }
                    }

                    LogosText {
                        Layout.fillWidth: true
                        text: qsTr("Price of 1 XMR, in %1").arg(page.unitName(entry.modelData))
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spacing.medium
                        LogosTextField {
                            id: price
                            objectName: "oraclePrice" + entry.index
                            Layout.fillWidth: true
                            // What the feed has now, or what is kept for it, to edit.
                            text: entry.modelData.configuredPrice ? page.fromBase(entry.modelData.configuredPrice, entry.places).replace(/,/g, "")
                                : entry.modelData.price ? page.fromBase(entry.modelData.price, entry.places).replace(/,/g, "") : ""
                            placeholderText: entry.places > 0 ? "165.8" : "165800000"
                        }
                        LogosButton {
                            objectName: "oraclePost" + entry.index
                            text: qsTr("Post price")
                            variant: LogosButton.Variant.Primary
                            enabled: entry.typed !== "" && !page.posting
                            onClicked: {
                                page.postTarget = entry.modelData
                                page.postPrice = entry.typed
                                page.postError = ""
                                confirmPost.open()
                            }
                        }
                    }
                    LogosText {
                        Layout.fillWidth: true
                        visible: price.text !== "" && entry.typed === ""
                        text: entry.places > 0 ? qsTr("A number above zero, with at most %1 decimals.").arg(entry.places)
                                               : qsTr("A whole number above zero.")
                        color: Theme.palette.error
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }

                    LogosSwitch {
                        id: keep
                        objectName: "oracleKeep" + entry.index
                        text: qsTr("Keep fresh automatically")
                        checked: entry.modelData.keepFresh
                        // Turning it on keeps what is typed, if it is a price; a typed non-price stops it.
                        enabled: !entry.keepBusy && (checked || price.text === "" || entry.typed !== "")
                        onToggled: {
                            entry.keepError = ""
                            entry.keepBusy = true
                            const done = function (err) {
                                entry.keepBusy = false
                                if (err) {
                                    entry.keepError = err
                                    keep.checked = entry.modelData.keepFresh
                                }
                            }
                            if (checked) page.client.oracleKeepFresh(entry.modelData.market, entry.modelData.collateral, entry.typed, done)
                            else page.client.oracleStopKeeping(entry.modelData.market, entry.modelData.collateral, done)
                        }
                    }
                    LogosText {
                        Layout.fillWidth: true
                        text: entry.modelData.keepFresh
                              ? qsTr("Your node posts %1 again, signing as this account, once the price is %2 old (half of what the market allows), until you turn this off. Keep it running.")
                                    .arg(entry.modelData.configuredPrice ? page.fromBase(entry.modelData.configuredPrice, entry.places) + " " + page.unitName(entry.modelData) : "")
                                    .arg(Z.duration(entry.modelData.refreshAfterMs))
                              : qsTr("Off: the price goes stale after %1 unless you post it again.").arg(Z.duration(entry.modelData.maxPriceAgeMs))
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        Layout.fillWidth: true
                        visible: entry.keepError !== ""
                        text: entry.keepError
                        color: Theme.palette.error
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
    }

    LogosWarningDialog {
        id: confirmPost
        objectName: "confirmOraclePost"
        parent: QQC.Overlay.overlay
        title: qsTr("Post this price?")
        message: page.postTarget === null ? "" : qsTr(
            "This sets the price of 1 XMR in %1 for market %2 to %3 %4 (%5 base units), signed from your account %6, and costs a LEZ fee. "
            + "Deposits and liquidations in that market use it from then on, so a wrong price puts its vaults and holders at risk. "
            + "This is a testnet's typed-in price, not a market's.")
            .arg(page.collateralName(page.postTarget))
            .arg(Z.num(page.postTarget.market))
            .arg(page.fromBase(page.postPrice, page.decimals(page.postTarget)))
            .arg(page.unitName(page.postTarget))
            .arg(Z.group(page.postPrice))
            .arg(Z.short(page.client.account))
        body: LogosText {
            visible: page.postError !== ""
            text: page.postError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        leftActions: [
            LogosButton { text: qsTr("Cancel"); onClicked: confirmPost.close() }
        ]
        rightActions: [
            LogosButton {
                objectName: "confirmOraclePostButton"
                enabled: !page.posting
                text: page.posting ? qsTr("Posting…") : qsTr("Post the price")
                onClicked: {
                    page.posting = true
                    page.client.oraclePost(page.postTarget.market, page.postTarget.collateral, page.postPrice, function (err) {
                        page.posting = false
                        if (err) { page.postError = err; return }
                        confirmPost.close()
                    })
                }
            }
        ]
    }
}
