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
// Technical details. Monero's side is monero_node_module's (`get_info`, and
// `get_block_headers_range` through its `raw_json_rpc`); LEZ's is
// monero_attestation_module's (`attestation("")`; `headers`, v0.3.4: each
// height's final block and pending headers pushed; `suspicious_headers`: the
// headers it finds forged; from an older module, `place` of each block's miner
// transaction instead). What to read, each row's state and every time in words
// are zxmr_module's (`headers_plan`, `headers_rows`, `headers_times`;
// headers.rs): this page draws what they answer. A header under challenge,
// while your node does not answer disputes for you, has a Respond button
// (with its deadline) on its row: `headers_answers`, answers.rs.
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
    // What the module is asked for each row: Monero's blocks and what LEZ holds at the window's heights.
    readonly property var rowsEnv: ({
        now: client.now, headers: client.moneroHeaders, window: client.headersWindow,
        tip: chain ? chain.tip : null, advancedAt: head ? client.attestationMs(head.stalls.advanced_at) : 0,
        attested: client.attestedHeights, placed: client.placed, suspicious: client.suspicious,
        lez: client.lez, lezError: client.lezError, fraud: fraud !== null,
        // The disputes that await your move, by height (left out when none: a row says nothing then).
        answers: client.answers.items.length > 0 ? client.answers.items : undefined })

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

    // The attestation program is not deployed or initialized: a state to
    // set up, not an error. (No LEZ wallet open is the app-wide card's.)
    SetupCard {
        objectName: "attestationSetup"
        visible: page.client.attestationSetup !== "" && !page.unset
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
        kind: page.unset ? LogosStateView.Empty
            : page.client.attestationError !== "" ? LogosStateView.Error
            : page.client.loading ? LogosStateView.Loading : LogosStateView.Empty
        title: page.unset ? qsTr("No attestation configured")
             : page.client.attestationError !== "" ? qsTr("Could not read the attestation")
             : page.client.loading ? qsTr("Reading the attestation") : qsTr("Not read yet")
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
        property real at: 0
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
                HoverTip { hovered: whenHover.hovered && line.at > 0; text: Z.absolute(line.at) }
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
            at: page.moneroTop ? Z.num(page.moneroTop.timestamp) * 1000 : 0
            caption: page.moneroTop ? qsTr("From your Monero node")
                : page.client.headersError
            color: page.moneroTop || page.client.headersError === "" ? Theme.palette.text : Theme.palette.error
        }
        TipLine {
            objectName: "attestedTipLine"
            readonly property int behind: page.moneroTop && page.chain ? Z.num(page.moneroTop.height) - Z.num(page.chain.tip.height) : 0
            text: page.chain ? qsTr("Attested tip: %1, moved ").arg(Z.count(page.chain.tip.height)) : ""
            when: page.head ? page.whenText(1) : ""
            at: page.head ? page.client.attestationMs(page.head.stalls.advanced_at) : 0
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
    // A fixture's reads answer in an order that is its own, so a fixture's rows and times are asked
    // for once its reads are in; a node's come as each read does (a row says "Checking…" until then).
    readonly property bool settled: !(page.client.fixtureMode && page.client.headersReading)
    onSettledChanged: { Qt.callLater(askRows); Qt.callLater(askTimes) }
    function askTimes() {
        if (!page.visible || page.head === null || !page.settled) return
        const mine = ++whenAsked
        client.call("headers_times", [client.now, JSON.stringify(whenItems)], function (err, texts) {
            if (mine === page.whenAsked && !err) page.whenTexts = texts
        })
    }
    onWhenItemsChanged: Qt.callLater(askTimes)

    // ── The heights, side by side ────────────────────────────────────────

    ListModel { id: heightRows }
    property int rowsAsked: 0
    // The rows are zxmr_module's (headers_rows): this puts them in the list in place, so a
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
                minedAt: Z.absolute(r.mined),
                attested: r.extra,
                attestedAt: r.hint,
                relayer: r.relayerText,
                relayerFull: r.relayer,
                ours: r.ours,
                stateText: r.stateText,
                tone: r.tone,
                state: r.state,
                claim: r.claim,
                reasonText: r.reasonText,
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
    function askRows() {
        // Rows made stay while the page is hidden (a list emptied while its rows are made warns).
        if (!page.settled || !page.visible || page.head === null) return
        if (!page.rowsEnv.window) { if (heightRows.count > 0) syncRows([]); return }
        const mine = ++rowsAsked
        client.call("headers_rows", [JSON.stringify(page.rowsEnv)], function (err, list) {
            if (mine !== page.rowsAsked) return
            if (!err) syncRows(list)
        })
    }
    onRowsEnvChanged: Qt.callLater(askRows)
    onVisibleChanged: { Qt.callLater(askRows); Qt.callLater(askTimes) }
    Component.onCompleted: { Qt.callLater(askRows); Qt.callLater(askTimes) }

    // The list scrolled to its end asks for the page of older heights.
    readonly property int listRows: 8
    function nearEnd(view) {
        if (view.contentHeight > view.height && view.contentY + view.height >= view.contentHeight - view.height / 2)
            page.client.moreHeaders()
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

    PushCard { client: page.client; onStakesRequested: page.stakesRequested(); onSettingsRequested: page.settingsRequested() }
    ForgeCard {
        client: page.client
        onSettingsRequested: page.settingsRequested()
        onDisputesRequested: page.disputeRequested("")
    }

    Card {
        objectName: "headersCard"
        visible: page.head !== null
        title: qsTr("Recent heights")
        subtitle: qsTr("Monero's blocks, newest first; scroll down for older ones. Hash on Monero is the block your Monero node has at that height; Hash on LEZ is the block hash the attestation program holds for that height on LEZ, which is what was pushed. Green: final, and the same block. Amber: pushed, waiting out its challenge window. Red: a different block on LEZ, or a header found false, which is what challenges are for; open it in Disputes.")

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
            function hashTint(row) {
                return !row ? Theme.palette.text : row.state === "final" ? Theme.palette.success
                     : row.state === "different" || row.state === "false" ? Theme.palette.error
                     : row.state === "window" ? Theme.palette.warning : Theme.palette.textTertiary
            }
            // The relayer under the time on LEZ, where it is known (a final block's is not kept).
            columns: [
                LogosTableColumn { title: qsTr("Height"); role: "height"; minWidth: 100 },
                LogosTableColumn {
                    title: qsTr("Hash on Monero"); role: "moneroHash"; minWidth: 110
                    cellDelegate: HoverText { text: rowItem ? rowItem.moneroHash : ""; font.family: Theme.typography.mono
                                              hint: rowItem ? rowItem.moneroFull : ""
                                              tint: rowItem && rowItem.state === "final" ? Theme.palette.success : Theme.palette.text }
                },
                LogosTableColumn {
                    title: qsTr("Mined"); role: "mined"; minWidth: 95; priority: 2
                    cellDelegate: HoverText { text: rowItem ? rowItem.mined : ""; hint: rowItem ? rowItem.minedAt : "" }
                },
                LogosTableColumn {
                    title: qsTr("Hash on LEZ"); role: "attestedHash"; minWidth: 110
                    cellDelegate: HoverText {
                        text: rowItem ? rowItem.attestedHash : ""
                        font.family: Theme.typography.mono
                        hint: rowItem ? (rowItem.note || rowItem.attestedFull) : ""
                        tint: table.hashTint(rowItem)
                    }
                },
                LogosTableColumn {
                    title: qsTr("On LEZ"); role: "attested"; minWidth: 150; priority: 1
                    cellDelegate: ColumnLayout {
                        spacing: 0
                        HoverText { Layout.fillWidth: true; Layout.fillHeight: true; text: rowItem ? rowItem.attested : ""; hint: rowItem ? rowItem.attestedAt : ""
                                    verticalAlignment: rowItem && rowItem.relayerFull ? Text.AlignBottom : Text.AlignVCenter }
                        HoverText {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            visible: rowItem ? rowItem.relayerFull !== "" : false
                            text: rowItem ? rowItem.relayer : ""
                            hint: rowItem ? rowItem.relayerFull : ""
                            font.pixelSize: Theme.typography.secondaryText
                            tint: rowItem && rowItem.ours ? Theme.palette.primary : Theme.palette.textTertiary
                            font.weight: rowItem && rowItem.ours ? Theme.typography.weightBold : Font.Normal
                            verticalAlignment: Text.AlignTop
                        }
                    }
                },
                LogosTableColumn {
                    title: qsTr("Status"); role: "stateText"; minWidth: 190; fillWidth: true
                    cellDelegate: ColumnLayout {
                        spacing: 0
                        RowLayout {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            spacing: Theme.spacing.small
                            Tone { text: rowItem ? rowItem.stateText : ""; tone: rowItem ? rowItem.tone : "info"
                                   HoverHandler { id: stateHover }
                                   HoverTip { hovered: stateHover.hovered && rowItem && rowItem.reasonText !== ""; text: rowItem ? rowItem.reasonText : "" } }
                            LogosLink {
                                visible: rowItem ? rowItem.state === "false" && rowItem.claim !== "" : false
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
                                reason: page.client.answers.blocked
                                text: rowItem ? rowItem.answerButton : ""
                                onClicked: respond.ask(rowItem.answerKey)
                            }
                        }
                        // When to respond and what it costs, under the status.
                        Tone {
                            objectName: rowItem && rowItem.answerKey !== "" ? "respondLine" : ""
                            Layout.fillWidth: true
                            visible: rowItem ? rowItem.answerKey !== "" : false
                            text: rowItem ? rowItem.answerLine : ""
                            tone: rowItem ? rowItem.answerTone : "info"
                            font.pixelSize: Theme.typography.secondaryText
                            elide: Text.ElideRight
                            HoverHandler { id: respondHover }
                            HoverTip { hovered: respondHover.hovered && rowItem && rowItem.answerKey !== ""; text: rowItem ? rowItem.answerLine : "" }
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
                        reason: page.client.answers.blocked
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
}
