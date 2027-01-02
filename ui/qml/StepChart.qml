import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

// Running totals that change in steps: a line a series over the same points, each point as wide as the
// others (they have an order, not a time). The points and the axis are the module's: `points` are
// `[{ text, <key>: { text, at } }]` and `axis` `[{ at, text }]`, `at` from 0 (the bottom) to 1. Hover, press
// or, with the keyboard, the arrows show one point: what it was and every series after it.
ColumnLayout {
    id: chart

    property var points: []
    property var axis: []
    // `[{ key, text, color }]`, drawn in this order.
    property var series: []
    property string startText: ""
    property string endText: ""
    // The point shown, -1 for none.
    property int shown: -1
    readonly property alias plot: plot
    readonly property alias tip: tip

    // The last value of each series beside its line, moved apart where they would touch.
    readonly property var ends: {
        const last = points.length > 0 ? points[points.length - 1] : null
        if (!last) return []
        const list = series.map(s => ({ key: s.key, color: s.color, text: last[s.key].text, line: plot.yOf(last[s.key].at) }))
        list.sort((a, b) => a.line - b.line)
        const step = Theme.typography.secondaryText + Theme.spacing.small
        for (let i = 0; i < list.length; ++i) list[i].y = Math.max(list[i].line, i > 0 ? list[i - 1].y + step : 0)
        for (let i = list.length - 1; i >= 0; --i) list[i].y = Math.min(list[i].y, i < list.length - 1 ? list[i + 1].y - step : plot.height)
        return list
    }

    spacing: Theme.spacing.small

    Flow {
        objectName: "chartLegend"
        Layout.fillWidth: true
        spacing: Theme.spacing.large
        Repeater {
            model: chart.series
            delegate: Row {
                required property var modelData
                spacing: Theme.spacing.small
                Rectangle { width: 16; height: 2; radius: 1; color: modelData.color; anchors.verticalCenter: parent.verticalCenter }
                LogosText { text: modelData.text; color: Theme.palette.textSecondary; font.pixelSize: Theme.typography.secondaryText }
            }
        }
    }

    Item {
        id: frame
        Layout.fillWidth: true
        Layout.topMargin: Theme.spacing.small
        implicitHeight: 220

        // Room for the axis's words on the left and the last values on the right.
        TextMetrics {
            id: widest
            font.family: Theme.typography.publicSans
            font.pixelSize: Theme.typography.secondaryText
            text: chart.axis.reduce((a, t) => t.text.length > a.length ? t.text : a, "")
        }
        TextMetrics {
            id: widestEnd
            font: widest.font
            text: chart.ends.reduce((a, e) => e.text.length > a.length ? e.text : a, "")
        }

        Repeater {
            model: chart.axis
            delegate: Item {
                required property var modelData
                y: plot.yOf(modelData.at)
                width: plot.x + plot.width
                LogosText {
                    width: plot.x - Theme.spacing.small
                    anchors.verticalCenter: parent.top
                    horizontalAlignment: Text.AlignRight
                    text: modelData.text
                    color: Theme.palette.textTertiary
                    font.pixelSize: Theme.typography.secondaryText
                }
                Rectangle { x: plot.x; width: plot.width; height: 1; color: Theme.palette.borderHairline }
            }
        }

        Item {
            id: plot
            objectName: "chartPlot"
            x: Math.ceil(widest.advanceWidth) + Theme.spacing.small
            width: Math.max(0, frame.width - x - Math.ceil(widestEnd.advanceWidth) - Theme.spacing.xlarge)
            height: frame.height
            activeFocusOnTab: true

            // Nothing before the first point, then each point in a slot of its own.
            readonly property real slot: width / (chart.points.length + 1)

            function yOf(at) { return height * (1 - at) }
            function xOf(i) { return (i + 1) * slot }
            function pointAt(x) { return Math.max(0, Math.min(chart.points.length - 1, Math.floor(x / slot) - 1)) }

            Accessible.role: Accessible.Chart
            Accessible.name: chart.series.map(s => s.text).join(", ")
            Accessible.description: chart.ends.map(e => e.text).join(", ")
            Keys.onLeftPressed: chart.shown = Math.max(0, (chart.shown < 0 ? chart.points.length : chart.shown) - 1)
            Keys.onRightPressed: chart.shown = Math.min(chart.points.length - 1, chart.shown + 1)
            Keys.onEscapePressed: chart.shown = -1
            onActiveFocusChanged: if (!activeFocus) chart.shown = -1

            Canvas {
                id: canvas
                anchors.fill: parent
                readonly property var drawn: [chart.points, chart.series, width, height]
                onDrawnChanged: requestPaint()
                onPaint: {
                    const ctx = getContext("2d")
                    ctx.reset()
                    ctx.lineWidth = 2
                    ctx.lineJoin = "round"
                    // A line's half above the top would be cut, and so would its half under 0.
                    const y = at => Math.max(1, Math.min(height - 1, plot.yOf(at)))
                    for (const s of chart.series) {
                        ctx.strokeStyle = s.color
                        ctx.beginPath()
                        ctx.moveTo(0, y(0))
                        let last = 0
                        chart.points.forEach((p, i) => {
                            ctx.lineTo(plot.xOf(i), y(last))
                            last = p[s.key].at
                            ctx.lineTo(plot.xOf(i), y(last))
                        })
                        ctx.lineTo(width, y(last))
                        ctx.stroke()
                    }
                }
            }

            Rectangle {
                id: cross
                visible: chart.shown >= 0
                x: Math.round(plot.xOf(chart.shown) + plot.slot / 2)
                width: 1
                height: parent.height
                color: Theme.palette.borderTertiary
            }
            Repeater {
                model: chart.shown >= 0 ? chart.series : []
                delegate: Rectangle {
                    required property var modelData
                    readonly property var point: chart.points[chart.shown] || null
                    x: cross.x - width / 2
                    y: point ? plot.yOf(point[modelData.key].at) - height / 2 : 0
                    width: 12
                    height: 12
                    radius: 6
                    color: modelData.color
                    border.width: 2
                    border.color: Theme.palette.surface
                }
            }

            MouseArea {
                objectName: "chartHover"
                anchors.fill: parent
                hoverEnabled: true
                // Where in the window the pointer last was: a page that moves under a resting pointer is not the
                // pointer's move, and the arrows' point stays.
                property point rested: Qt.point(-1, -1)
                function moved(x, y) {
                    const at = mapToItem(null, x, y)
                    if (Math.abs(at.x - rested.x) < 1 && Math.abs(at.y - rested.y) < 1) return false
                    rested = at
                    return true
                }
                onEntered: moved(mouseX, mouseY)
                onPositionChanged: mouse => { if (moved(mouse.x, mouse.y) || !plot.activeFocus) chart.shown = plot.pointAt(mouse.x) }
                onPressed: mouse => chart.shown = plot.pointAt(mouse.x)
                onExited: if (!plot.activeFocus) chart.shown = -1
            }
        }

        // The last values, each with a line to its own where it had to move away from it.
        Repeater {
            model: chart.ends
            delegate: Item {
                required property var modelData
                x: plot.x + plot.width
                y: modelData.y
                Rectangle {
                    readonly property real rise: modelData.y - modelData.line
                    x: 0
                    y: -rise
                    width: Math.sqrt(rise * rise + 12 * 12)
                    height: 1
                    transformOrigin: Item.Left
                    rotation: Math.atan2(rise, 12) * 180 / Math.PI
                    color: modelData.color
                }
                LogosText {
                    objectName: "chartEnd_" + modelData.key
                    x: Theme.spacing.large
                    anchors.verticalCenter: parent.top
                    text: modelData.text
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                }
            }
        }

        // What the point under the pointer was: beside the pointer, on the side that has the room.
        Rectangle {
            id: tip
            objectName: "chartTip"
            readonly property var point: chart.points[chart.shown] || null
            readonly property real wanted: plot.x + cross.x + Theme.spacing.medium
            visible: point !== null
            x: Math.max(0, wanted + width <= frame.width ? wanted : wanted - width - 2 * Theme.spacing.medium)
            y: Theme.spacing.small
            width: Math.min(240, frame.width)
            height: said.implicitHeight + 2 * Theme.spacing.medium
            radius: Theme.spacing.radiusMedium
            color: Theme.palette.backgroundSecondary
            border.width: Theme.size.borderWidth
            border.color: Theme.palette.borderTertiary

            ColumnLayout {
                id: said
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: Theme.spacing.medium
                spacing: Theme.spacing.tiny
                LogosText {
                    objectName: "chartTipText"
                    Layout.fillWidth: true
                    text: tip.point ? tip.point.text : ""
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    wrapMode: Text.Wrap
                }
                Repeater {
                    model: chart.series
                    delegate: RowLayout {
                        required property var modelData
                        spacing: Theme.spacing.small
                        Rectangle { implicitWidth: 12; implicitHeight: 2; radius: 1; color: modelData.color }
                        LogosText {
                            text: tip.point ? tip.point[modelData.key].text : ""
                            font.pixelSize: Theme.typography.secondaryText
                            font.weight: Theme.typography.weightBold
                        }
                        LogosText {
                            Layout.fillWidth: true
                            text: modelData.text
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }
    }

    // The two ends of the order.
    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: plot.x
        Layout.rightMargin: frame.width - plot.x - plot.width
        LogosText { Layout.fillWidth: true; text: chart.startText; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
        LogosText { text: chart.endText; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
    }
}
