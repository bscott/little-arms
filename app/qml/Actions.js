.pragma library
.import "Programs.js" as Programs
.import "SettingsSchema.js" as Schema

// Client actions, named like Rex for Mac's so init.lua, `rex do` and agents
// carry over. Keys are our Linux defaults, derived from Rex's (Ctrl+Shift
// where Rex uses Cmd). `keys` is display only; a space separates the steps of
// a sequence ("Ctrl+Space H"). `page` opens a palette page instead of running;
// `setting` shows the current value on the right like Rex's settings rows.
var list = [
    { name: "client.palette.toggle", title: "Command Palette…", category: "App", keys: "Ctrl+Shift+P" },
    { name: "client.list.next", title: "Select Next Row", category: "Lists", keys: "", listOnly: true },
    { name: "client.list.previous", title: "Select Previous Row", category: "Lists", keys: "", listOnly: true },
    { name: "client.key_hints.show", title: "Show Key Hints", category: "App", keys: "" },
    { name: "client.quick_terminal.toggle", title: "Toggle Quick Terminal", category: "App", keys: "" },
    { name: "client.window.new", title: "New Window", category: "App", keys: "" },
    { name: "client.session.copy_link", title: "Copy Session Link", category: "Session", keys: "" },
    { name: "client.settings", title: "Settings…", category: "App", keys: "Ctrl+," },
    { name: "client.window.fullscreen.toggle", title: "Toggle Full Screen", category: "App", keys: "F11" },

    { name: "session.switch", title: "Change Session…", category: "Session", keys: "Ctrl+Shift+K", page: "sessions" },
    { name: "session.rename", title: "Rename Session", category: "Session", keys: "", page: "rename-session" },
    { name: "session.new", title: "New Session", category: "Session", keys: "Ctrl+Shift+N" },
    { name: "session.next", title: "Next Session", category: "Session", keys: "Alt+Shift+]" },
    { name: "session.previous", title: "Previous Session", category: "Session", keys: "Alt+Shift+[" },
    { name: "session.refresh", title: "Refresh Sessions", category: "Session", keys: "Ctrl+Shift+R" },
    { name: "session.close", title: "Close Session", category: "Session", keys: "" },
    { name: "session.collapse", title: "Collapse Session", category: "Session", keys: "" },
    { name: "session.expand", title: "Expand Session", category: "Session", keys: "" },
    { name: "session.collapse_others", title: "Collapse Other Sessions", category: "Session", keys: "" },

    { name: "client.tab.new", title: "New Tab", category: "Tab", keys: "Ctrl+Shift+T" },
    { name: "client.tab.close", title: "Close Tab", category: "Tab", keys: "Ctrl+Alt+W" },
    { name: "client.tab.close_others", title: "Close Other Tabs", category: "Tab", keys: "" },
    { name: "client.tab.rename", title: "Rename Tab", category: "Tab", keys: "", page: "rename-tab" },
    { name: "client.tab.previous", title: "Show Previous Tab", category: "Tab", keys: "Ctrl+Shift+Tab" },
    { name: "client.tab.next", title: "Show Next Tab", category: "Tab", keys: "Ctrl+Tab" },
    { name: "client.tab.move.backward", title: "Move Tab Backward", category: "Tab", keys: "Ctrl+Shift+PgUp" },
    { name: "client.tab.move.forward", title: "Move Tab Forward", category: "Tab", keys: "Ctrl+Shift+PgDown" },
    { name: "client.tab.move_to_session", title: "Move Tab to Session…", category: "Tab", keys: "", page: "move-tab", when: "transfer" },
    { name: "client.tab.move_to_previous_session", title: "Move Tab to Previous Session", category: "Tab", keys: "", when: "transfer" },
    { name: "client.tab.move_to_next_session", title: "Move Tab to Next Session", category: "Tab", keys: "", when: "transfer" },

    { name: "pane.split.right", title: "Split Right", category: "Pane", keys: "Ctrl+Shift+D" },
    { name: "pane.split.down", title: "Split Down", category: "Pane", keys: "Ctrl+Shift+E" },
    { name: "pane.split.left", title: "Split Left", category: "Pane", keys: "Ctrl+Shift+←" },
    { name: "pane.split.up", title: "Split Up", category: "Pane", keys: "Ctrl+Shift+↑" },
    { name: "pane.split.auto", title: "Split Pane Best Fit", category: "Pane", keys: "Ctrl+Alt+D" },
    { name: "pane.zoom", title: "Zoom Pane", category: "Pane", keys: "Ctrl+Shift+Enter" },
    { name: "pane.float", title: "Float Pane", category: "Pane", keys: "Ctrl+Alt+Enter" },
    { name: "pane.new_floating", title: "New Floating Pane", category: "Pane", keys: "Ctrl+Alt+N" },
    { name: "pane.minimize_floating", title: "Minimize Floating Window", category: "Pane", keys: "Ctrl+Alt+M" },
    { name: "pane.minimize_all_floating", title: "Minimize All Floating Windows", category: "Pane", keys: "Ctrl+Alt+Shift+Enter" },
    { name: "pane.move.left", title: "Move Pane Left", category: "Pane", keys: "Ctrl+Alt+Shift+←" },
    { name: "pane.move.right", title: "Move Pane Right", category: "Pane", keys: "Ctrl+Alt+Shift+→" },
    { name: "pane.move.up", title: "Move Pane Up", category: "Pane", keys: "Ctrl+Alt+Shift+↑" },
    { name: "pane.move.down", title: "Move Pane Down", category: "Pane", keys: "Ctrl+Alt+Shift+↓" },
    { name: "pane.close", title: "Close Pane", category: "Pane", keys: "Ctrl+Shift+W" },
    { name: "pane.close_others", title: "Close Other Panes", category: "Pane", keys: "" },
    { name: "pane.balance", title: "Balance Splits", category: "Pane", keys: "Ctrl+Alt+=" },
    { name: "pane.reset", title: "Reset Terminal", category: "Pane", keys: "" },
    { name: "pane.copy", title: "Copy", category: "Pane", keys: "Ctrl+Shift+C" },
    { name: "pane.copy_mode.enter", title: "Enter Copy Mode", category: "Pane", keys: "Ctrl+Shift+X" },
    { name: "pane.paste", title: "Paste", category: "Pane", keys: "Ctrl+Shift+V" },
    { name: "pane.copy_id", title: "Copy Block ID", category: "Pane", keys: "" },
    { name: "pane.focus_next", title: "Focus Next Pane", category: "Pane", keys: "Alt+]" },
    { name: "pane.focus_previous", title: "Focus Previous Pane", category: "Pane", keys: "Alt+[" },
    { name: "pane.focus.left", title: "Focus Pane Left", category: "Pane", keys: "Ctrl+Alt+←" },
    { name: "pane.focus.right", title: "Focus Pane Right", category: "Pane", keys: "Ctrl+Alt+→" },
    { name: "pane.focus.up", title: "Focus Pane Up", category: "Pane", keys: "Ctrl+Alt+↑" },
    { name: "pane.focus.down", title: "Focus Pane Down", category: "Pane", keys: "Ctrl+Alt+↓" },
    { name: "client.navigate.back", title: "Navigate Back", category: "Pane", keys: "Ctrl+Alt+[" },
    { name: "client.navigate.forward", title: "Navigate Forward", category: "Pane", keys: "Ctrl+Alt+]" },
    { name: "client.undo_close", title: "Undo Close", category: "Pane", keys: "Ctrl+Shift+Z" },
    { name: "client.scroll.page_up", title: "Scroll Page Up", category: "Pane", keys: "Shift+PgUp" },
    { name: "client.scroll.page_down", title: "Scroll Page Down", category: "Pane", keys: "Shift+PgDown" },
    { name: "client.scroll.lines", title: "Scroll by Lines", category: "Pane", keys: "" },
    { name: "client.scroll.pages", title: "Scroll by Pages", category: "Pane", keys: "" },
    { name: "client.scroll.top", title: "Scroll to Top", category: "Pane", keys: "" },
    { name: "client.scroll.bottom", title: "Scroll to Bottom", category: "Pane", keys: "" },
    { name: "client.setting.interface.active_panes.fade", title: "Fade Inactive Panes", category: "Settings", keys: "" },

    { name: "client.sidebar.toggle", title: "Toggle Sidebar", category: "View", keys: "Ctrl+Shift+/" },
    { name: "client.sidebar.activity.toggle", title: "Toggle Activity", category: "View", keys: "Ctrl+." },
    { name: "client.sidebar.activity.by_session", title: "Show Activity by Session", category: "View", keys: "" },
    { name: "client.sidebar.activity.by_priority", title: "Show Activity by Priority", category: "View", keys: "" },
    { name: "client.sidebar.filter.focus", title: "Focus Tab Filter", category: "View", keys: "Ctrl+Alt+F" },
    { name: "client.tab_style.toggle", title: "Switch Tab Layout", category: "View", keys: "Ctrl+Shift+S" },
    { name: "client.toolbar.reveal", title: "Reveal Toolbar", category: "View", keys: "Ctrl+Alt+T" },
    { name: "client.appearance.switch_mode", title: "Switch Appearance Mode", category: "View", keys: "" },
    { name: "client.font.increase", title: "Increase Font Size", category: "View", keys: "Ctrl+=" },
    { name: "client.font.decrease", title: "Decrease Font Size", category: "View", keys: "Ctrl+-" },
    { name: "client.font.reset", title: "Reset Font Size", category: "View", keys: "Ctrl+0" },
    { name: "client.theme.reload", title: "Reload Theme", category: "View", keys: "" },

    { name: "client.host.connect", title: "Connect to Host…", category: "Hosts", keys: "", page: "hosts" },
    { name: "client.host.close_port_forward", title: "Close Port Forward…", category: "Hosts", keys: "", page: "forwards" },
    { name: "client.host.add", title: "Add Remote Host…", category: "Hosts", keys: "" },
    { name: "client.pair_device", title: "Pair Device with QR Code…", category: "Hosts", keys: "" },
    { name: "client.host.reconnect", title: "Reconnect", category: "Hosts", keys: "", when: "away" },
    // `when` keeps a command out of the palette until it applies.
    { name: "server.tailscale.enable", title: "Turn On Tailscale", category: "Tailscale", keys: "", when: "tailscale-off" },
    { name: "server.tailscale.login", title: "Sign In to Tailscale…", category: "Tailscale", keys: "", when: "tailscale-login" },
    { name: "server.tailscale.copy_address", title: "Copy Tailscale Address", category: "Tailscale", keys: "", when: "tailscale-serving" },
    { name: "server.tailscale.disable", title: "Turn Off Tailscale", category: "Tailscale", keys: "", when: "tailscale-on" },
    { name: "server.tailscale.logout", title: "Sign Out of Tailscale", category: "Tailscale", keys: "", when: "tailscale-account" },
];

