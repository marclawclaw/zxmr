import QtQuick

import Logos.Theme

// A red outline round the control it is placed in, for a value that cannot be
// used, shown once the person left the field or tried to go on (`active`). The
// message goes next to the field, in the form (FieldNote).
Rectangle {
    property bool active: false

    anchors.fill: parent
    z: 10
    visible: active
    color: "transparent"
    radius: Theme.spacing.radiusSmall
    border.width: 2
    border.color: Theme.palette.error
}
