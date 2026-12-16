.pragma library
.import "Actions.js" as Actions
.import "Programs.js" as Programs

// Program activity from OSC 7501 status records, per tab, the way Rex's eye
// (Activity) and tab indicators show it.

var order = ["blocked", "error", "done", "working", "idle"];

var groups = {
    "blocked": "Waiting for You",
    "error": "Failed",
    "done": "Done",
    "working": "Working",
    "idle": "Idle",
};

function rank(state) {
    var i = order.indexOf(state);
    return i < 0 ? order.length - 1 : i;
}

// The most pressing record across some blocks, or null. An unread record
// (isUnread, optional) comes first, so a tab's row leads to the pane that
// still needs looking at, then state, then recency.
function topRecord(blockIds, blocks, isUnread) {
    var best = null;
    var unread = function (b, id, r) { return isUnread ? !!isUnread(b, id, r) : false; };
    for (var i = 0; i < blockIds.length; i++) {
        var info = blocks[blockIds[i]];
        var statuses = info && info.statuses ? info.statuses : {};
        for (var id in statuses) {
            var r = statuses[id];
            if (!r || !r.state)
                continue;
            var u = unread(blockIds[i], id, r);
            // Unread first, whatever its state, then the most pressing state,
            // then the newest.
            var better = !best;
            if (!better && u !== best.unread)
                better = u;
            else if (!better && rank(r.state) !== rank(best.record.state))
                better = rank(r.state) < rank(best.record.state);
            else if (!better)
                better = (r.updated_at || "") > (best.record.updated_at || "");
            if (better)
                best = { record: r, blockId: blockIds[i], unread: u };
        }
    }
    return best;
}

function tabStatus(window, blocks, isUnread) {
    return topRecord(Programs.windowBlockIds(window), blocks || {}, isUnread);
}

// Every tab with activity, newest first within each state.
function entries(sessions, blocks, includeIdle, isUnread) {
    var out = [];
    // A label two sessions share (on different hosts) gets its host too.
    // Without a prototype: a label like "constructor" mustn't find one.
    var counts = Object.create(null);
    for (var k = 0; k < sessions.length; k++) {
        var l = sessions[k].label || "untitled";
        counts[l] = (counts[l] || 0) + 1;
    }
    for (var i = 0; i < sessions.length; i++) {
        var s = sessions[i];
        var windows = s.windows || [];
        for (var j = 0; j < windows.length; j++) {
            var top = tabStatus(windows[j], blocks, isUnread);
            if (!top || (top.record.state === "idle" && !includeIdle))
                continue;
            out.push({
                host: s.host, sessionId: s.session_id,
                // The host first, so cutting a long name short keeps it.
                sessionLabel: counts[s.label || "untitled"] > 1
                    ? (s.host_local ? "This Computer" : (s.host_label || "Remote host")) + " · " + (s.label || "untitled")
                    : (s.label || "untitled"),
                windowId: windows[j].window_id,
                blockId: top.blockId,
                state: top.record.state,
                unread: !!top.unread,
                kind: top.record.kind || "",
                progress: top.record.progress === undefined ? null : top.record.progress,
                message: top.record.msg || top.record.title || "",
                app: top.record.effective_app || top.record.app || "",
                updatedAt: top.record.updated_at || "",
                title: Actions.tabTitle(windows[j], blocks),
                glyphs: Programs.tabGlyphs(windows[j], blocks),
            });
        }
    }
    // Unread rows first, then by state, then newest.
    out.sort(function (a, b) {
        if (a.unread !== b.unread)
            return a.unread ? -1 : 1;
        var r = rank(a.state) - rank(b.state);
        return r !== 0 ? r : (a.updatedAt < b.updatedAt ? 1 : -1);
    });
    return out;
}

function stateLabel(e) {
    if (e.state === "blocked")
        return e.kind === "permission" ? "Needs permission" : e.kind === "question" ? "Has a question"
             : e.kind === "auth" ? "Needs a password" : "Waiting";
    if (e.state === "error") return "Failed";
    if (e.state === "done") return "Done";
    if (e.state === "working") return e.progress !== null ? "Working · " + e.progress + "%" : "Working";
    return "Idle";
}
