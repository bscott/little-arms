import QtQuick
import QtQuick.Controls.Basic as C
import LittleArms
import "Actions.js" as Actions
import "Programs.js" as Programs
import "Activity.js" as Activity

// Rex's vertical layout: every session as a group of tab rows, with the
// window's toolbar buttons on top and session buttons at the bottom.
Item {
    id: sidebar
    property var sessions: []
    property var blocks: ({})
    property string currentSessionId: ""
    property bool onRight: false
    signal paletteRequested(string page, string sessionId)
    signal newSessionRequested()
    signal settingsRequested(string page)
    // The filter closed while it had the keyboard: give it back to the panes.
    signal focusReturned()
    // Hidden (by the button, Ctrl+?, or the toolbar layout) with the filter
    // open: close it too, and hand the keyboard back, since a hidden field
    // that keeps it would swallow typing.
    onVisibleChanged: {
        if (!visible && filtering) {
            filterInput.text = "";
            filtering = false;
            focusReturned();
        }
        // Opened: the tab on screen comes into view.
        if (visible) {
            revealedTab = "";
            revealSelected();
        }
    }
    // The tab revealed last, so a rebuild of the list (another session
    // renamed) doesn't scroll back to it.
    property string revealedTab: ""
    signal revealSelected()
    function closeFilter() {
        const had = filterInput.activeFocus;
        filterInput.text = "";
        filtering = false;
        if (had) focusReturned();
    }
    function focusFilter() {
        Prefs.sidebarShowsActivity = false;
        filtering = true;
        Qt.callLater(() => filterInput.forceActiveFocus());
    }

    property string filter: ""
    property bool filtering: false
    property var collapsed: JSON.parse(Prefs.collapsedSessions || "[]")
    property var collapsedHosts: JSON.parse(Prefs.collapsedHosts || "[]")
    readonly property bool showingActivity: Prefs.sidebarShowsActivity
    readonly property bool activityFocused: visible && showingActivity && filterInput.activeFocus
    function moveActivity(delta) { activity.moveSelection(delta); }
    onShowingActivityChanged: {
        filterInput.clear();
        activity.currentId = "";
        list.contentY = 0;
        if (showingActivity && visible) {
            filtering = true;
            Qt.callLater(() => { if (visible && showingActivity) filterInput.forceActiveFocus(); });
        } else if (!showingActivity) {
            closeFilter();
            revealedTab = "";
            revealSelected();
        }
    }
    // Blocked or failed tabs not yet seen, from Main; the eye's dot.
    property var attention: []
    property var isUnread: null
    property var statusTabVisible: state => true
    property bool canNavBack: false
    property bool canNavForward: false
    signal navBackRequested()
    signal navForwardRequested()
    readonly property bool pointerHovered: sbHover.hovered || (showingActivity ? activityFocused : filtering)
    HoverHandler { id: sbHover }

    // A pane being dragged over the sidebar, in sidebar coordinates, and the
    // tab under it.
    property point dragPoint: Qt.point(-1, -1)
    property var dropTarget: null
    // Whether a dragged pane can move into a tab: (sessionId, windowId) => bool.
    property var acceptsDrop: (sessionId, windowId) => false

    // Tab drags target whole session groups, including collapsed and empty ones.
    property string transferTarget: ""
    function sessionAt(point, source) {
        const p = list.mapFromItem(sidebar, point.x, point.y);
        if (p.x < 0 || p.y < 0 || p.x >= list.width || p.y >= list.height) return "";
        for (let i = 0; i < sessionGroups.count; ++i) {
            const g = sessionGroups.itemAt(i);
            if (!g || !g.visible || g.hostCollapsed || g.sid === source.sid || g.modelData.host !== source.modelData.host) continue;
            const y = g.mapFromItem(list, p.x, p.y).y;
            if (y >= 0 && y < g.height) return g.sid;
        }
        return "";
    }

    function isCollapsed(id) { return collapsed.indexOf(id) >= 0; }

    // Hosts: headers appear once there's a remote host, like Rex's "This Mac".
    function hostShown(key) {
        const h = Remote.host(key);
        return !Prefs.sidebarOnlyOnlineHosts || !h || h.local || h.state === "online";
    }
    // Only a host with a header can be folded, or its sessions would vanish
    // with no way back. A filter looks inside folded hosts.
    function isHostCollapsed(key) {
        return Remote.hasRemotes && !filter && collapsedHosts.indexOf(key) >= 0;
    }
    function toggleHostCollapsed(key) {
        const next = collapsedHosts.filter(x => x !== key);
        if (next.length === collapsedHosts.length) next.push(key);
        Prefs.collapsedHosts = JSON.stringify(next);
    }
    function hostMenu(h, item, x, y) {
        const items = [
            { title: "New Session", icon: "gallery-vertical-end", enabled: h.state === "online",
              run: () => Nav.run("session.new", { host: h.key }) },
        ];
        if (item.collapsible)
            items.push({ title: item.collapsed ? "Expand Host" : "Collapse Host", icon: item.collapsed ? "chevron-down" : "chevron-right",
                         run: () => sidebar.toggleHostCollapsed(h.key) });
        if (!h.local) {
            items.push({ title: "Reconnect", icon: "refresh-cw", enabled: h.state !== "online", run: () => Workspace.retryHost(h.key) });
            items.push({ separator: true });
            items.push({ title: "Edit Host…", icon: "pencil", run: () => Remote.editHost(h) });
            items.push({ title: "Remove Host", icon: "trash-2", run: () => Remote.removeHost(h.key) });
        }
        items.push({ separator: true });
        items.push({ title: h.local ? "Server Settings…" : "Remote Hosts Settings…", icon: h.local ? "server" : "globe",
                     run: () => sidebar.settingsRequested(h.local ? "server" : "remoteHosts") });
        hostMenuPopup.items = items;
        hostMenuPopup.openAt(item, x, y);
    }
    function openHostsMenu(anchor) {
        const items = [];
        for (const h of Remote.remoteHosts) {
            if (h.state === "this_computer" || h.state === "duplicate") continue;
            items.push({ title: h.label, icon: "server", shortcut: Remote.stateLabel(h), run: () => Remote.openHost(h, sidebar.sessions) });
        }
        if (items.length) items.push({ separator: true });
        items.push({ title: "Show Only Online Hosts", icon: Prefs.sidebarOnlyOnlineHosts ? "check" : "",
                     run: () => Prefs.sidebarOnlyOnlineHosts = !Prefs.sidebarOnlyOnlineHosts });
        items.push({ separator: true });
        items.push({ title: "Add Remote Host…", icon: "plus", run: () => Remote.addHost() });
        items.push({ title: "Remote Hosts Settings…", icon: "globe", run: () => sidebar.settingsRequested("remoteHosts") });
        hostMenuPopup.items = items;
        let h = 10;
        for (const i of items) h += i.separator ? 9 : 26;
        hostMenuPopup.openAt(anchor, 0, -h - 6);
    }

    component HostHeader: Item {
        id: hh
        property var host: null
        property Item owner: null      // the sidebar; inline components can't see its id
        width: parent ? parent.width : 0
        height: 28
        readonly property bool online: !!host && (host.local || host.state === "online")
        readonly property int sessionCount: host && owner ? owner.sessions.filter(s => s.host === host.key).length : 0
        readonly property bool collapsible: sessionCount > 0 && !owner.filter
        readonly property bool collapsed: collapsible && owner.isHostCollapsed(host.key)
        HoverHandler { id: hhHover }
        Icon {
            id: hhIcon
            anchors.left: parent.left
            anchors.leftMargin: 18
            anchors.verticalCenter: parent.verticalCenter
            name: hh.host && hh.host.local ? "laptop" : "server"
            size: 14
            color: hh.online ? Style.t.text : Style.t.textTertiary
        }
        Text {
            id: hhLabel
            anchors.left: hhIcon.right
            anchors.leftMargin: 7
            anchors.right: hhButtons.left
            anchors.rightMargin: 6
            anchors.verticalCenter: parent.verticalCenter
            text: Actions.escapeHtml(Remote.hostName(hh.host)) + (hh.host && !hh.online ? "  <font color=\"" + Style.t.textTertiary + "\">"
                  + Actions.escapeHtml(Remote.stateLabel(hh.host)) + "</font>" : "")
                  + (hh.collapsed ? "  <font color=\"" + Style.t.textTertiary + "\">" + hh.sessionCount + "</font>" : "")
            textFormat: Text.StyledText
            elide: Text.ElideRight
            color: hh.online ? Style.t.text : Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 12
            font.weight: Font.DemiBold
            renderType: Text.NativeRendering
        }
        Rectangle {
            visible: !!hh.host && !hh.host.local
            x: hhIcon.x + hhIcon.width - 3
            y: hhIcon.y + hhIcon.height - 5
            width: 7; height: 7; radius: 3.5
            border.width: 1.5
            border.color: Style.t.chrome
            color: !hh.host ? "transparent" : hh.host.state === "online" ? "#3fb950"
                 : hh.host.state === "offline" ? "#e5534b" : "#e0a030"
        }
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: mouse => {
                if (mouse.button === Qt.RightButton) hh.owner.hostMenu(hh.host, hh, mouse.x, mouse.y);
                else if (!hh.online) Workspace.retryHost(hh.host.key);
                else if (hh.collapsible) hh.owner.toggleHostCollapsed(hh.host.key);
            }
        }
        Row {
            id: hhButtons
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            IconButton {
                opacity: hhHover.hovered ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Style.ms(100) } }
                implicitWidth: 22; implicitHeight: 22; iconSize: 14
                icon: hh.online ? "circle-plus" : "refresh-cw"
                onClicked: hh.online ? Nav.run("session.new", { host: hh.host.key })
                                     : Workspace.retryHost(hh.host.key)
            }
            // A folded host keeps its chevron, so it doesn't look empty.
            IconButton {
                visible: hh.collapsible
                opacity: hhHover.hovered || hh.collapsed ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Style.ms(100) } }
                implicitWidth: 22; implicitHeight: 22; iconSize: 14
                icon: "chevron-down"
                rotation: hh.collapsed ? -90 : 0
                onClicked: hh.owner.toggleHostCollapsed(hh.host.key)
            }
        }
    }
    function toggleCollapsed(id) {
        const next = collapsed.slice();
        const at = next.indexOf(id);
        if (at >= 0) next.splice(at, 1); else next.push(id);
        Prefs.collapsedSessions = JSON.stringify(next);
    }

    // Top: sidebar toggle at the outer edge, the window's buttons inside.
    Item {
        id: top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: 44

        Row {
            anchors.verticalCenter: parent.verticalCenter
            x: sidebar.onRight ? parent.width - width - 10 : 10
            spacing: 2
            layoutDirection: sidebar.onRight ? Qt.RightToLeft : Qt.LeftToRight
            IconButton {
                id: toggle
                icon: sidebar.onRight ? "panel-right" : "panel-left"
                onClicked: Prefs.sidebarVisible = false
            }
            IconButton {
                visible: Prefs.showsNavigationButtons
                icon: "chevron-left"
                iconSize: 15
                enabled: sidebar.canNavBack
                opacity: enabled ? 1 : 0.35
                onClicked: sidebar.navBackRequested()
            }
            IconButton {
                visible: Prefs.showsNavigationButtons
                icon: "chevron-right"
                iconSize: 15
                enabled: sidebar.canNavForward
                opacity: enabled ? 1 : 0.35
                onClicked: sidebar.navForwardRequested()
            }
        }
        Row {
            anchors.verticalCenter: parent.verticalCenter
            x: sidebar.onRight ? 10 : parent.width - width - 10
            spacing: 2
            layoutDirection: sidebar.onRight ? Qt.RightToLeft : Qt.LeftToRight
            IconButton {
                icon: "eye"
                active: sidebar.showingActivity
                onClicked: { Nav.engaged = true; Prefs.sidebarShowsActivity = !Prefs.sidebarShowsActivity; }
                // Something is waiting for you.
                Rectangle {
                    visible: sidebar.attention.length > 0 && !sidebar.showingActivity
                    width: 7; height: 7; radius: 3.5
                    x: parent.width - 9; y: 4
                    color: Style.t.accent
                    border.width: 1
                    border.color: Style.t.chrome
                }
            }
            IconButton { icon: "command"; onClicked: sidebar.paletteRequested("", "") }
            IconButton { icon: "plus"; iconSize: 17; onClicked: Nav.run("client.tab.new") }
        }
    }

    // Filter field, shown by the filter button.
    Rectangle {
        id: filterBox
        visible: sidebar.filtering || sidebar.showingActivity
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: top.bottom
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        height: visible ? 28 : 0
        radius: Style.capsule(28)
        color: Style.t.field
        Icon { id: filterIcon; name: "search"; size: 13; color: Style.t.textSecondary
               anchors.left: parent.left; anchors.leftMargin: 10; anchors.verticalCenter: parent.verticalCenter }
        TextInput {
            id: filterInput
            anchors.left: filterIcon.right
            anchors.leftMargin: 7
            anchors.right: parent.right
            anchors.rightMargin: 10
            anchors.verticalCenter: parent.verticalCenter
            color: Style.t.text
            font.family: Style.uiFont
            font.pixelSize: 13
            clip: true
            onTextChanged: {
                sidebar.filter = text;
                if (sidebar.showingActivity) { activity.currentId = ""; list.contentY = 0; }
            }
            Keys.onEscapePressed: {
                if (sidebar.showingActivity) Prefs.sidebarShowsActivity = false;
                else sidebar.closeFilter();
            }
            Keys.onShortcutOverride: event => {
                if (sidebar.showingActivity && Actions.listDirection(event, Nav.listBindings)) event.accepted = true;
            }
            Keys.onPressed: event => { if (sidebar.showingActivity) activity.keyPress(event, filterInput); }
            Text { visible: !filterInput.text; text: sidebar.showingActivity ? "Filter activity…" : "Filter tabs"; color: Style.t.textPlaceholder; font: filterInput.font }
        }
    }

    Flickable {
        id: list
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: filterBox.bottom
        anchors.topMargin: filterBox.visible ? 6 : 0
        anchors.bottom: bottom.top
        contentHeight: (sidebar.showingActivity ? activity.implicitHeight : groups.implicitHeight) + 8
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        C.ScrollBar.vertical: C.ScrollBar {
            visible: size < 1
            policy: Desktop.persistentScrollbars ? C.ScrollBar.AlwaysOn : C.ScrollBar.AsNeeded
            palette.mid: Style.t.textSecondary
            palette.dark: Style.t.text
        }

        // Right-click on empty space: the sidebar menu.
        MouseArea {
            width: list.width
            height: Math.max(list.height, groups.implicitHeight)
            acceptedButtons: Qt.RightButton
            onClicked: mouse => {
                sidebarMenu.items = [
                    { title: "New Tab", icon: "plus", shortcut: "Ctrl+Shift+T", run: () => Nav.run("client.tab.new") },
                    { separator: true },
                    { title: "Rename Session…", icon: "pencil", run: () => sidebar.paletteRequested("rename-session", sidebar.currentSessionId) },
                    { title: "Close Session", icon: "x", run: () => Workspace.runAction("session.close", "{}") },
                    { separator: true },
                    { title: "New Session", icon: "gallery-vertical-end", shortcut: "Ctrl+Shift+N", run: () => sidebar.newSessionRequested() },
                    { title: "Add Remote Host…", icon: "globe", run: () => Remote.addHost() },
                    { separator: true },
                    { title: "Toolbar Layout…", icon: "panel-left", run: () => sidebar.paletteRequested("toolbar-layout", "") },
                    { title: "Settings…", icon: "settings", shortcut: "Ctrl+,", run: () => sidebar.paletteRequested("settings", "") },
                ];
                sidebarMenu.openAt(list, mouse.x, mouse.y);
            }
        }

        ActivityList {
            id: activity
            visible: sidebar.showingActivity
            keyboard: sidebar.activityFocused
            filter: sidebar.showingActivity ? filterInput.text : ""
            onPicked: sidebar.focusReturned()
            onReveal: (top, bottom) => {
                if (top < list.contentY) list.contentY = top;
                else if (bottom > list.contentY + list.height) list.contentY = bottom - list.height;
            }
            x: 8
            width: list.width - 16
            sessions: sidebar.sessions
            blocks: sidebar.blocks
            isUnread: sidebar.isUnread
        }

        Column {
            id: groups
            visible: !sidebar.showingActivity
            width: list.width
            spacing: 6

            Repeater {
                id: sessionGroups
                model: sidebar.sessions
                delegate: Column {
                    id: group
                    required property var modelData
                    required property int index
                    readonly property string sid: modelData.session_id
                    readonly property bool collapsed: sidebar.isCollapsed(sid)
                    readonly property bool firstOfHost: index === 0 || sidebar.sessions[index - 1].host !== modelData.host
                    readonly property bool hostCollapsed: sidebar.isHostCollapsed(modelData.host)
                    // The first group of a folded host stays, to carry the host's header.
                    visible: sidebar.hostShown(modelData.host) && (!hostCollapsed || firstOfHost)
                    width: groups.width
                    spacing: 2

                    HostHeader {
                        visible: Remote.hasRemotes && group.firstOfHost
                        host: Remote.host(group.modelData.host)
                        owner: sidebar
                    }

                    // Session header: its label, with new-tab and collapse on hover.
                    Item {
                        id: header
                        visible: !group.hostCollapsed
                        width: parent.width
                        height: 26
                        HoverHandler { id: headerHover }
                        Rectangle {
                            visible: sidebar.transferTarget === group.sid
                            anchors.fill: parent
                            anchors.leftMargin: 9
                            anchors.rightMargin: 11
                            color: Qt.alpha(Style.t.accent, 0.25)
                            border.width: 1
                            border.color: Style.t.accent
                            radius: Style.capsule(height)
                        }
                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 20
                            anchors.right: headerButtons.left
                            anchors.verticalCenter: parent.verticalCenter
                            text: group.modelData.label || "untitled"
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            color: Style.t.textSecondary
                            font.family: Style.uiFont
                            font.pixelSize: 12
                            font.weight: Font.DemiBold
                            renderType: Text.NativeRendering
                        }
                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            onClicked: mouse => {
                                if (mouse.button === Qt.RightButton) {
                                    const sid = group.sid, host = group.modelData.host;
                                    const args = JSON.stringify({ session_id: sid });
                                    // Sessions move within their own host's order.
                                    const own = sidebar.sessions.filter(x => x.host === group.modelData.host);
                                    sessionMenu.items = [
                                        { title: "New Tab in Session", icon: "plus", run: () => Nav.run("client.tab.new", { session_id: sid }) },
                                        { separator: true },
                                        { title: "Copy Session Link", icon: "link", run: () => Nav.run("client.session.copy_link", { session_id: sid, host: host }) },
                                        { title: "Rename Session…", icon: "pencil", run: () => sidebar.paletteRequested("rename-session", sid) },
                                        { separator: true },
                                        { title: "Move Session Up", icon: "arrow-up", enabled: own.length > 0 && own[0].session_id !== sid,
                                          run: () => Workspace.runAction("session.move_up", args) },
                                        { title: "Move Session Down", icon: "arrow-down",
                                          enabled: own.length > 0 && own[own.length - 1].session_id !== sid,
                                          run: () => Workspace.runAction("session.move_down", args) },
                                        { separator: true },
                                        { title: "Close Session", icon: "x", run: () => Workspace.runAction("session.close", args) },
                                    ];
                                    sessionMenu.openAt(header, mouse.x, mouse.y);
                                } else {
                                    if (filterInput.activeFocus) sidebar.focusReturned();
                                    Nav.switchSession(group.sid, group.modelData.host);
                                }
                            }
                        }
                        Row {
                            id: headerButtons
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            opacity: headerHover.hovered ? 1 : 0
                            Behavior on opacity { NumberAnimation { duration: Style.ms(100) } }
                            IconButton { implicitWidth: 22; implicitHeight: 22; iconSize: 14; icon: "circle-plus"
                                onClicked: Nav.run("client.tab.new", { session_id: group.sid }) }
                            IconButton { implicitWidth: 22; implicitHeight: 22; iconSize: 14; icon: "chevron-down"
                                rotation: group.collapsed ? -90 : 0
                                onClicked: sidebar.toggleCollapsed(group.sid) }
                        }
                    }

                    Repeater {
                        model: group.collapsed || group.hostCollapsed ? [] : (group.modelData.windows || [])
                        delegate: Rectangle {
                            id: row
                            required property var modelData
                            readonly property var info: sidebar.blocks[modelData.focused_block_id] || ({})
                            readonly property string title: Actions.tabTitle(modelData, sidebar.blocks)
                            readonly property bool selected: group.modelData.host === Workspace.hostKey && group.sid === sidebar.currentSessionId
                                                             && modelData.window_id === group.modelData.active_window_id
                            // The tab on screen is kept in view, as the tab strip does.
                            // Whether the row could be placed (it's hidden while
                            // Activity shows, say).
                            function reveal() {
                                if (!selected || !visible || list.height <= 0) return false;
                                const p = row.mapToItem(list.contentItem, 0, 0);
                                if (p.y < list.contentY) list.contentY = Math.max(0, p.y - 6);
                                else if (p.y + height > list.contentY + list.height)
                                    list.contentY = Math.min(Math.max(0, list.contentHeight - list.height), p.y + height - list.height + 6);
                                return true;
                            }
                            // Once the list has laid the row out (a new session's
                            // group is placed after it's made).
                            Timer { id: revealTimer; interval: 40; onTriggered: if (row.reveal()) sidebar.revealedTab = row.tabKey }
                            readonly property string tabKey: group.sid + "/" + modelData.window_id
                            // Only when the tab on screen changes or the
                            // sidebar opens, not on every rebuild of the list.
                            function maybeReveal() {
                                if (selected && sidebar.revealedTab !== tabKey) revealTimer.restart();
                            }
                            onSelectedChanged: maybeReveal()
                            Component.onCompleted: maybeReveal()
                            Connections { target: sidebar; function onRevealSelected() { row.maybeReveal(); } }
                            visible: !sidebar.filter || title.toLowerCase().indexOf(sidebar.filter.toLowerCase()) >= 0
                            x: 9
                            width: group.width - 20
                            height: visible ? 30 : 0
                            radius: Style.capsule(30)
                            readonly property var status: Activity.tabStatus(modelData, sidebar.blocks)
                            readonly property bool dropHover: {
                                const p = mapFromItem(sidebar, sidebar.dragPoint.x, sidebar.dragPoint.y);
                                // Only the part of the row the list shows counts, not
                                // a row scrolled under the toolbar.
                                // Re-evaluate when the list scrolls under a still pointer.
                                const scrolled = list.contentY + group.y;
                                const v = list.mapFromItem(sidebar, sidebar.dragPoint.x, sidebar.dragPoint.y);
                                return sidebar.dragPoint.x >= 0 && p.x >= 0 && p.y >= 0 && p.x < width && p.y < height
                                       && v.x >= 0 && v.y >= 0 && v.x < list.width && v.y < list.height
                                       && sidebar.acceptsDrop(group.sid, modelData.window_id);
                            }
                            onDropHoverChanged: {
                                if (dropHover)
                                    sidebar.dropTarget = { session_id: group.sid, window_id: modelData.window_id,
                                                           focused_block_id: modelData.focused_block_id };
                                else if (sidebar.dropTarget && sidebar.dropTarget.window_id === modelData.window_id)
                                    sidebar.dropTarget = null;
                            }
                            color: dropHover ? Qt.alpha(Style.t.accent, 0.25)
                                 : selected ? Style.t.containerActive
                                 : rowHover.hovered ? Qt.alpha(Style.t.text, 0.05) : "transparent"
                            border.width: selected || dropHover ? 1 : 0
                            border.color: dropHover ? Style.t.accent : Qt.alpha(Style.t.text, 0.1)
                            HoverHandler { id: rowHover }

                            ProgramIcon {
                                id: rowIcon
                                visible: Prefs.tabIconCount > 0
                                anchors.left: parent.left
                                anchors.leftMargin: visible ? 11 : 0
                                anchors.verticalCenter: parent.verticalCenter
                                glyphs: Programs.tabGlyphs(row.modelData, sidebar.blocks).slice(0, Math.max(0, Prefs.tabIconCount))
                                size: visible ? 19 : 0
                                tiled: Prefs.tabIconColorMode === "always" || (Prefs.tabIconColorMode === "active_tab" && row.selected)
                            }
                            StatusDot {
                                visible: Prefs.showsProgramStatusInTabs && !!row.status && row.status.record.state !== "idle"
                                         && sidebar.statusTabVisible(row.status.record.state)
                                x: rowIcon.x + rowIcon.width - 5
                                y: rowIcon.y + rowIcon.height - 6
                                z: 2
                                status: row.status ? row.status.record.state : ""
                                progress: row.status && row.status.record.progress !== undefined ? row.status.record.progress : null
                            }
                            Text {
                                anchors.left: rowIcon.right
                                anchors.leftMargin: 9
                                anchors.right: close.left
                                anchors.rightMargin: 6
                                anchors.verticalCenter: parent.verticalCenter
                                text: row.title
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                color: Style.t.text
                                font.family: Style.uiFont
                                font.pixelSize: Prefs.sidebarTextSize > 0 ? Prefs.sidebarTextSize : 13
                                renderType: Text.NativeRendering
                            }
                            MouseArea {
                                anchors.fill: parent
                                acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
                                property point start
                                property bool moved: false
                                readonly property bool dragging: moved && pressed
                                preventStealing: dragging
                                cursorShape: dragging ? Qt.ClosedHandCursor : Qt.ArrowCursor
                                onPressed: mouse => {
                                    start = mapToItem(sidebar, mouse.x, mouse.y);
                                    moved = false;
                                }
                                onPositionChanged: mouse => {
                                    if (!(mouse.buttons & Qt.LeftButton) || !group.modelData.host_online) return;
                                    const p = mapToItem(sidebar, mouse.x, mouse.y);
                                    if (Math.hypot(p.x - start.x, p.y - start.y) > 6) moved = true;
                                    if (dragging) sidebar.transferTarget = sidebar.sessionAt(p, group);
                                }
                                onCanceled: if (moved) sidebar.transferTarget = ""
                                Component.onDestruction: if (moved && sidebar) sidebar.transferTarget = ""
                                onReleased: mouse => {
                                    if (!moved) return;
                                    const target = sidebar.sessionAt(mapToItem(sidebar, mouse.x, mouse.y), group);
                                    sidebar.transferTarget = "";
                                    if (target) Nav.run("client.tab.move_to_session", {
                                        session_id: group.sid, window_id: row.modelData.window_id, to_session_id: target
                                    });
                                }
                                onClicked: mouse => {
                                    if (moved) return;
                                    if (mouse.button === Qt.RightButton)
                                        Nav.openTabMenu(tabMenu, sidebar, mapToItem(sidebar, mouse.x, mouse.y),
                                                        sidebar.sessions, group.sid, row.modelData.window_id);
                                    else if (mouse.button === Qt.MiddleButton)
                                        Workspace.runAction("client.tab.close", JSON.stringify({ session_id: group.sid, window_id: row.modelData.window_id }));
                                    else {
                                        // Picking the tab already shown means typing
                                        // into it, and its pane doesn't change, so
                                        // hand the keyboard back now. Another tab
                                        // takes it when it shows, never the old one
                                        // in between.
                                        if (row.selected && !Nav.pending) sidebar.focusReturned();
                                        else {
                                            // A pick from the filter is a pick: the new tab's
                                            // terminal gets the keyboard, not the filter.
                                            if (filterInput.activeFocus) sidebar.focusReturned();
                                            Nav.focusWindow(group.sid, row.modelData.window_id, group.modelData.host);
                                        }
                                    }
                                }
                            }
                            IconButton {
                                id: close
                                anchors.right: parent.right
                                anchors.rightMargin: 5
                                anchors.verticalCenter: parent.verticalCenter
                                implicitWidth: 20
                                implicitHeight: 20
                                iconSize: 12
                                icon: "x"
                                visible: rowHover.hovered || row.selected
                                opacity: rowHover.hovered ? 1 : 0
                                onClicked: Workspace.runAction("client.tab.close", JSON.stringify({ session_id: group.sid, window_id: row.modelData.window_id }))
                            }
                        }
                    }
                }
            }

            // Remote hosts with no sessions to show: away, connecting, or empty.
            Repeater {
                model: Remote.remoteHosts.filter(h => h.state !== "this_computer" && h.state !== "duplicate"
                                                 && !sidebar.sessions.some(s => s.host === h.key)
                                                 && sidebar.hostShown(h.key))
                delegate: HostHeader {
                    required property var modelData
                    host: modelData
                    owner: sidebar
                }
            }
        }
    }

    // Bottom: filter on the outer side, new session and remote host inside.
    Item {
        id: bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 40
        IconButton {
            icon: "list-filter"
            visible: !sidebar.showingActivity
            active: sidebar.filtering
            anchors.verticalCenter: parent.verticalCenter
            x: sidebar.onRight ? parent.width - width - 10 : 10
            onClicked: {
                if (sidebar.filtering) { sidebar.closeFilter(); return; }
                sidebar.filtering = true;
                filterInput.forceActiveFocus();
            }
        }
        Row {
            anchors.verticalCenter: parent.verticalCenter
            x: sidebar.onRight ? 10 : parent.width - width - 10
            spacing: 2
            IconButton { icon: "gallery-vertical-end"; onClicked: sidebar.newSessionRequested() }
            IconButton { id: globe; icon: "globe"; onClicked: sidebar.openHostsMenu(globe) }
        }
    }

    ContextMenu { id: sessionMenu }
    ContextMenu { id: tabMenu }
    ContextMenu { id: sidebarMenu }
    ContextMenu { id: hostMenuPopup }
}
