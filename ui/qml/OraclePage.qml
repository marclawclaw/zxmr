import QtQuick
import QtQuick.Controls as QQC
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Relay · Oracle: the price feeds. A feed is an account of a price-feed program
// (an RFP-019 price account) holding the price of XMR in one token, with the time
// it was observed; it exists before any market, and a market's collateral listing
// names one (Curate). This page lists every feed (its pair, price, age, poster and
// the markets naming it), makes the configured account's feed of XMR in a token,
// and posts a price to a feed this account posts, or keeps it fresh. zxmr_module's
// `oracle_status`, `feed_create`, `feed_post`, `oracle_keep_fresh` and
// `oracle_stop_keeping` do the work.
//
// **The manual feed is testnet only**: its price is typed in by one person, who
// posts it, not a market's. A mainnet market needs a real oracle, and a market
// moves to one with SetFeed (the feed there writes the same account).
//
// The oracle is to become an app of its own: this page, its client calls
// (ZxmrClient.qml, "The price feeds"), TokenField and zxmr_module's oracle.rs are
// all it touches, and it imports none of the other roles' views.
Page {
    id: page
    objectName: "oraclePage"

    required property ZxmrClient client
    signal deployRequested()

    readonly property var status: client.oracle
    readonly property var feeds: status && status.feeds ? status.feeds : []
    readonly property bool unread: status === null
    // The price-feed program is not deployed or configured: nothing to list or make.
    readonly property bool noProgram: status !== null && !status.program

    // Read the feeds while this page shows.
    Binding { target: page.client; property: "oracleWanted"; value: page.visible && page.client.configured }

    title: qsTr("Oracle")
    subtitle: qsTr("The price feeds a market's collateral names. Make a feed of XMR in a token, post its price, and keep it fresh so deposits are not refused.")

    // For tests: the confirmation, a popup outside the item tree.
    readonly property alias postDialog: confirmPost
    property var postTarget: null
    property string postPrice: ""
    property string postError: ""
    property bool posting: false
    property bool creating: false
    property string createError: ""
    property string createNote: ""

    // ── What the view knows of a feed ────────────────────────────────────

    function tokenId(feed) { return Z.feedQuote(feed) }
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
    function quoteName(feed) { return Z.tokenLabel(tokenId(feed), page.client.tokenMeta) }
    // "XMR / LGO (native)".
    function pairName(feed) { return Z.feedPair(feed, page.client.tokenMeta) }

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
        return feed.state === "fresh" ? qsTr("Fresh")
             : feed.state === "stale" ? qsTr("Stale: deposits refused")
             : qsTr("No price: deposits refused")
    }
    function stateTone(feed) {
        return feed.state === "fresh" ? "ok" : "bad"
    }
    // Who posts it: you, or the account (named when the view knows it).
    function posterText(feed) {
        return feed.mine ? qsTr("You") : page.client.nameOf(feed.source)
    }
    // The markets naming it.
    function usedText(feed) {
        const uses = (feed.usedBy || [])
        if (uses.length === 0) return qsTr("No market yet")
        const live = uses.filter(u => !u.retired).map(u => Z.num(u.market))
        const seen = live.filter((m, i) => live.indexOf(m) === i)
        if (seen.length === 0) return qsTr("Retired in %1").arg(uses.map(u => qsTr("market %1").arg(Z.num(u.market))).join(", "))
        return (seen.length === 1 ? qsTr("Market %1") : qsTr("Markets %1")).arg(seen.join(", "))
    }
    // Why this account cannot post to the feed, or "".
    function postReason(feed) {
        if (!page.client.configured) return qsTr("Set up the bridge first: Settings holds the account that signs.")
        return feed.mine ? "" : qsTr("Only the feed's poster, %1, posts to it. This account is %2.")
                                    .arg(page.client.nameOf(feed.source)).arg(Z.short(page.client.account))
    }

    ListModel { id: rows }
    function rebuild() {
        rows.clear()
        for (const f of page.feeds) {
            rows.append({
                pair: pairName(f),
                address: Z.short(f.account, 6),
                price: priceText(f),
                age: ageText(f),
                stateText: stateText(f),
                tone: stateTone(f),
                keeps: f.keepFresh === true,
                poster: posterText(f),
                used: usedText(f)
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
        message: qsTr("A manual feed is one person's typed-in price: not a market price, and nothing here reads one. A market that holds anything of value needs a real price oracle, and that is still an open question (docs/curated-markets.md, \"Price feeds\"). A market moves to another feed with SetFeed.")
    }

    LogosNotice {
        objectName: "oracleError"
        Layout.fillWidth: true
        visible: page.client.oracleError !== ""
        severity: LogosNotice.Error
        title: qsTr("Could not read the oracle")
        message: page.client.oracleError
    }

    LogosText {
        objectName: "oracleUnread"
        Layout.fillWidth: true
        visible: page.unread && page.client.oracleError === "" && page.client.setup === ""
        text: page.client.loading ? qsTr("Reading the oracle…") : qsTr("Not read yet: refresh to read it.")
        color: Theme.palette.textTertiary
    }

    // ── No price-feed program ────────────────────────────────────────────

    Card {
        objectName: "oracleNoProgram"
        visible: page.noProgram
        title: qsTr("No price-feed program is deployed")
        subtitle: qsTr("Feeds are accounts of a price-feed program, and this network has none that the app knows. Deploy the manual feed program (feed.bin) on the Deploy page, or set feedProgram in Settings.")
        ActionButton {
            objectName: "oracleOpenDeploy"
            text: qsTr("Open Deploy")
            variant: LogosButton.Variant.Primary
            onClicked: page.deployRequested()
        }
    }

    // ── The feeds ────────────────────────────────────────────────────────

    Card {
        objectName: "oracleNoFeeds"
        visible: !page.unread && !page.noProgram && page.feeds.length === 0
        title: qsTr("No price feed yet")
        subtitle: qsTr("A feed exists before any market: make one below, post its price, and name it when opening a market or listing a token.")
    }

    Card {
        objectName: "oracleFeedsCard"
        visible: page.feeds.length > 0
        title: qsTr("Price feeds")
        subtitle: qsTr("Every feed of the price-feed program. A market's collateral names one; a deposit is refused once its price is older than the market allows.")

        LogosTable {
            objectName: "oracleTable"
            Layout.fillWidth: true
            Layout.preferredHeight: showingCards ? implicitHeight : headerHeight + rows.count * rowHeight + 2
            model: rows
            rowHeight: 56
            rowsOpen: true
            phoneCards: true
            columns: [
                LogosTableColumn {
                    title: qsTr("Pair"); role: "pair"; minWidth: 150; preferredWidth: 190
                    cellDelegate: ColumnLayout {
                        spacing: 0
                        LogosText { text: rowItem ? rowItem.pair : ""; elide: Text.ElideRight; Layout.fillWidth: true }
                        LogosText {
                            text: rowItem ? rowItem.address : ""
                            color: Theme.palette.textTertiary
                            font.family: Theme.typography.mono
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                },
                LogosTableColumn { title: qsTr("Price per XMR"); role: "price"; minWidth: 150; preferredWidth: 170 },
                LogosTableColumn { title: qsTr("Age"); role: "age"; minWidth: 90 },
                LogosTableColumn {
                    title: qsTr("Status"); role: "stateText"; minWidth: 200; preferredWidth: 220
                    cellDelegate: RowLayout {
                        spacing: Theme.spacing.small
                        Tone { visible: rowItem ? rowItem.tone !== "ok" : false; text: rowItem ? rowItem.stateText : ""; tone: rowItem ? rowItem.tone : "info" }
                        LogosText {
                            visible: rowItem ? rowItem.keeps : false
                            text: qsTr("kept fresh")
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                    }
                },
                LogosTableColumn { title: qsTr("Posted by"); role: "poster"; minWidth: 110; preferredWidth: 150; priority: 2 },
                LogosTableColumn { title: qsTr("Used by"); role: "used"; minWidth: 110; fillWidth: true; priority: 2 }
            ]
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("A price is the token's base units for 1 XMR; it goes stale after the age the markets naming the feed allow (the smallest of their max_price_age, an hour when none names it).")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    // ── Create a feed ────────────────────────────────────────────────────

    Card {
        id: createCard
        objectName: "oracleCreateCard"
        visible: !page.unread
        title: qsTr("Create a feed")
        subtitle: qsTr("A feed of XMR priced in a token, posted by this account (one per account and token). It holds no price until you post one.")

        Field { label: qsTr("Base"); value: qsTr("XMR (fixed)") }
        TokenField {
            id: quote
            objectName: "feedQuote"
            client: page.client
            label: qsTr("Quote: the token the price is in")
        }

        readonly property string mineAlready: {
            if (quote.tokenId === "") return ""
            for (const f of page.feeds)
                if (f.mine && Z.feedQuote(f) === quote.tokenId) return qsTr("You already post a feed of XMR in %1 (%2): post to it below.").arg(quote.display).arg(Z.short(f.account))
            return ""
        }
        readonly property string createReason: !page.client.configured ? qsTr("Set up the bridge first: Settings holds the account that signs.")
            : page.noProgram ? qsTr("No price-feed program is deployed: deploy it on the Deploy page first.")
            : quote.problem !== "" ? quote.problem
            : !quote.loaded ? qsTr("Load the token's details first: the feed is made for a token that exists.")
            : mineAlready !== "" ? mineAlready
            : page.creating ? qsTr("Creating…") : ""

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.medium
            ActionButton {
                id: createButton
                objectName: "oracleCreate"
                text: page.creating ? qsTr("Creating…") : qsTr("Create the feed")
                variant: LogosButton.Variant.Primary
                reason: createCard.createReason
                onClicked: {
                    page.createError = ""
                    page.createNote = ""
                    page.creating = true
                    page.client.feedCreate(Z.tokenArg(quote.tokenId), function (err, feed) {
                        page.creating = false
                        if (err) { page.createError = err; return }
                        page.createNote = qsTr("Feed %1 made: XMR in %2. Post its price below.").arg(feed && feed.account ? Z.short(feed.account, 6) : "").arg(quote.display)
                    })
                }
            }
            LogosText {
                objectName: "oracleCreateReason"
                Layout.fillWidth: true
                visible: text !== "" && !page.creating
                text: createCard.createReason
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
        }
        LogosText {
            objectName: "oracleCreateError"
            Layout.fillWidth: true
            visible: page.createError !== ""
            text: page.createError
            color: Theme.palette.error
            wrapMode: Text.Wrap
        }
        LogosText {
            objectName: "oracleCreateNote"
            Layout.fillWidth: true
            visible: page.createNote !== ""
            text: page.createNote
            color: Theme.palette.success
            wrapMode: Text.Wrap
        }
    }

    // ── Post a price, or keep one fresh ──────────────────────────────────

    Card {
        objectName: "oraclePostCard"
        visible: page.feeds.length > 0
        title: qsTr("Post a price")
        subtitle: qsTr("Type the price of 1 XMR in the feed's token. It reaches every market naming the feed as soon as it is on LEZ, and the program trusts it as it does any feed. Only a feed's poster posts to it: the others are greyed out, with why.")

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
                readonly property string reason: page.postReason(modelData)
                readonly property string postReasonText: reason !== "" ? reason
                    : price.text.trim() === "" ? qsTr("Type a price first.")
                    : typed === "" ? (places > 0 ? qsTr("A number above zero, with at most %1 decimals.").arg(places) : qsTr("A whole number above zero."))
                    : page.posting ? qsTr("Posting…") : ""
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
                            text: qsTr("%1 · %2").arg(page.pairName(entry.modelData)).arg(Z.short(entry.modelData.account, 6))
                            font.weight: Theme.typography.weightBold
                            wrapMode: Text.Wrap
                        }
                        Tone { visible: page.stateTone(entry.modelData) !== "ok"; text: page.stateText(entry.modelData); tone: page.stateTone(entry.modelData) }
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
                            enabled: entry.reason === ""
                            // What the feed has now, or what is kept for it, to edit.
                            text: entry.modelData.configuredPrice ? page.fromBase(entry.modelData.configuredPrice, entry.places).replace(/,/g, "")
                                : entry.modelData.price ? page.fromBase(entry.modelData.price, entry.places).replace(/,/g, "") : ""
                            placeholderText: entry.places > 0 ? "165.8" : "165800000"
                            ErrorFrame { active: price.text.trim() !== "" && entry.typed === "" && entry.reason === "" }
                        }
                        ActionButton {
                            objectName: "oraclePost" + entry.index
                            text: qsTr("Post price")
                            variant: LogosButton.Variant.Primary
                            reason: entry.postReasonText
                            onClicked: {
                                page.postTarget = entry.modelData
                                page.postPrice = entry.typed
                                page.postError = ""
                                confirmPost.open()
                            }
                        }
                    }
                    LogosText {
                        objectName: "oracleReason" + entry.index
                        Layout.fillWidth: true
                        visible: entry.postReasonText !== ""
                        text: entry.postReasonText
                        color: entry.reason !== "" || (price.text.trim() !== "" && entry.typed === "") ? Theme.palette.warning : Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }

                    LogosSwitch {
                        id: keep
                        objectName: "oracleKeep" + entry.index
                        text: qsTr("Keep fresh automatically")
                        checked: entry.modelData.keepFresh === true
                        // Turning it on keeps what is typed, if it is a price; a typed non-price stops it.
                        enabled: entry.reason === "" && !entry.keepBusy && (checked || price.text === "" || entry.typed !== "")
                        onToggled: {
                            entry.keepError = ""
                            entry.keepBusy = true
                            const done = function (err) {
                                entry.keepBusy = false
                                if (err) {
                                    entry.keepError = err
                                    keep.checked = entry.modelData.keepFresh === true
                                }
                            }
                            if (checked) page.client.oracleKeepFresh(entry.modelData.account, entry.typed, done)
                            else page.client.oracleStopKeeping(entry.modelData.account, done)
                        }
                    }
                    LogosText {
                        Layout.fillWidth: true
                        text: entry.reason !== "" ? qsTr("Not available: %1").arg(entry.reason)
                            : entry.modelData.keepFresh
                              ? qsTr("Your node posts %1 again, signing as this account, once the price is %2 old (half of what the markets allow), until you turn this off. Keep it running.")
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
            "This sets the price of 1 XMR in %1 on the feed %2 to %3 %4 (%5 base units), signed from your account %6, and costs a LEZ fee. "
            + "Every market naming the feed (%7) uses it from then on, so a wrong price puts its vaults and holders at risk. "
            + "This is a testnet's typed-in price, not a market's.")
            .arg(page.quoteName(page.postTarget))
            .arg(Z.short(page.postTarget.account, 6))
            .arg(page.fromBase(page.postPrice, page.decimals(page.postTarget)))
            .arg(page.unitName(page.postTarget))
            .arg(Z.group(page.postPrice))
            .arg(Z.short(page.client.account))
            .arg(page.usedText(page.postTarget).toLowerCase())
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
                    page.client.feedPost(page.postTarget.account, page.postPrice, function (err) {
                        page.posting = false
                        if (err) { page.postError = err; return }
                        confirmPost.close()
                    })
                }
            }
        ]
    }
}
