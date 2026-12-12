import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z

// Relay · Headers: Monero's chain tip beside the one attested on LEZ, the
// last heights as a double list (Monero's block, and what LEZ holds there
// and who relayed it), the attestation's program account, and details.
// Monero's side is monero_node_module's (`get_info`, and
// `get_block_headers_range` through its `raw_json_rpc`); LEZ's is
// monero_attestation_module's (`attestation("")`; `headers`, v0.3.4: each
// height's final block and pending claims; `suspicious_headers`: the claims
// it finds false; from an older module, `place` of each block's miner
// transaction instead).
Page {
    id: page

    required property ZxmrClient client
    signal settingsRequested()
    signal deployRequested()
    // A flagged row's claim (hex): its entry on Disputes.
    signal disputeRequested(string claim)

    readonly property bool unset: !client.attestationProgram && client.attestationError === ""
    readonly property var head: client.attestation
    readonly property var chain: head ? head.chain : null
    readonly property var config: head ? head.config : null
    readonly property var fraud: client.fraudParams
    readonly property var moneroTop: client.moneroTop
    readonly property var rows: Z.headerRows(client.moneroHeaders, chain ? chain.tip : null,
                                             head ? client.attestationMs(head.stalls.advanced_at) : 0,
                                             client.placed, client.suspicious, fraud !== null, client.attestedHeights)

    // Read the node's last blocks while this page shows.
    Binding { target: page.client; property: "headersWanted"; value: page.visible && page.head !== null }

    title: qsTr("Headers")
    subtitle: qsTr("Monero's chain, and the same chain as LEZ attests it: every market names an attestation as its source of chain state, and relayers' nodes push its headers.")

    function stateText(r) {
        return r.state === "match" ? qsTr("Match")
             : r.state === "differs" ? qsTr("Differs")
             : r.state === "flagged" ? (r.reason === "not_on_main_chain" ? qsTr("Claim off Monero's chain") : qsTr("Forged claim"))
             : r.state === "unread" ? qsTr("Not read")
             : r.state === "window" ? qsTr("In challenge window")
             : !page.fraud ? qsTr("Not attested yet")
             : page.client.attestedHeights !== null ? qsTr("Not claimed yet") : qsTr("Not final yet")
    }
    function stateTone(r) {
        return r.state === "match" ? "ok" : r.state === "differs" || r.state === "flagged" ? "bad"
             : r.state === "window" || r.state === "pending" ? "wait" : "info"
    }
    // LEZ's time for the row: when the tip moved (the attestation's clock),
    // when a claim was made and when its window ends, or just final.
    function attestedText(r) {
        if (r.state === "flagged" || r.state === "window")
            return r.windowEndsAt ? qsTr("final %1").arg(Z.relative(r.windowEndsAt, page.client.now)) : qsTr("in dispute")
        if (r.attestedAt) return qsTr("included %1").arg(Z.relative(r.attestedAt, page.client.now))
        if (r.state === "match" || r.state === "differs") return qsTr("final")
        return ""
    }
    function attestedHint(r) {
        if (r.state === "flagged" || r.state === "window")
            return (r.claimedAt ? qsTr("Claimed %1 (%2)").arg(Z.relative(r.claimedAt, page.client.now)).arg(Z.absolute(r.claimedAt)) : qsTr("Claimed"))
                 + (r.windowEndsAt ? qsTr("; final at %1 unless challenged").arg(Z.absolute(r.windowEndsAt)) : qsTr("; its window paused by a dispute"))
        if (r.attestedAt) return qsTr("Included %1 (the attestation's clock)").arg(Z.absolute(r.attestedAt))
        if (r.state === "match" || r.state === "differs") return qsTr("Final on LEZ; when it was finalized is not recorded")
        return ""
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
            text: page.moneroTop ? qsTr("Monero chain tip: %1, mined ").arg(Z.group(String(page.moneroTop.height)))
                : page.client.headersError !== "" ? qsTr("Monero chain tip: not read")
                : qsTr("Monero chain tip: reading…")
            when: page.moneroTop ? Z.relative(Z.num(page.moneroTop.timestamp) * 1000, page.client.now) : ""
            at: page.moneroTop ? Z.num(page.moneroTop.timestamp) * 1000 : 0
            caption: page.moneroTop ? qsTr("From your Monero node (monero_node_module, %1)").arg(page.client.headersNetwork)
                : page.client.headersError
            color: page.moneroTop || page.client.headersError === "" ? Theme.palette.text : Theme.palette.error
        }
        TipLine {
            objectName: "attestedTipLine"
            readonly property int behind: page.moneroTop && page.chain ? Z.num(page.moneroTop.height) - Z.num(page.chain.tip.height) : 0
            text: page.chain ? qsTr("Attested tip: %1, included ").arg(Z.group(String(page.chain.tip.height))) : ""
            when: page.head ? Z.relative(page.client.attestationMs(page.head.stalls.advanced_at), page.client.now) : ""
            at: page.head ? page.client.attestationMs(page.head.stalls.advanced_at) : 0
            caption: {
                const where = qsTr("Included: when the tip last moved on LEZ, by the attestation's own clock (LEZ time).")
                if (!page.moneroTop) return where
                const gap = behind <= 0 ? qsTr("Level with Monero.")
                          : behind === 1 ? qsTr("1 block behind Monero.") : qsTr("%1 blocks behind Monero.").arg(behind)
                const why = page.fraud ? qsTr(" A header is final once its challenge window has passed, so the attested tip follows Monero by about that much.") : ""
                return gap + why + " " + where
            }
        }
        RowLayout {
            objectName: "verificationLine"
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            Tone {
                Layout.alignment: Qt.AlignTop
                text: page.fraud ? qsTr("Verified optimistically, by fraud proofs") : qsTr("Devnet mode")
                tone: page.fraud ? "ok" : "info"
            }
            LogosText {
                objectName: "verificationText"
                Layout.fillWidth: true
                text: page.fraud
                    ? qsTr("Challenge window %1: a relayer stakes on each header it claims, and any watcher can challenge a false one within the window with a fraud proof.")
                        .arg(Z.duration(page.client.attestationMs(page.fraud.challenge_window)))
                    : qsTr("Proof of work isn't verified on this test attestation; production attestations verify it with fraud proofs.")
                color: Theme.palette.textSecondary
                wrapMode: Text.Wrap
            }
        }
    }

    // ── The last heights, side by side ───────────────────────────────────

    ListModel { id: heightRows }
    // Only while the page shows: a hidden table's cells are not made.
    function rebuild() {
        if (!page.visible) return
        heightRows.clear()
        for (const r of rows) {
            const shown = r.attestedHash !== "" || r.state === "differs"
            heightRows.append({
                height: Z.group(String(r.height)),
                moneroHash: Z.short(r.moneroHash, 4),
                moneroFull: r.moneroHash,
                lezHeight: shown ? Z.group(String(r.height)) : "—",
                attestedHash: r.attestedHash ? Z.short(r.attestedHash, 4)
                            : r.state === "differs" ? qsTr("another block") : "—",
                attestedFull: r.attestedHash,
                mined: Z.relative(r.mined, page.client.now),
                minedAt: Z.absolute(r.mined),
                attested: page.attestedText(r),
                attestedAt: page.attestedHint(r),
                relayer: r.relayer ? (r.ours ? qsTr("us · %1").arg(Z.short(r.relayer)) : Z.short(r.relayer)) : "—",
                relayerFull: r.relayer,
                ours: r.ours,
                stateText: page.stateText(r),
                tone: page.stateTone(r),
                state: r.state,
                claim: r.claim,
                note: r.note
            })
        }
    }
    onRowsChanged: rebuild()
    onVisibleChanged: rebuild()
    Component.onCompleted: rebuild()
    Connections {
        target: page.client
        function onNowChanged() { page.rebuild() }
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

    PushCard { client: page.client }

    Card {
        objectName: "headersCard"
        visible: page.head !== null
        title: qsTr("Recent heights")
        subtitle: qsTr("Monero's last %1 blocks, each beside what LEZ holds at that height and who relayed it. Green: the same block. Amber: claimed and in its challenge window, or not claimed yet. Red: LEZ holds, or someone claims, another block there, which is what watchers and Challenge are for; open it in Disputes.").arg(page.client.headerCount)

        LogosText {
            objectName: "headersNote"
            Layout.fillWidth: true
            visible: heightRows.count === 0
            text: page.client.headersError !== "" ? qsTr("Monero's blocks could not be read: %1").arg(page.client.headersError)
                : page.client.headersReading ? qsTr("Reading Monero's last blocks…") : qsTr("Not read yet: refresh to read them.")
            color: page.client.headersError !== "" ? Theme.palette.error : Theme.palette.textTertiary
            wrapMode: Text.Wrap
        }

        LogosTable {
            id: table
            objectName: "headersTable"
            Layout.fillWidth: true
            Layout.preferredHeight: showingCards ? implicitHeight : headerHeight + heightRows.count * rowHeight + 2
            visible: heightRows.count > 0
            model: heightRows
            rowHeight: 48
            rowsOpen: true
            phoneCards: true
            onRowClicked: (index, row) => { if (row.claim) page.disputeRequested(row.claim) }
            function hashTint(row) {
                return !row ? Theme.palette.text : row.state === "match" ? Theme.palette.success
                     : row.state === "differs" || row.state === "flagged" ? Theme.palette.error
                     : row.state === "window" ? Theme.palette.warning : Theme.palette.textTertiary
            }
            columns: [
                // Monero's side.
                LogosTableColumn { title: qsTr("Monero height"); role: "height"; minWidth: 100 },
                LogosTableColumn {
                    title: qsTr("Monero hash"); role: "moneroHash"; minWidth: 100
                    cellDelegate: HoverText { text: rowItem ? rowItem.moneroHash : ""; font.family: Theme.typography.mono
                                              hint: rowItem ? rowItem.moneroFull : ""
                                              tint: rowItem && rowItem.state === "match" ? Theme.palette.success : Theme.palette.text }
                },
                LogosTableColumn {
                    title: qsTr("Mined"); role: "mined"; minWidth: 95; priority: 2
                    cellDelegate: HoverText { text: rowItem ? rowItem.mined : ""; hint: rowItem ? rowItem.minedAt : "" }
                },
                // LEZ's side.
                LogosTableColumn { title: qsTr("LEZ height"); role: "lezHeight"; minWidth: 100; priority: 3 },
                LogosTableColumn {
                    title: qsTr("LEZ hash"); role: "attestedHash"; minWidth: 100
                    cellDelegate: HoverText {
                        text: rowItem ? rowItem.attestedHash : ""
                        font.family: Theme.typography.mono
                        hint: rowItem ? (rowItem.note || rowItem.attestedFull) : ""
                        tint: table.hashTint(rowItem)
                    }
                },
                LogosTableColumn {
                    title: qsTr("On LEZ"); role: "attested"; minWidth: 140; priority: 2
                    cellDelegate: HoverText { text: rowItem ? rowItem.attested : ""; hint: rowItem ? rowItem.attestedAt : "" }
                },
                LogosTableColumn {
                    title: qsTr("Relayer"); role: "relayer"; minWidth: 105; priority: 1
                    cellDelegate: HoverText {
                        text: rowItem ? rowItem.relayer : ""
                        font.family: Theme.typography.mono
                        hint: rowItem ? rowItem.relayerFull : ""
                        tint: rowItem && rowItem.ours ? Theme.palette.primary : Theme.palette.text
                        font.weight: rowItem && rowItem.ours ? Theme.typography.weightBold : Font.Normal
                    }
                },
                LogosTableColumn {
                    title: qsTr("Status"); role: "stateText"; minWidth: 150; fillWidth: true
                    cellDelegate: RowLayout {
                        spacing: Theme.spacing.small
                        Tone { text: rowItem ? rowItem.stateText : ""; tone: rowItem ? rowItem.tone : "info" }
                        LogosLink {
                            visible: rowItem ? rowItem.state === "flagged" && rowItem.claim !== "" : false
                            text: qsTr("Disputes ›")
                            onActivated: page.disputeRequested(rowItem.claim)
                        }
                    }
                }
            ]
        }
    }

    // ── The attestation's program account ────────────────────────────────

    Card {
        id: programCard
        objectName: "programCard"
        visible: page.head !== null
        title: qsTr("Program account")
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
        Field { label: qsTr("Account"); mono: true; copyable: true; value: page.client.attestationProgram }
        Field {
            objectName: "imageIdField"
            label: qsTr("Image id")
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

    // ── Details ──────────────────────────────────────────────────────────

    Card {
        objectName: "reorgCard"
        visible: page.head !== null
        title: qsTr("Details")
        TipLine {
            objectName: "forkDepthLine"
            text: page.config ? qsTr("Deepest reorg followed: %1 blocks").arg(Z.group(String(page.config.max_fork_depth))) : ""
            caption: page.config ? qsTr("A fork that branches more than %1 blocks below the attested tip is never followed, so neither is a Monero reorg that deep; its blocks may be pruned. Fixed in the attestation's config when it started (max_fork_depth).")
                                   .arg(Z.group(String(page.config.max_fork_depth))) : ""
        }
        TipLine {
            text: page.config ? qsTr("Evidence kept: %1 blocks").arg(Z.group(String(page.config.retention))) : ""
            caption: qsTr("How far below the attested tip a transaction can still be proven (its config's retention).")
        }
        Field { label: qsTr("Config hash"); mono: true; copyable: true; value: page.head && page.head.configHash ? Z.hex(page.head.configHash) : "" }
        Field {
            visible: page.fraud !== null
            label: qsTr("Relayer stake")
            value: page.fraud ? qsTr("%1 native units; a challenger's bond %2").arg(Z.group(String(page.fraud.stake))).arg(Z.group(String(page.fraud.challenger_bond))) : ""
        }
        Field {
            visible: page.fraud !== null
            label: qsTr("Response window")
            value: page.fraud ? qsTr("%1 per move; unstaking waits %2").arg(Z.duration(page.client.attestationMs(page.fraud.response_window))).arg(Z.duration(page.client.attestationMs(page.fraud.withdraw_delay))) : ""
        }
    }

    // ── Relay gaps: what markets extend deadlines by ─────────────────────

    Card {
        id: gaps
        objectName: "relayGapsCard"
        readonly property var items: page.head ? page.head.stalls.stalls.slice().reverse() : []
        visible: page.head !== null && items.length > 0
        title: qsTr("Relay gaps")
        subtitle: qsTr("Times the attested tip fell behind Monero, and how far: when it caught up, and how old its tip was by then. Markets extend a deadline that fell in a gap. The longest are kept.")
        Repeater {
            model: gaps.items.slice(0, 8)
            delegate: Field {
                required property var modelData
                labelWidth: 160
                label: Z.relative(page.client.attestationMs(modelData[0]), page.client.now)
                value: qsTr("caught up after %1 behind").arg(Z.duration(page.client.attestationMs(modelData[1])))
            }
        }
    }

    Gap {
        objectName: "headersGap"
        visible: page.head !== null && page.client.attestedHeights === null && page.client.moneroHeaders.length > 0
        message: qsTr("This monero_attestation_module has no headers call (v0.3.4 adds it): each block is placed through its miner transaction instead, so claims in their challenge window and their relayers are not shown.")
    }
}