// Keep Quick Terminal attached to its dedicated session.
function quickAction(name) {
    return !/^session\.(new|switch|next|previous|collapse|expand)/.test(name)
        && !/^client\.(host\.connect|tab\.move_to_|sidebar\.(toggle|filter|activity\.toggle)|tab_style\.)/.test(name);
}

function listDirection(event, bindings) {
    const chord = chordKey(chordFor(event.key, event.modifiers));
    if (!chord) return 0;
    for (const action of ["client.list.next", "client.list.previous"]) {
        if (chordKey(bindings[action]) === chord) return action === "client.list.next" ? 1 : -1;
    }
    // Modal lists own the keyboard while the window's tab shortcuts are off.
    if (chord === "ctrl+shift+tab" || (chord === "ctrl+tab" && event.key === Qt.Key_Backtab)) return -1;
    if (chord === "ctrl+tab") return 1;
    return 0;
}

// Ctrl+K retains its text-editing meaning when Vim navigation is disabled.
function editList(event, field, vim) {
    if (vim || event.modifiers !== Qt.ControlModifier || event.key !== Qt.Key_K) return false;
    field.remove(field.cursorPosition, field.length);
    event.accepted = true;
    return true;
}

function synonyms(name) {
    return name === "client.undo_close" ? "reopen last tab reopen last pane" : "";
}

