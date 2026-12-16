import QtQuick
import LittleArms
import "Activity.js" as Activity
import "Actions.js" as Actions

// Rex's Activity view: every tab whose program reported a status, grouped by
// priority (waiting, failed, done, working) or by session. Clicking a row
// opens that tab and focuses the pane that reported.
Column {
    id: list
    property var sessions: []
    property var blocks: ({})
    property string grouping: Prefs.activityGrouping || "priority"
    property bool includeIdle: !!Prefs.showsIdleProgramsInActivity
    property real rowWidth: width
    signal picked()

    // (blockId, statusId, record) => unread, from Main; picks which pane a
    // tab's row leads to.
    property var isUnread: null
    property string filter: ""
    property bool keyboard: false
    property string currentId: ""
    readonly property var entries: {
        const rows = Activity.entries(sessions, blocks, includeIdle, isUnread);
        const query = filter.trim().toLowerCase();
        return query ? rows.filter(e => [e.title, e.sessionLabel, e.message, e.app, Activity.stateLabel(e)]
            .join(" ").toLowerCase().includes(query)) : rows;
    }
    readonly property var ordered: sections.reduce((all, section) => all.concat(section.rows), [])
    function rowId(entry) { return entry.host + "/" + entry.blockId; }
    readonly property var current: keyboard && ordered.length ? ordered.find(e => rowId(e) === currentId) || ordered[0] : null
    function moveSelection(delta) {
        if (!current) return;
        const i = ordered.findIndex(e => rowId(e) === rowId(current));
        currentId = rowId(ordered[(i + delta + ordered.length) % ordered.length]);
    }
    function keyPress(event, field) {
        const ctrl = event.modifiers === Qt.ControlModifier;
        const move = Actions.listDirection(event, Nav.listBindings);
        if (move) list.moveSelection(move);
        else if (Actions.editList(event, field, Prefs.vimMotionsInSearch)) return;
        else if (event.key === Qt.Key_Backtab || event.key === Qt.Key_Up
            || (ctrl && (event.key === Qt.Key_P || (Prefs.vimMotionsInSearch && event.key === Qt.Key_K)))) list.moveSelection(-1);
        else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Down
            || (ctrl && (event.key === Qt.Key_N || (Prefs.vimMotionsInSearch && event.key === Qt.Key_J)))) list.moveSelection(1);
        else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            if (!event.isAutoRepeat) { Nav.holdKey(event.key, event.nativeScanCode); list.pick(list.current); }
        } else return;
        event.accepted = true;
    }
    function pick(entry) {
        if (!entry) return;
        Nav.focusWindow(entry.sessionId, entry.windowId, entry.host);
        Workspace.focusBlock(entry.blockId);
        list.picked();
    }
    signal reveal(real top, real bottom)
    readonly property var sections: {
        const out = [];
        const index = {};
        // Rows you haven't seen lead in a section of their own; the chosen
        // grouping applies to the rest.
        const unread = entries.filter(e => e.unread);
        if (unread.length) {
            index["::unread"] = 0;
            out.push({ title: "New", rows: unread });
        }
        for (const e of entries) {
            if (e.unread) continue;
            const key = grouping === "session" ? e.host + "/" + e.sessionId : e.state;
            if (index[key] === undefined) {
                index[key] = out.length;
                out.push({ title: grouping === "session" ? e.sessionLabel : Activity.groups[e.state] || e.state, rows: [] });
            }
            out[index[key]].rows.push(e);
        }
        return out;
    }

    spacing: 2

    Text {
        visible: list.entries.length === 0
        width: list.rowWidth
        topPadding: 18
        bottomPadding: 18
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: list.filter ? "No matching activity." : "Nothing to see yet. Programs that report their status, like Claude Code, show up here while they work."
        color: Style.t.textTertiary
        font.family: Style.uiFont
        font.pixelSize: 12
        lineHeight: 1.2
    }

    Repeater {
        model: list.sections
        delegate: Column {
            id: section
            required property var modelData
            width: list.rowWidth
            spacing: 2

            Text {
                width: parent.width
                elide: Text.ElideRight
                rightPadding: 12
                text: section.modelData.title
                textFormat: Text.PlainText
                leftPadding: 12
                topPadding: 8
                bottomPadding: 4
                color: Style.t.textSecondary
                font.family: Style.uiFont
                font.pixelSize: 12
                font.weight: Font.DemiBold
            }

            Repeater {
                model: section.modelData.rows
                delegate: Rectangle {
                    id: row
                    required property var modelData
                    width: list.rowWidth
                    height: 46
                    radius: Style.r(12)
                    readonly property bool highlighted: !!list.current && list.rowId(list.current) === list.rowId(modelData)
                    onHighlightedChanged: if (highlighted) Qt.callLater(row.revealIfCurrent)
                    function revealIfCurrent() {
                        // Filtering can remove this delegate before the next layout.
                        if (!list || !parent || !highlighted) return;
                        const top = mapToItem(list, 0, 0).y;
                        list.reveal(top, top + height);
                    }
                    color: highlighted ? Qt.alpha(Style.t.accent, 0.24) : rowMouse.containsMouse ? Qt.alpha(Style.t.text, 0.06) : "transparent"

                    ProgramIcon {
                        id: icon
                        x: 10
                        anchors.verticalCenter: parent.verticalCenter
                        glyphs: row.modelData.glyphs
                        size: 20
                    }
                    StatusDot {
                        x: icon.x + icon.width - 5
                        y: icon.y + icon.height - 5
                        z: 2
                        status: row.modelData.state
                        progress: row.modelData.progress
                        size: 8
                    }
                    Column {
                        anchors.left: icon.right
                        anchors.leftMargin: 10
                        anchors.right: parent.right
                        anchors.rightMargin: 10
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 2
                        Text {
                            width: parent.width
                            text: row.modelData.title
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            color: Style.t.text
                            font.family: Style.uiFont
                            font.pixelSize: 13
                            renderType: Text.NativeRendering
                        }
                        // The status elides on its own, so a long message
                        // can't push the session's name out of the row.
                        Item {
                            width: parent.width
                            height: status.implicitHeight
                            readonly property bool showsSession: !(list.grouping === "session" && !row.modelData.unread)
                            Text {
                                id: status
                                anchors.left: parent.left
                                anchors.right: sessionName.visible ? sessionName.left : parent.right
                                anchors.rightMargin: sessionName.visible ? 6 : 0
                                text: Activity.stateLabel(row.modelData)
                                      + (row.modelData.message ? " · " + row.modelData.message : "")
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                color: row.modelData.state === "blocked" ? Style.t.accentText
                                     : row.modelData.state === "error" ? Style.t.dangerText : Style.t.textSecondary
                                font.family: Style.uiFont
                                font.pixelSize: 11
                                renderType: Text.NativeRendering
                            }
                            Text {
                                id: sessionName
                                visible: parent.showsSession && text !== ""
                                anchors.right: parent.right
                                // Up to half the row; the status gets the rest.
                                width: Math.min(implicitWidth, parent.width / 2)
                                text: row.modelData.sessionLabel || ""
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                color: Style.t.textTertiary
                                font.family: Style.uiFont
                                font.pixelSize: 11
                                renderType: Text.NativeRendering
                            }
                        }
                    }
                    MouseArea {
                        id: rowMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: list.pick(row.modelData)
                    }
                }
            }
        }
    }
}
