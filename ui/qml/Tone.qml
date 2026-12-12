import QtQuick

import Logos.Theme
import Logos.Controls

// A status as a badge: ok, wait, bad or info.
LogosBadge {
    property string tone: "info"
    color: tone === "ok" ? Theme.palette.success
         : tone === "wait" ? Theme.palette.warning
         : tone === "bad" ? Theme.palette.error
         : Theme.palette.textSecondary
}
