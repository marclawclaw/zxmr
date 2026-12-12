import QtQuick

import Logos.Theme
import Logos.Controls

// One place to go: a role in the sidebar's grid, or a page under it. The
// current one is filled; a disabled one (before setup) is muted.
LogosItemDelegate {
    id: item

    property bool current: false
    property bool centered: false

    highlighted: current
    radius: Theme.spacing.radiusLarge
    highlightColor: Theme.palette.backgroundButton
    hoverColor: Theme.palette.glassOverlay
    textColor: current || hovered ? Theme.palette.text : Theme.palette.textSecondary
    font.weight: current ? Theme.typography.weightMedium : Theme.typography.weightRegular
    leftPadding: centered ? Theme.spacing.small : Theme.controls.listItem.paddingX
    rightPadding: leftPadding
    labelItem.horizontalAlignment: centered ? Text.AlignHCenter : Text.AlignLeft

    Accessible.role: Accessible.PageTab
    Accessible.selected: current
}
