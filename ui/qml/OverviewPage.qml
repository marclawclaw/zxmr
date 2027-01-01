import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

import "Chart.js" as Chart

// Overview: the whole bridge at a glance, over every market, vault and operator: zXMR minted, burned and in
// circulation, the collateral against what each vault owes, the operators that came and went, how deposits
// and redemptions ended, and a row a market. It is no role's page: it reads, needs no account and sends
// nothing. Every number and sentence is zxmr_module's (`overview`, overview.rs); this draws them.
Page {
    id: page

    required property ZxmrClient client

    // Asked from the first time it is opened, then kept up to date as the others are.
    property bool opened: false
    onVisibleChanged: if (visible) opened = true
    Component.onCompleted: if (visible) opened = true
    readonly property var answer: query.result
    // LEZ answers nothing while its wallet is locked, whatever was read before.
    readonly property bool locked: client.setup === "wallet_closed"
    // Shown once it is unlocked, without being asked: this page has no account to select, so no setup block.
    readonly property bool watching: visible && locked
    onWatchingChanged: client.watchLezWallet(page, watching)
    Component.onDestruction: client.watchLezWallet(page, false)
    readonly property string openError: client.openLez && client.openLez.state === "failed" ? client.openLez.error : ""
    // The feeds are read after the records: shown before, it would say that no token has a price.
    readonly property bool pricesToCome: client.loading && client.oracle === null && client.oracleError === ""
    readonly property bool empty: client.setup !== "" || pricesToCome || answer === null || answer.empty !== ""

    title: qsTr("Overview")
    subtitle: qsTr("zXMR across every market, vault and operator.")

    CurateQuery {
        id: query
        client: page.client
        followsClock: true
        request: page.opened && page.client.configured && !page.pricesToCome ? { method: "overview", args: [] } : null
    }

    LogosStateView {
        objectName: "overviewEmpty"
        Layout.fillWidth: true
        Layout.preferredHeight: 240
        visible: page.empty
        readonly property bool reading: !page.locked && (page.pricesToCome || page.answer === null && (query.pending || page.client.loading))
        readonly property bool failed: page.answer === null && query.error !== "" && page.client.setup === ""
        kind: reading ? LogosStateView.Loading : failed ? LogosStateView.Error : LogosStateView.Empty
        title: page.locked ? qsTr("Unlock your LEZ wallet") : reading ? qsTr("Reading the bridge") : failed ? qsTr("The overview could not be read") : qsTr("Nothing to show yet")
        message: page.locked ? qsTr("Unlock it in the LEZ App: LEZ is read through it. No account is needed.") + (page.openError !== "" ? "\n" + page.openError : "") : reading ? "" : page.answer && page.client.setup === "" ? page.answer.empty : failed ? query.error : ""
        rightActions: [
            LogosButton {
                objectName: "overviewOpenLez"
                visible: page.locked
                text: qsTr("Open LEZ App")
                variant: LogosButton.Variant.Primary
                onClicked: page.client.openLezWallet()
            }
        ]
    }

    LogosNotice {
        objectName: "overviewPrices"
        Layout.fillWidth: true
        visible: !page.empty && page.client.oracle === null
        severity: LogosNotice.Warning
        title: qsTr("The price feeds could not be read")
        message: qsTr("Collateral is shown with no price until they are.") + (page.client.oracleError !== "" ? " " + page.client.oracleError : "")
    }

    LogosCardGrid {
        objectName: "overviewTiles"
        Layout.fillWidth: true
        visible: !page.empty
        maximumColumns: 3
        Repeater {
            model: page.empty ? [] : page.answer.tiles
            delegate: LogosStatCard {
                required property var modelData
                objectName: "tile_" + modelData.key
                label: modelData.label
                value: modelData.value
                caption: modelData.caption
                valueFontSizeMode: Text.HorizontalFit
            }
        }
    }

    Card {
        id: supplyCard
        objectName: "supplyCard"
        readonly property var supply: page.empty ? null : page.answer.supply
        visible: supply !== null
        title: qsTr("Minted, burned and in circulation")
        subtitle: supply ? supply.line : ""

        LogosText {
            objectName: "supplyEmpty"
            visible: text !== ""
            text: supplyCard.supply ? supplyCard.supply.empty : ""
            color: Theme.palette.textTertiary
        }
        StepChart {
            objectName: "supplyChart"
            Layout.fillWidth: true
            visible: points.length > 0
            points: supplyCard.supply ? supplyCard.supply.points : []
            axis: supplyCard.supply ? supplyCard.supply.axis : []
            series: [{ key: "minted", text: qsTr("Minted"), color: Chart.series.minted },
                     { key: "burned", text: qsTr("Burned"), color: Chart.series.burned },
                     { key: "circulating", text: qsTr("In circulation"), color: Chart.series.circulating }]
            startText: qsTr("First request")
            endText: qsTr("Latest")
        }
        LogosText {
            objectName: "supplyNote"
            Layout.fillWidth: true
            visible: supplyCard.supply !== null && supplyCard.supply.points.length > 0
            text: supplyCard.supply ? supplyCard.supply.note : ""
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        Details {
            objectName: "supplyList"
            visible: supplyCard.supply !== null && supplyCard.supply.points.length > 0
            title: qsTr("Every mint and burn, newest first")
            ShortList {
                objectName: "supplyRows"
                few: 10
                rows: supplyCard.supply ? supplyCard.supply.points.slice().reverse() : []
                delegate: LogosText {
                    required property var modelData
                    Layout.fillWidth: true
                    text: modelData.text
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }
        }
    }

    // The vaults beside the rest, which together are about as long; one under the other where that is narrow.
    GridLayout {
        id: halves
        Layout.fillWidth: true
        visible: !page.empty
        columns: width >= 800 ? 2 : 1
        columnSpacing: Theme.spacing.large
        rowSpacing: Theme.spacing.large

        Card {
            id: backingCard
            objectName: "backingCard"
            readonly property var c: page.empty ? null : page.answer.collateral
            Layout.preferredWidth: 1
            Layout.alignment: Qt.AlignTop
            title: qsTr("Collateral against what is owed")
            subtitle: qsTr("Tokens differ, so each is valued in XMR at its market's price feed.")

            Field { label: qsTr("Collateral"); labelWidth: 130; stackBelow: 300; value: backingCard.c ? backingCard.c.value.text : "" }
            Field { label: qsTr("Owed"); labelWidth: 130; stackBelow: 300; value: backingCard.c ? backingCard.c.owed.text : "" }
            Field { objectName: "overallRatio"; label: qsTr("Collateral ratio"); labelWidth: 130; stackBelow: 300; value: backingCard.c ? backingCard.c.ratio : "" }
            Field { label: qsTr("First-loss stake"); labelWidth: 130; stackBelow: 300; value: backingCard.c ? qsTr("%1, from the curators").arg(backingCard.c.stake.text) : "" }
            Repeater {
                model: backingCard.c ? backingCard.c.tokens : []
                delegate: Field {
                    required property var modelData
                    label: modelData.name
                    labelWidth: 130
                    stackBelow: 300
                    value: modelData.text + " · " + modelData.value
                }
            }
            Repeater {
                model: backingCard.c ? backingCard.c.notes : []
                delegate: LogosText {
                    required property string modelData
                    objectName: "backingNote"
                    Layout.fillWidth: true
                    text: modelData
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
            }

            Flow {
                Layout.fillWidth: true
                Layout.topMargin: Theme.spacing.small
                spacing: Theme.spacing.large
                Row {
                    spacing: Theme.spacing.small
                    Rectangle { width: 16; height: 8; radius: 2; color: Chart.steps[2]; anchors.verticalCenter: parent.verticalCenter }
                    LogosText { text: qsTr("A vault's collateral"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
                }
                Row {
                    spacing: Theme.spacing.small
                    Rectangle { width: 2; height: 14; color: Theme.palette.text; anchors.verticalCenter: parent.verticalCenter }
                    LogosText { text: qsTr("What it owes"); color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
                }
            }
            // The axis the bars share, in XMR.
            Item {
                Layout.fillWidth: true
                visible: page.answer !== null && page.answer.vaults.length > 0
                implicitHeight: Theme.typography.secondaryText + Theme.spacing.small
                Repeater {
                    model: page.empty ? [] : page.answer.vaultAxis
                    delegate: LogosText {
                        required property var modelData
                        required property int index
                        readonly property real at: parent ? parent.width * modelData.at : 0
                        x: Math.max(0, Math.min(at - width / 2, (parent ? parent.width : 0) - width))
                        text: index === page.answer.vaultAxis.length - 1 && index > 0 ? qsTr("%1 XMR").arg(modelData.text) : modelData.text
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                    }
                }
            }
            ShortList {
                objectName: "vaultRows"
                few: 8
                spacing: Theme.spacing.medium
                rows: page.empty ? [] : page.answer.vaults
                delegate: VaultBar {}
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.alignment: Qt.AlignTop
            spacing: Theme.spacing.large

            Card {
                id: operatorsCard
                objectName: "operatorsCard"
                readonly property var o: page.empty ? null : page.answer.operators
                title: qsTr("Operators in and out")
                subtitle: o ? o.line : ""

                SegmentBar { objectName: "operatorStates"; parts: operatorsCard.o ? operatorsCard.o.states : [] }
                Heading { visible: operatorsCard.o !== null && operatorsCard.o.came.length > 0; text: qsTr("Joined"); note: operatorsCard.o ? operatorsCard.o.cameNote : "" }
                ShortList { objectName: "cameRows"; rows: operatorsCard.o ? operatorsCard.o.came : []; delegate: Event {} }
                Heading { visible: operatorsCard.o !== null && operatorsCard.o.went.length > 0; text: qsTr("Left, or leaving"); note: operatorsCard.o ? operatorsCard.o.wentNote : "" }
                ShortList { objectName: "wentRows"; rows: operatorsCard.o ? operatorsCard.o.went : []; delegate: Event {} }
            }

            Card {
                objectName: "depositsCard"
                title: qsTr("Deposits")
                subtitle: page.empty ? "" : page.answer.deposits.line
                SegmentBar { objectName: "depositOutcomes"; parts: page.empty ? [] : page.answer.deposits.outcomes }
            }
            Card {
                objectName: "redemptionsCard"
                title: qsTr("Redemptions")
                subtitle: page.empty ? "" : page.answer.redemptions.line
                SegmentBar { objectName: "redemptionOutcomes"; parts: page.empty ? [] : page.answer.redemptions.outcomes }
            }
        }
    }

    ListModel { id: markets }
    onAnswerChanged: {
        markets.clear()
        for (const m of answer ? answer.markets : [])
            markets.append({ name: qsTr("%1 (market %2)").arg(page.client.symbolOf(m.market)).arg(m.market), minted: m.minted.text, burned: m.burned.text, circulating: m.circulating.text,
                             vaults: String(m.vaults), value: m.value.text, ratio: m.ratio })
    }
    LogosTable {
        objectName: "overviewMarkets"
        Layout.fillWidth: true
        Layout.preferredHeight: headerHeight + markets.count * rowHeight + 2
        visible: !page.empty
        model: markets
        phoneCards: true
        cardDelegate: LogosListRow {
            title: rowItem ? rowItem.name : ""
            subtitle: rowItem ? qsTr("%1 in circulation · %2 minted · %3 burned").arg(rowItem.circulating).arg(rowItem.minted).arg(rowItem.burned) : ""
            caption: rowItem ? qsTr("Vaults: %1 · collateral %2 · ratio %3").arg(rowItem.vaults).arg(rowItem.value).arg(rowItem.ratio) : ""
            subtitleWraps: true
        }
        columns: [
            LogosTableColumn { title: qsTr("Market"); role: "name"; minWidth: 150; preferredWidth: 190; fillWidth: true },
            LogosTableColumn { title: qsTr("Minted"); role: "minted"; minWidth: 120; fillWidth: true },
            LogosTableColumn { title: qsTr("Burned"); role: "burned"; minWidth: 120; fillWidth: true },
            LogosTableColumn { title: qsTr("In circulation"); role: "circulating"; minWidth: 120; fillWidth: true },
            LogosTableColumn { title: qsTr("Vaults"); role: "vaults"; minWidth: 90; fillWidth: true; priority: 1 },
            LogosTableColumn { title: qsTr("Collateral"); role: "value"; minWidth: 120; fillWidth: true },
            LogosTableColumn { title: qsTr("Ratio"); role: "ratio"; minWidth: 70; fillWidth: true }
        ]
    }

    component Heading: ColumnLayout {
        property alias text: head.text
        property string note: ""
        Layout.fillWidth: true
        Layout.topMargin: Theme.spacing.small
        spacing: 2
        LogosText { id: head; font.weight: Theme.typography.weightBold }
        LogosText {
            Layout.fillWidth: true
            visible: parent.note !== ""
            text: parent.note
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }

    // One coming or going: who, and what they did.
    component Event: LogosText {
        required property var modelData
        objectName: "event" + modelData.vault
        Layout.fillWidth: true
        text: modelData.name + " " + modelData.text
        wrapMode: Text.Wrap
    }

    // A vault: its collateral as a bar and what it owes as a mark, on the axis all the vaults share, with the
    // numbers in words.
    component VaultBar: ColumnLayout {
        id: row
        required property var modelData
        readonly property color tone: modelData.ratioTone === "bad" ? Theme.palette.error : modelData.ratioTone === "wait" ? Theme.palette.warning : Chart.steps[2]
        objectName: "vaultBar" + modelData.vault
        Layout.fillWidth: true
        spacing: 2

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            LogosText {
                Layout.fillWidth: true
                text: qsTr("%1 · vault %2, market %3").arg(row.modelData.name).arg(row.modelData.vault).arg(row.modelData.market)
                elide: Text.ElideRight
            }
            Tone { visible: row.modelData.state !== ""; text: row.modelData.state; tone: row.modelData.stateTone }
        }
        Item {
            Layout.fillWidth: true
            implicitHeight: 20
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: 1
                color: Theme.palette.borderHairline
            }
            Rectangle {
                visible: row.modelData.value !== null
                anchors.verticalCenter: parent.verticalCenter
                width: row.modelData.value ? parent.width * row.modelData.value.at : 0
                height: hover.hovered ? 12 : 8
                topRightRadius: 4
                bottomRightRadius: 4
                color: row.tone
            }
            // The mark, in a gap of the card's own colour so that it reads on the bar.
            Rectangle {
                visible: row.modelData.owed.at > 0
                x: parent.width * row.modelData.owed.at - width / 2
                width: 6
                height: parent.height
                color: Theme.palette.surface
                Rectangle { anchors.centerIn: parent; width: 2; height: parent.height; color: Theme.palette.text }
            }
            HoverHandler { id: hover }
            LogosToolTip { text: row.modelData.price; visible: hover.hovered }
        }
        LogosText {
            objectName: "vaultRatio"
            Layout.fillWidth: true
            text: row.modelData.ratioLine
            color: row.modelData.ratioTone === "" ? Theme.palette.text : row.tone
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
        LogosText {
            Layout.fillWidth: true
            text: row.modelData.detail
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            wrapMode: Text.Wrap
        }
    }
}
