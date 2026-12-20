import QtQuick
import QtQuick.Layouts

// Relay: the attestation program monero_attestation_module feeds and reads,
// Monero's chain as LEZ knows it. Its pages, chosen in the sidebar as Use's
// are, in the order a relayer needs them: Stakes (the relayer's stake and a
// challenger's bonds, and whether the account is ready to push or to
// challenge), Headers (Monero's tip beside the attested one, the last heights
// side by side, pushing headers, the attestation itself), Disputes (the
// headers a watcher finds forged, a Challenge for each, and the disputes this
// account is party to) and Oracle (a testnet price feed; its own page,
// OraclePage.qml, for the app it is to become). The view opens on Stakes while
// the account is not staked, on Headers otherwise, until a page is chosen.
Item {
    id: view

    required property ZxmrClient client
    signal settingsRequested()
    signal deployRequested()

    // 0 Stakes, 1 Headers, 2 Disputes, 3 Oracle.
    property int section: 1
    // Whether a page was chosen (show), after which the default no longer moves it.
    property bool chosen: false
    // A header's hash (hex) Disputes shows first, from a row of the Headers table.
    property string focusClaim: ""
    // The default page: Stakes while this account cannot push for want of a stake.
    readonly property bool needsStake: client.fraudParams !== null && client.pushReady.action === "stakes"
    onNeedsStakeChanged: if (!chosen) section = needsStake ? 0 : 1
    Component.onCompleted: if (!chosen && needsStake) section = 0

    // For tests: the Challenge confirmation, a popup outside the item tree.
    readonly property alias challengeDialog: disputes.challengeDialog
    readonly property alias oracleDialog: oracle.postDialog
    readonly property alias respondDialog: disputes.respondDialog
    readonly property alias headersPage: headers
    readonly property alias stakesPage: stakes

    // A page by name: "stakes", "headers", "oracle", or "disputes" with a header to show first;
    // "relay" is the role's own page, its default.
    function show(screen, claim) {
        chosen = screen !== "relay"
        if (screen === "relay") {
            section = needsStake ? 0 : 1
        } else if (screen === "oracle") {
            section = 3
        } else if (screen === "stakes") {
            section = 0
        } else if (screen === "disputes") {
            focusClaim = claim || ""
            section = 2
            if (focusClaim !== "") disputes.reveal(focusClaim)
        } else {
            section = 1
        }
    }

    AccountSelect {
        id: roleBar
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: implicitHeight
        objectName: "roleAccountBar"
        client: view.client
        role: view.section === 3 ? "oracle" : "relayer"
        purpose: view.section === 3 ? qsTr("It posts the testnet price feeds and keeps them fresh.") : qsTr("It pushes headers, holds the relayer stake and answers disputes.")
    }

    // When the node's access to the reserve wallet ends, on every page (named as the operator's).
    ExpiryBanner {
        id: expiry
        objectName: "relayExpiry"
        anchors.top: roleBar.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        client: view.client
        named: true
    }

    StackLayout {
        anchors.top: expiry.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        currentIndex: view.section

        StakesPage {
            id: stakes
            client: view.client
            onSettingsRequested: view.settingsRequested()
            onDeployRequested: view.deployRequested()
            onDisputesRequested: view.show("disputes")
        }
        HeadersPage {
            id: headers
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
        OraclePage {
            id: oracle
            client: view.client
            onDeployRequested: view.deployRequested()
        }
    }
}
