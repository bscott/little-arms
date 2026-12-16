import QtQuick
import LittleArms
import "Actions.js" as Actions
import "Programs.js" as Programs
import "Activity.js" as Activity

// Rex's horizontal toolbar (layouts Above and Below): the session button,
// one capsule of equal-width tabs, and the window's buttons.
Item {
    id: bar
    property var sessions: []
    property var view: null
    property var blocks: ({})
    property string currentSessionId: ""
    property string sessionLabel: ""
    signal paletteRequested(string page)
    signal sessionPickerRequested(Item anchor)
    signal showSidebarRequested()
    property alias sessionAnchor: sessionButton
    property point dragPoint: Qt.point(-1, -1)
    property var dropTarget: null
    // Whether a dragged pane can move into a tab: (sessionId, windowId) => bool.
    property var acceptsDrop: (sessionId, windowId) => false
    // Blocked or failed tabs not yet seen, from Main; the eye's dot.
    property var attention: []
    property var isUnread: null
    property var statusTabVisible: state => true
    property bool canNavBack: false
    property bool canNavForward: false
    signal navBackRequested()
    signal navForwardRequested()
    readonly property bool pointerHovered: barHover.hovered || activityPopover.visible
    HoverHandler { id: barHover }
    ContextMenu { id: tabMenu }

    implicitHeight: 44

    Row {
        id: leading
        anchors.left: parent.left
        anchors.leftMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6

        // Back to the sidebar when it was hidden in a vertical layout.
        IconButton {
            visible: Prefs.toolbarLayout === "left" || Prefs.toolbarLayout === "right"
            anchors.verticalCenter: parent.verticalCenter
            icon: "panel-left"
            onClicked: bar.showSidebarRequested()
        }

        // Back / Forward pane focus history (Interface > Window).
        Row {
            visible: Prefs.showsNavigationButtons
            anchors.verticalCenter: parent.verticalCenter
            spacing: 0
            IconButton {
                icon: "chevron-left"
                iconSize: 15
                enabled: bar.canNavBack
                opacity: enabled ? 1 : 0.35
                onClicked: bar.navBackRequested()
            }
            IconButton {
                icon: "chevron-right"
                iconSize: 15
                enabled: bar.canNavForward
                opacity: enabled ? 1 : 0.35
                onClicked: bar.navForwardRequested()
            }
        }

        // The session button: a stack glyph, and the session's name once
        // there's more than one session to tell apart.
        Rectangle {
            id: sessionButton
            // Named once there's more than one session to tell apart, or
            // when the one shown is on a remote host (say which).
            readonly property bool named: bar.sessions.length > 1 || (Remote.hasRemotes && Workspace.hostKey !== "local")
            anchors.verticalCenter: parent.verticalCenter
            height: 32
            width: named ? sessionRow.implicitWidth + 24 : 32
            radius: Style.capsule(32)
            color: sessionMouse.containsMouse ? Qt.alpha(Style.t.text, 0.08)
                 : named ? Style.t.container : "transparent"
            Row {
                id: sessionRow
                anchors.centerIn: parent
                spacing: 8
                Icon { name: "gallery-vertical-end"; size: 16; color: Qt.alpha(Style.t.text, 0.8)
                       anchors.verticalCenter: parent.verticalCenter }
                Column {
                    visible: sessionButton.named
                    anchors.verticalCenter: parent.verticalCenter
                    // A long name mustn't push the tabs out: cap it and elide.
                    readonly property real cap: Math.max(60, Math.min(220, bar.width * 0.16))
                    Text {
                        text: bar.sessionLabel
                        textFormat: Text.PlainText
                        width: Math.min(implicitWidth, parent.cap)
                        elide: Text.ElideRight
                        color: Style.t.text
                        font.family: Style.uiFont
                        font.pixelSize: Remote.hasRemotes ? 12 : 13
                        font.weight: Font.DemiBold
                        renderType: Text.NativeRendering
                    }
                    // With remote hosts, which one the session is on, as in
                    // Rex: two sessions can share a name across hosts.
                    Text {
                        visible: Remote.hasRemotes
                        text: Remote.hostName(Remote.host(Workspace.hostKey))
                        textFormat: Text.PlainText
                        width: Math.min(implicitWidth, parent.cap)
                        elide: Text.ElideRight
                        color: Style.t.textTertiary
                        font.family: Style.uiFont
                        font.pixelSize: 10
                        renderType: Text.NativeRendering
                    }
                }
            }
            MouseArea {
                id: sessionMouse
                anchors.fill: parent
                hoverEnabled: true
                onClicked: bar.sessionPickerRequested(sessionButton)
            }
        }
    }

    // One capsule holding the tabs; each tab is as wide as Rex's (about
    // 238pt) until they have to share the space. Tabs never get narrower than
    // their icon and a few letters; past that the strip scrolls sideways and
    // keeps the active tab in view.
    Rectangle {
        id: strip
        readonly property var windows: bar.view && bar.view.windows ? bar.view.windows : []
        readonly property real available: Math.max(0, trailing.x - leading.x - leading.width - 16)
        readonly property real minTab: 96
        readonly property real tabWidth: windows.length
            ? Math.max(minTab, Prefs.tabsFillAvailableSpace ? available / windows.length : Math.min(238, available / windows.length))
            : 0
        readonly property int activeIndex: windows.findIndex(w => bar.view && w.window_id === bar.view.active_window_id)
        anchors.left: leading.right
        anchors.leftMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        height: 32
        width: Math.min(available, tabWidth * windows.length)
        radius: Style.capsule(32)
        color: Style.t.container
        clip: true

        // Too narrow for the active tab and both chevrons: drop the chevrons
        // (the wheel still scrolls) rather than cover the tab.
        readonly property bool roomForChevrons: width >= tabWidth + 68
        function revealActive() {
            if (activeIndex < 0) return;
            // Leave room for the chevron an end shows while tabs hide past it.
            const edge = roomForChevrons ? 34 : 0;
            const left = Math.max(0, activeIndex * tabWidth - (activeIndex > 0 ? edge : 0));
            const right = Math.min(stripView.contentWidth,
                                   (activeIndex + 1) * tabWidth + (activeIndex < windows.length - 1 ? edge : 0));
            if (left < stripView.contentX) stripView.contentX = left;
            else if (right > stripView.contentX + stripView.width) stripView.contentX = right - stripView.width;
        }
        onActiveIndexChanged: Qt.callLater(revealActive)
        onWidthChanged: Qt.callLater(revealActive)

        Flickable {
            id: stripView
            anchors.fill: parent
            contentWidth: strip.tabWidth * strip.windows.length
            flickableDirection: Flickable.HorizontalFlick
            boundsBehavior: Flickable.StopAtBounds
            interactive: contentWidth > width
            onContentWidthChanged: Qt.callLater(strip.revealActive)
            Row {
                height: parent.height
                Repeater {
                    model: strip.windows
                    delegate: Item {
                        id: tab
                        required property var modelData
                        required property int index
                        readonly property var info: bar.blocks[modelData.focused_block_id] || ({})
                        readonly property bool active: modelData.window_id === bar.view.active_window_id
                        readonly property bool nextActive: index + 1 < strip.windows.length
                                                           && strip.windows[index + 1].window_id === bar.view.active_window_id
                        readonly property var status: Activity.tabStatus(modelData, bar.blocks)
                        readonly property bool dropHover: {
                            const p = mapFromItem(bar, bar.dragPoint.x, bar.dragPoint.y);
                            // Only the part of the strip that's showing counts.
                            const scrolled = stripView.contentX;
                            const v = strip.mapFromItem(bar, bar.dragPoint.x, bar.dragPoint.y);
                            return bar.dragPoint.x >= 0 && p.x >= 0 && p.y >= 0 && p.x < width && p.y < height
                                   && v.x >= 0 && v.x < strip.width
                                   && bar.acceptsDrop(bar.currentSessionId, modelData.window_id);
                        }
                        onDropHoverChanged: {
                            if (dropHover)
                                bar.dropTarget = { session_id: bar.currentSessionId, window_id: modelData.window_id,
                                                   focused_block_id: modelData.focused_block_id };
                            else if (bar.dropTarget && bar.dropTarget.window_id === modelData.window_id)
                                bar.dropTarget = null;
                        }
                        width: strip.tabWidth
                        height: strip.height

                        Rectangle {
                            anchors.fill: parent
                            radius: Style.capsule(height)
                            color: tab.dropHover ? Qt.alpha(Style.t.accent, 0.25)
                                 : tab.active ? Style.t.containerActive
                                 : tabMouse.containsMouse ? Qt.alpha(Style.t.text, 0.04) : "transparent"
                            border.width: tab.active || tab.dropHover ? 1 : 0
                            border.color: tab.dropHover ? Style.t.accent : Qt.alpha(Style.t.text, 0.1)
                        }
                        ProgramIcon {
                            id: tabIcon
                            visible: Prefs.tabIconCount > 0
                            anchors.left: parent.left
                            anchors.leftMargin: visible ? 12 : 0
                            anchors.verticalCenter: parent.verticalCenter
                            glyphs: Programs.tabGlyphs(tab.modelData, bar.blocks).slice(0, Math.max(0, Prefs.tabIconCount))
                            size: visible ? 17 : 0
                            fan: "right"
                            tiled: Prefs.tabIconColorMode === "always" || (Prefs.tabIconColorMode === "active_tab" && tab.active)
                        }
                        StatusDot {
                            visible: Prefs.showsProgramStatusInTabs && !!tab.status && tab.status.record.state !== "idle"
                                     && bar.statusTabVisible(tab.status.record.state)
                            x: tabIcon.x + tabIcon.size - 5
                            y: tabIcon.y + tabIcon.height - 6
                            z: 2
                            status: tab.status ? tab.status.record.state : ""
                            progress: tab.status && tab.status.record.progress !== undefined ? tab.status.record.progress : null
                        }
                        FadeText {
                            id: tabText
                            anchors.left: tabIcon.right
                            anchors.leftMargin: 9
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: Actions.tabTitle(tab.modelData, bar.blocks)
                            color: tab.active ? Style.t.text : Qt.alpha(Style.t.text, 0.85)
                            font.family: Style.uiFont
                            font.pixelSize: 13
                        }
                        // Dividers sit between tabs that aren't the active one.
                        Rectangle {
                            visible: tab.index < strip.windows.length - 1 && !tab.active && !tab.nextActive
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            width: 1
                            height: 16
                            color: Style.t.divider
                        }
                        MouseArea {
                            id: tabMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
                            onClicked: mouse => {
                                if (mouse.button === Qt.RightButton)
                                    Nav.openTabMenu(tabMenu, bar, mapToItem(bar, mouse.x, mouse.y),
                                                    bar.sessions, bar.currentSessionId, tab.modelData.window_id);
                                else if (mouse.button === Qt.MiddleButton)
                                    Workspace.runAction("client.tab.close", JSON.stringify({ window_id: tab.modelData.window_id }));
                                else {
                                    if (!tab.active || Nav.pending) Nav.focusWindow(bar.currentSessionId, tab.modelData.window_id);
                                }
                            }
                        }
                    }
                }
            }
        }

        // A mouse wheel scrolls the strip sideways too.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.NoButton
            enabled: stripView.interactive
            onWheel: wheel => {
                const d = wheel.angleDelta.x !== 0 ? wheel.angleDelta.x : wheel.angleDelta.y;
                stripView.contentX = Math.max(0, Math.min(stripView.contentWidth - stripView.width,
                                                          stripView.contentX - d));
            }
        }

        // When tabs overflow, a chevron at each hidden end scrolls the strip
        // over a couple of tabs, over a fade so it reads as more to come.
        component StripEdge: Rectangle {
            id: edge
            property bool leading: false
            readonly property bool shown: stripView.interactive && strip.roomForChevrons
                && (leading ? stripView.contentX > 1 : stripView.contentX < stripView.contentWidth - stripView.width - 1)
            visible: shown
            width: 34
            height: parent.height
            radius: Style.capsule(height)
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: edge.leading ? Style.t.container : Qt.alpha(Style.t.container, 0) }
                GradientStop { position: 0.45; color: Style.t.container }
                GradientStop { position: 1; color: edge.leading ? Qt.alpha(Style.t.container, 0) : Style.t.container }
            }
            IconButton {
                anchors.centerIn: parent
                anchors.horizontalCenterOffset: edge.leading ? -3 : 3
                implicitWidth: 22; implicitHeight: 22; iconSize: 14
                icon: "chevron-right"
                rotation: edge.leading ? 180 : 0
                onClicked: stripView.contentX = Math.max(0, Math.min(stripView.contentWidth - stripView.width,
                    stripView.contentX + (edge.leading ? -2 : 2) * strip.tabWidth))
            }
        }
        StripEdge { leading: true; anchors.left: parent.left }
        StripEdge { anchors.right: parent.right }
    }

    Row {
        id: trailing
        anchors.right: parent.right
        anchors.rightMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        spacing: 4
        IconButton {
            id: eye
            visible: !Desktop.quick
            icon: "eye"
            active: activityPopover.opened
            // `visible`, not `opened`: it's true while the popover animates in.
            onClicked: activityPopover.visible ? activityPopover.close() : activityPopover.openUnder(eye)
            Rectangle {
                visible: bar.attention.length > 0
                width: 7; height: 7; radius: 3.5
                x: parent.width - 9; y: 4
                color: Style.t.accent
                border.width: 1
                border.color: Style.t.chrome
            }
        }
        IconButton { icon: "command"; onClicked: bar.paletteRequested("") }
        IconButton { icon: "plus"; iconSize: 17; onClicked: Nav.run("client.tab.new") }
    }

    readonly property bool activityOpen: activityPopover.visible
    function moveActivity(delta) { activityPopover.moveSelection(delta); }
    function toggleActivity() {
        if (activityPopover.visible) activityPopover.close();
        else activityPopover.openUnder(eye);
    }
    function closeActivity() {
        if (activityPopover.visible) activityPopover.close();
    }

    ActivityPopover {
        id: activityPopover
        isUnread: bar.isUnread
        sessions: bar.sessions
        blocks: bar.blocks
    }
}
