import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Layouts

// zXMR in Basecamp: one app, a role for each kind of user, chosen in a
// sidebar. Use is for holders: mint zXMR through a market's operator, follow
// a deposit, redeem, and read the token's details. Operate, Curate and Relay
// show the status of what an operator's, a curator's or a relayer's node does
// on its own server; what only an owner's key may sign stays on this device.
// Operate also opens a vault, its reserve wallet signing in the Monero wallet app.
//
// The sidebar (Sidebar.qml) holds Overview, the roles, the role's pages, the account
// and Settings. Where the content would get narrower than
// LogosSidebarLayout's minimum beside it (a phone, a narrow pane), the same
// choices are a switcher over the content (Switcher.qml): no drawer, which
// the design system keeps off phones. Until zxmr_module has a config, both
// are disabled and say so, and Settings is the page.
Rectangle {
    id: root
    objectName: "zxmrRoot"

    // Tests and the screenshot harness hand a fixture in place of the module
    // (ZxmrClient). Basecamp never sets it.
    property var fixture: null
    readonly property alias client: client

    // 0 Use, 1 Operate, 2 Curate, 3 Relay.
    property int role: 0
    // The page that is open in place of the role's: "settings", "overview" (the whole bridge at a glance,
    // no role's), or "" for none.
    property string place: ""
    // The Deploy page (DeployPage.qml), reached from Settings: a page of its
    // own, not one of a role's, over whichever was open.
    property bool deployOpen: false
    property int operatePage: 0
    property int curatePage: 0

    readonly property var roles: [qsTr("Use"), qsTr("Operate"), qsTr("Curate"), qsTr("Relay")]
    readonly property var useKeys: ["markets", "deposits", "tokens", "redeem"]
    readonly property var myMarkets: client.mine(client.markets, "curator")
    // The role's pages: `title` in the sidebar, `short` where room is tight.
    readonly property var pages: {
        if (role === 0)
            return [{ title: qsTr("Markets") }, { title: qsTr("Mint") },
                    { title: qsTr("zXMR Balances"), short: qsTr("Balances") }, { title: qsTr("Burn & Redeem"), short: qsTr("Redeem") }]
        if (role === 1)
            return [{ title: qsTr("Dashboard") }, { title: qsTr("Activities") }, { title: qsTr("Parameters") }, { title: qsTr("Balances") }]
        if (role === 2)
            return [{ title: qsTr("Dashboard") }, { title: qsTr("Operators") }, { title: qsTr("Parameters") }, { title: qsTr("Balances") }]
        // Relay: Stakes first; on a test attestation Stakes and Disputes have nothing to do, so they are greyed with why.
        return [{ title: qsTr("Stakes"), reason: testAttestation ? qsTr("A test attestation asks for no stake.") : "" },
                { title: qsTr("Headers") },
                { title: client.suspicious.length > 0 ? qsTr("Disputes · %1").arg(client.suspicious.length) : qsTr("Disputes"),
                  short: qsTr("Disputes"),
                  reason: testAttestation ? qsTr("A test attestation does not check proof of work: there is nothing to dispute.") : "" },
                { title: qsTr("Oracle") }]
    }
    // The attestation is read, and it takes headers without checking their proof of work.
    readonly property bool testAttestation: client.attestation !== null && !client.fraudProof
    // Said under the role's pages when one is greyed out (written, not only a tooltip).
    readonly property string pagesNote: role === 3 && testAttestation
        ? qsTr("Stakes and Disputes are for an attestation that checks headers with fraud proofs. This one is a test attestation.") : ""
    readonly property int page: role === 0 ? useView.section : role === 1 ? operatePage : role === 2 ? curatePage : relayView.section

    // The balances a page shows are read again when it is switched to (not more than once in 5 s; they
    // are also read by themselves, ZxmrClient.readBalances).
    onPageChanged: client.readBalances(5000)
    onRoleChanged: client.readBalances(5000)

    // Nothing but Settings until the module knows which bridge and account.
    readonly property bool navEnabled: client.configured
    readonly property bool needsSetup: !client.configured && !client.loading && client.refreshedAt > 0
    readonly property bool deployShown: deployOpen
    // Deploy is under Settings: the sidebar keeps Settings current there.
    readonly property bool settingsShown: place === "settings" || needsSetup || deployOpen
    readonly property bool overviewShown: place === "overview" && !settingsShown
    // A role's page is the one shown: it and its role are lit.
    readonly property bool roleShown: navEnabled && !settingsShown && !overviewShown
    readonly property bool sideShown: body.sideShown

    color: Theme.palette.background
    implicitWidth: 1280
    implicitHeight: 900

    ZxmrClient {
        id: client
        fixture: root.fixture
    }

    Component.onCompleted: client.refresh()

    function openRole(i) {
        if (!navEnabled) return
        place = ""
        deployOpen = false
        role = i
    }

    function openPage(i) {
        if (!navEnabled) return
        place = ""
        deployOpen = false
        if (role === 0) useView.show(useKeys[i], -1)
        else if (role === 1) operatePage = i
        else if (role === 2) curatePage = i
        else if (!pages[i].reason) relayView.show(["stakes", "headers", "disputes", "oracle"][i])
    }

    function openSettings() {
        deployOpen = false
        place = "settings"
    }

    function openOverview() {
        if (!navEnabled) return
        deployOpen = false
        place = "overview"
    }

    function openDeploy() {
        deployOpen = true
    }

    // Open a screen by name: "markets", "market/<id>", "deposits",
    // "deposit/<id>", "redeem", "tokens", "operate" (or "operate/activities", "operate/parameters",
    // "operate/balances", "operate/open" for Open a vault), "curate",
    // "curate/operators", "curate/parameters", "curate/balances", "relay" (its default page: Stakes
    // until the account is staked, else Headers), "headers", "disputes" (or
    // "disputes/<claim>", that claim first), "stakes", "oracle",
    // "overview", "settings". For the harness, and for links between screens.
    function show(screen) {
        const parts = String(screen).split("/")
        deployOpen = parts[0] === "deploy"
        place = ["settings", "overview"].indexOf(parts[0]) >= 0 ? parts[0] : ""
        if (deployOpen || place !== "") return
        const use = ["markets", "market", "tokens", "deposits", "deposit", "redeem"]
        if (use.indexOf(parts[0]) >= 0) {
            role = 0
            useView.show(parts[0], parts.length > 1 ? Number(parts[1]) : -1)
        } else if (["relay", "headers", "disputes", "stakes", "oracle"].indexOf(parts[0]) >= 0) {
            role = 3
            relayView.show(parts[0], parts.length > 1 ? parts[1] : "")
        } else {
            role = ["use", "operate", "curate", "relay"].indexOf(parts[0])
            // "curate/operators": the role's page by name.
            if (role === 2) curatePage = Math.max(0, ["dashboard", "operators", "parameters", "balances"].indexOf(parts[1] || "dashboard"))
            if (role === 1) {
                operatePage = ["", "activities", "parameters", "balances"].indexOf(parts[1] || "")
                if (operatePage < 0) operatePage = 0
                operateView.opening = parts[1] === "open"
            }
        }
    }

    LogosSidebarLayout {
        id: body
        anchors.fill: parent
        sideWidth: 232
        spacing: 0

        side: Sidebar { app: root }

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            Switcher {
                Layout.fillWidth: true
                visible: !body.sideShown
                app: root
            }

            // The saved settings could not be read (zxmr_module's words): nothing is signed until they are saved again.
            LogosText {
                objectName: "configProblem"
                Layout.fillWidth: true
                Layout.leftMargin: Theme.pageMargin(width)
                Layout.rightMargin: Theme.pageMargin(width)
                Layout.topMargin: Theme.spacing.medium
                visible: client.configProblem !== ""
                text: client.configProblem
                color: Theme.palette.error
                wrapMode: Text.Wrap
            }

            // A read that failed, on every page, when no banner says it. What is being read is not
            // shown here (it came and went with every read): hover "Reading…" by the title for it.
            ReadingLine {
                objectName: "readingLine"
                client: client
                // Before setup Settings says itself when the Monero node is not reached, Deploy what it
                // could not read, and the banner below when a module's settings were not read.
                suppressed: setupCard.visible || client.setup === "wallet_closed" || !client.configured
                reading: false
                Layout.leftMargin: Theme.pageMargin(width)
                Layout.rightMargin: Theme.pageMargin(width)
                Layout.topMargin: Theme.spacing.medium
                // The banner below says an error; this says a read that failed without one. Overview says
                // its own: what failed is often a role's ("choose the account"), and it has none.
                failures: client.error === "" && !root.overviewShown
            }

            // What the module's background jobs (a send to LEZ, a proof) are doing, on every page.
            JobLine {
                objectName: "jobLine"
                client: client
                suppressed: client.forging
                Layout.leftMargin: Theme.pageMargin(width)
                Layout.rightMargin: Theme.pageMargin(width)
                Layout.topMargin: Theme.spacing.medium
            }

            LogosNotice {
                objectName: "errorNotice"
                Layout.fillWidth: true
                Layout.leftMargin: Theme.pageMargin(width)
                Layout.rightMargin: Theme.pageMargin(width)
                Layout.topMargin: Theme.spacing.large
                visible: client.error !== ""
                severity: LogosNotice.Error
                title: qsTr("Something went wrong")
                message: client.error
            }

            // The bridge program is not deployed or initialized: a state to set up (the
            // pages show their empty states), not an error. Settings and Deploy are where
            // to fix it. A locked LEZ wallet is the role pages' setup block's (AccountSelect).
            SetupCard {
                id: setupCard
                objectName: "setupNotice"
                Layout.fillWidth: true
                Layout.leftMargin: Theme.pageMargin(width)
                Layout.rightMargin: Theme.pageMargin(width)
                Layout.topMargin: Theme.spacing.large
                visible: client.setup !== "" && client.setup !== "wallet_closed" && !root.settingsShown
                client: client
                code: client.setup
                program: client.config.programId || ""
                programAddress: client.config.programIdAddress || null
                onSettingsRequested: root.openSettings()
                onDeployRequested: root.openDeploy()
                onRetryRequested: client.refresh()
            }

            StackLayout {
                objectName: "screens"
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: root.deployShown ? 5 : root.settingsShown ? 4 : root.overviewShown ? 6 : root.role

                UseView { id: useView; client: client }
                OperateView { id: operateView; client: client; picked: root.operatePage }
                CurateView { objectName: "curateView"; client: client; section: root.curatePage; onOracleRequested: root.show("oracle"); onDashboardRequested: root.show("curate/dashboard") }
                RelayView { id: relayView; objectName: "relayView"; client: client; onSettingsRequested: root.openSettings(); onDeployRequested: root.openDeploy() }
                SettingsPage {
                    client: client
                    onDone: root.place = ""
                    onDeployRequested: root.openDeploy()
                }
                DeployPage {
                    client: client
                    onDone: root.deployOpen = false
                }
                OverviewPage { objectName: "overviewPage"; client: client }
            }
        }
    }
}
