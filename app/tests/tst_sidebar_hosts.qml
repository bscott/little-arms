// The real Sidebar with made-up hosts; run by sidebar-hosts.test.sh.
import QtQuick
import QtQuick.Controls.Basic as C
import QtTest
import LittleArms

Rectangle {
    id: window
    width: 260
    height: 420
    color: Style.t.chrome
    readonly property Item menus: C.Overlay.overlay

    function session(host, id, tabs) {
        return { host: host, host_online: true, session_id: id, label: id, active_window_id: id + "-w0",
                 windows: tabs.map((t, i) => ({ window_id: id + "-w" + i, label: t, focused_block_id: id + "-b" + i })) };
    }

    Sidebar {
        id: sidebar
        anchors.fill: parent
        currentSessionId: "notes"
        sessions: [
            window.session("local", "notes", ["shell", "editor"]),
            window.session("local", "website", ["server"]),
            window.session("host:build", "deploy", ["logs"]),
        ]
    }

    TestCase {
        name: "SidebarHosts"
        when: windowShown

        // Every visible text, top to bottom; menus are in the window's overlay.
        function texts(root) {
            const found = [];
            (function walk(item) {
                if (!item.visible) return;
                if (item.text !== undefined && item.text !== "" && item.height > 0 && item.font !== undefined)
                    found.push({ item: item, text: String(item.text).replace(/<[^>]*>/g, "").trim(), y: item.mapToItem(window, 0, 0).y });
                for (const child of item.children) walk(child);
            })(root || sidebar);
            return found.sort((a, b) => a.y - b.y);
        }
        function shows(text) { return texts().some(t => t.text === text); }
        function find(text) { return texts().find(t => t.text.indexOf(text) === 0); }
        // Columns place their items when the frame is made, so a click
        // straight after a change would land where the header used to be.
        function settle() {
            for (const item of [sidebar, window]) while (isPolishScheduled(item)) waitForItemPolished(item);
            wait(60);
        }
        function clickHost(name) {
            settle();
            const label = find(name).item;
            mouseClick(label, 4, label.height / 2);
        }
        function shot(name) {
            if (!shotDir) return;
            wait(250);
            grabImage(window).save(shotDir + "/" + name + ".png");
        }

        function init() {
            Prefs.collapsedHosts = "[]";
            Prefs.collapsedSessions = "[]";
            sidebar.filter = "";
            Workspace.hostsJson = Workspace.twoHosts;
            settle();
        }

        function test_click_folds_only_that_host() {
            verify(shows("notes") && shows("website") && shows("deploy"));
            shot("expanded");
            const before = find("build").y;
            clickHost("This Computer");
            tryVerify(() => !shows("notes"));
            verify(!shows("website"));
            verify(shows("deploy"));
            verify(shows("This Computer  2"));
            tryVerify(() => find("build").y < before);
            compare(JSON.parse(Prefs.collapsedHosts), ["local"]);
            shot("collapsed");
            clickHost("This Computer");
            tryVerify(() => shows("notes") && shows("website"));
            compare(JSON.parse(Prefs.collapsedHosts), []);
        }

        function test_session_folds_survive() {
            sidebar.toggleCollapsed("notes");
            clickHost("This Computer");
            clickHost("This Computer");
            tryVerify(() => shows("notes"));
            verify(sidebar.isCollapsed("notes"));
        }

        function test_filter_looks_inside() {
            clickHost("This Computer");
            tryVerify(() => !shows("website"));
            sidebar.filter = "server";
            tryVerify(() => shows("website"));
            sidebar.filter = "";
            tryVerify(() => !shows("website"));
        }

        // Without a remote host there are no headers, so nothing may stay hidden.
        function test_no_headers_no_folding() {
            clickHost("This Computer");
            tryVerify(() => !shows("notes"));
            Workspace.hostsJson = Workspace.localOnly;
            tryVerify(() => shows("notes"));
            verify(!find("This Computer"));
        }

        // An away host's header still means "try again".
        function test_offline_click_reconnects() {
            Workspace.hostsJson = Workspace.twoHosts.replace('"state":"online","label":"build"', '"state":"offline","label":"build"');
            Workspace.retried = "";
            clickHost("build");
            compare(Workspace.retried, "host:build");
            compare(Prefs.collapsedHosts, "[]");
        }

        function test_menu_folds() {
            settle();
            const label = find("This Computer").item;
            mouseClick(label, 4, label.height / 2, Qt.RightButton);
            const entry = text => texts(window.menus).find(t => t.text === text);
            tryVerify(() => entry("Collapse Host"));
            settle();
            shot("menu");
            const item = entry("Collapse Host").item;
            mouseClick(item, 4, item.height / 2);
            tryVerify(() => !shows("notes"));
            tryVerify(() => !entry("Collapse Host"));
        }
    }
}
