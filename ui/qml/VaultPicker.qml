import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "Zxmr.js" as Z

// Which of an account's vaults a page shows, when it has several. Shared by
// the roles that hold more than one thing (Operate's vaults, Curate's markets).
ColumnLayout {
    id: root

    property var vaults: []
    property var current: null
    property var labelOf: function (v) { return qsTr("Vault %1 · market %2").arg(v.id).arg(v.market) }
    signal picked(int id)

    Layout.fillWidth: true
    visible: vaults.length > 1
    spacing: Theme.spacing.small

    LogosText { text: qsTr("Vault"); color: Theme.palette.textSecondary }
    LogosComboBox {
        objectName: root.objectName + "Box"
        Layout.fillWidth: true
        model: root.vaults.map(root.labelOf)
        currentIndex: root.current ? Math.max(0, root.vaults.findIndex(v => Z.num(v.id) === Z.num(root.current.id))) : 0
        onActivated: i => root.picked(Z.num(root.vaults[i].id))
    }
}
