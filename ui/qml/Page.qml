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

    LogosScrollView {
        id: scroll
        anchors.fill: parent
        anchors.leftMargin: Theme.pageMargin(page.width)
        anchors.rightMargin: Theme.pageMargin(page.width) - Theme.spacing.medium
        anchors.topMargin: Theme.spacing.xlarge
        contentWidth: availableWidth

        ColumnLayout {
            width: scroll.availableWidth - Theme.spacing.medium
            spacing: Theme.spacing.xlarge

            LogosButton {
                visible: page.canGoBack
                text: "‹ " + page.backText
                compact: true
                onClicked: page.backRequested()
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spacing.large
                LogosPageHeader {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignTop
                    title: page.title
                    subtitle: page.subtitle
                }
                RowLayout {
                    id: headerRow
                    Layout.alignment: Qt.AlignTop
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
