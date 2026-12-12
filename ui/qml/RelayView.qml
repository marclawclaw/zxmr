import QtQuick
import QtQuick.Layouts

// Relay: the attestation program monero_attestation_module feeds and reads,
// Monero's chain as LEZ knows it. Its pages, chosen in the sidebar as Use's
// are: Headers (Monero's tip beside the attested one, the last heights side
// by side, the attestation itself), Disputes (the claims a watcher finds
// false, a Challenge for each, and the disputes this account is party to),
// Stakes (the relayer's stake and a challenger's bonds, and whether the
// account is ready to push or to challenge) and Oracle (a testnet price feed; its own page, OraclePage.qml, for the app it
// is to become).
Item {
    id: view

    required property ZxmrClient client
    signal settingsRequested()
    signal deployRequested()

    // 0 Headers, 1 Disputes, 2 Stakes, 3 Oracle.
    property int section: 0
    // A claim (hex) Disputes shows first, from a row of the Headers table.
    property string focusClaim: ""

    // For tests: the Challenge confirmation, a popup outside the item tree.
    readonly property alias challengeDialog: disputes.challengeDialog
    readonly property alias oracleDialog: oracle.postDialog
    readonly property alias stakesPage: stakes

    // A page by name: "headers", "stakes", "oracle", or "disputes" with a claim to show first.
    function show(screen, claim) {
        if (screen === "oracle") {
            section = 3
        } else if (screen === "stakes") {
            section = 2
        } else if (screen === "disputes") {
            focusClaim = claim || ""
            section = 1
            if (focusClaim !== "") disputes.reveal(focusClaim)
        } else {
            section = 0
        }
    }

    StackLayout {
        anchors.fill: parent
        currentIndex: view.section

        HeadersPage {
            client: view.client
            onSettingsRequested: view.settingsRequested()
            onDeployRequested: view.deployRequested()
            onStakesRequested: view.show("stakes")
            onDisputeRequested: claim => view.show("disputes", claim)
        }
        DisputesPage {
            id: disputes
            client: view.client
            focusClaim: view.focusClaim
            onSettingsRequested: view.settingsRequested()
            onDeployRequested: view.deployRequested()
            onStakesRequested: view.show("stakes")
        }
        StakesPage {
            id: stakes
            client: view.client
            onSettingsRequested: view.settingsRequested()
            onDeployRequested: view.deployRequested()
        }
        OraclePage {
            id: oracle
            client: view.client
            onDeployRequested: view.deployRequested()
        }
    }
}
