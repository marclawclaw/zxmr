import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Which market a Curate page shows: the account's own first, then the
// others. Hidden when there is one.
RowLayout {
    id: picker

    required property ZxmrClient client
    property var markets: []
    property int picked: 0
    signal choose(int index)

    visible: markets.length > 1
    spacing: Theme.spacing.small

    LogosText { text: qsTr("Market"); color: Theme.palette.textSecondary }
    LogosComboBox {
        objectName: "marketPicker"
        model: picker.markets.map(m => qsTr("Market %1 · %2").arg(m.id).arg(picker.client.symbolOf(m.id))
                                       + (Z.sameAccount(m.curator, picker.client.account) ? qsTr(" · yours") : qsTr(" · curated by %1").arg(picker.client.nameOf(m.curator))))
        currentIndex: Math.min(picker.picked, Math.max(0, picker.markets.length - 1))
        onActivated: index => picker.choose(index)
    }
}
