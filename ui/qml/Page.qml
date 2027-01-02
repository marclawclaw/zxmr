import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// A screen: its header, then its sections, scrolling.
Item {
    id: page

    property string title: ""
    property string subtitle: ""
    property bool canGoBack: false
    property string backText: ""
    default property alias content: column.data
    property alias headerTrailing: headerRow.data
    readonly property alias flickable: scroll

    signal backRequested()

    // Scrolls `item` into view once it is laid out, if what shows leaves it out.
    function reveal(item) { Qt.callLater(() => { if (item && item.visible) Theme.scrollIntoView(item, scroll) }) }

    // The scroll area covers the whole page, margins included, so the wheel scrolls the page wherever
    // it is over it: the margins are padding inside the area, not space beside it.
    LogosScrollView {
        id: scroll
        anchors.fill: parent
        contentWidth: availableWidth

        Item {
            width: scroll.availableWidth
            implicitHeight: body.implicitHeight + Theme.spacing.xlarge

            ColumnLayout {
                id: body
                x: Theme.pageMargin(page.width)
                y: Theme.spacing.xlarge
                width: scroll.availableWidth - Theme.pageMargin(page.width) * 2
                spacing: Theme.spacing.xlarge

                LogosButton {
                    visible: page.canGoBack
                    text: "‹ " + page.backText
                    compact: true
                    onClicked: page.backRequested()
                }

                // The title, and what the page puts beside it: under it below
                // desktop width, where beside it would squeeze the title.
                GridLayout {
                    Layout.fillWidth: true
                    columns: Theme.windowClass(page.width) === "desktop" ? 2 : 1
                    columnSpacing: Theme.spacing.large
                    rowSpacing: Theme.spacing.medium
                    LogosPageHeader {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignTop
                        title: page.title
                        subtitle: page.subtitle
                    }
                    RowLayout {
                        id: headerRow
                        Layout.alignment: Qt.AlignTop
                        Layout.maximumWidth: body.width
                        visible: children.length > 0
                        spacing: Theme.spacing.medium
                    }
                }

                ColumnLayout {
                    id: column
                    Layout.fillWidth: true
                    spacing: Theme.spacing.large
                }

                Item { implicitHeight: Theme.spacing.xlarge }
            }
        }
    }
}
