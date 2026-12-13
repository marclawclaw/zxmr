import QtQuick

import Logos.Theme
import Logos.Controls

// A word that needs attention, in its colour: overdue, forged, no price.
// Not a badge (no box, no pill): the colour is the only decoration. Use it
// only where the state is not already said by the text beside it, and
// never for a normal state ("Ready", "Active", "Paid") a page shows with
// words alone. `tone`: "ok", "wait", "bad" or "info" (plain).
LogosText {
    property string tone: "info"
    color: tone === "ok" ? Theme.palette.success
         : tone === "wait" ? Theme.palette.warning
         : tone === "bad" ? Theme.palette.error
         : Theme.palette.textSecondary
    font.pixelSize: Theme.typography.secondaryText
    font.weight: Theme.typography.weightMedium
}