// Normalize shortcut strings across display arrows, XKB shifted punctuation,
// and Qt key aliases so override/conflict checks agree everywhere.
function chordKey(s) {
    if (!s) return "";
    var norm = String(s).trim().toLowerCase()
        .replace(/←/g, "left").replace(/→/g, "right").replace(/↑/g, "up").replace(/↓/g, "down")
        .replace(/\+enter$/, "+return")
        .replace(/\bpgup\b/g, "pageup")
        .replace(/\bpgdown\b/g, "pagedown");
    if (norm === "ctrl+?") return "ctrl+shift+/";
    if (norm === "ctrl++") return "ctrl+=";
    if (norm === "ctrl+shift+backtab") return "ctrl+shift+tab";
    var unshift = {
        "?": "/", "+": "=", "_": "-", "<": ",", ">": ".", ":": ";", "\"": "'",
        "{": "[", "}": "]", "|": "\\", "~": "`",
        "!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0"
    };
    var m = norm.match(/^(.*)\+([^+]+)$/);
    if (m && unshift[m[2]] && m[1].indexOf("shift") < 0)
        return m[1] + "+shift+" + unshift[m[2]];
    return norm;
}

function expandShortcut(s) {
    var clean = String(s || "").trim()
        .replace(/←/g, "Left").replace(/→/g, "Right").replace(/↑/g, "Up").replace(/↓/g, "Down")
        .replace(/\+Enter$/, "+Return")
        .replace(/\bPageUp\b/g, "PgUp")
        .replace(/\bPageDown\b/g, "PgDown");
    if (!clean) return [];
    var out = [clean];
    // Qt's XKB mapper matches Shift+/ and the resulting ? on the same press.
    // Registering both forms makes the shortcut ambiguous.
    var shiftedMap = {
        "=": "+", "-": "_", ",": "<", ".": ">", ";": ":", "'": "\"",
        "[": "{", "]": "}", "\\": "|", "`": "~",
        "1": "!", "2": "@", "3": "#", "4": "$", "5": "%", "6": "^", "7": "&", "8": "*", "9": "(", "0": ")"
    };
    var m = clean.match(/^(.*)\+Shift\+([^+]+)$/);
    if (m) {
        if (m[2] === "Tab") out.push(m[1] + "+Shift+Backtab");
        else if (shiftedMap[m[2]]) out.push(m[1] + "+" + shiftedMap[m[2]]);
    } else if (clean.toLowerCase() === "ctrl+=") {
        out.push("Ctrl++");
    }
    return out;
}

