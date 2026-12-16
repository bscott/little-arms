import QtQuick
import LittleArms

Column {
    id: panel
    width: parent.width
    spacing: 16

    property string key: "local"
    readonly property var host: Remote.host(key)
    readonly property string connection: visible && enabled && host?.state === "online" ? host.connection : ""
    readonly property bool canCheck: !!connection && host.status?.api_revision >= (host.endpoint.startsWith("/") ? 30 : 39)
    property bool ready: false
    property bool checked: false
    property string busy: ""
    property string error: ""
    property int serial: 0
    property var policy: null
    property var pairing: null
    property string invitation: ""
    property bool copied: false
    property bool showAddress: false
    property var removing: null
    readonly property bool blocked: Remote.blocked(policy, "pairing")
    readonly property var pending: pairing?.request || null
    readonly property string until: pairing?.open_until || ""
    readonly property string address: {
        if (!connection || (canCheck && !checked) || policy?.untrusted || policy?.remote_access?.allowed === false) return "";
        // Share only the exact endpoint that connected, never the first
        // guess from a scheme-less host. Never share a Unix socket path.
        const endpoint = host.endpoint;
        if (/^https?:\/\/[^@\s?#]+$/.test(endpoint)) return endpoint;
        const ts = host.local ? Remote.tailscale : host.status?.tailscale;
        if (!Remote.blocked(policy, "tailscale") && ts?.https?.state === "available"
            && /^https:\/\/[^@\s?#]+$/.test(ts.https.url)) return ts.https.url;
        return endpoint.startsWith("ssh://") ? endpoint : "";
    }

    function reset() {
        serial++;
        busy = error = invitation = "";
        removing = null;
        checked = copied = showAddress = false;
        policy = pairing = null;
        // Opening Settings can change enabled, visible and the selected
        // connection together. Read the derived capability after they settle.
        if (connection) Qt.callLater(refresh);
    }
    function refresh() { if (canCheck && !busy && !checked) send("status"); }
    Component.onCompleted: { ready = true; reset(); }
    onConnectionChanged: if (ready) reset()
    onAddressChanged: { showAddress = false; copied = false; }

    function send(op, data) {
        if (!canCheck || (busy && busy !== "status")) return;
        const seq = ++serial;
        const previous = until;
        busy = op;
        error = "";
        Remote.devices(host, Object.assign({}, data || {}, {op}), (ok, result) => {
            if (!panel || panel.serial !== seq) return;
            panel.busy = "";
            if (!ok) {
                panel.error = Remote.errorText(result);
                panel.invitation = "";
                panel.removing = panel.pairing = null;
                panel.checked = false;
                return;
            }
            panel.checked = true;
            panel.policy = result.policy || null;
            const next = result.pairing || null;
            if (JSON.stringify(panel.pairing) !== JSON.stringify(next)) panel.pairing = next;
            if (!panel.until || panel.blocked || previous !== panel.until) panel.invitation = "";
            if (op === "open" && panel.until && !panel.blocked) {
                panel.invitation = result.link;
                panel.copied = panel.showAddress = false;
            }
            if (op === "remove") panel.removing = null;
        });
    }
    // Rex emits no event when a device requests access.
    Timer {
        interval: 1000
        repeat: true
        running: !!panel.connection && !!(panel.until || panel.pending)
        onTriggered: {
            if (Date.parse(panel.until) <= Date.now()) panel.invitation = "";
            if (!panel.busy) panel.send("status");
        }
    }
    TextEdit {
        id: clipboard
        visible: false
        textFormat: TextEdit.PlainText
        function put(s) {
            if (!s) return;
            text = s;
            selectAll();
            copy();
            text = "";
            panel.copied = true;
            copyTimer.restart();
        }
    }
    Timer { id: copyTimer; interval: 1400; onTriggered: panel.copied = false }

    function policyDetails(p) {
        if (!p) return "";
        const lines = [];
        if (p.untrusted) lines.push("Rex cannot trust this policy. Remote access is disabled.");
        if (p.minimum_version) lines.push("Minimum Rex version " + p.minimum_version);
        for (const key of ["remote_access", "pairing", "tailscale", "anonymous", "websocket_origins"]) {
            const rule = p[key];
            if (rule?.allowed === false || rule?.any === false) {
                const reason = rule.reason || rule.key || rule.cause || key;
                if (!lines.includes(reason)) lines.push(reason);
            }
        }
        for (const d of p.disabled || []) lines.push("Disabled at startup · " + d.name);
        for (const d of p.restart_required || []) lines.push("Restart required · " + d.name + (d.reason ? " · " + d.reason : ""));
        return lines.concat(p.warnings || []).join("\n") || "No remote features are restricted.";
    }

    SettingGroup {
        title: "Pair from Another Device"
        SettingRow {
            title: "Server"
            desc: !panel.connection ? Remote.stateLabel(panel.host) || "Unavailable"
                : panel.address || (panel.canCheck && !panel.checked ? "" : "No address to share. For Tailscale, wait for HTTPS to be ready.")
            problem: panel.error
            Row {
                spacing: 6
                SettingMenu {
                    visible: Remote.hasRemotes || panel.key !== "local"
                    choices: Remote.hosts.filter(h => h.local || h.state === "online" || h.key === panel.key)
                        .map(h => ({id: h.key, title: Remote.hostName(h).slice(0, 24)}))
                    value: panel.key
                    onPicked: id => panel.key = id
                }
                SettingButton {
                    visible: panel.canCheck
                    text: "Refresh"
                    enabled: !panel.busy
                    onClicked: panel.send("status")
                }
            }
        }
        SettingRow {
            visible: !!panel.policy
            title: panel.policy?.managed_by ? "Managed by " + panel.policy.managed_by : "Device policy"
            desc: panel.policyDetails(panel.policy)
        }
        SettingRow {
            visible: !!panel.address && !panel.invitation
            title: "Share address"
            desc: "The other device needs access to the same network."
            Row {
                spacing: 6
                SettingButton {
                    text: panel.showAddress ? "Hide QR" : "Show QR"
                    onClicked: panel.showAddress = !panel.showAddress
                }
                SettingButton {
                    text: panel.copied ? "Copied" : "Copy URL"
                    onClicked: clipboard.put(panel.address)
                }
            }
        }
        SettingRow {
            visible: !!panel.pairing && !panel.until && !panel.pending
            title: "Pair without Tailscale"
            desc: panel.blocked ? "Disabled by device policy."
                : "Experimental. Start Rex networking and invite one device for five minutes. Verify its code before allowing access."
            SettingButton {
                text: panel.busy === "open" ? "Starting…" : "Create Invitation"
                enabled: !panel.blocked && !panel.busy
                onClicked: panel.send("open")
            }
        }
        SettingRow {
            visible: !!panel.until
            title: "Pairing open until " + (panel.until ? new Date(panel.until).toLocaleTimeString() : "")
            desc: panel.invitation ? "Scan in Rex or copy the private link. Clipboard managers can retain copied links."
                : "An invitation is active. Close it before creating a new one."
            Row {
                spacing: 6
                SettingButton {
                    visible: !!panel.invitation
                    text: panel.copied ? "Copied" : "Copy Link"
                    onClicked: clipboard.put(panel.invitation)
                }
                SettingButton {
                    text: "Close"
                    enabled: !panel.busy || panel.busy === "status"
                    onClicked: panel.send("close", {open_until: panel.until})
                }
            }
        }
        QrCode {
            x: (parent.width - width) / 2
            payload: !panel.pending ? panel.invitation || (panel.showAddress ? panel.address : "") : ""
        }
        // Replace both buttons when the request changes. Releasing an
        // already pressed button must never approve a different device.
        Repeater {
            model: panel.pending ? [panel.pending] : []
            delegate: SettingRow {
                id: approval
                required property var modelData
                title: "Compare code  " + modelData.code
                desc: "Allow only if the device in your hand shows this same code.\n" + (modelData.name || "Unknown device")
                Row {
                    spacing: 6
                    enabled: !panel.busy || panel.busy === "status"
                    SettingButton { text: "Reject"; onClicked: panel.send("reject", approval.modelData) }
                    SettingButton {
                        text: "Codes Match"
                        primary: true
                        enabled: !panel.blocked && /^\d{6}$/.test(approval.modelData.code)
                        onClicked: panel.send("confirm", approval.modelData)
                    }
                }
            }
        }
    }

    SettingGroup {
        visible: !!panel.pairing?.devices?.length
        title: "Paired Devices"
        Repeater {
            model: panel.pairing?.devices || []
            delegate: SettingRow {
                id: device
                required property var modelData
                readonly property bool confirm: panel.removing?.id === modelData.id && panel.removing?.paired_at === modelData.paired_at
                title: modelData.name || "Unnamed device"
                desc: confirm ? "Remove this device’s access to the server?"
                    : (modelData.connected ? "Connected" : "Offline") + " · " + modelData.id.slice(-12)
                Row {
                    spacing: 6
                    SettingButton { visible: device.confirm; text: "Cancel"; onClicked: panel.removing = null }
                    SettingButton {
                        text: device.confirm ? "Revoke Access" : "Remove…"
                        enabled: !panel.busy || panel.busy === "status"
                        onClicked: {
                            if (!device.confirm) panel.removing = device.modelData;
                            else panel.send("remove", {device_id: device.modelData.id, paired_at: device.modelData.paired_at});
                        }
                    }
                }
            }
        }
    }
}
