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
// moves to one with SetFeed (the feed there writes the same account). Only the
// feeds this account posts offer Post a price; the others are listed above.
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
    readonly property var myFeeds: feeds.filter(f => f.mine === true)
    readonly property string myFeedIds: myFeeds.map(f => f.account).join(",")
    readonly property bool unread: status === null
    // A phone shows the feeds as cards: a table's columns do not fit it.
    readonly property bool phone: Theme.windowClass(page.width) === "phone"
    // The price-feed program is not deployed or configured: nothing to list or make.
    readonly property bool noProgram: status !== null && !status.program

    // Read the feeds while this page shows.
    Binding { target: page.client; property: "oracleWanted"; value: page.visible && page.client.configured }

    title: qsTr("Oracle")
    subtitle: qsTr("The price feeds a market's collateral names. Make a feed of XMR in a token, post its price, and keep it fresh so deposits are not refused.")

    // For tests: the confirmations, popups outside the item tree.
    readonly property alias postDialog: confirmPost
    readonly property alias keepDialog: confirmKeep
    property var postTarget: null
    property string postPrice: ""
    property string postError: ""
    property bool posting: false
    property bool creating: false
    property string createError: ""
    property string createNote: ""
    // The feed to keep fresh, and the price typed for it ("" for the one it has), while the person is asked.
    property var keepTarget: null
    property string keepPrice: ""
    // What the last price post did, as a LEZ transaction state (Z.sentNote).
    property string postNote: ""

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
        return m && m.symbol ? m.symbol : Z.tokenLabel(tokenId(feed), page.client.tokenMeta, Z.feedQuoteAddress(feed))
    }
    function quoteName(feed) { return Z.tokenLabel(tokenId(feed), page.client.tokenMeta, Z.feedQuoteAddress(feed)) }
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
        return feed.timestamp === null || feed.timestamp === undefined ? qsTr("never set")
             : qsTr("%1 ago").arg(Z.duration(Math.max(0, page.client.now - Z.num(feed.timestamp))))
    }
    function stateText(feed) {
        return feed.state === "fresh" ? qsTr("Fresh")
             : feed.state === "stale" ? qsTr("Stale")
             : qsTr("No price yet")
    }
    function stateTone(feed) {
        return feed.state === "fresh" ? "ok" : feed.state === "stale" ? "wait" : "info"
    }
    // Who posts it: you, or the account (named when the view knows it).
    function posterText(feed) {
        return feed.mine ? qsTr("You") : page.client.nameOf(feed.source, feed.sourceAddress)
    }
    // Feeds of the same pair and the same poster look alike: the feed's short id then tells them apart.
    function lookalike(feed) {
        const pair = pairName(feed)
        const maker = f => f.mine ? "mine" : Z.hex(f.source)
        return page.feeds.filter(f => pairName(f) === pair && maker(f) === maker(feed)).length > 1
    }
    // "XMR / USDL", and its short id when another feed has the same name.
    function feedName(feed) {
        return lookalike(feed) ? qsTr("%1 · %2").arg(pairName(feed)).arg(feed.accountAddress ? feed.accountAddress.short : "") : pairName(feed)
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
        return !page.client.configured ? qsTr("Set up the bridge first: Settings holds the bridge's program.") : page.client.roleReason("oracle", ["feed_post"])
    }

    // The poster, and the feed's short address where another feed of theirs looks the same.
    function addressText(f) {
        return lookalike(f) ? qsTr("by %1 · feed %2").arg(posterText(f)).arg(f.accountAddress ? f.accountAddress.short : "") : qsTr("by %1").arg(posterText(f))
    }
    // The widest of those lines, so that the Feed column holds an address whole (an address is wider than the hex it replaced).
    readonly property string widestAddress: {
        let best = ""
        for (const f of page.feeds) { const t = addressText(f); if (t.length > best.length) best = t }
        return best
    }
    TextMetrics { id: addressProbe; font.pixelSize: Theme.typography.secondaryText; text: page.widestAddress }

    ListModel { id: rows }
    function rebuild() {
        rows.clear()
        for (const f of page.feeds) {
            rows.append({
                pair: pairName(f),
                // The poster, and the feed's short id where another feed of theirs looks the same.
                address: addressText(f),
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
    Connections {
        target: page.client
        function onNowChanged() { page.feeds.forEach((f, i) => rows.setProperty(i, "age", page.ageText(f))) }
    }
    Component.onCompleted: rebuild()

    // ── Testnet only ─────────────────────────────────────────────────────

    LogosNotice {
        objectName: "oracleBanner"
        Layout.fillWidth: true
        severity: LogosNotice.Warning
        title: qsTr("Testnet only")
        message: qsTr("A manual feed is one person's typed-in price, not a market price. A market that holds anything of value needs a real price oracle, which is still to be decided; a market can be pointed at another feed later.")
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
        subtitle: qsTr("Feeds belong to a price-feed program, and this network has none that the app knows. Deploy it on the Deploy page, or give its address in Settings, under Advanced, if it is deployed already.")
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
        subtitle: qsTr("Every price feed. A market's collateral names one; a deposit is refused once its price is older than the market allows.")

        LogosTable {
            objectName: "oracleTable"
            Layout.fillWidth: true
            Layout.preferredHeight: headerHeight + rows.count * rowHeight + 2
            visible: !page.phone
            model: rows
            rowHeight: 56
            columns: [
                LogosTableColumn {
                    title: qsTr("Feed"); role: "pair"; minWidth: Math.max(170, Math.ceil(addressProbe.advanceWidth) + 12); preferredWidth: Math.max(220, Math.ceil(addressProbe.advanceWidth) + 12)
                    cellDelegate: ColumnLayout {
                        spacing: 0
                        LogosText { text: rowItem ? rowItem.pair : ""; elide: Text.ElideRight; Layout.fillWidth: true }
                        LogosText {
                            text: rowItem ? rowItem.address : ""
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            elide: Text.ElideRight
                            Layout.fillWidth: true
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
                LogosTableColumn { title: qsTr("Used by"); role: "used"; minWidth: 110; fillWidth: true; priority: 2 }
            ]
        }
        // On a phone: one card for each feed.
        ColumnLayout {
            objectName: "oracleCards"
            Layout.fillWidth: true
            visible: page.phone && rows.count > 0
            spacing: Theme.spacing.small
            Repeater {
                model: rows
                delegate: Rectangle {
                    id: feedCard
                    required property var model
                    Layout.fillWidth: true
                    implicitHeight: feedColumn.implicitHeight + 2 * Theme.spacing.medium
                    color: "transparent"
                    radius: Theme.spacing.radiusSmall
                    border.width: Theme.size.borderWidth
                    border.color: Theme.palette.borderHairline
                    ColumnLayout {
                        id: feedColumn
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: Theme.spacing.medium
                        spacing: Theme.spacing.tiny
                        LogosText { Layout.fillWidth: true; text: feedCard.model.pair; font.weight: Theme.typography.weightBold; wrapMode: Text.Wrap }
                        LogosText {
                            Layout.fillWidth: true
                            text: feedCard.model.address
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                        LogosText { Layout.fillWidth: true; text: qsTr("%1 per XMR · %2").arg(feedCard.model.price).arg(feedCard.model.age); wrapMode: Text.Wrap }
                        Tone {
                            Layout.fillWidth: true
                            visible: feedCard.model.tone !== "ok"
                            text: feedCard.model.stateText
                            tone: feedCard.model.tone
                            wrapMode: Text.Wrap
                        }
                        LogosText {
                            Layout.fillWidth: true
                            visible: feedCard.model.keeps
                            text: qsTr("kept fresh")
                            color: Theme.palette.textTertiary
                            font.pixelSize: Theme.typography.secondaryText
                        }
                        LogosText {
                            Layout.fillWidth: true
                            text: qsTr("Used by: %1").arg(feedCard.model.used)
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            wrapMode: Text.Wrap
                        }
                    }
                }
            }
        }
        LogosText {
            Layout.fillWidth: true
            text: qsTr("Prices are for 1 XMR. A price goes stale after the shortest age the markets naming the feed allow (an hour when none names it).")
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    // ── Create a feed ────────────────────────────────────────────────────

    Card {
        id: createCard
        objectName: "oracleCreateCard"
        title: qsTr("Create a feed")
        subtitle: qsTr("A feed of XMR priced in a token, posted by this account (one per account and token). It holds no price until you post one.")

        TokenField {
            id: quote
            objectName: "feedQuote"
            client: page.client
            label: qsTr("The token the price is in")
        }

        readonly property string mineAlready: {
            if (quote.tokenId === "") return ""
            for (const f of page.feeds)
                if (f.mine && Z.feedQuote(f) === quote.tokenId) return qsTr("You already post a feed of XMR in %1: post its price below.").arg(quote.display)
            return ""
        }
        readonly property string createReason: !page.client.configured ? qsTr("Set up the bridge first: Settings holds the bridge's program.")
            : page.client.roleReason("oracle", ["feed_create"]) !== "" ? page.client.roleReason("oracle", ["feed_create"])
            : page.unread ? qsTr("Reading the feeds…")
            : page.noProgram ? qsTr("No price-feed program is deployed: deploy it on the Deploy page first.")
            : quote.problem !== "" ? quote.problem
            : !quote.loaded ? qsTr("Load the token's details first: the feed is made for a token that exists.")
            : mineAlready !== "" ? mineAlready
            : page.creating ? qsTr("Creating…") : ""

        ActionRow {
            objectName: "oracleCreateRow"
            // The reason is written once, at the card's width; "Creating…" is the button's own word.
            reason: page.creating ? "" : createCard.createReason
            ConfirmButton {
                objectName: "oracleCreate"
                width: asking ? parent.width : Math.min(implicitWidth, parent.width)
                primary: true
                client: page.client
                text: page.creating ? qsTr("Creating…") : qsTr("Create the feed")
                busy: page.creating
                busyText: ""
                confirmText: qsTr("Create")
                detail: qsTr("Your node makes a feed of the price of XMR in %1 on LEZ, signed by %2, its poster. Each price you then post is a transaction of its own.")
                            .arg(quote.display).arg(page.client.nameOf(page.client.oracleAccount))
                spend: [{ spend: "feed_create" }]
                onConfirmed: {
                    page.createError = ""
                    page.createNote = ""
                    page.creating = true
                    page.client.feedCreate(Z.tokenArg(quote.tokenId), function (err, feed, job) {
                        page.creating = false
                        if (err) { page.createError = err; return }
                        // The LEZ transaction's state, then what it did (Z.sentNote).
                        page.createNote = Z.sentNote({ outcome: qsTr("the feed of XMR in %1 is made, with no price yet. Post its price below").arg(quote.display) }, null, job)
                    })
                }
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
        visible: !page.unread && !page.noProgram && page.feeds.length > 0
        title: qsTr("Post a price")
        subtitle: page.myFeeds.length > 0
            ? qsTr("Type the price of 1 XMR in the feed's token. Every market naming the feed uses it as soon as it is on LEZ.")
            : qsTr("You post no feed yet. Create one above, then post its price here: only a feed's poster can post to it.")

        LogosText {
            objectName: "oraclePostNote"
            Layout.fillWidth: true
            visible: page.postNote !== ""
            text: page.postNote
            color: Theme.palette.success
            wrapMode: Text.Wrap
        }

        Repeater {
            objectName: "oracleFeedList"
            // By account: new words for a feed leave its row, and the price typed in it, as they are.
            model: page.myFeedIds === "" ? [] : page.myFeedIds.split(",")
            delegate: Rectangle {
                id: entry
                required property string modelData
                required property int index
                readonly property var item: page.myFeeds.find(f => f.account === modelData) || ({})
                objectName: "oracleFeed" + index
                readonly property int places: page.decimals(item)
                readonly property string current: item.configuredPrice ? page.fromBase(item.configuredPrice, places).replace(/,/g, "")
                    : item.price ? page.fromBase(item.price, places).replace(/,/g, "") : ""
                readonly property string typed: page.toBase(price.text, places) || ""
                readonly property string reason: page.postReason(item)
                readonly property string postReasonText: reason !== "" ? reason
                    : price.text.trim() === "" ? qsTr("Type a price first.")
                    : typed === "" ? (places > 0 ? qsTr("A number above zero, with at most %1 decimals.").arg(places) : qsTr("A whole number above zero."))
                    : page.posting ? qsTr("Posting…") : ""
                // Why it cannot be kept fresh now, or "": with no price typed, the one it has is kept. Turning it off is always possible.
                readonly property string keepReason: item.keepFresh === true ? ""
                    : reason !== "" ? reason
                    : typed !== "" ? ""
                    : price.text.trim() !== "" ? postReasonText
                    : current === "" ? qsTr("Type the price to keep fresh first.") : ""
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
                            text: page.feedName(entry.item)
                            font.weight: Theme.typography.weightBold
                            wrapMode: Text.Wrap
                        }
                        Tone { visible: page.stateTone(entry.item) !== "ok"; text: page.stateText(entry.item); tone: page.stateTone(entry.item) }
                    }

                    LogosText {
                        Layout.fillWidth: true
                        text: qsTr("Price of 1 XMR, in %1").arg(page.unitName(entry.item))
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
                            text: entry.current
                            placeholderText: entry.places > 0 ? "165.8" : "165800000"
                            ErrorFrame { active: price.text.trim() !== "" && entry.typed === "" && entry.reason === "" }
                        }
                        ActionButton {
                            objectName: "oraclePost" + entry.index
                            Layout.alignment: Qt.AlignTop
                            text: qsTr("Post price")
                            primary: true
                            // Written under the field, with the other things to fix.
                            showReason: false
                            reason: entry.postReasonText
                            onClicked: {
                                page.postTarget = entry.item
                                page.postPrice = entry.typed
                                page.postError = ""
                                page.postNote = ""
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
                        checked: entry.item.keepFresh === true
                        // Turning it on asks first, and the switch moves once it is on.
                        // Turning it on keeps what is typed, if it is a price.
                        enabled: entry.keepReason === "" && !entry.keepBusy
                        onToggled: {
                            const on = checked
                            checked = Qt.binding(() => entry.item.keepFresh === true)
                            entry.keepError = ""
                            if (on) {
                                page.keepTarget = entry.item
                                page.keepPrice = entry.typed
                                confirmKeep.ask()
                                return
                            }
                            entry.keepBusy = true
                            page.client.oracleStopKeeping(entry.item.account, function (err) {
                                entry.keepBusy = false
                                entry.keepError = err || ""
                            })
                        }
                    }
                    // Only when it differs from the reason written under the field.
                    Reason {
                        objectName: "oracleKeepReason" + entry.index
                        Layout.fillWidth: true
                        text: entry.keepReason !== entry.postReasonText ? entry.keepReason : ""
                    }
                    // What your node posted by itself since it started, and what that cost (zxmr_module's oracle_status).
                    LogosText {
                        objectName: "oracleAutoPosted" + entry.index
                        Layout.fillWidth: true
                        visible: !!entry.item.autoPosted
                        text: entry.item.autoPosted ? entry.item.autoPosted.text : ""
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    LogosText {
                        Layout.fillWidth: true
                        text: entry.item.keepFresh
                              ? qsTr("Your node posts %1 again, signing as this account, once the price is %2 old (half of what the markets allow), until you turn this off. Keep it running.")
                                    .arg(entry.item.configuredPrice ? page.fromBase(entry.item.configuredPrice, entry.places) + " " + page.unitName(entry.item) : "")
                                    .arg(Z.duration(entry.item.refreshAfterMs))
                              : qsTr("Off: the price goes stale after %1 unless you post it again.").arg(Z.duration(entry.item.maxPriceAgeMs))
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        wrapMode: Text.Wrap
                    }
                    // What the node's own last post of this feed failed with (zxmr_module's oracle_status),
                    // until a post goes through: it tries again after a wait that doubles.
                    LogosText {
                        objectName: "oracleFeedError" + entry.index
                        Layout.fillWidth: true
                        visible: !!entry.item.error
                        text: entry.item.error ? entry.item.error.text : ""
                        color: Theme.palette.error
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
            "This sets the price of 1 XMR in %1 on the feed %2 to %3 %4, signed from your account %5. "
            + "Every market naming the feed (%6) uses it from then on.")
            .arg(page.quoteName(page.postTarget))
            .arg(page.feedName(page.postTarget))
            .arg(page.fromBase(page.postPrice, page.decimals(page.postTarget)))
            .arg(page.unitName(page.postTarget))
            .arg(page.client.nameOf(page.client.oracleAccount))
            .arg(page.usedText(page.postTarget).toLowerCase())
        body: ColumnLayout {
            spacing: Theme.spacing.small
            SpendLine {
                objectName: "confirmOraclePostFee"
                Layout.fillWidth: true
                client: page.client
                spend: [{ spend: "feed_post" }]
                asked: confirmPost.visible
            }
            LogosText {
                Layout.fillWidth: true
                visible: page.postError !== ""
                text: page.postError
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }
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
                    page.client.feedPost(page.postTarget.account, page.postPrice, function (err, r, job) {
                        page.posting = false
                        if (err) { page.postError = err; return }
                        page.postNote = Z.sentNote({ outcome: qsTr("the price is posted") }, null, job)
                        confirmPost.close()
                    })
                }
            }
        ]
    }

    TurnOnDialog {
        id: confirmKeep
        objectName: "confirmOracleKeep"
        // How often the price reaches the age it is posted again at.
        readonly property int aDay: page.keepTarget ? Math.max(1, Math.round(86400000 / Z.num(page.keepTarget.refreshAfterMs))) : 1
        readonly property string price: !page.keepTarget ? "" : page.keepPrice || page.keepTarget.configuredPrice || page.keepTarget.price || ""
        client: page.client
        account: page.client.oracleAccount
        title: qsTr("Keep this price fresh?")
        message: page.keepTarget === null ? "" : qsTr(
            "From now on your node posts the price of 1 XMR on the feed %1 again by itself, each time it is %2 old (half of what the markets allow). "
            + "It posts %3, the price given here, whatever the market does: change it here when it moves.")
            .arg(page.feedName(page.keepTarget))
            .arg(Z.duration(page.keepTarget.refreshAfterMs))
            .arg(price === "" ? qsTr("the price the feed has") : page.fromBase(price, page.decimals(page.keepTarget)) + " " + page.unitName(page.keepTarget))
        onConfirmed: page.client.oracleKeepFresh(page.keepTarget.account, page.keepPrice, confirmKeep.settled)

        SpendLine {
            objectName: "oracleKeepFee"
            Layout.fillWidth: true
            client: page.client
            spend: [{ spend: "feed_post" }]
            asked: confirmKeep.visible
            words: amount => amount && qsTr("Each post costs about %1 in LEZ fees at the current price.").arg(amount)
        }
        SpendLine {
            objectName: "oracleKeepDailyFee"
            Layout.fillWidth: true
            client: page.client
            spend: [{ spend: "feed_post", count: confirmKeep.aDay }]
            asked: confirmKeep.visible
            words: amount => (confirmKeep.aDay === 1 ? qsTr("That is about one post a day")
                                                     : qsTr("That is about %1 posts a day").arg(Z.count(confirmKeep.aDay)))
                             + (amount ? qsTr(", %1 in all.").arg(amount) : ".")
        }
    }
}
