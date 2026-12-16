import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Effects
import LittleArms
import "Actions.js" as Actions

// The session popover under the session button: filter or create, the
// sessions with a check on the current one, then New Session and Add Remote Host.
C.Popup {
    id: picker
    property var sessions: []
    property string currentSessionId: ""
    property int current: 0
    // What the selection is, by session id or action, so the highlight stays
    // on the same thing when another client adds or removes sessions.
    property string currentKey: ""
    property var shown: []
    property bool suppressFilter: false
    // Lock hover on keyboard navigation and list rebuilds so a stationary
    // pointer over a rebuilt or scrolled row never steals Enter's target,
    // while the very first real pointer move after keyboard nav unlocks it.
    property bool pointerLocked: false
    property real lastX: -1
    property real lastY: -1
    property real lockX: -1
    property real lockY: -1
    property int hoveredRow: -1
    function currentPointerPos() {
        if (contentTracker.hovered) return contentTracker.point.scenePosition;
        if (bgTracker.hovered) return bgTracker.point.scenePosition;
        if (lastX >= 0) return Qt.point(lastX, lastY);
        return null;
    }
    function lockPointer() {
        const p = currentPointerPos();
        if (p) {
            pointerLocked = true;
            lockX = p.x;
            lockY = p.y;
        }
    }
    function handleEnter(scenePos, index) {
        hoveredRow = index;
        handleHover(scenePos, index);
    }
    function handleExit(index) {
        if (hoveredRow === index) {
            hoveredRow = -1;
            if (!pointerLocked) {
                lastX = -1;
                lastY = -1;
            }
        }
    }
    function handleHover(scenePos, index) {
        lastX = scenePos.x;
        lastY = scenePos.y;
        if (pointerLocked) {
            if (Math.abs(scenePos.x - lockX) <= 0.5 && Math.abs(scenePos.y - lockY) <= 0.5)
                return;
            pointerLocked = false;
        }
        current = index;
    }
    function keyAt(i) { return i < shown.length ? shown[i].host + "/" + shown[i].session_id : i === shown.length ? "::new" : "::host"; }
    onCurrentChanged: currentKey = keyAt(current)
    // Recompute matching sessions. User edits to the filter reset selection
    // to the top match (so backspacing back to an existing session picks it,
    // not New Session); background session updates keep the selection by ID.
    function rebuildShown(resetSelection) {
        lockPointer();
        const q = field.text.toLowerCase();
        const named = Remote.remoteHosts.length > 0;
        shown = sessions.filter(s => !q || (s.label || "").toLowerCase().indexOf(q) >= 0
                                || (named && Remote.hostName(Remote.host(s.host)).toLowerCase().indexOf(q) >= 0));
        if (resetSelection) {
            current = 0;
            currentKey = keyAt(0);
            return;
        }
        const i = currentKey === "::new" ? shown.length : currentKey === "::host" ? shown.length + 1
                : shown.findIndex((s, index) => keyAt(index) === currentKey);
        // Gone: the nearest session, or Create when nothing matches.
        current = i >= 0 ? i : shown.length ? Math.min(current, shown.length - 1) : 0;
        currentKey = keyAt(current);
    }
    onSessionsChanged: rebuildShown(false)
    Component.onCompleted: rebuildShown(false)
    Connections {
        target: Remote
        function onRemoteHostsChanged() { picker.rebuildShown(false); }
    }

    padding: 6
    // Wider with remote hosts, to fit each session's host name.
    width: Remote.hasRemotes ? 300 : 220
    focus: true
    // A press on its own button doesn't close it; the button toggles it.
    closePolicy: C.Popup.CloseOnEscape | C.Popup.CloseOnPressOutsideParent

    readonly property int rowCount: shown.length + 2

    // Below its button, or above it when the toolbar sits at the bottom;
    // `margins` keeps it inside the window either way.
    // The position follows the popup's height as it filters, and the list
    // scrolls when there isn't room for every session.
    margins: 8
    property bool above: false
    property real room: 400
    y: above ? -height - 6 : (parent ? parent.height + 6 : 0)
    // Where it fits, from the button's place in the window now; measured
    // again whenever the window resizes while it's open.
    function measure() {
        const anchor = parent;
        if (!anchor) return;
        const top = anchor.mapToItem(null, 0, 0).y;
        const winH = anchor.Window.height || 800;
        above = top > winH / 2;
        room = Math.max(140, (above ? top : winH - top - anchor.height) - 22);
    }
    property Connections resizes: Connections {
        target: picker.parent && picker.parent.Window.window ? picker.parent.Window.window : null
        enabled: picker.opened
        function onHeightChanged() { Qt.callLater(picker.measure); }
        function onWidthChanged() { Qt.callLater(picker.measure); }
    }
    function openUnder(anchor) {
        // `visible` is already true while it animates open, unlike `opened`.
        if (visible && parent === anchor) { close(); return; }
        parent = anchor;
        x = 0;
        measure();
        pointerLocked = false;
        lastX = -1;
        lastY = -1;
        lockX = -1;
        lockY = -1;
        hoveredRow = -1;
        suppressFilter = true;
        field.text = "";
        suppressFilter = false;
        rebuildShown(false);
        current = Math.max(0, shown.findIndex(s => s.host === Workspace.hostKey && s.session_id === currentSessionId));
        currentKey = keyAt(current);
        open();
        field.forceActiveFocus();
        // Once it's laid out, show the selected row, even when the selection
        // didn't change and the list kept an old scroll position.
        Qt.callLater(() => { if (current < shown.length) list.reveal(current); });
    }

    function moveSelection(delta) {
        lockPointer();
        current = Math.max(0, Math.min(rowCount - 1, current + delta));
    }
    function activate(i) {
        if (i < shown.length) {
            Nav.switchSession(shown[i].session_id, shown[i].host);
        } else if (i === shown.length) {
            Nav.run("session.new", field.text ? { label: field.text } : {});
        } else if (i === shown.length + 1) {
            Remote.addHost();
        }
        close();
    }

    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Style.ms(90) } }

    background: Rectangle {
        color: Style.t.container
        radius: Style.r(12)
        border.width: 1
        border.color: Style.t.popoverBorder
        HoverHandler { id: bgTracker }
        // No layer effects under the software renderer, which can't draw them
        // (the card would vanish); it goes without its shadow instead.
        layer.enabled: GraphicsInfo.api !== GraphicsInfo.Software
        layer.effect: MultiEffect { shadowEnabled: true; shadowOpacity: 0.5; shadowBlur: 0.7; shadowVerticalOffset: 6 }
    }

    contentItem: Column {
        spacing: 4
        // Tracks the pointer across the entire popup (including the filter
        // field and divider) so rebuilds can lock against a stationary cursor.
        HoverHandler { id: contentTracker }

        Rectangle {
            width: parent.width
            height: 28
            radius: Style.r(7)
            color: Style.t.field
            Icon { id: mag; name: "search"; size: 14; color: Style.t.textSecondary
                   anchors.left: parent.left; anchors.leftMargin: 9; anchors.verticalCenter: parent.verticalCenter }
            TextInput {
                id: field
                anchors.left: mag.right
                anchors.leftMargin: 7
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 13
                clip: true
                onTextChanged: if (!picker.suppressFilter) picker.rebuildShown(true)
                Text { visible: !field.text; text: "Filter or create…"; color: Style.t.textPlaceholder; font: field.font }
                Keys.onShortcutOverride: event => {
                    if (Actions.listDirection(event, Nav.listBindings)) event.accepted = true;
                }
                Keys.onPressed: event => {
                    const move = Actions.listDirection(event, Nav.listBindings);
                    if (move) { picker.moveSelection(move); event.accepted = true; return; }
                    if (Actions.editList(event, field, Prefs.vimMotionsInSearch)) return;
                    const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.ShiftModifier | Qt.MetaModifier);
                    // Escape closes the picker (its close policy); its repeats
                    // mustn't reach the terminal behind.
                    if (event.key === Qt.Key_Escape) {
                        event.accepted = true;
                        if (event.isAutoRepeat) return;
                        Nav.holdKey(event.key, event.nativeScanCode);
                        picker.close();
                        return;
                    }
                    // Alt+Shift+N picks the Nth session shown, as its badge
                    // says. By the key's place (evdev 2..10 are the digit row),
                    // since Shift turns the digit into a symbol on most layouts.
                    const digit = event.nativeScanCode - 8 - 1;
                    if (mods === (Qt.AltModifier | Qt.ShiftModifier) && digit >= 1 && digit <= 9) {
                        // A fresh press only; its repeats go nowhere.
                        if (!event.isAutoRepeat && digit <= picker.shown.length) {
                            Nav.holdKey(event.key, event.nativeScanCode);
                            picker.activate(digit - 1);
                        }
                        event.accepted = true;
                        return;
                    }
                    // Ctrl+Shift+N, as the New Session row says (the window's
                    // own shortcut is off while the picker has the keyboard).
                    if (event.key === Qt.Key_N && mods === (Qt.ControlModifier | Qt.ShiftModifier)) {
                        // A fresh press only, held to its release: a New
                        // Session chord already held mustn't make another.
                        event.accepted = true;
                        if (event.isAutoRepeat) return;
                        Nav.holdKey(event.key, event.nativeScanCode);
                        picker.activate(picker.shown.length);
                        return;
                    }
                    if ((mods === Qt.NoModifier && event.key === Qt.Key_Down)
                        || (Prefs.vimMotionsInSearch && mods === Qt.ControlModifier && event.key === Qt.Key_J)) {
                        picker.lockPointer();
                        picker.current = Math.min(picker.rowCount - 1, picker.current + 1);
                        event.accepted = true;
                    } else if ((mods === Qt.NoModifier && event.key === Qt.Key_Up)
                               || (Prefs.vimMotionsInSearch && mods === Qt.ControlModifier && event.key === Qt.Key_K)) {
                        picker.lockPointer();
                        picker.current = Math.max(0, picker.current - 1);
                        event.accepted = true;
                    } else if (mods === Qt.NoModifier && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
                        if (event.isAutoRepeat) { event.accepted = true; return; }
                        Nav.holdKey(event.key, event.nativeScanCode);
                        picker.activate(picker.current);
                        event.accepted = true;
                    }
                }
            }
        }

        Flickable {
            id: list
            width: parent.width
            // Everything but this list: field, divider, two actions, gaps.
            readonly property real fixed: 28 + 1 + 2 * 26 + 4 * 4 + picker.topPadding + picker.bottomPadding
            height: Math.min(contentHeight, Math.max(26, picker.room - fixed))
            contentHeight: rows.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            interactive: contentHeight > height
            // A shorter list (the window shrank) must still show the row
            // Enter would pick.
            onHeightChanged: if (picker.current < picker.shown.length) Qt.callLater(() => list.reveal(picker.current))
            function reveal(i) {
                const top = i * 26, bottom = top + 26;
                if (top < contentY) contentY = top;
                else if (bottom > contentY + height) contentY = bottom - height;
            }
            Connections {
                target: picker
                function onCurrentChanged() { if (picker.current < picker.shown.length) list.reveal(picker.current); }
            }
        Column {
            id: rows
            width: parent.width
        Repeater {
            model: picker.shown
            delegate: Rectangle {
                id: srow
                required property var modelData
                required property int index
                width: rows.width
                height: 26
                radius: Style.r(6)
                color: picker.current === index ? Style.t.accent : "transparent"
                readonly property color fg: picker.current === index ? Style.t.onAccent : Style.t.text
                Icon { visible: srow.modelData.host === Workspace.hostKey && srow.modelData.session_id === picker.currentSessionId; name: "check"; size: 14; stroke: 2.4
                       color: srow.fg; anchors.left: parent.left; anchors.leftMargin: 8; anchors.verticalCenter: parent.verticalCenter }
                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 30
                    anchors.right: hostName.visible ? hostName.left : num.visible ? num.left : parent.right
                    anchors.rightMargin: hostName.visible ? 6 : num.visible ? 6 : 9
                    anchors.verticalCenter: parent.verticalCenter
                    text: srow.modelData.label || "untitled"
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: srow.fg
                    font.family: Style.uiFont
                    font.pixelSize: 13
                    renderType: Text.NativeRendering
                }
                // With remote hosts, say where each session lives, in its
                // own space so a long label can't push it out (or it the label).
                Text {
                    id: hostName
                    visible: Remote.hasRemotes
                    anchors.right: num.visible ? num.left : parent.right
                    anchors.rightMargin: num.visible ? 8 : 9
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, srow.width * 0.38)
                    text: Remote.hasRemotes ? Remote.hostName(Remote.host(srow.modelData.host)) : ""
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: picker.current === srow.index ? Qt.alpha(Style.t.onAccent, 0.7) : Style.t.textTertiary
                    font.family: Style.uiFont
                    font.pixelSize: 12
                    renderType: Text.NativeRendering
                }
                Text {
                    id: num
                    visible: srow.index < 9
                    anchors.right: parent.right
                    anchors.rightMargin: 9
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Alt+Shift+" + (srow.index + 1)
                    color: picker.current === srow.index ? Qt.alpha(Style.t.onAccent, 0.8) : Style.t.textTertiary
                    font.family: Style.uiFont
                    font.pixelSize: 11
                }
                MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    onEntered: picker.handleEnter(mapToItem(null, mouseX, mouseY), srow.index)
                    onPositionChanged: mouse => picker.handleHover(mapToItem(null, mouse.x, mouse.y), srow.index)
                    onExited: picker.handleExit(srow.index)
                    onClicked: picker.activate(srow.index)
                }
            }
        }
        }
        }

        Rectangle { width: parent.width; height: 1; color: Style.t.divider; opacity: 0.6 }

        Repeater {
            model: [
                { title: picker.shown.length === 0 && field.text ? "Create “" + field.text + "”" : "New Session",
                  icon: "gallery-vertical-end", keys: "Ctrl+Shift+N", enabled: true },
                { title: "Add Remote Host…", icon: "globe", keys: "", enabled: true },
            ]
            delegate: Rectangle {
                id: arow
                required property var modelData
                required property int index
                readonly property int at: picker.shown.length + index
                width: parent.width
                height: 26
                radius: Style.r(6)
                opacity: modelData.enabled ? 1 : 0.4
                color: picker.current === at && modelData.enabled ? Style.t.accent : "transparent"
                readonly property color fg: picker.current === at && modelData.enabled ? Style.t.onAccent : Style.t.text
                Icon { name: arow.modelData.icon; size: 14; color: arow.fg
                       anchors.left: parent.left; anchors.leftMargin: 8; anchors.verticalCenter: parent.verticalCenter }
                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 30
                    // Stops short of the shortcut, so a long "Create …" elides.
                    anchors.right: hint.left
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: arow.modelData.title
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: arow.fg
                    font.family: Style.uiFont
                    font.pixelSize: 13
                    renderType: Text.NativeRendering
                }
                Text {
                    id: hint
                    anchors.right: parent.right
                    anchors.rightMargin: 9
                    anchors.verticalCenter: parent.verticalCenter
                    // Highlighted, Enter is what runs it.
                    text: picker.current === arow.at ? "Enter" : arow.modelData.keys
                    color: picker.current === arow.at ? Qt.alpha(Style.t.onAccent, 0.8) : Style.t.textTertiary
                    font.family: Style.uiFont
                    font.pixelSize: 11
                }
                MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    enabled: arow.modelData.enabled
                    onEntered: picker.handleEnter(mapToItem(null, mouseX, mouseY), arow.at)
                    onPositionChanged: mouse => picker.handleHover(mapToItem(null, mouse.x, mouse.y), arow.at)
                    onExited: picker.handleExit(arow.at)
                    onClicked: picker.activate(arow.at)
                }
            }
        }
    }
}
