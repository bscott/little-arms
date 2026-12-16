import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Window
import LittleArms
import "Actions.js" as Actions

// One pane, drawn like Rex's. The focused pane is a card a shade lighter than
// the window with a hairline edge; other panes fade into the window (surface,
// content, both or neither, per the Inactive Panes settings). The header
// holds the program glyph, title and pane buttons, and dragging it moves the
// pane: around the layout for tiled panes, freely for floating ones.
Item {
    id: card
    property string paneBlockId
    property var info: ({})
    property bool focused: false
    property bool floatingPane: false
    // Zoomed to fill the area. With its header hidden it gets a small
    // floating control to unzoom or close, as in Rex.
    property bool zoomed: false
    // A zoomed floating pane fills the area: no moving or resizing it until
    // it's unzoomed.
    readonly property bool filling: zoomed && floatingPane
    // Its menu is up and has the keyboard (Escape closes it, not the shell).
    readonly property bool menuOpen: paneMenu.visible || fileDrop.menuOpen
    // The terminal's grid, for checks that can't wait on Rex's copy.
    readonly property int cols: term.columns
    readonly property int rows: term.rows
    readonly property real cellW: term.cellWidth
    readonly property real cellH: term.cellHeight
    // The card's edges that are its floating layer's outer edges (1 left,
    // 2 top, 4 right, 8 bottom). Only those resize the layer; an inner edge
    // is a divider between the layer's panes.
    property int outerEdges: 15
    property bool leaderActive: false
    // Focus follows the mouse only while nothing else owns the keyboard.
    property bool hoverFocus: true
    // A floating pane can dock only when its tab has a layout to dock into.
    property bool canDock: true
    property bool canFloat: true
    property real fontSize: 13
    readonly property string blockId: paneBlockId
    signal leaderKey(string text, int key, int modifiers)

    // Header drags and floating resizes, in the parent's coordinates.
    signal headerPressed(point p)
    signal headerDragged(point p)
    signal headerReleased(point p)
    // The drag ended without a drop: an overlay opened and took the pointer.
    signal headerCanceled()
    signal resizeDragged(int edges, real dx, real dy)
    signal resizeReleased()
    signal resizeCanceled()

    // With Fade Panes for Inactive Windows on, every pane fades while another
    // window has focus.
    readonly property bool lit: focused && (Window.active || !Prefs.usesInactivePaneStylesInInactiveWindows)
    readonly property real surfaceOpacity: lit ? 1 : Math.max(0, Math.min(1, Prefs.inactivePaneSurfaceOpacity))
    readonly property string headerMode: Desktop.quick ? Prefs.quickToolbar : Prefs.paneHeaderVisibility || "always"
    readonly property bool headerShown: headerMode === "always" || floatingPane
                                        || (headerMode === "hover" && (hover.hovered || term.copyMode))
    // Whether the header has its own strip above the terminal. A hover
    // header keeps the strip and only fades in, so hovering neither resizes
    // the terminal (and its PTY) nor covers its top rows.
    readonly property bool headerReserved: headerMode === "always" || headerMode === "hover" || floatingPane
    // The handle (glyph and a short title, about 90 px) plus the buttons
    // don't fit: the header goes compact.
    readonly property bool compactHeader: width < 8 + 90 + 8 + buttons.implicitWidth + 8
    // Blend once against the window. Actual translucency would make a
    // floating terminal unreadable when it overlaps another pane.
    readonly property color surface: Qt.tint(Style.t.chrome, Qt.alpha(Style.t.card, surfaceOpacity))

    function takeFocus() { term.forceActiveFocus(); }
    function enterCopyMode() {
        if (!term.enabled) return;
        term.forceActiveFocus();
        if (term.activeFocus) term.enterCopyMode();
    }
    function scroll(name, count) {
        switch (name) {
        case "client.scroll.top": term.scrollToTop(); break;
        case "client.scroll.bottom":
        case "client.scroll.to_bottom": term.scrollToBottom(); break;
        case "client.scroll.lines": term.scrollLines(count); break;
        case "client.scroll.pages": term.scrollPages(count); break;
        case "client.scroll.page_up": term.scrollPages(-1); break;
        case "client.scroll.page_down": term.scrollPages(1); break;
        }
    }
    function flashCopy() {
        if (Prefs.terminalCopyAnimation && !Style.reduceMotion)
            copyFlashAnim.restart();
    }
    // Every paste (shortcut, menu, middle click) comes here, so each returns
    // to the live view and steadies the cursor, as typing does.
    // Asked before a paste that could run commands: line breaks into a
    // program that hasn't asked for bracketed paste (each line would run),
    // or text that ends a bracketed paste early. As Ghostty does.
    property var confirmPaste: (text, go, target, reason) => {}
    property var refusePaste: message => {}
    property var pasteClipboard: target => {}
    required property var pasteSizeError
    required property var pasteTarget
    function swallowHeldKey(key) { term.swallowHeldKey(key); }
    function displaysConnection(connection) { return term.displaysConnection(connection); }
    function paste(text, typed, target) {
        if (!text) return;
        Nav.engaged = true;
        const error = pasteSizeError(text);
        if (error) { refusePaste(error); return; }
        const bracketed = term.bracketedPaste();
        const risky = bracketed ? text.indexOf("\x1b[201~") >= 0 : /[\r\n]/.test(text);
        const send = () => {
            term.userInput();
            if (typed && !risky) Workspace.pasteTyped(card.blockId, text);
            else Workspace.paste(card.blockId, text);
        };
        // A confirmation approves this pane, not whichever one Rex focuses next.
        if (risky) confirmPaste(text, send, target || pasteTarget(false), bracketed ? "marker" : "lines");
        else send();
    }
    // Asked before a split from this pane's own buttons and menu; the pane
    // area answers whether the split leaves both halves usable.
    property var splitAllowed: name => true
    // Asks Rex to focus this pane; the pane area keeps the requests in order
    // and knows which one is still on its way.
    property var requestFocus: (id, explicit) => Workspace.focusBlock(id)
    property var focusArrived: id => {}
    // Held during a tab switch: the terminal takes no keys, clicks or focus.
    property bool inputHeld: false
    function act(name) {
        if (name.startsWith("pane.split") && !splitAllowed(name)) {
            console.warn("little-arms: the pane is too small to split");
            return;
        }
        // Through the window's `run`, the way the shortcuts go.
        Nav.run(name, { block_id: card.blockId });
    }

    HoverHandler {
        id: hover
        onHoveredChanged: if (hovered && Prefs.focusFollowsMouse && card.hoverFocus) card.requestFocus(card.blockId)
    }

    PinchHandler {
        target: null
        enabled: Prefs.useTrackpadGestures && !card.inputHeld
        property bool acted: false
        onActiveChanged: acted = false
        onScaleChanged: {
            if (!active || acted || (card.zoomed ? activeScale > 0.8 : activeScale < 1.25)) return;
            acted = true;
            card.act("pane.zoom");
        }
    }

    readonly property bool multiFloating: floatingPane && outerEdges !== 15
    readonly property real tlRadius: !floatingPane || ((outerEdges & 3) === 3) ? Style.radius : 0
    readonly property real trRadius: !floatingPane || ((outerEdges & 6) === 6) ? Style.radius : 0
    readonly property real blRadius: !floatingPane || ((outerEdges & 9) === 9) ? Style.radius : 0
    readonly property real brRadius: !floatingPane || ((outerEdges & 12) === 12) ? Style.radius : 0

    Rectangle {
        id: body
        anchors.fill: parent
        topLeftRadius: card.tlRadius
        topRightRadius: card.trRadius
        bottomLeftRadius: card.blRadius
        bottomRightRadius: card.brRadius
        color: card.surface
        border.width: Prefs.highlightFocusedPane && card.focused ? 2 : 1
        border.color: Prefs.highlightFocusedPane && card.focused ? Style.activeBorderColor
                    : card.floatingPane && !card.multiFloating ? Style.t.popoverBorder
                    : Qt.tint(Style.t.chrome, Qt.alpha(Style.t.cardBorder, card.surfaceOpacity))
        Behavior on color { ColorAnimation { duration: Style.ms(140) } }
        Behavior on border.color { enabled: Prefs.activePaneBorderAnimation !== "instant"; ColorAnimation { duration: Style.ms(140) } }
    }

    FileDrop {
        id: fileDrop
        pane: card
        anchors.fill: parent
        z: 4
    }

    Item {
        id: header
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: card.headerShown || card.headerReserved ? (Style.compactPanes ? 28 : 36) : 0
        opacity: card.headerShown ? 1 : 0
        clip: true
        z: 2
        Behavior on opacity { NumberAnimation { duration: Style.ms(120) } }

        // Over the terminal (hover mode), the header needs its own ground.
        Rectangle {
            visible: !card.headerReserved
            anchors.fill: parent
            anchors.margins: 1
            radius: Style.radius
            color: body.color
        }

        // Press to focus, drag to move, double-click to zoom.
        MouseArea {
            id: drag
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            preventStealing: true
            cursorShape: pressed && !card.filling ? Qt.ClosedHandCursor : Qt.ArrowCursor
            onPressed: mouse => {
                // A click on the header picks this pane, keyboard and all
                // (from the sidebar filter, say), as a click in it does.
                Nav.engaged = true;
                card.requestFocus(card.blockId, true);
                card.takeFocus();
                if (!card.filling) card.headerPressed(mapToItem(card.parent, mouse.x, mouse.y));
            }
            onPositionChanged: mouse => card.headerDragged(mapToItem(card.parent, mouse.x, mouse.y))
            onReleased: mouse => card.headerReleased(mapToItem(card.parent, mouse.x, mouse.y))
            onCanceled: card.headerCanceled()
            onDoubleClicked: if (card.filling || !card.floatingPane || card.canDock)
                card.act(card.floatingPane && !card.filling ? "pane.float" : "pane.zoom")
        }

        // The glyph and title are the pane's handle. Hovering them shows a
        // capsule with a move glyph, as Rex does, to say they can be dragged.
        Item {
            x: handle.x
            width: handle.width
            height: parent.height
            HoverHandler { id: handleHover }
        }
        Rectangle {
            id: handle
            // Not while it fills the area: it can't be moved then.
            readonly property bool shown: (handleHover.hovered || drag.pressed) && !card.filling
            x: 6
            anchors.verticalCenter: parent.verticalCenter
            width: titleText.x + titleText.width + 9 - x
            height: 26
            radius: Style.capsule(26)
            color: Qt.alpha(Style.t.text, drag.pressed ? 0.12 : 0.07)
            opacity: shown ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Style.ms(100) } }
        }
        ProgramIcon {
            id: headerIcon
            anchors.left: parent.left
            anchors.leftMargin: fileDrop.uploading ? 36 : 12
            anchors.verticalCenter: parent.verticalCenter
            program: card.info.program || ""
            title: card.info.title || ""
            tiled: false
            size: 15
            glyphColor: titleText.color
            opacity: handle.shown ? 0 : 1
        }
        Icon {
            anchors.centerIn: headerIcon
            name: "move"
            size: 15
            stroke: 2
            color: Style.t.text
            opacity: handle.shown ? 1 : 0
        }
        Text {
            id: titleText
            anchors.left: headerIcon.right
            anchors.leftMargin: 7
            width: Math.max(0, Math.min(implicitWidth, (card.compactHeader ? more.x : buttons.x) - 8 - x))
            anchors.verticalCenter: parent.verticalCenter
            text: term.copyMode ? "Copy mode   ·   Shift or v to select   ·   Enter to copy   ·   Esc to exit"
                                : Actions.displayTitle(card.info) || "shell"
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: term.copyMode ? Style.t.accentText
                 : card.focused || (card.floatingPane && !card.multiFloating) ? Style.t.text : Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 13
            font.weight: Font.Medium
            renderType: Text.NativeRendering
            Behavior on color { ColorAnimation { duration: Style.ms(140) } }
        }
        // Too narrow for the buttons beside the handle: one button opens the
        // pane's menu, which has them all, so none sits over the handle.
        IconButton {
            id: more
            // Narrower still than the glyph and this button side by side:
            // no button, so it can't cover the glyph (right-click still
            // opens the menu).
            visible: card.compactHeader && card.width >= 8 + 26 + 8 + 24 + 8
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "chevron-down"; restOpacity: 0.45
            onClicked: {
                const p = more.mapToItem(term, 0, more.height);
                term.contextMenuRequested(p.x, Math.max(0, p.y));
            }
        }
        Row {
            id: buttons
            visible: !card.compactHeader
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 0
            opacity: hover.hovered ? 1 : card.focused ? 0.75 : 0.4
            Behavior on opacity { NumberAnimation { duration: Style.ms(120) } }
            IconButton { id: splitRightBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "columns-2"; restOpacity: 0.45
                onClicked: card.act("pane.split.right") }
            IconButton { id: splitDownBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "rows-2"; restOpacity: 0.45
                onClicked: card.act("pane.split.down") }
            IconButton { id: floatBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "copy"
                tint: card.floatingPane ? Style.t.accentText : Style.t.text
                restOpacity: card.floatingPane ? 0.85 : 0.45
                visible: card.floatingPane ? card.canDock : card.canFloat
                onClicked: card.act("pane.float") }
            IconButton { id: zoomBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; restOpacity: 0.45
                icon: card.zoomed ? "minimize-2" : "maximize-2"
                onClicked: card.act("pane.zoom") }
            IconButton { id: minBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "minus"; restOpacity: 0.45
                visible: card.floatingPane && !card.filling
                onClicked: card.act("pane.minimize_floating") }
            IconButton { id: closeBtn; implicitWidth: 24; implicitHeight: 24; iconSize: 14; icon: "x"; restOpacity: 0.45
                onClicked: card.act("pane.close") }
        }
    }

    readonly property var shortcutOverrides: {
        try { return JSON.parse(Prefs.customShortcuts || "{}"); }
        catch (e) { return {}; }
    }
    readonly property var claimedChords: {
        const m = {};
        for (const k in shortcutOverrides) {
            if (k.startsWith("client.list.") || (Desktop.quick && !Actions.quickAction(k))) continue;
            const ck = Actions.chordKey(shortcutOverrides[k]);
            if (ck) m[ck] = k;
        }
        return m;
    }
    function shortcutFor(actionName) {
        if (actionName && Object.prototype.hasOwnProperty.call(shortcutOverrides, actionName))
            return shortcutOverrides[actionName];
        const a = Actions.list.find(x => x.name === actionName);
        const def = a && a.keys ? a.keys : "";
        if (def && claimedChords[Actions.chordKey(def)]) return "";
        return def;
    }

    // Hover tooltip pill below pane header buttons (matching Rex for Mac).
    readonly property var hoveredButton:
        splitRightBtn.hovered ? { btn: splitRightBtn, label: "Split Right", key: card.shortcutFor("pane.split.right") } :
        splitDownBtn.hovered  ? { btn: splitDownBtn,  label: "Split Down",  key: card.shortcutFor("pane.split.down") } :
        floatBtn.hovered      ? { btn: floatBtn,      label: card.floatingPane ? "Dock Pane" : "Float Pane", key: card.shortcutFor("pane.float") } :
        zoomBtn.hovered       ? { btn: zoomBtn,       label: card.zoomed ? "Unzoom Pane" : "Zoom Pane", key: card.shortcutFor("pane.zoom") } :
        minBtn.hovered        ? { btn: minBtn,        label: "Minimize",    key: card.shortcutFor("pane.minimize_floating") } :
        closeBtn.hovered      ? { btn: closeBtn,      label: "Close Pane",  key: card.shortcutFor("pane.close") } : null
    property var shownTip: null
    onHoveredButtonChanged: {
        if (hoveredButton) {
            if (shownTip) shownTip = hoveredButton;
            else tipDelay.restart();
        } else {
            tipDelay.stop();
            shownTip = null;
        }
    }
    Timer { id: tipDelay; interval: 320; onTriggered: card.shownTip = card.hoveredButton }
    Rectangle {
        visible: !!card.shownTip && card.headerShown && !card.compactHeader
        z: 6
        y: header.height + 2
        x: {
            if (!card.shownTip) return 0;
            const p = card.shownTip.btn.mapToItem(card, card.shownTip.btn.width / 2, 0);
            return Math.max(8, Math.min(card.width - width - 8, p.x - width / 2));
        }
        width: tipRow.implicitWidth + 16
        height: 26
        radius: Style.r(7)
        color: Style.t.container
        border.width: 1
        border.color: Style.t.popoverBorder
        Row {
            id: tipRow
            anchors.centerIn: parent
            spacing: 8
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: card.shownTip ? card.shownTip.label : ""
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 12
                renderType: Text.NativeRendering
            }
            Rectangle {
                visible: !!card.shownTip && !!card.shownTip.key
                anchors.verticalCenter: parent.verticalCenter
                width: tipKey.implicitWidth + 10
                height: 18
                radius: Style.r(4)
                color: Style.t.field
                Text {
                    id: tipKey
                    anchors.centerIn: parent
                    text: card.shownTip ? card.shownTip.key : ""
                    color: Style.t.textSecondary
                    font.family: Style.uiFont
                    font.pixelSize: 10
                    renderType: Text.NativeRendering
                }
            }
        }
    }

    TerminalItem {
        id: term
        enabled: !card.inputHeld
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: card.headerReserved ? header.bottom : parent.top
        anchors.bottom: parent.bottom
        anchors.leftMargin: Math.max(0, Prefs.terminalPaddingX)
        anchors.rightMargin: Math.max(0, Prefs.terminalPaddingX - 2)
        anchors.topMargin: card.headerReserved ? Math.min(4, Math.max(0, Prefs.terminalPaddingY)) : Math.max(0, Prefs.terminalPaddingY)
        anchors.bottomMargin: Math.max(0, Prefs.terminalPaddingY)
        blockId: card.blockId
        fontFamily: Style.monoFont
        fontSize: card.fontSize
        fontStyle: Prefs.terminalFontStyle
        boldFace: Prefs.terminalBoldFace
        italicFace: Prefs.terminalItalicFace
        boldItalicFace: Prefs.terminalBoldItalicFace
        fontWeight: Prefs.terminalFontWeight
        lineHeightPercent: Prefs.terminalLineHeightPercent
        characterSpacing: Prefs.terminalCharacterSpacing
        allowsLigatures: Prefs.terminalAllowsLigatures
        boldItalic: Prefs.terminalBoldItalic
        fontSmoothing: Prefs.terminalFontSmoothing
        improveTextContrast: Prefs.terminalImproveTextContrast
        forceThemePalette: Prefs.terminalForceThemePalette
        boldBright: Prefs.terminalBoldBright === "always" || Prefs.terminalBoldBright === Style.t.mode + "_themes"
        cursorStyle: Prefs.terminalCursorStyle
        cursorThickness: Prefs.terminalCursorThickness
        cursorRounded: Prefs.terminalCursorRounded
        cursorSmooth: Prefs.terminalCursorSmooth && !Style.reduceMotion
        cursorBlinkSpeed: Prefs.terminalCursorBlinkSpeed
        cursorBlinkIntervalMs: Prefs.terminalCursorBlinkIntervalMs
        cursorStyleForced: Prefs.terminalCursorStyleForced
        copyOnSelect: Prefs.terminalCopyOnSelect
        selectionForegroundMode: Prefs.terminalSelectionForeground
        selectionForeground: Style.t.selectionForeground || Style.t.text
        selectionRoundedCorners: Prefs.terminalSelectionRoundedCorners
        terminalAnchor: Prefs.terminalAnchor
        // Follow body.color (not card.surface) so the terminal interior and
        // card frame animate in lockstep when focus changes between panes.
        background: body.color
        themeBackground: Style.t.terminalBackground || Style.t.background
        ansiPalette: Style.t.palette || []
        // Another client may own a wider grid; draw only inside the pane.
        clip: true
        foreground: Style.t.terminalForeground || Style.t.text
        cursorColor: Style.t.brightForeground
        selectionColor: Prefs.terminalSelectionBackground === "accent"
            ? Style.t.accent
            : (Style.t.selection || Qt.alpha(Style.t.text, 0.25))
        active: card.focused
        interceptKeys: card.leaderActive
        Keys.onShortcutOverride: event => { if (term.copyMode) event.accepted = true; }
        opacity: card.lit ? 1 : Math.max(0.1, Math.min(1, Prefs.inactivePaneContentOpacity))
        Behavior on opacity { NumberAnimation { duration: Style.ms(140) } }

        onKeyInput: json => { Nav.engaged = true; Workspace.sendKey(card.blockId, json); }
        onTextInput: text => { Nav.engaged = true; Workspace.writeText(card.blockId, text); }
        onPaneText: text => Workspace.writeToBlock(card.blockId, text)
        onWheelInput: json => Workspace.blockEvent(card.blockId, "wheel", json)
        onSideSwipe: (right, alt) => {
            if (!Prefs.useTrackpadGestures || Prefs.sidebarSwipe !== (alt ? "option_swipe" : "swipe")) return;
            if (Prefs.toolbarLayout === "left" || Prefs.toolbarLayout === "right")
                Prefs.sidebarVisible = right === (Prefs.toolbarLayout === "left");
        }
        onScrolled: { Nav.engaged = true; scrollHint.restart(); }
        // A press is a click on this pane even when it already has the
        // keyboard: a request for another pane may still be on its way.
        onPressed: { Nav.engaged = true; card.requestFocus(card.blockId, true); Workspace.claimBlock(card.blockId); }
        onMouseInput: json => Workspace.blockEvent(card.blockId, "mouse", json)
        onFocusInput: json => Workspace.blockEvent(card.blockId, "focus", json)
        onPasteRequested: text => card.paste(text)
        onLinkActivated: url => {
            if (/^file:\/\//i.test(url)) Nav.openFile(url);
            else Workspace.openLink(card.blockId, url);
        }
        onCopied: card.flashCopy()
        onInterceptedKey: (text, key, modifiers) => card.leaderKey(text, key, modifiers)
        // Gaining the keyboard isn't asking for this pane: a popup closing
        // hands it back to whatever had it, which may not be Rex's focus by
        // now. Clicks, presses, hover and moves ask for themselves; the
        // area puts a stray keyboard back on Rex's pane.
        onActiveFocusChanged: if (activeFocus) card.focusArrived(card.blockId)
        onGridChanged: resizeTimer.restart()
        onContextMenuRequested: (x, y) => {
            const target = card.pasteTarget(true);
            paneMenu.items = [
                { title: "Copy", icon: "copy", shortcut: card.shortcutFor("pane.copy"), enabled: term.hasSelection(),
                  run: () => term.copySelection() },
                { title: "Paste", icon: "clipboard-paste", shortcut: card.shortcutFor("pane.paste"),
                  run: () => card.pasteClipboard(target) },
                { separator: true },
                { title: "Split Right", icon: "columns-2", shortcut: card.shortcutFor("pane.split.right"), run: () => card.act("pane.split.right") },
                { title: "Split Left", icon: "columns-2", shortcut: card.shortcutFor("pane.split.left"), run: () => card.act("pane.split.left") },
                { title: "Split Down", icon: "rows-2", shortcut: card.shortcutFor("pane.split.down"), run: () => card.act("pane.split.down") },
                { title: "Split Up", icon: "rows-2", shortcut: card.shortcutFor("pane.split.up"), run: () => card.act("pane.split.up") },
                card.floatingPane
                    ? { title: "Dock Pane", icon: "copy", shortcut: card.shortcutFor("pane.float"), enabled: card.canDock, run: () => card.act("pane.float") }
                    : { title: "Float Pane", icon: "copy", shortcut: card.shortcutFor("pane.float"), enabled: card.canFloat, run: () => card.act("pane.float") },
                ...(card.floatingPane && !card.filling
                    ? [{ title: "Minimize", icon: "minus", shortcut: card.shortcutFor("pane.minimize_floating"), run: () => card.act("pane.minimize_floating") }] : []),
                { title: card.zoomed ? "Unzoom Pane" : "Zoom Pane", icon: card.zoomed ? "minimize-2" : "maximize-2", shortcut: card.shortcutFor("pane.zoom"),
                  run: () => card.act("pane.zoom") },
                { separator: true },
                { title: "Close Pane", icon: "x", shortcut: card.shortcutFor("pane.close"), run: () => card.act("pane.close") },
                { title: "Reset Terminal", icon: "rotate-ccw", shortcut: card.shortcutFor("pane.reset"), run: () => card.act("pane.reset") },
            ];
            paneMenu.openAt(term, x, y);
        }
        Component.onCompleted: resizeTimer.restart()
        // A pane removed with a button held (its tab switched away, say)
        // never sees the release; send it now, while the block takes input.
        // The same for focus.
        Component.onDestruction: { releaseForwardedButtons(); reportFocusOut(); }
        // Quitting tears the panes down after the connections close, so
        // release now, while there's still a connection to send it on.
        Connections {
            target: Qt.application
            function onAboutToQuit() { term.releaseForwardedButtons(); term.reportFocusOut(); }
        }

        Timer {
            id: resizeTimer
            interval: Prefs.smoothTerminalResizing ? 16 : 60
            onTriggered: {
                Workspace.resizeBlock(card.blockId, term.columns, term.rows,
                                      term.deviceCellWidth(), term.deviceCellHeight());
            }
        }
    }

    // Output changes the thumb's size and location, but never flashes it.
    Timer { id: scrollHint; interval: 400 }
    C.ScrollBar {
        anchors.right: parent.right
        anchors.top: term.top
        anchors.bottom: term.bottom
        orientation: Qt.Vertical
        width: 9
        visible: term.scrollSize < 1
        interactive: !term.copyMode
        policy: Desktop.persistentScrollbars ? C.ScrollBar.AlwaysOn : C.ScrollBar.AsNeeded
        palette.mid: Style.t.textSecondary
        palette.dark: Style.t.text
        size: term.scrollSize
        position: term.scrollPosition
        active: hovered || pressed || scrollHint.running || term.copyMode || term.scrollPosition + term.scrollSize < 0.999999
        onPositionChanged: if (pressed && position !== term.scrollPosition) term.scrollToPosition(position)
    }

    Rectangle {
        visible: term.copyMode && !card.headerReserved
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 6
        color: Style.t.container
        border.color: Style.t.popoverBorder
        radius: Style.r(6)
        width: copyLabel.implicitWidth + 16
        height: 24
        Text {
            id: copyLabel
            anchors.centerIn: parent
            color: Style.t.accentText
            font.family: Style.uiFont
            font.pixelSize: 12
            text: "Copy mode · Esc"
        }
    }

    // Floating panes resize from any edge or corner. Edge bits: 1 left,
    // 2 top, 4 right, 8 bottom.
    component Grip: MouseArea {
        property int edges
        enabled: (edges & card.outerEdges) === edges
        visible: enabled
        property point last
        hoverEnabled: true
        preventStealing: true
        cursorShape: (edges === 1 || edges === 4) ? Qt.SizeHorCursor
                   : (edges === 2 || edges === 8) ? Qt.SizeVerCursor
                   : (edges === 3 || edges === 12) ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
        onPressed: mouse => last = mapToItem(card.parent, mouse.x, mouse.y)
        onPositionChanged: mouse => {
            if (!pressed) return;
            const p = mapToItem(card.parent, mouse.x, mouse.y);
            card.resizeDragged(edges, p.x - last.x, p.y - last.y);
            last = p;
        }
        onReleased: card.resizeReleased()
        onCanceled: card.resizeCanceled()
    }
    Item {
        anchors.fill: parent
        visible: card.floatingPane && !card.filling
        enabled: visible
        Grip { edges: 1; x: -4; y: 12; width: 8; height: parent.height - 24 }
        Grip { edges: 4; x: parent.width - 4; y: 12; width: 8; height: parent.height - 24 }
        Grip { edges: 2; x: 12; y: -4; width: parent.width - 24; height: 8 }
        Grip { edges: 8; x: 12; y: parent.height - 4; width: parent.width - 24; height: 8 }
        Grip { edges: 3; x: -5; y: -5; width: 17; height: 17 }
        Grip { edges: 6; x: parent.width - 12; y: -5; width: 17; height: 17 }
        Grip { edges: 9; x: -5; y: parent.height - 12; width: 17; height: 17 }
        Grip { edges: 12; x: parent.width - 12; y: parent.height - 12; width: 17; height: 17 }
    }

    Rectangle {
        id: zoomControl
        visible: card.zoomed && !card.headerShown
        z: 3
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 8
        width: zoomRow.implicitWidth + 8
        height: 28
        radius: Style.capsule(28)
        color: Style.t.container
        border.width: 1
        border.color: Style.t.popoverBorder
        Row {
            id: zoomRow
            anchors.centerIn: parent
            spacing: 2
            IconButton { implicitWidth: 24; implicitHeight: 24; icon: "minimize-2"; iconSize: 13
                         onClicked: card.act("pane.zoom") }
            IconButton { implicitWidth: 24; implicitHeight: 24; icon: "x"; iconSize: 13
                         onClicked: card.act("pane.close") }
        }
    }

    Rectangle {
        id: copyFlash
        anchors.fill: body
        topLeftRadius: card.tlRadius
        topRightRadius: card.trRadius
        bottomLeftRadius: card.blRadius
        bottomRightRadius: card.brRadius
        color: Style.t.accent
        opacity: 0
        visible: opacity > 0.001
        z: 4
        SequentialAnimation on opacity {
            id: copyFlashAnim
            running: false
            NumberAnimation { from: 0; to: 0.16; duration: 70; easing.type: Easing.OutQuad }
            NumberAnimation { from: 0.16; to: 0; duration: 210; easing.type: Easing.InQuad }
        }
    }

    ContextMenu { id: paneMenu }
}
