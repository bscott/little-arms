import QtQuick
import QtQuick.Effects
import LittleArms
import "Actions.js" as Actions

// The command palette as Rex draws it: a narrow card near the top of the
// window, an inset search field, commands (and, once you type, tabs and
// sessions), the selected row filled with the accent, and a hint footer.
Item {
    id: cmd
    property bool open: false
    property string page: ""
    property var forwards: []
    function loadForwards() {
        Remote.request("local", "little_arms.forwards", {}, (ok, rows) => {
            if (cmd.page !== "forwards" || !cmd.open) return;
            cmd.forwards = ok ? rows : [];
            cmd.refreshKeepingSelection();
        });
    }
    Timer { interval: 1500; repeat: true; running: cmd.open && cmd.page === "forwards"; onTriggered: cmd.loadForwards() }
    property string targetSessionId: ""
    // Keep the original tab for rename and transfer while the palette is open.
    property string targetWindowId: ""
    property var sessions: []
    property var blocks: ({})
    property string currentSessionId: ""
    signal closed()
    signal runAction(string name)

    readonly property bool inputPage: page === "rename-session" || page === "rename-tab"
    readonly property var choicePage: Actions.pages[page] || null

    visible: opacity > 0.01
    enabled: open
    opacity: open ? 1 : 0
    Behavior on opacity { NumberAnimation { duration: Style.ms(100); easing.type: Easing.OutCubic } }

    // Whether a command with a `when` applies right now.
    function applies(when) {
        const ts = Remote.tailscale;
        switch (when) {
        case "transfer": return !!activeWindow() && sessions.some(s => s.host === Workspace.hostKey && s.session_id !== currentSessionId);
        case "away": return Workspace.status === "reconnecting"
                          || Workspace.status === "missing_server"
                          || Workspace.status.indexOf("error") === 0;
        case "tailscale-off": return !Remote.tailscaleBlocked && !!ts && ts.state === "disabled";
        case "tailscale-login": return !Remote.tailscaleBlocked && !!ts && (ts.state === "disabled" || ts.state === "needs_login");
        case "tailscale-serving": return !!ts && !!ts.https && !!ts.https.url;
        case "tailscale-on": return !!ts && ts.state !== "disabled";
        case "tailscale-account": return !!ts && !!ts.account;
        }
        return true;
    }

    function sessionById(id) {
        return sessions.find(s => s.session_id === id && s.host === Workspace.hostKey)
            || sessions.find(s => s.session_id === id) || null;
    }
    function currentSession() { return sessionById(currentSessionId); }
    function activeWindow() {
        const s = currentSession();
        if (!s) return null;
        for (const w of s.windows || []) if (w.window_id === s.active_window_id) return w;
        return null;
    }

    function show(p, sessionId, windowId) {
        page = p || "";
        if (page === "forwards") { forwards = []; loadForwards(); }
        targetSessionId = sessionId || currentSessionId;
        if (page === "move-tab") {
            const source = sessionById(targetSessionId);
            targetWindowId = windowId || (source && source.active_window_id) || "";
        }
        if (page === "rename-session") {
            const s = sessionById(targetSessionId);
            query.text = s ? s.label : "";
        } else if (page === "rename-tab") {
            // The tab a menu named, even if it has just closed (the rename
            // is then refused), else the one showing in that session.
            const s = sessionById(targetSessionId);
            targetWindowId = windowId || (s && s.active_window_id) || "";
            query.text = Actions.windowLabel(s && (s.windows || []).find(w => w.window_id === targetWindowId));
        } else {
            query.text = "";
        }
        query.selectAll();
        open = true;
        rebuild();
        query.forceActiveFocus();
    }
    function hide() { open = false; closed(); }
    function refocus() { if (open) query.forceActiveFocus(); }
    function toggle() { open ? hide() : show("", ""); }

    function push(row) {
        results.append(Object.assign({ kind: "action", name: "", html: "", subtitle: "", detail: "", chevron: false,
                                       check: false, program: "", title: "", section: "", sessionId: "", hostKey: "",
                                       windowId: "", choice: "", tall: false, page: "", score: 0 }, row));
    }

    // A session's row, or null when the query doesn't find it. With remote
    // hosts it names the session's host, and the host's name finds it too.
    function sessionRow(s, q, tint, extra) {
        const label = s.label || "untitled";
        const host = Remote.remoteHosts.length > 0 ? Remote.hostName(Remote.host(s.host)) : "";
        const m = Actions.match(q, label) || (host && Actions.match(q, label + " " + host));
        if (!m) return null;
        const inLabel = (m.indices || []).filter(i => i < label.length);
        return Object.assign({ kind: "session", sessionId: s.session_id, hostKey: s.host, title: label,
                               html: Actions.highlight(label, inLabel, tint), detail: host,
                               check: s.host === Workspace.hostKey && s.session_id === currentSessionId }, extra || {});
    }

    // Sessions or hosts changed while it's open: rebuild, keeping the
    // selected row when it's still there, so Enter can't act on a stale one
    // (a "Create" for a session that now exists, say).
    function refreshKeepingSelection() {
        if (!open || inputPage) return;
        const was = list.currentIndex >= 0 && list.currentIndex < results.count ? results.get(list.currentIndex) : null;
        // By id where a row has one, so a rename keeps it selected; by title
        // only for rows without (Create).
        const key = r => (r.sessionId || r.windowId || r.name || r.choice
                          ? [r.kind, r.hostKey, r.sessionId, r.windowId, r.name, r.choice] : [r.kind, r.title]).join("\u0001");
        const wanted = was ? key(was) : "";
        rebuild();
        for (let i = 0; wanted && i < results.count; ++i) {
            if (key(results.get(i)) === wanted) { list.currentIndex = i; break; }
        }
    }
    onSessionsChanged: refreshKeepingSelection()
    // Tab results carry their titles, so a title change refreshes them.
    // Without a query no tabs are listed, so nothing to refresh.
    onBlocksChanged: if (query.text) refreshKeepingSelection()
    Connections { target: Remote; function onHostsChanged() { cmd.refreshKeepingSelection(); } }

    function rebuild() {
        results.clear();
        if (inputPage) return;
        const q = query.text;
        const tint = Style.t.accent;

        if (choicePage) {
            const value = Prefs[choicePage.setting];
            for (const c of choicePage.choices) {
                const m = Actions.match(q, c.title);
                if (!m) continue;
                push({ kind: "choice", choice: c.id, title: c.title, html: Actions.highlight(c.title, m.indices, tint),
                       check: c.id === value });
            }
        } else if (page === "undo-time") {
            const timed = Remote.supportsUndoTime(Workspace.hostKey);
            const value = timed || !Prefs.undoCloseSeconds ? Prefs.undoCloseSeconds : 60;
            const typed = /^\d{1,3}$/.test(q.trim());
            const times = timed ? [0, 5, 10, 15, 30, 60, 120, 180, 240, 300] : [0, 60];
            if (!times.includes(value)) times.push(value);
            if (typed && timed && Number(q) <= 300 && !times.includes(Number(q))) times.push(Number(q));
            for (const seconds of times) {
                const label = seconds === 0 ? "Off" : seconds % 60 === 0 ? seconds / 60 + " min" : seconds + " s";
                if (typed ? Number(q) !== seconds : !Actions.match(q, label)) continue;
                push({ kind: "undo", choice: String(seconds), title: label, html: label, check: value === seconds });
            }
        } else if (page === "forwards") {
            for (const f of forwards) {
                const label = f.target + " · " + Remote.hostName(Remote.host(f.host));
                const m = Actions.match(q, label);
                if (m) push({ kind: "forward", choice: f.connection + "/" + f.id, title: label,
                              html: Actions.highlight(label, m.indices, tint), subtitle: f.listener, tall: true });
            }
            if (!q && forwards.length > 0)
                push({ kind: "forward", choice: "all", title: "Close All Forwards", html: "Close All Forwards" });
        } else if (page === "hosts") {
            for (const h of Remote.hosts) {
                if (h.state === "this_computer" || h.state === "duplicate") continue;
                const name = Remote.hostName(h);
                const m = Actions.match(q, name + " " + (h.label || ""));
                if (!m) continue;
                push({ kind: "host", choice: h.key, title: name, html: Actions.highlight(name, m.indices, tint),
                       detail: h.state === "online" ? "" : Remote.stateLabel(h), check: h.key === Workspace.hostKey });
            }
            push({ kind: "action", name: "client.host.add", title: "Add Remote Host…", html: "Add Remote Host…" });
        } else if (page === "move-tab") {
            const source = sessionById(targetSessionId);
            if (source && source.host_online && source.windows.some(w => w.window_id === targetWindowId)) {
                for (const s of sessions) {
                    if (s.host !== source.host || s.session_id === targetSessionId) continue;
                    const row = sessionRow(s, q, tint, { kind: "transfer", check: false });
                    if (row) push(row);
                }
            }
        } else if (page === "sessions") {
            for (const s of sessions) {
                const r = sessionRow(s, q, tint);
                if (r) push(r);
            }
            if (q && results.count === 0)
                push({ kind: "create", title: q, html: "Create “" + Actions.escapeHtml(q) + "”" });
        } else {
            // Tabs and sessions join the commands once there's a query.
            if (q) {
                const tabs = [];
                for (const s of sessions) {
                    if (Desktop.quick && (s.host !== Workspace.hostKey || s.session_id !== currentSessionId)) continue;
                    for (const w of s.windows || []) {
                        const title = Actions.tabTitle(w, blocks);
                        const m = Actions.match(q, title);
                        if (!m) continue;
                        const info = blocks[w.focused_block_id] || {};
                        // With remote hosts, the subtitle names the host too.
                        const host = Remote.remoteHosts.length > 0 ? Remote.hostName(Remote.host(s.host)) : "";
                        tabs.push({ kind: "tab", sessionId: s.session_id, hostKey: s.host, windowId: w.window_id, title: title,
                                    html: Actions.highlight(title, m.indices, tint), detail: host,
                                    subtitle: s.label || "untitled",
                                    program: info.program || "", tall: true, section: "Tabs", score: m.score,
                                    check: s.host === Workspace.hostKey && s.session_id === currentSessionId && w.window_id === s.active_window_id });
                    }
                }
                tabs.sort((a, b) => b.score - a.score);
                for (const t of tabs.slice(0, 6)) push(t);
                if (!Desktop.quick) for (const s of sessions) {
                    const r = sessionRow(s, q, tint, { section: "Sessions" });
                    if (r) push(r);
                }
            }
            const commands = [];
            for (const a of Actions.list) {
                if (a.when && !applies(a.when)) continue;
                if (a.listOnly || (Desktop.quick && !Actions.quickAction(a.name))) continue;
                let m = Actions.match(q, a.title);
                if (!m && Actions.synonyms(a.name)) {
                    const alias = Actions.match(q, Actions.synonyms(a.name));
                    if (alias) m = { score: alias.score, indices: [] };
                }
                if (q && !m) continue;
                const value = a.setting ? Actions.settingLabel(a.setting, Prefs[a.setting]) : "";
                commands.push({ kind: "action", name: a.name, title: a.title, section: q ? "Commands" : "",
                                html: m ? Actions.highlight(a.title, m.indices, tint) : Actions.escapeHtml(a.title),
                                detail: value || a.keys || "", chevron: !!a.page, score: m ? m.score : 0,
                                page: a.page || "" });
            }
            if (q) commands.sort((a, b) => b.score - a.score);
            for (const c of commands) push(c);
        }
        list.currentIndex = results.count > 0 ? 0 : -1;
    }

    function moveSelection(delta) {
        if (delta > 0) list.incrementCurrentIndex();
        else list.decrementCurrentIndex();
    }
    function activate(index) {
        if (inputPage) {
            const label = query.text;
            if (page === "rename-session")
                Workspace.runAction("session.rename", JSON.stringify({ session_id: targetSessionId, label: label }));
            else
                Workspace.runAction("client.tab.rename", JSON.stringify(targetWindowId
                    ? { session_id: targetSessionId, window_id: targetWindowId, label: label } : { label: label }));
            hide();
            return;
        }
        if (index < 0 || index >= results.count) return;
        const row = results.get(index);
        switch (row.kind) {
        case "tab":
            Nav.focusWindow(row.sessionId, row.windowId, row.hostKey);
            hide();
            return;
        case "transfer": {
            const args = { session_id: targetSessionId, window_id: targetWindowId, to_session_id: row.sessionId };
            hide();
            Nav.run("client.tab.move_to_session", args);
            return;
        }
        case "session":
            Nav.switchSession(row.sessionId, row.hostKey);
            hide();
            return;
        case "create":
            Nav.run("session.new", { label: row.title });
            hide();
            return;
        case "choice":
            Prefs[choicePage.setting] = row.choice;
            hide();
            return;
        case "undo":
            Prefs.undoCloseSeconds = Number(row.choice);
            hide();
            return;
        case "forward":
            for (const f of forwards) {
                if (row.choice === "all" || row.choice === f.connection + "/" + f.id)
                    Remote.request(f.host, "little_arms.stop_forward", { connection: f.connection, id: f.id });
            }
            hide();
            return;
        case "host":
            Remote.openHost(Remote.host(row.choice), sessions);
            hide();
            return;
        }
        const action = Actions.list.find(a => a.name === row.name);
        if (action && action.page) {
            show(action.page, "");
        } else {
            hide();
            cmd.runAction(row.name);
        }
    }

    ListModel { id: results }

    // Clicking outside dismisses, with no dimming: Rex doesn't dim.
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons
        onPressed: mouse => { cmd.hide(); mouse.accepted = false; }
        onWheel: wheel => wheel.accepted = true }

    Rectangle {
        id: card
        width: 330
        height: column.implicitHeight
        x: (cmd.width - width) / 2
        y: 80
        radius: Style.r(12)
        color: Style.t.container
        border.width: 1
        border.color: Style.t.popoverBorder
        scale: cmd.open ? 1 : 0.98
        Behavior on scale { NumberAnimation { duration: Style.ms(120); easing.type: Easing.OutCubic } }
        // No layer effects under the software renderer, which can't draw them
        // (the card would vanish); it goes without its shadow instead.
        layer.enabled: GraphicsInfo.api !== GraphicsInfo.Software
        layer.effect: MultiEffect { shadowEnabled: true; shadowOpacity: 0.55; shadowBlur: 0.9; shadowVerticalOffset: 10 }

        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }

        Column {
            id: column
            width: parent.width

            Item {
                width: parent.width
                height: 42
                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 6
                    radius: Style.r(8)
                    color: Style.t.field
                    Icon { id: mag; name: cmd.inputPage ? "pencil" : "search"; size: 15; color: Style.t.textSecondary
                           anchors.left: parent.left; anchors.leftMargin: 10; anchors.verticalCenter: parent.verticalCenter }
                    TextInput {
                        id: query
                        anchors.left: mag.right
                        anchors.leftMargin: 8
                        anchors.right: clear.left
                        anchors.rightMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        color: Style.t.text
                        selectionColor: Qt.alpha(Style.t.accent, 0.5)
                        selectedTextColor: Style.t.text
                        font.family: Style.uiFont
                        font.pixelSize: 14
                        renderType: Text.NativeRendering
                        clip: true
                        onTextChanged: cmd.rebuild()
                        Text {
                            visible: !query.text
                            text: cmd.page === "sessions" ? "Switch to or create a session…"
                                : cmd.page === "move-tab" ? "Move tab to session…"
                                : cmd.page === "undo-time" ? (Remote.supportsUndoTime(Workspace.hostKey)
                                    ? "Choose or type 0–300 seconds…" : "Undo Close on this server…")
                                : cmd.page === "forwards" ? (cmd.forwards.length ? "Close a port forward…" : "No active port forwards")
                                : cmd.page === "hosts" ? "Connect to a host…"
                                : cmd.page === "rename-session" ? "Session name"
                                : cmd.page === "rename-tab" ? "Tab name"
                                : cmd.choicePage ? cmd.choicePage.title
                                : "Search commands, sessions, and tabs…"
                            color: Style.t.textPlaceholder
                            font: query.font
                            renderType: Text.NativeRendering
                        }
                        Keys.onShortcutOverride: event => {
                            if (!cmd.inputPage && Actions.listDirection(event, Nav.listBindings)) event.accepted = true;
                        }
                        Keys.onPressed: event => {
                            const move = !cmd.inputPage && Actions.listDirection(event, Nav.listBindings);
                            if (move) { cmd.moveSelection(move); event.accepted = true; return; }
                            if (!cmd.inputPage && Actions.editList(event, query, Prefs.vimMotionsInSearch)) return;
                            if (event.key === Qt.Key_Down || (event.key === Qt.Key_N && event.modifiers & Qt.ControlModifier)) {
                                list.incrementCurrentIndex(); event.accepted = true;
                            } else if (event.key === Qt.Key_Up || (event.key === Qt.Key_P && event.modifiers & Qt.ControlModifier)) {
                                list.decrementCurrentIndex(); event.accepted = true;
                            } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                                // A fresh press only: a held Enter from the
                                // terminal mustn't pick rows as it repeats.
                                if (!event.isAutoRepeat) {
                                    Nav.holdKey(event.key, event.nativeScanCode);
                                    cmd.activate(list.currentIndex);
                                }
                                event.accepted = true;
                            } else if (Prefs.vimMotionsInSearch && (event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_J) {
                                list.incrementCurrentIndex();
                                event.accepted = true;
                            } else if (Prefs.vimMotionsInSearch && (event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_K) {
                                list.decrementCurrentIndex();
                                event.accepted = true;
                            } else if (event.key === Qt.Key_Escape) {
                                event.accepted = true;
                                if (event.isAutoRepeat) return;
                                Nav.holdKey(event.key, event.nativeScanCode);
                                if (cmd.page) cmd.show("", ""); else cmd.hide();
                                event.accepted = true;
                            }
                        }
                    }
                    Rectangle {
                        id: clear
                        visible: query.text.length > 0
                        width: 16
                        height: 16
                        radius: 8
                        color: Style.t.textTertiary
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        Icon { anchors.centerIn: parent; name: "x"; size: 10; stroke: 3; color: Style.t.field }
                        MouseArea { anchors.fill: parent; onClicked: query.text = "" }
                    }
                }
            }

            ListView {
                id: list
                visible: !cmd.inputPage
                width: parent.width
                // Whatever the window leaves below the card's top, past the
                // search field (42) and the footer (30).
                height: visible ? Math.max(0, Math.min(contentHeight, 430, cmd.height - card.y - 12 - 42 - 30)) : 0
                clip: true
                model: results
                bottomMargin: 4
                boundsBehavior: Flickable.StopAtBounds
                highlightMoveDuration: 0
                section.property: "section"
                section.delegate: Item {
                    required property string section
                    width: list.width
                    height: section ? 24 : 0
                    Text {
                        visible: !!parent.section
                        anchors.left: parent.left
                        anchors.leftMargin: 12
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 4
                        text: parent.section
                        color: Style.t.textSecondary
                        font.family: Style.uiFont
                        font.pixelSize: 12
                        font.weight: Font.DemiBold
                        renderType: Text.NativeRendering
                    }
                }
                delegate: Item {
                    id: row
                    required property int index
                    required property string kind
                    required property string html
                    required property string subtitle
                    required property string detail
                    required property bool chevron
                    required property bool check
                    required property string program
                    required property string title
                    required property bool tall
                    readonly property bool selected: ListView.isCurrentItem
                    readonly property color fg: selected ? Style.t.onAccent : Style.t.text
                    width: list.width
                    height: tall ? 40 : 28

                    Rectangle {
                        anchors.fill: parent
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        radius: Style.r(6)
                        color: row.selected ? Style.t.accent : rowMouse.containsMouse ? Qt.alpha(Style.t.text, 0.05) : "transparent"
                    }
                    ProgramIcon {
                        id: rowIcon
                        visible: row.kind === "tab"
                        anchors.left: parent.left
                        anchors.leftMargin: 14
                        anchors.verticalCenter: parent.verticalCenter
                        program: row.program
                        title: row.title
                        size: 22
                    }
                    Column {
                        anchors.left: parent.left
                        anchors.leftMargin: row.kind === "tab" ? 44 : 14
                        anchors.right: trailing.left
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 1
                        Text {
                            width: parent.width
                            // On the accent pill the matched letters turn bold
                            // instead of accent colored. The html is already
                            // escaped, so names show as typed.
                            text: !row.selected ? row.html
                                : row.html.replace(/<font color="[^"]*">(.*?)<\/font>/g, "<b>$1</b>")
                            textFormat: Text.StyledText
                            elide: Text.ElideRight
                            color: row.fg
                            font.family: Style.uiFont
                            font.pixelSize: 13
                            renderType: Text.NativeRendering
                        }
                        Text {
                            visible: !!row.subtitle
                            width: parent.width
                            text: row.subtitle
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            color: row.selected ? Qt.alpha(Style.t.onAccent, 0.75) : Style.t.textSecondary
                            font.family: Style.uiFont
                            font.pixelSize: 11
                            renderType: Text.NativeRendering
                        }
                    }
                    Row {
                        id: trailing
                        anchors.right: parent.right
                        anchors.rightMargin: 14
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 6
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !!row.detail
                            // Never more than about half the row, so a long
                            // host name can't push the title out.
                            width: Math.min(implicitWidth, row.width * 0.45)
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: row.detail
                            color: row.selected ? Qt.alpha(Style.t.onAccent, 0.8) : Style.t.textSecondary
                            font.family: Style.uiFont
                            font.pixelSize: 12
                            renderType: Text.NativeRendering
                        }
                        Icon { visible: row.check; name: "check"; size: 14; stroke: 2.4; color: row.fg
                               anchors.verticalCenter: parent.verticalCenter }
                        Icon { visible: row.chevron; name: "chevron-right"; size: 14; color: row.selected ? row.fg : Style.t.textSecondary
                               anchors.verticalCenter: parent.verticalCenter }
                    }
                    MouseArea {
                        id: rowMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: cmd.activate(row.index)
                    }
                }
            }

            Item {
                width: parent.width
                height: 30
                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: cmd.inputPage ? "Save" : cmd.page ? "Choose" : "Action"
                        color: Style.t.textSecondary
                        font.family: Style.uiFont
                        font.pixelSize: 12
                        renderType: Text.NativeRendering
                    }
                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 22
                        height: 18
                        radius: Style.r(5)
                        color: "transparent"
                        border.width: 1
                        border.color: Style.t.divider
                        Icon { anchors.centerIn: parent; name: "corner-down-left"; size: 11; color: Style.t.textSecondary }
                    }
                }
            }
        }
    }
}
