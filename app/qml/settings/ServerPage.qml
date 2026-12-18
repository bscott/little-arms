import QtQuick
import QtQuick.Window
import LittleArms

// Settings > Server: matches Rex for Mac's Server card, Remote Address card,
// Server Version section, and Tailscale section.
Flickable {
    id: page
    signal navigate(string pageId)

    readonly property var host: Remote.localHost
    readonly property var status: host && host.status ? host.status : ({})
    readonly property var ts: Remote.tailscale
    readonly property string tsState: ts ? ts.state || "starting" : ""
    readonly property bool tsOn: !!ts && tsState !== "disabled"
    property var version: null
    property string busy: ""
    property string error: ""
    property bool showServerInfo: false
    property bool copiedEndpoint: false
    readonly property bool missingServer: !!(host && host.missing)

    function refreshVersion() {
        if (!host || host.state !== "online") return;
        Remote.request("local", "server.version", {}, (ok, result) => { if (ok) page.version = result; });
    }
    Component.onCompleted: refreshVersion()
    onHostChanged: if (!version) refreshVersion()

    function uptime(iso) {
        if (!iso) return "";
        const secs = Math.max(0, Math.floor((Date.now() - Date.parse(iso)) / 1000));
        if (secs < 60) return "less than a minute";
        const mins = Math.floor(secs / 60);
        if (mins < 60) return mins + "m";
        const hours = Math.floor(mins / 60);
        if (hours < 24) return hours + "h " + (mins % 60) + "m";
        const days = Math.floor(hours / 24);
        return days + "d " + (hours % 24) + "h";
    }

    function tsCall(method, params, label) {
        busy = label;
        error = "";
        Remote.tailscaleCall(method, params, (ok, result) => {
            busy = "";
            if (!ok) error = Remote.errorText(result);
        });
    }

    function stopServer() {
        busy = "stop";
        error = "";
        Workspace.stopLocalServer("settings-server-stop", page.host && page.host.endpoint ? page.host.endpoint : "");
    }

    Connections {
        target: Workspace
        function onReply(id, ok, result) {
            if (id !== "settings-server-stop") return;
            page.busy = "";
            if (!ok) {
                try { page.error = JSON.parse(result).error || "Could not stop server."; }
                catch (e) { page.error = "Could not stop server."; }
            }
        }
    }

    function tsSummary() {
        if (!ts) return "Connect to your local Rex Server over your Tailnet.";
        switch (tsState) {
        case "disabled": return "Connect to your local Rex Server over your Tailnet.";
        case "starting": return "Starting…";
        case "needs_login": return Remote.signingIn ? "Finish signing in in your browser." : "Sign in to add this server to your tailnet.";
        case "needs_machine_approval": return "Waiting for a tailnet admin to approve this device.";
        case "running":
            return ts.https && ts.https.state === "available"
                ? "Connect to your local Rex Server over your Tailnet."
                : "Connected, waiting for its HTTPS certificate…";
        }
        return tsState;
    }

    Timer { id: endpointCopyTimer; interval: 1400; onTriggered: page.copiedEndpoint = false }
    TextEdit { id: clip; visible: false; function put(s) { text = s; selectAll(); copy(); } }

    contentHeight: column.implicitHeight + 40
    clip: true
    boundsBehavior: Flickable.StopAtBounds

    Column {
        id: column
        x: 24
        y: 18
        width: page.width - 48
        spacing: 16

        // Top Rex Server status card (like Mac).
        SettingGroup {
            Item {
                width: parent ? parent.width : 400
                implicitHeight: Math.max(60, serverMeta.implicitHeight + 24)
                Image {
                    id: mark
                    x: 14
                    anchors.verticalCenter: parent.verticalCenter
                    width: 34
                    height: 34
                    fillMode: Image.PreserveAspectFit
                    smooth: true
                    mipmap: true
                    sourceSize.width: Math.ceil(width * Screen.devicePixelRatio)
                    sourceSize.height: Math.ceil(height * Screen.devicePixelRatio)
                    source: Qt.resolvedUrl("../../../packaging/icons/little-arms-mark.svg")
                }
                Column {
                    id: serverMeta
                    anchors.left: mark.right
                    anchors.leftMargin: 12
                    anchors.right: serverActions.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2
                    Text {
                        text: "Rex Server"
                        color: Style.t.text
                        font.family: Style.uiFont
                        font.pixelSize: 13
                        font.weight: Font.DemiBold
                        renderType: Text.NativeRendering
                    }
                    Row {
                        spacing: 6
                        Text {
                            text: !page.host ? "Not connected"
                                : page.host.state === "online"
                                    ? (page.status.started_at ? "Running for " + page.uptime(page.status.started_at) : "Running")
                                    : Remote.stateLabel(page.host)
                            color: Style.t.textSecondary
                            font.family: Style.uiFont
                            font.pixelSize: 12
                            renderType: Text.NativeRendering
                        }
                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: "info"
                            size: 13
                            color: page.showServerInfo ? Style.t.accent : Style.t.textTertiary
                            MouseArea {
                                anchors.fill: parent
                                anchors.margins: -4
                                cursorShape: Qt.PointingHandCursor
                                onClicked: page.showServerInfo = !page.showServerInfo
                            }
                        }
                    }
                    Text {
                        visible: !!page.host && !!page.host.error && page.host.state !== "online" && !page.missingServer
                        width: parent.width
                        wrapMode: Text.Wrap
                        text: page.host ? page.host.error : ""
                        color: Style.t.dangerText
                        font.family: Style.uiFont
                        font.pixelSize: 11
                    }
                }
                Row {
                    id: serverActions
                    anchors.right: parent.right
                    anchors.rightMargin: 14
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8
                    SettingButton {
                        visible: !!page.host && page.host.state !== "online"
                        text: page.missingServer ? "Retry" : "Start / Retry"
                        primary: true
                        onClicked: Workspace.retryHost("local")
                    }
                    SettingButton {
                        visible: !!page.host && page.host.state === "online"
                        text: page.busy === "stop" ? "Stopping…" : "Stop Server"
                        enabled: !page.busy
                        onClicked: page.stopServer()
                    }
                }
            }
            SettingRow {
                visible: page.showServerInfo
                title: "Details"
                desc: {
                    const bits = [];
                    if (page.status.pid) bits.push("PID " + page.status.pid);
                    if (page.status.api_revision) bits.push("API rev " + page.status.api_revision);
                    if (page.status.session_count !== undefined)
                        bits.push(page.status.session_count + (page.status.session_count === 1 ? " session" : " sessions"));
                    if (page.host && page.host.endpoint) bits.push(page.host.endpoint);
                    return bits.join(" · ");
                }
                SettingButton {
                    text: page.copiedEndpoint ? "Copied" : "Copy Endpoint"
                    icon: page.copiedEndpoint ? "check" : "copy"
                    enabled: !!(page.host && page.host.endpoint)
                    onClicked: {
                        const ep = page.host.endpoint;
                        clip.put(ep.indexOf("://") >= 0 ? ep : "unix://" + ep);
                        page.copiedEndpoint = true;
                        endpointCopyTimer.restart();
                    }
                }
            }
            SettingRow {
                visible: page.missingServer
                title: "Install Rex"
                desc: Remote.canInstallRex ? Remote.installDescription : "Follow the Rex installation guide to install the local server, then click Retry."
                problem: Remote.installError
                SettingButton {
                    visible: Remote.canInstallRex
                    enabled: !Remote.installingRex
                    text: Remote.installingRex ? "Installing…" : "Install Rex"
                    onClicked: Remote.installRex()
                }
                SettingButton {
                    visible: !Remote.canInstallRex
                    text: "Installation Guide"
                    icon: "external-link"
                    onClicked: Qt.openUrlExternally(Remote.localRexInstallUrl)
                }
            }
            SettingRow {
                visible: page.status.exit_empty === true
                title: "Stops when it's empty"
                desc: "This server was started on demand and stops about 10 seconds after its last session and connection close. Run rex server install to keep one running."
            }
        }

        Devices {}

        // Server Version section.
        SettingGroup {
            title: "Server Version"
            SettingRow {
                title: "Installed"
                desc: page.status.api_revision ? "API revision " + page.status.api_revision : "Local rex server"
                Text {
                    text: page.version && page.version.rex_version ? page.version.rex_version
                        : (page.host && page.host.state === "online" ? "…"
                        : page.missingServer ? "Not installed" : "Unavailable")
                    color: Style.t.textSecondary
                    font.family: Style.uiFont
                    font.pixelSize: 12
                    renderType: Text.NativeRendering
                }
            }
        }

        // Tailscale section (matching Mac order).
        SettingGroup {
            title: "Tailscale"
            visible: !!page.ts
            note: page.error || (Remote.tailscaleBlocked ? "Device policy restricts Tailscale on this computer." : "")

            SettingRow {
                visible: !!page.ts && !!page.ts.account
                title: "Signed in to Tailscale"
                desc: page.ts && page.ts.account
                    ? "Signed in as " + page.ts.account.login_name + (page.ts.tailnet_name ? " · " + page.ts.tailnet_name : "")
                    : ""
                SettingButton {
                    text: "Sign Out…"
                    enabled: !page.busy
                    onClicked: page.tsCall("server.tailscale.logout", {}, "logout")
                }
            }
            SettingRow {
                visible: page.tsOn && page.tsState === "needs_login"
                title: "Sign in to Tailscale"
                desc: Remote.signingIn ? "Finish signing in in your browser." : "Open Tailscale in your browser to add this server to your tailnet."
                problem: Remote.tailscaleError
                SettingButton {
                    text: page.ts && page.ts.auth_url ? "Open Browser" : "Sign In…"
                    enabled: !Remote.tailscaleBlocked
                    icon: "external-link"
                    primary: true
                    onClicked: page.ts && page.ts.auth_url ? Qt.openUrlExternally(page.ts.auth_url) : Remote.tailscaleSignIn()
                }
            }
            SettingRow {
                title: "Serve over Tailscale"
                desc: page.tsSummary() + (page.ts && page.ts.error ? "\n" + page.ts.error : "")
                SettingSwitch {
                    checked: page.tsOn
                    enabled: !page.busy && (page.tsOn || !Remote.tailscaleBlocked)
                    onToggled: on => {
                        if (!on) page.tsCall("server.tailscale.disable", {}, "disable");
                        else page.tsCall("server.tailscale.enable",
                                         { allow_tailnet_members: false,
                                           hostname: hostnameField.text.trim() || Workspace.defaultTailscaleHostname || undefined },
                                         "enable");
                    }
                }
            }
            SettingRow {
                title: "Limit access to your Tailscale account"
                desc: page.ts && page.ts.allow_tailnet_members
                    ? "Anyone your tailnet's access rules allow can connect."
                    : (page.ts && page.ts.account && page.ts.account.login_name
                       ? "Rex will verify the caller is signed in as " + page.ts.account.login_name + "."
                       : "Only the Tailscale user who signed this device in can connect.")
                SettingSwitch {
                    checked: !(page.ts && page.ts.allow_tailnet_members)
                    enabled: page.tsOn && !page.busy && !Remote.tailscaleBlocked
                    onToggled: on => page.tsCall("server.tailscale.enable", { allow_tailnet_members: !on }, "access")
                }
            }
            SettingRow {
                title: "Tags"
                desc: page.ts && page.ts.tags && page.ts.tags.length > 0 ? "Sign out and back in to change tags." : ""
                Text {
                    text: page.ts && page.ts.tags && page.ts.tags.length > 0 ? page.ts.tags.join(", ") : "None"
                    color: Style.t.textSecondary
                    font.family: Style.uiFont
                    font.pixelSize: 12
                    renderType: Text.NativeRendering
                }
            }
            SettingRow {
                title: "Control Server"
                Text {
                    text: page.ts && page.ts.control_url ? page.ts.control_url : "Tailscale"
                    color: Style.t.textSecondary
                    font.family: Style.uiFont
                    font.pixelSize: 12
                    renderType: Text.NativeRendering
                }
            }
            SettingRow {
                title: "Preferred Hostname"
                desc: page.ts && page.ts.dns_name ? "Assigned " + page.ts.dns_name : "Used to generate the Tailscale address."
                Rectangle {
                    width: 220
                    height: 28
                    radius: Style.r(7)
                    color: Style.t.field
                    border.width: 1
                    border.color: hostnameField.activeFocus ? Qt.alpha(Style.t.accent, 0.8) : Style.t.popoverBorder
                    TextInput {
                        id: hostnameField
                        enabled: !Remote.tailscaleBlocked
                        anchors.fill: parent
                        anchors.leftMargin: 9
                        anchors.rightMargin: 9
                        verticalAlignment: TextInput.AlignVCenter
                        color: Style.t.text
                        selectionColor: Style.t.accent
                        selectedTextColor: Style.t.onAccent
                        font.family: Style.uiFont
                        font.pixelSize: 12
                        clip: true
                        validator: RegularExpressionValidator { regularExpression: /[A-Za-z0-9-]{0,63}/ }
                        text: page.ts && page.ts.dns_name ? page.ts.dns_name.split(".")[0] : ""
                        onAccepted: if (page.tsOn && text) page.tsCall("server.tailscale.rename", { hostname: text }, "rename")
                        Text {
                            visible: !hostnameField.text
                            width: parent.width
                            elide: Text.ElideRight
                            text: Workspace.defaultTailscaleHostname || "rex"
                            color: Style.t.textPlaceholder
                            font: hostnameField.font
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }
            }
        }

        Text {
            visible: !page.ts && !!page.host && page.host.state === "online"
            width: parent.width
            wrapMode: Text.WordWrap
            text: "This server can't run built-in Tailscale."
            color: Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 12
        }
    }
}
