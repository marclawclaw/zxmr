import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Zxmr.js" as Z
import "Stakes.js" as S

// Relay · Headers: Monero's chain tip beside the one attested on LEZ, the
// last heights as a double list (Monero's block, and what LEZ holds there
// and who relayed it; cards on a phone), and the attestation itself under
// folded Technical details. Monero's side is monero_node_module's
// (`get_info`, and `get_block_headers_range` through its `raw_json_rpc`);
// LEZ's is monero_attestation_module's (`attestation("")`; `headers`, v0.3.4:
// each height's final block and pending headers pushed; `suspicious_headers`:
// the headers it finds forged; from an older module, `place` of each block's
// miner transaction instead).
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
    readonly property var rows: Z.headerRows(client.moneroHeaders, chain ? chain.tip : null,
                                             head ? client.attestationMs(head.stalls.advanced_at) : 0,
                                             client.placed, client.suspicious, fraud !== null, client.attestedHeights)

    // Read the node's last blocks while this page shows.
    Binding { target: page.client; property: "headersWanted"; value: page.visible && page.head !== null }

    title: qsTr("Headers")
    subtitle: qsTr("Monero's chain, and the same chain as LEZ attests it. Every market names an attestation as its source of Monero's chain, and relayers' nodes push its headers.")

    function stateText(r) {
        return r.state === "match" ? qsTr("Match")
             : r.state === "differs" ? qsTr("Differs")
             : r.state === "flagged" ? (r.reason === "not_on_main_chain" ? qsTr("Header off Monero's chain") : qsTr("Forged header"))
             : r.state === "unread" ? qsTr("Not read")
             : r.state === "window" ? qsTr("In challenge window")
             : !page.fraud ? qsTr("Not pushed to LEZ yet")
             : page.client.attestedHeights !== null ? qsTr("Not pushed to LEZ yet") : qsTr("Not final yet")
    }
    function stateTone(r) {
        return r.state === "match" ? "info" : r.state === "differs" || r.state === "flagged" ? "bad"
             : r.state === "window" || r.state === "pending" ? "wait" : "info"
    }
    // LEZ's time for the row: when the tip moved (the attestation's clock),
    // when a header was pushed and when its window ends, or just final.
    function attestedText(r) {
        if (r.state === "flagged" || r.state === "window")
            return r.windowEndsAt ? qsTr("final %1").arg(Z.relative(r.windowEndsAt, page.client.now)) : qsTr("in dispute")
        if (r.attestedAt) return qsTr("included %1").arg(Z.relative(r.attestedAt, page.client.now))
        if (r.state === "match" || r.state === "differs") return qsTr("final")
        return ""
    }
    function attestedHint(r) {
        if (r.state === "flagged" || r.state === "window")
            return (r.claimedAt ? qsTr("Pushed %1 (%2)").arg(Z.relative(r.claimedAt, page.client.now)).arg(Z.absolute(r.claimedAt)) : qsTr("Pushed"))
                 + (r.windowEndsAt ? qsTr("; final at %1 unless challenged").arg(Z.absolute(r.windowEndsAt)) : qsTr("; its window paused by a dispute"))
        if (r.attestedAt) return qsTr("Included %1 (LEZ's time)").arg(Z.absolute(r.attestedAt))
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
            text: page.moneroTop ? qsTr("Monero chain tip: %1, mined ").arg(Z.count(page.moneroTop.height))
                : page.client.headersError !== "" ? qsTr("Monero chain tip: not read")
                : qsTr("Monero chain tip: reading…")
            when: page.moneroTop ? Z.relative(Z.num(page.moneroTop.timestamp) * 1000, page.client.now) : ""
            at: page.moneroTop ? Z.num(page.moneroTop.timestamp) * 1000 : 0
            caption: page.moneroTop ? qsTr("From your Monero node")
                : page.client.headersError
            color: page.moneroTop || page.client.headersError === "" ? Theme.palette.text : Theme.palette.error
        }
        TipLine {
            objectName: "attestedTipLine"
            readonly property int behind: page.moneroTop && page.chain ? Z.num(page.moneroTop.height) - Z.num(page.chain.tip.height) : 0
            text: page.chain ? qsTr("Attested tip: %1, moved ").arg(Z.count(page.chain.tip.height)) : ""
            when: page.head ? Z.relative(page.client.attestationMs(page.head.stalls.advanced_at), page.client.now) : ""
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

    // ── The last heights, side by side ───────────────────────────────────

    ListModel { id: heightRows }
    // Only while the page shows: a hidden table's cells are not made.
    function rebuild() {
        if (!page.visible) return
        heightRows.clear()
        for (const r of rows) {
            const shown = r.attestedHash !== "" || r.state === "differs"
            heightRows.append({
                height: Z.count(r.height),
                moneroHash: Z.short(r.moneroHash, 4),
                moneroFull: r.moneroHash,
                lezHeight: shown ? Z.count(r.height) : "—",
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

    PushCard { client: page.client; onStakesRequested: page.stakesRequested(); onSettingsRequested: page.settingsRequested() }

    Card {
        objectName: "headersCard"
        visible: page.head !== null
        title: qsTr("Recent heights")
        subtitle: qsTr("Monero's last %1 blocks, each beside what LEZ holds at that height. Green: the same block. Amber: pushed and in its challenge window, or not pushed yet. Red: another block, which is what challenges are for; open it in Disputes.").arg(page.client.headerCount)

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
            Layout.preferredHeight: headerHeight + heightRows.count * rowHeight + 2
            visible: heightRows.count > 0 && !page.phone
            model: heightRows
            rowHeight: 48
            rowsOpen: true
            onRowClicked: (index, row) => { if (row.claim) page.disputeRequested(row.claim) }
            function hashTint(row) {
                return !row ? Theme.palette.text : row.state === "match" ? Theme.palette.success
                     : row.state === "differs" || row.state === "flagged" ? Theme.palette.error
                     : row.state === "window" ? Theme.palette.warning : Theme.palette.textTertiary
            }
            // One height column (LEZ holds the same height), and the relayer under
            // the time on LEZ, where it is known (a final block's is not kept).
            columns: [
                LogosTableColumn { title: qsTr("Height"); role: "height"; minWidth: 100 },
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
                    title: qsTr("On LEZ"); role: "attested"; minWidth: 150; priority: 1
                    cellDelegate: ColumnLayout {
                        spacing: 0
                        HoverText { Layout.fillWidth: true; Layout.fillHeight: true; text: rowItem ? rowItem.attested : ""; hint: rowItem ? rowItem.attestedAt : ""
                                    verticalAlignment: rowItem && rowItem.relayerFull ? Text.AlignBottom : Text.AlignVCenter }
                        HoverText {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            visible: rowItem ? rowItem.relayerFull !== "" : false
                            text: rowItem ? qsTr("pushed by %1").arg(rowItem.relayer) : ""
                            hint: rowItem ? rowItem.relayerFull : ""
                            font.pixelSize: Theme.typography.secondaryText
                            tint: rowItem && rowItem.ours ? Theme.palette.primary : Theme.palette.textTertiary
                            font.weight: rowItem && rowItem.ours ? Theme.typography.weightBold : Font.Normal
                            verticalAlignment: Text.AlignTop
                        }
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

        // On a phone: one card for each height, in the table's order.
        ColumnLayout {
            objectName: "headersCards"
            Layout.fillWidth: true
            visible: heightRows.count > 0 && page.phone
            spacing: Theme.spacing.small
            Repeater {
                objectName: "headersCardList"
                model: heightRows
                delegate: Rectangle {
                    id: heightCard
                    // The row's roles (height and state are Item's own names).
                    required property var model
                    Layout.fillWidth: true
                    implicitHeight: cardColumn.implicitHeight + 2 * Theme.spacing.medium
                    color: "transparent"
                    radius: Theme.spacing.radiusSmall
                    border.width: Theme.size.borderWidth
                    border.color: model.state === "flagged" || model.state === "differs" ? Theme.palette.error : Theme.palette.borderHairline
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
                            text: qsTr("Monero %1 · LEZ %2").arg(heightCard.model.moneroHash).arg(heightCard.model.attestedHash)
                            font.family: Theme.typography.mono
                            font.pixelSize: Theme.typography.secondaryText
                            color: Theme.palette.textSecondary
                            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                        }
                        LogosText {
                            Layout.fillWidth: true
                            text: heightCard.model.relayerFull !== "" ? qsTr("Mined %1 · %2 · pushed by %3").arg(heightCard.model.mined).arg(heightCard.model.attested).arg(heightCard.model.relayer)
                                : heightCard.model.attested !== "" ? qsTr("Mined %1 · %2").arg(heightCard.model.mined).arg(heightCard.model.attested)
                                : qsTr("Mined %1").arg(heightCard.model.mined)
                            font.pixelSize: Theme.typography.secondaryText
                            color: Theme.palette.textTertiary
                            wrapMode: Text.Wrap
                        }
                        LogosLink {
                            visible: heightCard.model.state === "flagged" && heightCard.model.claim !== ""
                            text: qsTr("Disputes ›")
                            onActivated: page.disputeRequested(heightCard.model.claim)
                        }
                    }
                }
            }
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
                    labelWidth: 160
                    label: Z.relative(page.client.attestationMs(modelData[0]), page.client.now)
                    value: qsTr("caught up after %1 behind").arg(Z.duration(page.client.attestationMs(modelData[1])))
                }
            }
        }
    }
}