// The chord a key press makes, as Settings > Shortcuts records it ("" for
// none).
function chordFor(key, modifiers) {
    if (key === Qt.Key_Control || key === Qt.Key_Shift || key === Qt.Key_Alt || key === Qt.Key_Meta)
        return "";
    const isFnKey = key >= Qt.Key_F1 && key <= Qt.Key_F12;
    const hasPrimaryMod = !!(modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier));
    const shiftNav = !!(modifiers & Qt.ShiftModifier)
        && (key === Qt.Key_PageUp || key === Qt.Key_PageDown || key === Qt.Key_Insert);
    // Reject bare keys and Shift-only letters/F-keys so recording never
    // hijacks text entry or TUI function keys, while still allowing
    // Shift+PgUp/PgDown/Insert for scrollback and selection paste.
    if (!hasPrimaryMod && !shiftNav) return "";
    const parts = [];
    if (modifiers & Qt.ControlModifier) parts.push("Ctrl");
    if (modifiers & Qt.AltModifier) parts.push("Alt");
    if (modifiers & Qt.ShiftModifier) parts.push("Shift");
    if (modifiers & Qt.MetaModifier) parts.push("Meta");
    const map = {};
    map[Qt.Key_Return] = "Return"; map[Qt.Key_Enter] = "Enter";
    map[Qt.Key_Tab] = "Tab"; map[Qt.Key_Backtab] = "Tab";
    map[Qt.Key_Space] = "Space"; map[Qt.Key_Backspace] = "Backspace";
    map[Qt.Key_PageUp] = "PgUp"; map[Qt.Key_PageDown] = "PgDown";
    map[Qt.Key_Home] = "Home"; map[Qt.Key_End] = "End"; map[Qt.Key_Insert] = "Insert";
    map[Qt.Key_Left] = "Left"; map[Qt.Key_Right] = "Right";
    map[Qt.Key_Up] = "Up"; map[Qt.Key_Down] = "Down";
    map[Qt.Key_Comma] = ","; map[Qt.Key_Less] = ",";
    map[Qt.Key_Period] = "."; map[Qt.Key_Greater] = ".";
    map[Qt.Key_Slash] = "/"; map[Qt.Key_Question] = "/";
    map[Qt.Key_Backslash] = "\\"; map[Qt.Key_Bar] = "\\";
    map[Qt.Key_Semicolon] = ";"; map[Qt.Key_Colon] = ";";
    map[Qt.Key_Apostrophe] = "'"; map[Qt.Key_QuoteDbl] = "'";
    map[Qt.Key_QuoteLeft] = "`"; map[Qt.Key_AsciiTilde] = "`";
    map[Qt.Key_Equal] = "="; map[Qt.Key_Plus] = "=";
    map[Qt.Key_Minus] = "-"; map[Qt.Key_Underscore] = "-";
    map[Qt.Key_BracketLeft] = "["; map[Qt.Key_BraceLeft] = "[";
    map[Qt.Key_BracketRight] = "]"; map[Qt.Key_BraceRight] = "]";
    map[Qt.Key_Exclam] = "1"; map[Qt.Key_At] = "2"; map[Qt.Key_NumberSign] = "3";
    map[Qt.Key_Dollar] = "4"; map[Qt.Key_Percent] = "5"; map[Qt.Key_AsciiCircum] = "6";
    map[Qt.Key_Ampersand] = "7"; map[Qt.Key_Asterisk] = "8"; map[Qt.Key_ParenLeft] = "9";
    map[Qt.Key_ParenRight] = "0";
    let name = map[key] || "";
    if (!name && key >= Qt.Key_A && key <= Qt.Key_Z) name = String.fromCharCode(key);
    else if (!name && key >= Qt.Key_0 && key <= Qt.Key_9) name = String.fromCharCode(key);
    else if (!name && isFnKey) name = "F" + (key - Qt.Key_F1 + 1);
    if (!name) return "";
    parts.push(name);
    return parts.join("+");
}

