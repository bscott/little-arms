import QtQuick
import LittleArms
import "../Actions.js" as Actions

// Settings > Shortcuts: matches Rex for Mac's filter bar, categorized actions,
// interactive Record Shortcut buttons, and Reset All Defaults.
Flickable {
    id: page
    signal navigate(string pageId)
    property string filter: ""
    property string recordingAction: ""
    onRecordingActionChanged: Nav.recordingShortcut = recordingAction !== ""
    Component.onDestruction: Nav.recordingShortcut = false

    readonly property var overrides: {
        try { return JSON.parse(Prefs.customShortcuts || "{}"); }
        catch (e) { return {}; }
    }
    // The keys after the leader: action name -> key.
    readonly property var leaderOverrides: {
        try { return JSON.parse(Prefs.leaderShortcuts || "{}"); }
        catch (e) { return {}; }
    }
    readonly property bool hasOverrides: Object.keys(overrides).length > 0 || Object.keys(leaderOverrides).length > 0
    // Rows for the keys after the leader go by "leader:" and the action's name.
    readonly property string leaderPrefix: "leader:"

    readonly property var claimedChords: {
        const m = {};
        for (const k in overrides) {
            if (k.startsWith("client.list.")) continue;
            const ck = Actions.chordKey(overrides[k]);
            if (ck) m[ck] = k;
        }
        return m;
    }

    function effectiveKeys(actionName, defaultKeys) {
        if (actionName && Object.prototype.hasOwnProperty.call(overrides, actionName))
            return overrides[actionName];
        if (defaultKeys && claimedChords[Actions.chordKey(defaultKeys)])
            return "";
        return defaultKeys || "";
    }
    function setOverride(actionName, chord) {
        if (actionName.startsWith(leaderPrefix)) {
            const keys = Object.assign({}, leaderOverrides);
            for (const other in keys) {
                if (chord && keys[other] === chord)
                    delete keys[other];
            }
            keys[actionName.slice(leaderPrefix.length)] = chord;
            Prefs.leaderShortcuts = JSON.stringify(keys);
            return;
        }
        const next = Object.assign({}, overrides);
        const ck = Actions.chordKey(chord);
        if (ck) {
            for (const other in next) {
                if (other !== actionName && other.startsWith("client.list.") === actionName.startsWith("client.list.") && Actions.chordKey(next[other]) === ck)
                    delete next[other];
            }
        }
        next[actionName] = chord;
        Prefs.customShortcuts = JSON.stringify(next);
    }
    function resetOverride(actionName) {
        if (actionName.startsWith(leaderPrefix)) {
            const keys = Object.assign({}, leaderOverrides);
            delete keys[actionName.slice(leaderPrefix.length)];
            Prefs.leaderShortcuts = JSON.stringify(keys);
            return;
        }
        const next = Object.assign({}, overrides);
        delete next[actionName];
        Prefs.customShortcuts = JSON.stringify(next);
    }
    function resetAll() {
        recordingAction = "";
        Prefs.customShortcuts = "{}";
        Prefs.leaderShortcuts = "{}";
    }

    readonly property var groups: {
        const f = filter.trim().toLowerCase();
        const out = [];
        const at = {};
        const add = (category, name, title, defaultKeys, recordable) => {
            const keys = recordable ? page.effectiveKeys(name, defaultKeys) : defaultKeys;
            const hay = (title + " " + Actions.synonyms(name) + " " + keys + " " + category + " " + (name || "")).toLowerCase();
            if (f && hay.indexOf(f) < 0) return;
            if (!(category in at)) {
                at[category] = out.length;
                out.push({ title: category, rows: [] });
            }
            out[at[category]].rows.push({
                name: name || "",
                title: title,
                keys: keys,
                defaultKeys: defaultKeys || "",
                recordable: recordable,
                overridden: recordable && Object.prototype.hasOwnProperty.call(page.overrides, name)
            });
        };
        for (const a of Actions.list)
            add(a.category, a.name, a.title.replace(/…$/, ""), a.keys || "", true);
        add("Tab", "", "Go to Tab 1–9", "Alt+1–9", false);
        add("Session", "", "Go to Session 1–9", "Alt+Shift+1–9", false);
        add("Pane", "", "Paste Primary Selection", "Shift+Insert", false);
        add("Leader", "client.leader", "Leader Key", "Ctrl+Space", true);
        for (const k of Actions.leaderKeys(page.leaderOverrides)) {
            if (f && (k.label + " " + k.key + " leader " + k.name).toLowerCase().indexOf(f) < 0) continue;
            if (!("Leader" in at)) {
                at["Leader"] = out.length;
                out.push({ title: "Leader", rows: [] });
            }
            out[at["Leader"]].rows.push({
                name: page.leaderPrefix + k.name,
                title: k.label,
                keys: k.key,
                defaultKeys: k.defaultKey,
                recordable: !k.fixed,
                overridden: k.overridden
            });
        }
        return out;
    }

    contentHeight: column.implicitHeight + 40
    clip: true
    boundsBehavior: Flickable.StopAtBounds

    // Key capture while recording a shortcut. Accepting ShortcutOverride
    // stops global ApplicationShortcuts (like Ctrl+Shift+P and Ctrl+,) from
    // firing before Keys.onPressed records them.
    Item {
        id: recorder
        focus: page.recordingAction !== ""
        onActiveFocusChanged: if (!activeFocus && page.recordingAction) page.recordingAction = ""
        Keys.onShortcutOverride: event => {
            if (page.recordingAction) event.accepted = true;
        }
        Keys.onPressed: event => {
            if (!page.recordingAction) return;
            event.accepted = true;
            if (event.key === Qt.Key_Escape) {
                page.recordingAction = "";
                return;
            }
            if ((event.key === Qt.Key_Backspace || event.key === Qt.Key_Delete) && event.modifiers === Qt.NoModifier) {
                page.setOverride(page.recordingAction, "");
                page.recordingAction = "";
                return;
            }
            let chord = Actions.chordFor(event.key, event.modifiers);
            if (page.recordingAction.startsWith(page.leaderPrefix)) {
                // One key as it's typed: h, K, =.
                chord = Actions.leaderKeyFor(event.text, event.key, event.modifiers);
                if (chord.length !== 1 || chord <= " " || chord === "\x7f") chord = "";
            }
            if (chord) {
                page.setOverride(page.recordingAction, chord);
                page.recordingAction = "";
            }
        }
    }

    Column {
        id: column
        x: 24
        y: 18
        width: page.width - 48
        spacing: 16

        Row {
            width: parent.width
            spacing: 8
            Rectangle {
                width: page.hasOverrides ? parent.width - resetAllBtn.width - 8 : parent.width
                height: 30
                radius: Style.r(8)
                color: Style.t.field
                border.width: 1
                border.color: filterInput.activeFocus ? Qt.alpha(Style.t.accent, 0.8) : Style.t.cardBorder
                Icon {
                    id: glass
                    name: "search"
                    size: 13
                    color: Style.t.textTertiary
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                }
                TextInput {
                    id: filterInput
                    anchors.left: glass.right
                    anchors.leftMargin: 7
                    anchors.right: clearBtn.left
                    anchors.rightMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    color: Style.t.text
                    font.family: Style.uiFont
                    font.pixelSize: 13
                    clip: true
                    onTextChanged: page.filter = text
                    Text {
                        visible: !filterInput.text
                        text: "Filter Shortcuts…"
                        color: Style.t.textPlaceholder
                        font: filterInput.font
                    }
                }
                Icon {
                    id: clearBtn
                    visible: !!filterInput.text
                    name: "circle-x"
                    size: 14
                    color: Style.t.textTertiary
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    MouseArea { anchors.fill: parent; anchors.margins: -4; onClicked: filterInput.text = "" }
                }
            }
            SettingButton {
                id: resetAllBtn
                visible: page.hasOverrides
                anchors.verticalCenter: parent.verticalCenter
                text: "Reset All"
                onClicked: page.resetAll()
            }
        }

        Text {
            width: parent.width
            text: "A shortcut recorded here takes priority over defaults. Search for a key, such as ctrl+k, to see everything bound to it. Click any button and press a modifier chord to bind it, or Backspace to clear. The keys after the leader are a single key each."
            color: Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 11
            wrapMode: Text.Wrap
            renderType: Text.NativeRendering
        }

        Repeater {
            model: page.groups
            delegate: SettingGroup {
                id: group
                required property var modelData
                title: modelData.title
                Repeater {
                    model: group.modelData.rows
                    delegate: SettingRow {
                        id: sRow
                        required property var modelData
                        readonly property bool recording: page.recordingAction !== "" && page.recordingAction === modelData.name
                        title: modelData.title
                        minHeight: 38
                        Row {
                            spacing: 6
                            IconButton {
                                visible: sRow.modelData.overridden && !sRow.recording
                                anchors.verticalCenter: parent.verticalCenter
                                implicitWidth: 22; implicitHeight: 22; iconSize: 12; icon: "rotate-ccw"
                                onClicked: page.resetOverride(sRow.modelData.name)
                            }
                            Rectangle {
                                id: keyBtn
                                width: sRow.modelData.recordable ? Math.max(136, keyLabel.implicitWidth + 24)
                                                                 : Math.max(64, keyLabel.implicitWidth + 20)
                                height: 24
                                radius: Style.r(6)
                                color: sRow.recording ? Qt.alpha(Style.t.accent, 0.25)
                                     : sRow.modelData.keys ? Style.t.field
                                     : Qt.alpha(Style.t.field, 0.55)
                                border.width: 1
                                border.color: sRow.recording ? Style.t.accent
                                            : btnArea.containsMouse && sRow.modelData.recordable ? Style.t.popoverBorder
                                            : Style.t.cardBorder
                                Text {
                                    id: keyLabel
                                    anchors.centerIn: parent
                                    text: sRow.recording ? "Press shortcut…"
                                        : sRow.modelData.keys ? sRow.modelData.keys
                                        : "Record Shortcut"
                                    color: sRow.recording ? Style.t.text
                                         : sRow.modelData.keys ? Style.t.text
                                         : Style.t.textTertiary
                                    font.family: Style.uiFont
                                    font.pixelSize: 11
                                    font.weight: sRow.modelData.keys || sRow.recording ? Font.Medium : Font.Normal
                                    renderType: Text.NativeRendering
                                }
                                MouseArea {
                                    id: btnArea
                                    anchors.fill: parent
                                    enabled: sRow.modelData.recordable
                                    hoverEnabled: true
                                    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                                    onClicked: {
                                        page.recordingAction = sRow.recording ? "" : sRow.modelData.name;
                                        if (page.recordingAction) recorder.forceActiveFocus();
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
