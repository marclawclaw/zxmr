import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Stakes.js" as S

// Relay · Headers: Monero's chain tip beside the one attested on LEZ, the
// heights as a double list that scrolls (Monero's block, and what LEZ holds
// there and who relayed it; cards on a phone), anchored at Monero's tip or at
// the newest header LEZ has (Follow), and the attestation itself under folded
// Technical details. What is read, kept and said of each row (Monero's blocks
// from monero_node_module, what the attestation holds from
// monero_attestation_module's `headers`, in the background) is zxmr_module's
// (`headers_view`, `headers_times`; headers_store.rs, headers.rs): this page draws
// what they answer. A header under challenge, while your node does not answer
// disputes for you, has a Respond button (with its deadline) on its row:
// `headers_answers`, answers.rs. The heights come last on the page; the table is as
// wide as its columns, centred, so that its empty sides scroll the page.
Page {
    id: page

    required property ZxmrClient client
    signal settingsRequested()
    signal deployRequested()
    // The Stakes page, from the push controls when they wait for a stake.
    signal stakesRequested()
    // A flagged row's header (hex): its entry on Disputes.
    signal disputeRequested(string claim)
    // A phone shows the heights as cards: a table's columns do not fit it.
    readonly property bool phone: Theme.windowClass(page.width) === "phone"

    readonly property bool unset: !client.attestationProgram && client.attestationError === ""
    readonly property var head: client.attestation
    readonly property var chain: head ? head.chain : null
    readonly property var config: head ? head.config : null
    readonly property var fraud: client.fraudParams
    readonly property var moneroTop: client.moneroTop
    // Read the node's blocks while this page shows.
    Binding { target: page.client; property: "headersWanted"; value: page.visible && page.head !== null }
    // And whether a false header may be pushed (the card under the push card), unless this is mainnet.
    Binding {
        target: page.client; property: "forgeWanted"
        value: page.visible && page.head !== null && page.client.headersNetwork.toLowerCase() !== "mainnet"
    }

    title: qsTr("Headers")
    subtitle: qsTr("Monero's chain, and the same chain as LEZ attests it. Every market names an attestation as its source of Monero's chain, and relayers' nodes push its headers.")

    // For tests: the confirmation of a Respond, a popup outside the item tree.
    readonly property alias respondDialog: respond
    RespondDialog { id: respond; objectName: "respondDialog"; client: page.client }

    // A dispute awaits your move and your node does not answer for you: said first, with the deadline.
    AnswerAttention {
        client: page.client
        prefix: "headers"
        linkText: qsTr("Go to Disputes ›")
        onLinked: page.disputeRequested("")
    }
    WatchOff { client: page.client; prefix: "headers" }

    // The attestation program is not deployed or initialized: a state to
    // set up, not an error. (A locked LEZ wallet is the page's setup block's.)
    SetupCard {
        objectName: "attestationSetup"
        visible: page.client.attestationSetup !== "" && page.client.attestationSetup !== "wallet_closed" && !page.unset
        client: page.client
        attestation: true
        code: page.client.attestationSetup
        program: page.client.attestationProgram
        onSettingsRequested: page.settingsRequested()
        onDeployRequested: page.deployRequested()
        onRetryRequested: page.client.refresh()
    }

    LogosStateView {
        objectName: "relayState"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.head === null && page.client.attestationNeeds === ""
        // Never the Loading kind: its spinner is an animation that keeps the window redrawing.
        kind: page.client.attestationError !== "" && !page.unset ? LogosStateView.Error : LogosStateView.Empty
        title: page.unset ? qsTr("No attestation configured")
             : page.client.attestationError !== "" ? qsTr("Could not read the attestation")
             : page.client.loading ? qsTr("Reading the attestation…") : qsTr("Not read yet")
        message: page.unset ? qsTr("Set the attestation program in Settings to see Monero's chain as LEZ knows it.")
               : page.client.attestationError !== "" ? page.client.attestationError
               : page.client.loading ? "" : qsTr("Refresh to read it.")
        rightActions: [
            LogosButton {
                objectName: "relaySettingsButton"
                visible: page.unset
                text: qsTr("Open Settings")
                onClicked: page.settingsRequested()
            }
        ]
    }

    // ── The two tips ─────────────────────────────────────────────────────

    component TipLine: ColumnLayout {
        id: line
        property string text: ""
        property string when: ""
        // The moment itself, in the time zone of Settings, as the tooltip says it.
        property string atText: ""
        property string caption: ""
        property color color: Theme.palette.text
        Layout.fillWidth: true
        spacing: 2
        RowLayout {
            Layout.fillWidth: true
            spacing: 0
            LogosText {
                objectName: "lineText"
                text: line.text
                color: line.color
                font.pixelSize: Theme.typography.subtitleText
                font.weight: Theme.typography.weightBold
                wrapMode: Text.Wrap
                Layout.maximumWidth: line.width
            }
            LogosText {
                visible: line.when !== ""
                text: line.when
                color: line.color
                font.pixelSize: Theme.typography.subtitleText
                font.weight: Theme.typography.weightBold
                HoverHandler { id: whenHover }
                HoverTip { hovered: whenHover.hovered && line.atText !== ""; text: line.atText }
            }
            Item { Layout.fillWidth: true }
        }
        LogosText {
            Layout.fillWidth: true
            visible: line.caption !== ""
            text: line.caption
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    Card {
        objectName: "tipsCard"
        visible: page.head !== null

        TipLine {
            objectName: "moneroTipLine"
            text: page.moneroTop ? qsTr("Monero chain tip: %1, mined ").arg(Z.count(page.moneroTop.height))
                : page.client.headersError !== "" ? qsTr("Monero chain tip: not read")
                : qsTr("Monero chain tip: reading…")
            when: page.moneroTop ? page.whenText(0) : ""
            atText: page.moneroTop ? page.client.momentText(Z.num(page.moneroTop.timestamp) * 1000) : ""
            caption: page.moneroTop ? qsTr("From your Monero node")
                : page.client.headersError
            color: page.moneroTop || page.client.headersError === "" ? Theme.palette.text : Theme.palette.error
        }
        TipLine {
            objectName: "attestedTipLine"
            readonly property int behind: page.moneroTop && page.chain ? Z.num(page.moneroTop.height) - Z.num(page.chain.tip.height) : 0
            text: page.chain ? qsTr("Attested tip: %1, moved ").arg(Z.count(page.chain.tip.height)) : ""
            when: page.head ? page.whenText(1) : ""
            atText: page.head ? page.client.momentText(page.client.attestationMs(page.head.stalls.advanced_at)) : ""
            caption: {
                if (!page.moneroTop) return qsTr("When the tip last moved on LEZ, by LEZ's own clock.")
                return behind <= 0 ? qsTr("Level with Monero.")
                     : behind === 1 ? qsTr("1 block behind Monero.") : qsTr("%1 blocks behind Monero.").arg(Z.count(behind))
            }
        }
        LogosText {
            objectName: "verificationText"
            Layout.fillWidth: true
            text: page.fraud
                ? qsTr("A header is final once its challenge window (%1) has passed, so the attested tip follows Monero by about that much. A relayer stakes on each header it pushes, and anyone can challenge a forged one with a fraud proof.")
                    .arg(Z.duration(page.client.attestationMs(page.fraud.challenge_window)))
                : qsTr("This is a test attestation: it takes the headers pushed to it without checking their proof of work. A production attestation checks them with fraud proofs.")
            color: Theme.palette.textSecondary
            wrapMode: Text.Wrap
        }
    }

    // ── The times in words ───────────────────────────────────────────────

    // The tips' times and the relay gaps', as zxmr_module's headers_times puts them: what
    // has happened is never "in".
    property var whenTexts: []
    readonly property var gapList: head ? head.stalls.stalls.slice().reverse().slice(0, 8) : []
    readonly property var whenItems: {
        const items = [{ at: moneroTop ? Z.num(moneroTop.timestamp) * 1000 : 0, tense: "past" },
                       { at: head ? client.attestationMs(head.stalls.advanced_at) : 0, tense: "past" }]
        for (const g of gapList) items.push({ at: client.attestationMs(g[0]), tense: "past" })
        return items
    }
    function whenText(i) { return i < whenTexts.length ? whenTexts[i] : "" }
    property int whenAsked: 0
    readonly property bool settled: page.client.headersView !== null
    onSettledChanged: Qt.callLater(askTimes)
    function askTimes() {
        if (!page.visible || page.head === null || !page.settled) return
        const mine = ++whenAsked
        client.call("headers_times", [client.fixtureMode ? client.fixture.now : Date.now(), JSON.stringify(whenItems)], function (err, texts) {
            if (mine === page.whenAsked && !err) page.whenTexts = texts
        })
    }
    onWhenItemsChanged: Qt.callLater(askTimes)

    // ── The heights, side by side ────────────────────────────────────────

    ListModel { id: heightRows }
    // The rows are zxmr_module's (`headers_view`): this puts them in the list in place, so a
    // list scrolled down stays where it is when a read brings new answers.
    function syncRows(list) {
        const n = heightRows.count
        for (let i = 0; i < list.length; ++i) {
            const r = list[i]
            const row = {
                height: r.heightText,
                heightNum: r.height,
                moneroHash: r.moneroShort,
                moneroFull: r.moneroHash,
                attestedHash: r.attestedShort,
                attestedFull: r.attestedHash,
                mined: r.minedText,
                minedAt: r.minedAtText,
                attested: r.extra,
                attestedAt: r.hint,
                relayer: r.relayerText,
                relayerShort: r.relayerShort,
                relayerHint: r.relayerHint,
                relayerFull: r.relayer,
                ours: r.ours,
                stateText: r.stateText,
                tone: r.tone,
                state: r.state,
                claim: r.claim,
                reasonText: r.reasonText,
                detail: r.detail,
                retry: r.retry,
                note: r.note,
                answerKey: r.answerKey,
                answerLine: r.answerLine,
                answerTone: r.answerTone,
                answerButton: r.answerButton
            }
            if (i < n) heightRows.set(i, row)
            else heightRows.append(row)
        }
        if (n > list.length) heightRows.remove(list.length, n - list.length)
    }
    readonly property var viewRows: client.headersView ? client.headersView.rows : []
    // Rows made stay while the page is hidden (a list emptied while its rows are made warns).
    onViewRowsChanged: if (page.visible) syncRows(viewRows)
    onVisibleChanged: { if (visible) syncRows(viewRows); Qt.callLater(askTimes) }
    Component.onCompleted: { syncRows(viewRows); Qt.callLater(askTimes) }

    // The list scrolled to its end asks for the page of older heights.
    readonly property int listRows: 8
    function nearEnd(view) {
        if (view.contentHeight > view.height && view.contentY + view.height >= view.contentHeight - view.height / 2)
            page.client.moreHeaders()
    }
    // The wheel over a list scrolls the list and stops at its top and its end: it does not go on to the
    // page, which would move under the pointer. A list with nothing to scroll leaves the wheel to the page.
    function wheelList(list, event) {
        const dy = (event.pixelDelta.y !== 0 ? event.pixelDelta.y : event.angleDelta.y / 2)
        const overflows = list.contentHeight > list.height
        const target = overflows ? list : page.flickable.contentItem
        const max = Math.max(0, target.contentHeight - target.height)
        target.contentY = Math.max(0, Math.min(max, target.contentY - dy))
    }
    // The newest height, at the top: a changed anchor starts the list there.
    function toNewest() {
        table.view.positionViewAtBeginning()
        cardList.positionViewAtBeginning()
    }
    Connections {
        target: page.client
        function onHeadersFollowChanged() { page.toNewest() }
    }

    component HoverText: LogosText {
        property string hint: ""
        property color tint: Theme.palette.text
        verticalAlignment: Text.AlignVCenter
        color: tint
        elide: Text.ElideRight
        HoverHandler { id: hover }
        HoverTip { hovered: hover.hovered && parent.hint !== ""; text: parent.hint }
    }

    // A tooltip made only while hovered: cells come and go with the rows.
    component HoverTip: Loader {
        property bool hovered: false
        property string text: ""
        anchors.fill: parent
        active: hovered
        sourceComponent: LogosToolTip { text: parent ? parent.text : ""; visible: true; openOnLongPress: false }
    }

    // ── The width of the table ───────────────────────────────────────────

    // Each column is as wide as its widest word (its title, or the longest thing it shows) and the cell's padding: the
    // table is as wide as its columns, never wider than the page. These are the words a row can have, set in the fonts
    // the cells use (hidden texts, so they are measured as the cells' are); the widths are fixed, so they stay put
    // while rows come and go. A hash is measured in zeros: the widest hex digit, where the font is not truly monospace.
    component Probe: Text {
        visible: false
        font.family: Theme.typography.publicSans
        font.pixelSize: Theme.typography.primaryText
        font.weight: Theme.typography.weightRegular
    }
    component HeadProbe: Probe {
        font.pixelSize: Theme.typography.secondaryText
        font.weight: Theme.typography.weightMedium
    }
    component MonoProbe: Probe { font.family: Theme.typography.mono }
    component ToneProbe: HeadProbe {}
    function fit() { return Math.ceil(Math.max.apply(null, arguments)) + 2 * Theme.spacing.medium }
    // The columns' widths, and so the table's (a narrower page drops or scrolls columns, as LogosTable does).
    readonly property real tableWidth: colHeight.minWidth + colMonero.minWidth + colMined.minWidth
                                       + colLez.minWidth + colRelayer.minWidth + colStatus.minWidth

    Item {
        id: measure
        visible: false
        // The widths of what a column shows.
        readonly property real heightWidth: heightProbe.implicitWidth
        readonly property real hash: hashProbe.implicitWidth
        readonly property real another: anotherProbe.implicitWidth
        // A relayer is its account in base58, cut to 6…4. W is the widest base58 letter where the font is not monospace.
        readonly property real account: accountProbe.implicitWidth
        // The longest a time can be said in: minutes, hours, then days.
        readonly property real mined: Math.max(minProbe.implicitWidth, hourProbe.implicitWidth, dayProbe.implicitWidth)
        // The longest status a row can have: its words, and what stands beside them (a link, or the Respond button).
        // A window paused by a dispute is longer than any: cut, and whole on hover.
        readonly property real status: Math.max(
            finalTone.implicitWidth, absentTone.implicitWidth, checkingTone.implicitWidth, differentTone.implicitWidth,
            windowTone.implicitWidth,
            falseTone.implicitWidth + Theme.spacing.small + Math.max(disputesLink.implicitWidth, respondButton.implicitWidth),
            unreadableTone.implicitWidth + Theme.spacing.small + retryLink.implicitWidth)
        Probe { id: heightProbe; text: "99,999,999" }
        MonoProbe { id: hashProbe; text: "0000…0000" }
        MonoProbe { id: anotherProbe; text: "another block" }
        MonoProbe { id: accountProbe; text: "WWWWWW…WWWW" }
        Probe { id: minProbe; text: "59 min ago" }
        Probe { id: hourProbe; text: "47 h ago" }
        Probe { id: dayProbe; text: "99 days ago" }
        ToneProbe { id: finalTone; text: "Final" }
        ToneProbe { id: absentTone; text: "Not on LEZ" }
        ToneProbe { id: checkingTone; text: "Checking…" }
        ToneProbe { id: differentTone; text: "Different block on LEZ" }
        ToneProbe { id: windowTone; text: "Pushed, final in 1 h 59 min" }
        ToneProbe { id: falseTone; text: "False header: challenge it" }
        ToneProbe { id: unreadableTone; text: "Couldn't read LEZ" }
        // The titles'.
        HeadProbe { id: headHeight; text: colHeight.title }
        HeadProbe { id: headMonero; text: colMonero.title }
        HeadProbe { id: headMined; text: colMined.title }
        HeadProbe { id: headLez; text: colLez.title }
        HeadProbe { id: headRelayer; text: colRelayer.title }
        HeadProbe { id: headStatus; text: colStatus.title }
        LogosLink { id: disputesLink; text: qsTr("Disputes ›") }
        LogosLink { id: retryLink; text: qsTr("Try again ›") }
        ActionButton { id: respondButton; primary: true; showReason: false; text: qsTr("Respond") }
    }

    PushCard { client: page.client; onStakesRequested: page.stakesRequested(); onSettingsRequested: page.settingsRequested() }
    ForgeCard {
        client: page.client
        onSettingsRequested: page.settingsRequested()
        onDisputesRequested: page.disputeRequested("")
    }

    // ── The attestation itself: checked once, then folded away ───────────

    Card {
        id: programCard
        objectName: "programCard"
        visible: page.head !== null
        title: qsTr("The attestation")
        readonly property var check: page.client.attestationCheck
        readonly property bool ok: !!check && check.ok === true
        RowLayout {
            objectName: "programCheckLine"
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            LogosText {
                Layout.alignment: Qt.AlignTop
                text: programCard.ok ? "✓" : "✕"
                visible: !!programCard.check
                color: programCard.ok ? Theme.palette.success : Theme.palette.error
                font.weight: Theme.typography.weightBold
            }
            LogosText {
                objectName: "programCheckText"
                Layout.fillWidth: true
                readonly property var line: Z.programCheckLine(page.client.attestationCheck)
                text: line.text
                color: line.tone === "ok" ? Theme.palette.success : line.tone === "bad" ? Theme.palette.error : Theme.palette.warning
                wrapMode: Text.Wrap
            }
        }

        Details {
            objectName: "programDetails"
            title: qsTr("Program account")
            Field { label: qsTr("Account"); mono: true; copyable: true; value: page.client.attestationProgram }
            Field {
                objectName: "imageIdField"
                label: qsTr("Build id")
                mono: true
                copyable: true
                value: programCard.check && programCard.check.imageId ? Z.hex(programCard.check.imageId) : qsTr("not read")
            }
            Field {
                objectName: "immutableField"
                label: qsTr("Immutable")
                readonly property var c: page.client.attestationCheck
                value: !c || c.immutable === undefined ? qsTr("not read") : c.immutable ? qsTr("yes: its code can never be replaced") : qsTr("no: its deployer can replace its code")
                valueColor: c && c.immutable === false ? Theme.palette.error : Theme.palette.text
            }
        }

        Details {
            objectName: "settingsDetails"
            title: qsTr("Limits and settings")
            TipLine {
                objectName: "forkDepthLine"
                text: page.config ? qsTr("Deepest reorg supported: %1 blocks").arg(Z.count(page.config.max_fork_depth)) : ""
                caption: page.config ? qsTr("A fork that branches more than %1 blocks below the attested tip is never followed, so neither is a Monero reorg that deep; its blocks may be pruned. Fixed when the attestation started.")
                                       .arg(Z.count(page.config.max_fork_depth)) : ""
            }
            TipLine {
                text: page.config ? qsTr("Evidence kept: %1 blocks").arg(Z.count(page.config.retention)) : ""
                caption: qsTr("How far below the attested tip a transaction can still be proven.")
            }
            Field { label: qsTr("Config hash"); mono: true; copyable: true; value: page.head && page.head.configHash ? Z.hex(page.head.configHash) : "" }
            Field {
                visible: page.fraud !== null
                label: qsTr("Relayer stake")
                value: page.fraud ? qsTr("%1; a challenger's bond %2 each").arg(S.lgo(page.fraud.stake)).arg(S.lgo(page.fraud.challenger_bond)) : ""
            }
            Field {
                visible: page.fraud !== null
                label: qsTr("Response window")
                value: page.fraud ? qsTr("%1 per move; unstaking waits %2").arg(Z.duration(page.client.attestationMs(page.fraud.response_window))).arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))) : ""
            }
        }

        // Relay gaps: what markets extend deadlines by.
        Details {
            id: gaps
            objectName: "relayGapsCard"
            readonly property var items: page.head ? page.head.stalls.stalls.slice().reverse() : []
            visible: items.length > 0
            title: qsTr("Relay gaps")
            LogosText {
                Layout.fillWidth: true
                text: qsTr("Times the attested tip fell behind Monero, and how far: when it caught up, and how old its tip was by then. Markets extend a deadline that fell in a gap. The longest are kept.")
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                wrapMode: Text.Wrap
            }
            Repeater {
                model: gaps.items.slice(0, 8)
                delegate: Field {
                    required property var modelData
                    required property int index
                    labelWidth: 160
                    label: page.whenText(2 + index)
                    value: qsTr("caught up after %1 behind").arg(Z.duration(page.client.attestationMs(modelData[1])))
                }
            }
        }
    }

    Card {
        objectName: "headersCard"
        visible: page.head !== null
        title: qsTr("Recent heights")
        subtitle: qsTr("Monero's blocks, newest first; scroll down for older ones. The Monero block hash is the block your Monero node has at that height; the block hash on LEZ is the one the attestation program holds for that height on LEZ, which is what was pushed, and the relayer is who pushed it. Green: final, and the same block. Amber: pushed, waiting out its challenge window, or past it and waiting to be finalized. Red: a different block on LEZ, or a header found false, which is what challenges are for; open it in Disputes.")

        // The table is as wide as its columns and in the middle of the card; what is said about it (Follow, its
        // notes, the hint under it) stands on its left edge. The empty sides are the page's to scroll by.
        Item {
            id: tableBox
            Layout.fillWidth: true
            implicitHeight: tableColumn.implicitHeight
            ColumnLayout {
                id: tableColumn
                objectName: "headersTableColumn"
                // As wide as the table's columns, or the page, whichever is less; in the middle.
                width: page.phone ? tableBox.width : Math.min(tableBox.width, page.tableWidth)
                x: (tableBox.width - width) / 2
                spacing: Theme.spacing.medium

                RowLayout {
                    objectName: "followRow"
                    Layout.fillWidth: true
                    spacing: Theme.spacing.medium
                    LogosText { text: qsTr("Follow"); font.weight: Theme.typography.weightBold }
                    LogosRadioButton {
                        objectName: "followMonero"
                        text: qsTr("Monero")
                        checked: page.client.headersFollow === "monero"
                        onClicked: page.client.headersFollow = "monero"
                    }
                    LogosRadioButton {
                        objectName: "followLez"
                        text: qsTr("LEZ")
                        checked: page.client.headersFollow === "lez"
                        onClicked: page.client.headersFollow = "lez"
                    }
                    Item { Layout.fillWidth: true }
                }
                LogosText {
                    objectName: "followHelp"
                    Layout.fillWidth: true
                    text: page.client.headersFollow === "lez"
                        ? qsTr("The list starts at the newest header LEZ has, including headers still in their challenge window.")
                        : qsTr("The list starts at Monero's newest block.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }

                LogosText {
                    objectName: "headersNote"
                    Layout.fillWidth: true
                    visible: heightRows.count === 0
                    text: page.client.headersError !== "" ? qsTr("Monero's blocks could not be read: %1").arg(page.client.headersError)
                        : page.client.headersReading ? qsTr("Reading Monero's blocks…") : qsTr("Not read yet: refresh to read them.")
                    color: page.client.headersError !== "" ? Theme.palette.error : Theme.palette.textTertiary
                    wrapMode: Text.Wrap
                }
                // The attestation module is busy (sending a push): the rows wait, they have not failed.
                LogosText {
                    objectName: "headersBusy"
                    Layout.fillWidth: true
                    visible: page.client.headersBusy !== ""
                    text: page.client.headersBusy
                    color: Theme.palette.textTertiary
                    wrapMode: Text.Wrap
                }

                LogosTable {
                    id: table
                    objectName: "headersTable"
                    Layout.fillWidth: true
                    // Its own scroll area: a page of rows high, then the list scrolls.
                    Layout.preferredHeight: headerHeight + Math.min(heightRows.count, page.listRows) * rowHeight + 2
                    visible: heightRows.count > 0 && !page.phone
                    model: heightRows
                    // Two lines where a header awaits your answer: its deadline under its status.
                    rowHeight: 56
                    rowsOpen: true
                    onRowClicked: (index, row) => { if (row.claim) page.disputeRequested(row.claim) }
                    Connections {
                        target: table.view
                        function onContentYChanged() { page.nearEnd(table.view) }
                    }
                    WheelHandler { parent: table.view; onWheel: event => page.wheelList(table.view, event) }
                    function hashTint(row) {
                        return !row ? Theme.palette.text : row.state === "final" ? Theme.palette.success
                             : row.state === "different" || row.state === "false" ? Theme.palette.error
                             : row.state === "window" || row.state === "finalizing" ? Theme.palette.warning : Theme.palette.textTertiary
                    }
                    columns: [
                        LogosTableColumn { id: colHeight; title: qsTr("Monero block height"); role: "height"; minWidth: page.fit(headHeight.implicitWidth, measure.heightWidth) },
                        LogosTableColumn {
                            id: colMonero; title: qsTr("Monero block hash"); role: "moneroHash"; minWidth: page.fit(headMonero.implicitWidth, measure.hash)
                            cellDelegate: HoverText { text: rowItem ? rowItem.moneroHash : ""; font.family: Theme.typography.mono
                                                      hint: rowItem ? rowItem.moneroFull : ""
                                                      tint: rowItem && rowItem.state === "final" ? Theme.palette.success : Theme.palette.text }
                        },
                        LogosTableColumn {
                            id: colMined; title: qsTr("Mined"); role: "mined"; minWidth: page.fit(headMined.implicitWidth, measure.mined); priority: 2
                            cellDelegate: HoverText { text: rowItem ? rowItem.mined : ""; hint: rowItem ? rowItem.minedAt : "" }
                        },
                        LogosTableColumn {
                            id: colLez; title: qsTr("Block hash on LEZ"); role: "attestedHash"; minWidth: page.fit(headLez.implicitWidth, measure.hash, measure.another)
                            cellDelegate: HoverText {
                                text: rowItem ? rowItem.attestedHash : ""
                                font.family: Theme.typography.mono
                                hint: rowItem ? (rowItem.note || rowItem.attestedFull) : ""
                                tint: table.hashTint(rowItem)
                            }
                        },
                        // Who pushed it: "you", or the other relayer's address, cut, with its copy button.
                        LogosTableColumn {
                            id: colRelayer; title: qsTr("Relayer"); role: "relayerShort"; minWidth: page.fit(headRelayer.implicitWidth, measure.account + Theme.spacing.tiny + 24); priority: 1
                            cellDelegate: RowLayout {
                                spacing: Theme.spacing.tiny
                                HoverText {
                                    objectName: rowItem && rowItem.relayerFull !== "" ? "relayerText" : ""
                                    Layout.fillWidth: true
                                    Layout.fillHeight: true
                                    text: rowItem ? rowItem.relayerShort : ""
                                    hint: rowItem ? rowItem.relayerHint : ""
                                    font.family: rowItem && rowItem.relayerFull !== "" && !rowItem.ours ? Theme.typography.mono : font.family
                                    tint: rowItem && rowItem.ours ? Theme.palette.primary : rowItem && rowItem.relayerFull !== "" ? Theme.palette.text : Theme.palette.textTertiary
                                    font.weight: rowItem && rowItem.ours ? Theme.typography.weightBold : Font.Normal
                                }
                                LogosCopyButton {
                                    objectName: rowItem && rowItem.relayerFull !== "" ? "relayerCopy" : ""
                                    visible: rowItem ? rowItem.relayerFull !== "" : false
                                    value: rowItem ? rowItem.relayerFull : ""
                                    size: 24
                                    iconSize: 14
                                }
                            }
                        },
                        LogosTableColumn {
                            id: colStatus; title: qsTr("Status"); role: "stateText"; minWidth: page.fit(headStatus.implicitWidth, measure.status)
                            cellDelegate: ColumnLayout {
                                spacing: 0
                                RowLayout {
                                    Layout.fillWidth: true
                                    Layout.fillHeight: true
                                    spacing: Theme.spacing.small
                                    Tone {
                                        text: rowItem ? rowItem.stateText : ""; tone: rowItem ? rowItem.tone : "info"
                                        elide: Text.ElideRight
                                        HoverHandler { id: stateHover }
                                        // The raw words of an error, and why a header is false, on hover.
                                        HoverTip { hovered: stateHover.hovered && rowItem && (rowItem.note !== "" || rowItem.reasonText !== "")
                                                   text: rowItem ? [rowItem.reasonText, rowItem.note].filter(t => t !== "").join("\n") : "" }
                                    }
                                    LogosLink {
                                        // The Respond button takes its place on a row that awaits your answer (the row opens the dispute too).
                                        visible: rowItem ? rowItem.state === "false" && rowItem.claim !== "" && rowItem.answerKey === "" : false
                                        text: qsTr("Disputes ›")
                                        onActivated: page.disputeRequested(rowItem.claim)
                                    }
                                    LogosLink {
                                        objectName: "retryLink"
                                        visible: rowItem ? rowItem.retry : false
                                        text: qsTr("Try again ›")
                                        onActivated: page.client.readHeaders()
                                    }
                                    ActionButton {
                                        // Named only on the row that awaits an answer: a table has a button for each row.
                                        objectName: rowItem && rowItem.answerKey !== "" ? "respondButton" : ""
                                        visible: rowItem ? rowItem.answerKey !== "" : false
                                        primary: true
                                        showReason: false
                                        reason: page.client.respondBlocked
                                        text: rowItem ? rowItem.answerButton : ""
                                        onClicked: respond.ask(rowItem.answerKey)
                                    }
                                }
                                // Under the status, in plain words: why Respond is greyed out, when to respond and what it
                                // costs, else why it is false or could not be read.
                                Tone {
                                    objectName: rowItem && rowItem.answerKey !== "" ? "respondLine" : (rowItem && rowItem.detail !== "" ? "detailLine" : "")
                                    Layout.fillWidth: true
                                    visible: rowItem ? (rowItem.answerKey !== "" || rowItem.detail !== "") : false
                                    text: rowItem ? (rowItem.answerKey !== "" ? page.client.respondBlocked || rowItem.answerLine : rowItem.detail) : ""
                                    tone: rowItem ? (rowItem.answerKey !== "" ? rowItem.answerTone : "info") : "info"
                                    font.pixelSize: Theme.typography.secondaryText
                                    elide: Text.ElideRight
                                    HoverHandler { id: respondHover }
                                    HoverTip {
                                        hovered: respondHover.hovered && rowItem && (rowItem.answerKey !== "" || rowItem.detail !== "")
                                        text: rowItem ? (rowItem.answerKey !== "" ? [page.client.respondBlocked, rowItem.answerLine].filter(t => t !== "").join("\n") : [rowItem.detail, rowItem.note].filter(t => t !== "").join("\n")) : ""
                                    }
                                }
                            }
                        }
                    ]
                }

                // On a phone: one card for each height, in the table's order, in a list of its own.
                ListView {
                    id: cardList
                    objectName: "headersCardList"
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.min(contentHeight, 440)
                    visible: heightRows.count > 0 && page.phone
                    clip: true
                    spacing: Theme.spacing.small
                    boundsBehavior: Flickable.StopAtBounds
                    model: heightRows
                    onContentYChanged: page.nearEnd(cardList)
                    WheelHandler { onWheel: event => page.wheelList(cardList, event) }
                    delegate: Rectangle {
                        id: heightCard
                        // The row's roles (height and state are Item's own names).
                        required property var model
                        width: ListView.view.width
                        height: cardColumn.implicitHeight + 2 * Theme.spacing.medium
                        color: "transparent"
                        radius: Theme.spacing.radiusSmall
                        border.width: Theme.size.borderWidth
                        border.color: model.state === "false" || model.state === "different" ? Theme.palette.error : Theme.palette.borderHairline
                        ColumnLayout {
                            id: cardColumn
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: Theme.spacing.medium
                            spacing: Theme.spacing.tiny
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spacing.small
                                LogosText { text: heightCard.model.height; font.weight: Theme.typography.weightBold }
                                Tone { Layout.fillWidth: true; text: heightCard.model.stateText; tone: heightCard.model.tone; wrapMode: Text.Wrap }
                            }
                            LogosText {
                                Layout.fillWidth: true
                                text: qsTr("On Monero %1 · on LEZ %2").arg(heightCard.model.moneroHash).arg(heightCard.model.attestedHash)
                                font.family: Theme.typography.mono
                                font.pixelSize: Theme.typography.secondaryText
                                color: Theme.palette.textSecondary
                                wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                            }
                            LogosText {
                                Layout.fillWidth: true
                                text: [qsTr("Mined %1").arg(heightCard.model.mined), heightCard.model.attested, heightCard.model.relayer]
                                      .filter(t => t !== "").join(" · ")
                                font.pixelSize: Theme.typography.secondaryText
                                color: Theme.palette.textTertiary
                                wrapMode: Text.Wrap
                            }
                            LogosText {
                                Layout.fillWidth: true
                                visible: heightCard.model.reasonText !== ""
                                text: heightCard.model.reasonText
                                font.pixelSize: Theme.typography.secondaryText
                                color: Theme.palette.textTertiary
                                wrapMode: Text.Wrap
                            }
                            LogosLink {
                                visible: heightCard.model.state === "false" && heightCard.model.claim !== ""
                                text: qsTr("Disputes ›")
                                onActivated: page.disputeRequested(heightCard.model.claim)
                            }
                            LogosLink {
                                objectName: "retryLinkCard"
                                visible: heightCard.model.retry
                                text: qsTr("Try again ›")
                                onActivated: page.client.readHeaders()
                            }
                            Tone {
                                objectName: heightCard.model.answerKey !== "" ? "respondLineCard" : ""
                                Layout.fillWidth: true
                                visible: heightCard.model.answerKey !== ""
                                text: heightCard.model.answerLine
                                tone: heightCard.model.answerTone
                                wrapMode: Text.Wrap
                            }
                            ActionButton {
                                objectName: heightCard.model.answerKey !== "" ? "respondButtonCard" : ""
                                visible: heightCard.model.answerKey !== ""
                                primary: true
                                reason: page.client.respondBlocked
                                text: heightCard.model.answerButton
                                onClicked: respond.ask(heightCard.model.answerKey)
                            }
                        }
                    }
                }

                LogosText {
                    objectName: "olderNote"
                    Layout.fillWidth: true
                    visible: heightRows.count > 0 && page.client.headersMore
                    text: page.client.headersReading ? qsTr("Reading older heights…") : qsTr("Scroll down for older heights.")
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                }
            }
        }
    }
}