// The key a press after the leader stands for ("" for none).
function leaderKeyFor(text, key, modifiers) {
    // Ctrl, Alt or Super with the key makes another chord, not the binding
    // for its letter (Shift is part of some bindings).
    if (modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)) return "";
    // Composed text from an input method (more than one character) is never
    // a binding.
    if (key === 0 && text.length > 1) return "";
    // Letters by their key and Shift, not the text: Caps Lock turns k into
    // K, and K closes the whole session.
    if (key >= Qt.Key_A && key <= Qt.Key_Z) {
        var c = String.fromCharCode(key).toLowerCase();
        return (modifiers & Qt.ShiftModifier) ? c.toUpperCase() : c;
    }
    return text;
}

// Choices for the setting pages: one per choice setting in SettingsSchema.js
// ("setting:<key>"), plus the older names menus still open.
var pages = {};
(function () {
    for (var i = 0; i < Schema.rows.length; i++) {
        var r = Schema.rows[i];
        if (r.key && r.choices)
            pages["setting:" + r.key] = { title: r.paletteTitle || r.title, setting: r.key, choices: r.choices };
    }
    pages["toolbar-layout"] = pages["setting:toolbarLayout"];
    pages["corner-style"] = pages["setting:cornerStyle"];
})();

function settingLabel(key, value) {
    return Schema.label(key, value);
}

// Subsequence match, preferring a contiguous hit and word starts.
// Returns { score, indices } or null.
function match(query, text) {
    if (!query)
        return { score: 0, indices: [] };
    var q = query.toLowerCase();
    var t = text.toLowerCase();
    var at = t.indexOf(q);
    if (at >= 0) {
        var hit = [];
        for (var k = 0; k < q.length; k++)
            hit.push(at + k);
        var wordStart = at === 0 || t[at - 1] === " ";
        return { score: 100 + q.length * 3 + (wordStart ? 20 : 0), indices: hit };
    }
    var indices = [];
    var score = 0;
    var ti = 0;
    var last = -2;
    for (var qi = 0; qi < q.length; qi++) {
        var c = q[qi];
        if (c === " ")
            continue;
        var found = t.indexOf(c, ti);
        if (found < 0)
            return null;
        score += (found === last + 1) ? 3 : 1;
        if (found === 0 || t[found - 1] === " ")
            score += 2;
        indices.push(found);
        last = found;
        ti = found + 1;
    }
    return { score: score, indices: indices };
}

function escapeHtml(s) {
    return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

// Highlight matched characters in a blue-ish tint, the way Rex marks them.
function highlight(text, indices, color) {
    var out = "";
    var set = {};
    for (var i = 0; i < indices.length; i++)
        set[indices[i]] = true;
    for (var j = 0; j < text.length; j++) {
        var ch = escapeHtml(text[j]);
        out += set[j] ? (color ? "<font color=\"" + color + "\">" + ch + "</font>" : "<b>" + ch + "</b>") : ch;
    }
    return out;
}

// The keys after the leader and what they run, mirroring Omarchy's tmux
// config (~/.config/tmux/tmux.conf). A key is one character as typed: "K" is
// Shift+K. A row with no key waits to be given one in Settings > Shortcuts,
// `hint: false` keeps one out of the hint, and `fixed` rows can't be changed.
var leaderList = [
    { name: "pane.split.down", key: "h", label: "Split down" },
    { name: "pane.split.right", key: "v", label: "Split right" },
    { name: "pane.close", key: "x", label: "Close pane" },
    { name: "pane.zoom", key: "z", label: "Zoom" },
    { name: "pane.float", key: "f", label: "Float / dock" },
    { name: "pane.balance", key: "=", label: "Balance splits" },
    { name: "pane.focus.left", key: "", label: "Focus pane left" },
    { name: "pane.focus.down", key: "", label: "Focus pane down" },
    { name: "pane.focus.up", key: "", label: "Focus pane up" },
    { name: "pane.focus.right", key: "", label: "Focus pane right" },
    { name: "client.key_hints.show", key: "", label: "Show hints" },
    { name: "client.tab.new", key: "c", label: "New tab" },
    { name: "client.tab.close", key: "k", label: "Close tab" },
    { name: "client.tab.rename", key: "r", label: "Rename tab" },
    { name: "client.tab.goto", key: "1–9", label: "Go to tab", fixed: true },
    { name: "session.switch", key: "s", label: "Sessions" },
    { name: "session.new", key: "C", label: "New session" },
    { name: "session.rename", key: "R", label: "Rename session" },
    { name: "session.close", key: "K", label: "Close session", hint: false },
    { name: "session.previous", key: "P", label: "Previous session" },
    { name: "session.next", key: "N", label: "Next session" },
    { name: "client.palette.toggle", key: "?", label: "Command palette", hint: false },
];

// The leader's keys with the overrides from Settings > Shortcuts applied
// (action name -> key, "" for none). A key given to one action is taken from
// the default that had it.
function leaderKeys(overrides) {
    overrides = overrides || {};
    var taken = {};
    for (var n in overrides)
        if (overrides[n]) taken[overrides[n]] = n;
    var out = [];
    var seen = {};
    for (var i = 0; i < leaderList.length; i++) {
        var e = leaderList[i];
        var overridden = !e.fixed && Object.prototype.hasOwnProperty.call(overrides, e.name);
        seen[e.name] = true;
        out.push({
            name: e.name, label: e.label, defaultKey: e.key, fixed: !!e.fixed, hint: e.hint !== false,
            key: overridden ? overrides[e.name] : (!e.fixed && taken[e.key]) ? "" : e.key,
            overridden: overridden
        });
    }
    // Any other action, bound by hand in settings.ini.
    for (var name in overrides) {
        if (seen[name] || !overrides[name]) continue;
        var a = list.find(function (x) { return x.name === name; });
        if (a)
            out.push({ name: name, label: a.title.replace(/…$/, ""), defaultKey: "", fixed: false, hint: true,
                       key: overrides[name], overridden: true });
    }
    return out;
}

// Map a key pressed after the leader to an action.
function leaderAction(text, overrides) {
    if (!text) return null;
    var keys = leaderKeys(overrides);
    for (var i = 0; i < keys.length; i++) {
        if (keys[i].fixed || keys[i].key !== text) continue;
        var name = keys[i].name;
        var a = list.find(function (x) { return x.name === name; });
        return a && a.page ? { page: a.page } : { name: name };
    }
    if (text >= "1" && text <= "9")
        return { name: "client.tab.goto", args: { index: parseInt(text) } };
    return null;
}

// Shorten a path the way Rex's generated titles do: ~ for home.
function shortPath(path) {
    if (!path)
        return "";
    var p = String(path).replace(/^file:\/\/[^/]*/, "");
    p = p.replace(/^\/home\/[^/]+/, "~");
    var parts = p.split("/");
    if (parts.length > 4)
        p = parts[0] + "/…/" + parts.slice(-2).join("/");
    return p;
}

// Titles shells set on their own ("ryan@host:~/src", "zsh") say less than
// Rex's generated "program directory" title, so those give way to it.
// Settings > Terminal > Titles: when off, a title the shell set wins too.
var preferGenerated = true;

function isGenericTitle(title, program) {
    if (!preferGenerated)
        return false;
    return /^[\w.-]+@[\w.-]+[:\s]/.test(title) || title === program || /^-?(zsh|bash|fish|sh|nu)$/.test(title);
}

// A pane's title: what a program set on purpose ("✳ Claude Code"), else
// Rex's generated "program cwd" ("zsh ~/src").
function displayTitle(info) {
    if (!info)
        return "";
    var program = info.program || "";
    var title = info.title || "";
    if (title && !isGenericTitle(title, program))
        return title;
    var cwd = shortPath(info.cwd || info.pwd || "");
    var generated = (Programs.displayName(program, title) + " " + cwd).trim();
    return generated || title;
}

// The server names unlabeled windows "Window 0dc431e6"; treat those as unset.
function windowLabel(window) {
    var label = window && window.label ? window.label : "";
    return /^Window [0-9a-f]{6,}$/.test(label) ? "" : label;
}

function tabTitle(window, blocks) {
    return windowLabel(window) || displayTitle(blocks[window.focused_block_id]) || "shell";
}

// Every setting with a Rex palette id becomes a palette command: switches
// flip, choices open a page, and the rest open Settings at their page.
(function () {
    for (var i = 0; i < Schema.rows.length; i++) {
        var r = Schema.rows[i];
        if (!r.action) continue;
        var entry = { name: r.action, title: r.paletteTitle || r.title, category: "Settings", keys: "" };
        if (r.control === "switch" || r.choices) entry.setting = r.key;
        if (r.choices) entry.page = "setting:" + r.key;
        if (r.key === "undoCloseSeconds") entry.page = "undo-time";
        list.push(entry);
    }
})();
