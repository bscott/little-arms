import QtQuick
import QtQuick.Effects
import QtQuick.Window
import LittleArms
import "Actions.js" as Actions
import "Programs.js" as Programs

// Lays out the active window's panes from the server's view. Rects in the
// view are fractions of the window, so every pane is placed directly; the
// model is keyed by block id so terminals survive view updates.
//
// Dragging a pane's header moves it. A tiled pane drops onto another pane:
// near an edge it splits there, in the middle the two swap. A floating pane
// moves freely and resizes from its edges. Minimized floating panes wait as
// capsules in a corner of the tab.
Item {
    id: area
    property var view: null
    property var blocks: ({})
    property bool leaderActive: false
    // An overlay owns the keyboard: leave focus where it is.
    property bool inputBlocked: false
    property real fontSize: 13
    // A tab switch is in flight: terminals take no input until it lands.
    property bool inputHeld: false
    signal leaderKey(string text, int key, int modifiers)
    // A tiled pane dropped outside the pane area, in area coordinates.
    signal paneDroppedOutside(string blockId, point p)
    // Where a dragged pane is over the rest of the window, for tab targets.
    signal paneDragMoved(string blockId, point p)
    signal paneDragEnded()
    signal cardRemoved(var card)

    readonly property real gap: Style.gap
    readonly property var activeWindow: {
        if (!view || !view.windows) return null;
        for (let i = 0; i < view.windows.length; i++)
            if (view.windows[i].window_id === view.active_window_id) return view.windows[i];
        return null;
    }
    // Whether a floating pane has a layout to dock into. Rex can't dock into
    // an empty one, which another client can leave behind.
    readonly property int tiledCount: {
        const win = activeWindow;
        const tiled = win ? (win.layers || []).find(l => l.kind === "tiled") : null;
        return tiled ? (tiled.blocks || []).length : 0;
    }
    readonly property bool canDock: tiledCount > 0
    readonly property string focusedBlockId: activeWindow && activeWindow.focused_block_id ? activeWindow.focused_block_id : ""
    readonly property var minimized: {
        const out = [];
        const win = activeWindow;
        if (!win) return out;
        for (const layer of win.layers || [])
            if (layer.kind !== "tiled" && layer.state === "minimized")
                out.push({ layerId: layer.layer_id, blockId: layer.blocks && layer.blocks.length ? layer.blocks[0].block_id : "" });
        return out;
    }

    onViewChanged: sync()
    onActiveWindowChanged: sync()

    function collect(node, layer, layerIndex, floating, out) {
        if (!node) return;
        if (node.block_id) {
            out.push({ blockId: node.block_id, rx: node.rect[0], ry: node.rect[1], rw: node.rect[2], rh: node.rect[3],
                       floating: floating, layerIndex: layerIndex, layerId: layer.layer_id || "",
                       lx: layer.bounds ? layer.bounds[0] : 0, ly: layer.bounds ? layer.bounds[1] : 0,
                       lw: layer.bounds ? layer.bounds[2] : 1, lh: layer.bounds ? layer.bounds[3] : 1 });
        } else if (node.split) {
            collect(node.split.before, layer, layerIndex, floating, out);
            collect(node.split.after, layer, layerIndex, floating, out);
        }
    }

    // A split's border, to drag: its rect and direction, and a block from each
    // side (Rex finds the split from any pair across it).
    readonly property string zoomedBlockId: activeWindow ? (activeWindow.zoomed_block_id || activeWindow.tiled_zoomed_block_id || "") : ""
    // The zoomed pane is a floating one: it fills the area but is still
    // floating, with a floating pane's controls.
    readonly property bool zoomedFloating: {
        if (!zoomedBlockId) return false;
        const l = (activeWindow.layers || []).find(l => (l.blocks || []).some(b => b.block_id === zoomedBlockId));
        return !!l && l.kind !== "tiled";
    }

    function firstLeaf(node) {
        while (node && !node.block_id) node = node.split ? node.split.before : null;
        return node ? node.block_id : "";
    }
    // The share of a subtree that its smallest pane gets along one axis:
    // splits across that axis divide it, splits along it don't.
    function smallestShare(node, horizontal) {
        if (!node || !node.split) return 1;
        const s = node.split;
        if ((s.direction === "horizontal") === horizontal)
            return Math.min(s.ratio * smallestShare(s.before, horizontal),
                            (1 - s.ratio) * smallestShare(s.after, horizontal));
        return Math.min(smallestShare(s.before, horizontal), smallestShare(s.after, horizontal));
    }
    function collectSplits(node, layer, layerIndex, out) {
        if (!node || !node.split) return;
        const s = node.split;
        const horizontal = s.direction === "horizontal";
        out.push({ splitId: s.split_id || "", horizontal: horizontal, ratio: s.ratio,
                   sx: node.rect[0], sy: node.rect[1], sw: node.rect[2], sh: node.rect[3], layerIndex: layerIndex,
                   floating: layer.kind !== "tiled",
                   lx: layer.bounds ? layer.bounds[0] : 0, ly: layer.bounds ? layer.bounds[1] : 0,
                   lw: layer.bounds ? layer.bounds[2] : 1, lh: layer.bounds ? layer.bounds[3] : 1,
                   layerId: layer.layer_id || "", beforeId: firstLeaf(s.before), afterId: firstLeaf(s.after),
                   beforeShare: smallestShare(s.before, horizontal), afterShare: smallestShare(s.after, horizontal) });
        collectSplits(s.before, layer, layerIndex, out);
        collectSplits(s.after, layer, layerIndex, out);
    }

    // A floating layer's live move offset while it's dragged, and until its
    // new bounds arrive, so its dividers move with its cards.
    property var layerOffset: ({})
    // While a split border is dragged (and until its layout lands), panes
    // take each new layout at once instead of animating behind the border.
    property int splitDrags: 0
    // A floating layer's live resize, {dx, dy, dw, dh} on its bounds, while
    // one of its outer edges is dragged and until its new bounds arrive:
    // every pane in it scales with the layer, divider included.
    property var layerResize: ({})
    property var layerResizeRaw: ({})
    function endLayerResize(layerId) {
        resizingLayer = "";
        if (!layerResizeRaw[layerId]) return;
        const next = Object.assign({}, layerResizeRaw);
        delete next[layerId];
        layerResizeRaw = next;
    }
    // Asked before a risky paste, and told of one too big to send; Main
    // shows them.
    property var confirmPaste: (text, go, target, reason) => {}
    property var refusePaste: message => {}
    property var pasteClipboard: target => {}
    property string resizingLayer: ""
    function resizeLayer(layerId, edges, ddx, ddy) {
        const cards = layerCards(layerId);
        if (!cards.length) return;
        const c0 = cards[0];
        const baseW = px(c0.lw, width), baseH = px(c0.lh, height);
        // Each pane keeps at least 160x100, so a split layer's minimum is
        // set by its narrowest and shortest share.
        let shareW = 1, shareH = 1;
        for (const c of cards) {
            shareW = Math.min(shareW, c.rw / Math.max(1e-6, c.lw));
            shareH = Math.min(shareH, c.rh / Math.max(1e-6, c.lh));
        }
        const minW = Math.min(width + gap, 160 / shareW), minH = Math.min(height + gap, 100 / shareH);
        // From the whole drag so far, unclamped, so pointer travel past a
        // limit isn't lost when the pointer comes back.
        const raw = Object.assign({ dx: 0, dy: 0, dw: 0, dh: 0 }, layerResizeRaw[layerId] || {});
        if (edges & 1) { raw.dx += ddx; raw.dw -= ddx; }
        if (edges & 4) raw.dw += ddx;
        if (edges & 2) { raw.dy += ddy; raw.dh -= ddy; }
        if (edges & 8) raw.dh += ddy;
        const rawNext = Object.assign({}, layerResizeRaw);
        rawNext[layerId] = raw;
        layerResizeRaw = rawNext;
        const r = Object.assign({}, raw);
        // The dragged edge stops at the pane area's edge; the opposite edge
        // stays where it is.
        const baseX = px(c0.lx, width), baseY = px(c0.ly, height);
        if ((edges & 1) && baseX + r.dx < 0) { r.dw -= -(baseX + r.dx); r.dx = -baseX; }
        if ((edges & 2) && baseY + r.dy < 0) { r.dh -= -(baseY + r.dy); r.dy = -baseY; }
        if ((edges & 4) && baseX + r.dx + baseW + r.dw > width + gap) r.dw = width + gap - baseX - r.dx - baseW;
        if ((edges & 8) && baseY + r.dy + baseH + r.dh > height + gap) r.dh = height + gap - baseY - r.dy - baseH;
        // Only along the axes the grip moves, and never past where it
        // started: a layer already under its minimum isn't pushed out.
        const floorW = Math.min(minW, baseW), floorH = Math.min(minH, baseH);
        if ((edges & 5) && baseW + r.dw < floorW) { if (edges & 1) r.dx -= floorW - (baseW + r.dw); r.dw = floorW - baseW; }
        if ((edges & 10) && baseH + r.dh < floorH) { if (edges & 2) r.dy -= floorH - (baseH + r.dh); r.dh = floorH - baseH; }
        const next = Object.assign({}, layerResize);
        next[layerId] = r;
        layerResize = next;
        resizingLayer = layerId;
    }
    function clearLayerResize(layerId) {
        if (!layerResize[layerId]) return;
        const next = Object.assign({}, layerResize);
        delete next[layerId];
        layerResize = next;
    }

    function setLayerOffset(layerId, dx, dy) {
        const next = Object.assign({}, layerOffset);
        if (dx === 0 && dy === 0) delete next[layerId]; else next[layerId] = { dx: dx, dy: dy };
        layerOffset = next;
    }

    function sync() {
        const items = [];
        const splits = [];
        const floatLayers = [];
        const win = activeWindow;
        if (win) {
            // A zoomed tiled pane fills the tiled layer and floating panes stay
            // over it; a zoomed floating pane takes the whole area alone.
            const zoomed = win.zoomed_block_id || win.tiled_zoomed_block_id;
            const zoomLayer = zoomed ? (win.layers || []).findIndex(l => (l.blocks || []).some(b => b.block_id === zoomed)) : -1;
            const zoomFloating = zoomLayer >= 0 && win.layers[zoomLayer].kind !== "tiled";
            if (zoomed && zoomFloating) {
                items.push({ blockId: zoomed, rx: 0, ry: 0, rw: 1, rh: 1, floating: false, layerIndex: zoomLayer,
                             layerId: "", lx: 0, ly: 0, lw: 1, lh: 1 });
            } else {
                for (let i = 0; i < win.layers.length; i++) {
                    const layer = win.layers[i];
                    if (layer.state === "minimized") continue;
                    if (zoomed && layer.kind === "tiled") {
                        items.push({ blockId: zoomed, rx: 0, ry: 0, rw: 1, rh: 1, floating: false, layerIndex: i,
                                     layerId: layer.layer_id || "", lx: 0, ly: 0, lw: 1, lh: 1 });
                        continue;
                    }
                    if (layer.kind !== "tiled" && layer.bounds && (layer.blocks || []).length > 0) {
                        floatLayers.push({ layerId: layer.layer_id || "", layerIndex: i,
                                           lx: layer.bounds[0], ly: layer.bounds[1],
                                           lw: layer.bounds[2], lh: layer.bounds[3] });
                    }
                    collect(layer.layout, layer, i, layer.kind !== "tiled", items);
                    collectSplits(layer.layout, layer, i, splits);
                }
                if (zoomed && !items.some(it => it.blockId === zoomed))
                    items.unshift({ blockId: zoomed, rx: 0, ry: 0, rw: 1, rh: 1, floating: false, layerIndex: 0,
                                    layerId: "", lx: 0, ly: 0, lw: 1, lh: 1 });
            }
        }
        const wantedLayers = {};
        for (const fl of floatLayers) wantedLayers[fl.layerId] = true;
        for (let i = floatingLayers.count - 1; i >= 0; i--)
            if (!wantedLayers[floatingLayers.get(i).layerId]) floatingLayers.remove(i);
        for (const fl of floatLayers) {
            let found = -1;
            for (let i = 0; i < floatingLayers.count; i++)
                if (floatingLayers.get(i).layerId === fl.layerId) { found = i; break; }
            if (found < 0) floatingLayers.append(fl);
            else floatingLayers.set(found, fl);
        }
        const wanted = {};
        for (const item of items) wanted[item.blockId] = item;
        // A dragged pane that leaves (another tab shown, or it closed) takes
        // its drag with it, as if the drag were cancelled.
        // The layout changed under a still pointer: find its target again
        // once the panes have moved.
        if (dragging && wanted[dragBlockId]) Qt.callLater(() => { if (area.dragging) area.drop = area.dropFor(area.dragPoint); });
        if (dragBlockId && !wanted[dragBlockId]) {
            const wasDragging = dragging;
            dragging = false;
            dragBlockId = "";
            dragLayerId = "";
            drop = null;
            if (wasDragging) area.paneDragEnded();
        }
        // Dividers keep their delegate across updates (by split id), so one
        // being dragged survives the view updates its own resizes cause.
        const wantedSplits = {};
        for (const sp of splits) wantedSplits[sp.splitId] = true;
        for (let i = dividers.count - 1; i >= 0; i--)
            if (!wantedSplits[dividers.get(i).splitId]) dividers.remove(i);
        for (const sp of splits) {
            let found = -1;
            for (let i = 0; i < dividers.count; i++)
                if (dividers.get(i).splitId === sp.splitId) { found = i; break; }
            if (found < 0) dividers.append(sp);
            else dividers.set(found, sp);
        }
        for (let i = panes.count - 1; i >= 0; i--)
            if (!wanted[panes.get(i).blockId]) panes.remove(i);
        // A request for a pane no longer on screen (another tab or host is
        // shown now) has nothing left to wait for.
        if (pendingFocus !== "" && !wanted[pendingFocus]) {
            pendingFocus = "";
            pendingFocusTimer.stop();
            Qt.callLater(followFocus);
        }
        Qt.callLater(reportArea);
        for (const item of items) {
            let found = -1;
            for (let i = 0; i < panes.count; i++)
                if (panes.get(i).blockId === item.blockId) { found = i; break; }
            if (found < 0) panes.append(item);
            else panes.set(found, item);
        }
    }

    function pasteTarget(blockId, forImage, sourceCard) {
        if (!blockId) return null;
        const card = sourceCard || cardFor(blockId);
        const address = Object.freeze({ host: Workspace.hostKey, session: Workspace.sessionId,
                                        block: blockId, connection: Workspace.hostConnection });
        // A card lost during a clipboard read must not become a no-card fallback.
        return { card, address, withoutCard: !card, displayed: forImage && card && card.displaysConnection(address.connection) };
    }

    // Rex reads up to 1 MiB. Count the JSON-escaped bytes with room for the envelope,
    // including when a remote paste names a block that has no visible card.
    readonly property int maxPasteBytes: 1000000
    function pasteSizeError(s) {
        let n = 0;
        for (let i = 0; i < s.length; i++) {
            const c = s.charCodeAt(i);
            if (c === 0x22 || c === 0x5c || c === 0x08 || c === 0x0c || c === 0x0a || c === 0x0d || c === 0x09) n += 2;
            else if (c < 0x20) n += 6;
            else if (c < 0x80) n += 1;
            else if (c < 0x800) n += 2;
            else if (c >= 0xd800 && c < 0xdc00) { n += 4; i++; }
            else n += 3;
        }
        return n > maxPasteBytes ? "Too big to paste: " + Math.round(n / 1024) + " KB as sent (up to " + Math.floor(maxPasteBytes / 1024) + " KB)" : "";
    }

    // A tiled pane's rect (window fractions) once another pane is taken out
    // of the layout and its split collapses, the way Rex rearranges before a
    // move. Null when the two aren't in the tab's tiled layout.
    function rectWithout(removedId, blockId) {
        const win = activeWindow;
        const layer = win ? (win.layers || []).find(l => l.kind === "tiled") : null;
        if (!layer || !layer.layout) return null;
        const strip = n => {
            if (!n) return null;
            if (n.block_id) return n.block_id === removedId ? null : n;
            if (!n.split) return n;
            const b = strip(n.split.before), a = strip(n.split.after);
            if (!b) return a;
            if (!a) return b;
            return { split: { direction: n.split.direction, ratio: n.split.ratio, before: b, after: a } };
        };
        const rootNode = strip(layer.layout);
        if (!rootNode) return null;
        let found = null;
        const lay = (n, r) => {
            if (n.block_id) { if (n.block_id === blockId) found = r; return; }
            if (!n.split) return;
            const h = n.split.direction === "horizontal", q = n.split.ratio;
            lay(n.split.before, h ? [r[0], r[1], r[2] * q, r[3]] : [r[0], r[1], r[2], r[3] * q]);
            lay(n.split.after, h ? [r[0] + r[2] * q, r[1], r[2] * (1 - q), r[3]]
                                 : [r[0], r[1] + r[3] * q, r[2], r[3] * (1 - q)]);
        };
        lay(rootNode, layer.layout.rect || [0, 0, 1, 1]);
        return found;
    }

    // Whether splitting this pane leaves each half a usable terminal (about
    // 12 columns, or 4 rows plus a header), judged from where the pane sits
    // in the layout: its final size, not a size still animating, and its
    // own space if it's zoomed (Rex unzooms it to split).
    function splitRoom(blockId, name) {
        const c = cardFor(blockId);
        if (!c) return true;
        const f = rectWithout("", blockId);
        const w = f ? px(f[2], area.width) - area.gap : c.width;
        const h = f ? px(f[3], area.height) - area.gap : c.height;
        const cw = c.cellW > 0 ? c.cellW : area.fontSize * 0.62;
        const ch = c.cellH > 0 ? c.cellH : area.fontSize * 1.35;
        const across = !(name === "pane.split.down" || name === "pane.split.up");
        // Each half loses the card's padding (18) and the new gap; going down
        // the new pane brings a header too.
        return across ? (w - area.gap) / 2 - 18 >= 12 * cw
                      : (h - area.gap) / 2 - 18 - 36 >= 4 * ch;
    }

    function cardFor(blockId) {
        for (let i = 0; i < repeater.count; ++i) {
            const c = repeater.itemAt(i);
            if (c && c.blockId === blockId) return c;
        }
        return null;
    }

    function flashCopy(blockId) {
        const c = cardFor(blockId);
        if (c) c.flashCopy();
    }

    function scrollBlockPages(blockId, pages) {
        const c = cardFor(blockId);
        if (c) c.scrollPages(pages);
    }

    function scrollBlockToBottom(blockId) {
        const c = cardFor(blockId);
        if (c) c.scrollToBottom();
    }

    function hasBlock(blockId) {
        for (let i = 0; i < panes.count; i++)
            if (panes.get(i).blockId === blockId) return true;
        return false;
    }

    // Set while a switch hands the keyboard back to a field: the new tab's
    // pane doesn't take it from there.
    property bool holdFocus: false
    function focusActive() {
        if (inputBlocked) return;
        // A pane's menu keeps the keyboard until it closes.
        for (let i = 0; i < repeater.count; i++) {
            const c = repeater.itemAt(i);
            if (c && c.menuOpen) return;
        }
        // The pane asked for, while Rex's view hasn't caught up with it.
        const target = pendingFocus || focusedBlockId;
        for (let i = 0; i < repeater.count; i++) {
            const card = repeater.itemAt(i);
            if (card && card.blockId === target) {
                card.takeFocus();
                return;
            }
        }
    }
    // Rex moved focus: the keyboard follows, unless a switch just handed it
    // to a field (an explicit refocus still goes through).
    // Not from anything outside the panes that has the keyboard (the
    // sidebar filter, the Activity popover): it stays there when Rex moves
    // focus (a pane exiting), and the panes get it back when it lets go.
    function followFocus() {
        if (holdFocus || pendingFocus !== "") return;
        const f = area.Window.activeFocusItem;
        if (f && f !== area.Window.contentItem) {
            let inside = false;
            for (let p = f; p; p = p.parent) if (p === area) { inside = true; break; }
            if (!inside) return;
        }
        focusActive();
    }
    onFocusedBlockIdChanged: {
        if (focusedBlockId === pendingFocus) {
            pendingFocus = "";
            pendingFocusTimer.stop();
        }
        Qt.callLater(followFocus);
    }

    // The pane we last asked Rex to focus, until its view says so. Views
    // in between (an earlier move landing) don't pull the keyboard back,
    // and a move back to the pane Rex still shows focused is still sent:
    // the request before it is on its way.
    property string pendingFocus: ""
    Timer {
        id: pendingFocusTimer
        interval: 1000
        onTriggered: { area.pendingFocus = ""; Qt.callLater(area.followFocus); }
    }
    // `explicit`: a press, which always goes out (a move Rex resolves, like
    // Focus Next, may be on its way without a pending request here).
    // A focus move Rex resolves (Focus Next, a split, a close) supersedes
    // ours: its views are the ones to follow.
    function dropPendingFocus() {
        if (pendingFocus === "") return;
        pendingFocus = "";
        pendingFocusTimer.stop();
    }
    // A terminal got the keyboard without asking (a popup closing gave it
    // back): if it isn't the pane Rex has focused, or the one we asked
    // for, the keyboard goes to that one.
    function focusArrived(blockId) {
        const target = pendingFocus || focusedBlockId;
        if (target !== "" && blockId !== target) Qt.callLater(focusActive);
    }
    function requestFocus(blockId, explicit) {
        if (!explicit && (blockId === pendingFocus || (pendingFocus === "" && blockId === focusedBlockId))) return;
        // A press on the pane Rex shows focused, with nothing of ours on its
        // way: sent (a move Rex resolves may be), but nothing to wait for,
        // so the keyboard keeps following Rex's views.
        if (pendingFocus === "" && blockId === focusedBlockId) {
            Workspace.focusBlock(blockId);
            return;
        }
        // Even back to the pane Rex shows focused now: views of the earlier
        // request are still coming, and mustn't take the keyboard.
        pendingFocus = blockId;
        pendingFocusTimer.restart();
        Workspace.focusBlock(blockId);
    }

    // Drop `key`'s repeats in every terminal until it's released.
    function swallowHeldKey(key) {
        for (let i = 0; i < repeater.count; i++) {
            const c = repeater.itemAt(i);
            if (c) { c.swallowHeldKey(key); return; }
        }
    }

    // For Rex-side checks on a pane that hasn't reported its grid yet.
    // In cells of the panes on screen (their font and pixel snapping), so
    // the estimate needs no pixel ratio.
    function reportArea() {
        for (let i = 0; i < repeater.count; i++) {
            const c = repeater.itemAt(i);
            if (c && c.cellW > 0 && c.cellH > 0) {
                Workspace.setPaneArea((width + gap) / c.cellW, (height + gap) / c.cellH);
                return;
            }
        }
    }
    onWidthChanged: reportArea()
    onHeightChanged: reportArea()

    // The pane next to `blockId` in direction `dir` (left, right, up, down)
    // on screen, in its own layer: the nearest one, or "".
    function neighbourOf(blockId, dir) {
        const c = cardFor(blockId);
        if (!c) return "";
        let best = "", bestGap = Infinity;
        for (let i = 0; i < repeater.count; i++) {
            const o = repeater.itemAt(i);
            if (!o || o === c || !o.visible || o.layerId !== c.layerId || o.floating !== c.floating) continue;
            const across = dir === "left" || dir === "right"
                ? o.y < c.y + c.height && o.y + o.height > c.y
                : o.x < c.x + c.width && o.x + o.width > c.x;
            if (!across) continue;
            const gap = dir === "left" ? c.x - (o.x + o.width) : dir === "right" ? o.x - (c.x + c.width)
                      : dir === "up" ? c.y - (o.y + o.height) : o.y - (c.y + c.height);
            if (gap >= -1 && gap < bestGap) { bestGap = gap; best = o.blockId; }
        }
        return best;
    }

    // Window fractions <-> area pixels. Neighbouring cards sit one gap apart
    // and outer edges are flush with the area, which carries the margin.
    function px(f, extent) { return f * (extent + gap); }
    function frac(p, extent) { return p / (extent + gap); }

    // --- Dragging a tiled pane onto another --------------------------------

    property string dragBlockId: ""
    // The floating layer being dragged, whose cards all follow the pointer.
    property string dragLayerId: ""
    property bool dragging: false
    property point dragStart
    property point dragPoint
    property var drop: null   // { blockId, zone: left|right|up|down|swap, rect }

    function cardAt(p, except) {
        let best = null;
        for (let i = 0; i < repeater.count; i++) {
            const c = repeater.itemAt(i);
            if (!c || c.blockId === except || c.floatingPane) continue;
            if (p.x >= c.x && p.x <= c.x + c.width && p.y >= c.y && p.y <= c.y + c.height) best = c;
        }
        return best;
    }

    // `source` is the dragged pane, never a target of its own drop.
    function dropFor(p, source) {
        const sourceId = source === undefined ? dragBlockId : source;
        // A floating pane over the point is what's under the pointer, and a
        // tiled pane can't drop onto it: no drop, not one on the tile below.
        for (let i = 0; i < repeater.count; i++) {
            const f = repeater.itemAt(i);
            if (f && f.floatingPane && f.visible && f.blockId !== sourceId
                    && p.x >= f.x && p.x <= f.x + f.width && p.y >= f.y && p.y <= f.y + f.height)
                return null;
        }
        const c = cardAt(p, sourceId);
        if (!c) return null;
        const u = (p.x - c.x) / c.width, v = (p.y - c.y) / c.height;
        if (u > 0.3 && u < 0.7 && v > 0.3 && v < 0.7)
            return { blockId: c.blockId, zone: "swap", rect: Qt.rect(c.x, c.y, c.width, c.height) };
        const d = { left: u, right: 1 - u, up: v, down: 1 - v };
        let zone = "left";
        for (const k in d) if (d[k] < d[zone]) zone = k;
        // Dropping on an edge splits that pane, so it needs the same room a
        // split does: about 12 columns or 4 rows (plus a header) per half.
        const cellW = area.fontSize * 0.62, cellH = area.fontSize * 1.35;
        const across = zone === "left" || zone === "right";
        // Where the target will be once the moved pane leaves: Rex removes
        // it first and its split collapses, so the target can grow (a
        // sibling's room, or a whole subtree's). That's the space the split
        // and the preview work from.
        const srcId = source === undefined ? dragBlockId : source;
        const src = cardFor(srcId);
        let box = Qt.rect(c.x, c.y, c.width, c.height);
        if (src && !src.floatingPane && !c.floatingPane) {
            const f = rectWithout(srcId, c.blockId);
            if (f) box = Qt.rect(px(f[0], area.width), px(f[1], area.height),
                                 px(f[2], area.width) - area.gap, px(f[3], area.height) - area.gap);
        }
        const half = (across ? box.width : box.height) / 2;
        if (half < (across ? 12 * cellW + 18 + area.gap : 4 * cellH + 36 + 18 + area.gap))
            return null;
        // The preview shows where the pane will land: half of that space.
        const r = zone === "left" ? Qt.rect(box.x, box.y, box.width / 2, box.height)
                : zone === "right" ? Qt.rect(box.x + box.width / 2, box.y, box.width / 2, box.height)
                : zone === "up" ? Qt.rect(box.x, box.y, box.width, box.height / 2)
                : Qt.rect(box.x, box.y + box.height / 2, box.width, box.height / 2);
        return { blockId: c.blockId, zone: zone, rect: r };
    }

    // The cards of a floating layer (a split floating pane has several):
    // they move as one, since Rex moves the layer.
    function layerCards(layerId) {
        const out = [];
        for (let i = 0; i < repeater.count; ++i) {
            const it = repeater.itemAt(i);
            if (it && it.floating && it.layerId === layerId) out.push(it);
        }
        return out;
    }

    function beginDrag(card, p) {
        dragLayerId = card.floatingPane ? card.layerId : "";
        if (card.floatingPane)
            for (const c of layerCards(card.layerId)) { c.dx0 = c.dx; c.dy0 = c.dy; }
        dragBlockId = card.blockId;
        dragStart = p;
        dragPoint = p;
        dragging = false;
        drop = null;
    }

    function moveDrag(card, p) {
        if (dragBlockId !== card.blockId) return;
        dragPoint = p;
        if (!dragging && Math.hypot(p.x - dragStart.x, p.y - dragStart.y) > 6) dragging = true;
        if (!dragging) return;
        if (card.floatingPane) {
            for (const c of layerCards(card.layerId)) {
                c.dx = c.dx0 + p.x - dragStart.x;
                c.dy = c.dy0 + p.y - dragStart.y;
            }
            setLayerOffset(card.layerId, card.dx, card.dy);
            return;
        }
        drop = dropFor(p);
        area.paneDragMoved(dragBlockId, p);
    }

    function endDrag(card, p) {
        if (dragBlockId !== card.blockId) return;
        const wasDragging = dragging;
        dragging = false;
        dragBlockId = "";
        dragLayerId = "";
        if (!wasDragging) return;
        if (card.floatingPane) {
            card.commitBounds();
            // The rest of the layer holds its offset until the new bounds come.
            for (const c of layerCards(card.layerId)) if (c !== card) c.hold();
            return;
        }
        // Hit-test again: the pane under the pointer may have closed or
        // moved since the last pointer move.
        const target = dropFor(p, card.blockId);
        drop = null;
        if (!target) {
            if (p.x < 0 || p.y < 0 || p.x > width || p.y > height) area.paneDroppedOutside(card.blockId, p);
            area.paneDragEnded();
            return;
        }
        area.paneDragEnded();
        if (target.zone === "swap") {
            Workspace.call("session.swap_blocks", JSON.stringify({ session_id: Workspace.sessionId,
                block_id: card.blockId, other_block_id: target.blockId }));
        } else {
            Workspace.call("session.move_block", JSON.stringify({ session_id: Workspace.sessionId,
                block_id: card.blockId, anchor_block_id: target.blockId,
                direction: target.zone === "left" || target.zone === "right" ? "horizontal" : "vertical",
                side: target.zone === "left" || target.zone === "up" ? "before" : "after" }));
        }
    }

    // Drop the drag without moving anything, as if it never started.
    function cancelDrag(card) {
        if (dragBlockId !== card.blockId) return;
        const wasDragging = dragging;
        dragging = false;
        dragBlockId = "";
        dragLayerId = "";
        drop = null;
        if (card.floatingPane) for (const c of layerCards(card.layerId)) c.settle();
        if (wasDragging) area.paneDragEnded();
    }

    ListModel { id: panes }
    ListModel { id: dividers }
    ListModel { id: floatingLayers }

    // One unified drop shadow per floating layer so split floating windows
    // render as a single window without colliding shadows.
    Repeater {
        model: floatingLayers
        delegate: Item {
            id: flShell
            required property string layerId
            required property int layerIndex
            required property real lx
            required property real ly
            required property real lw
            required property real lh
            readonly property var lres: area.layerResize[layerId] || null
            readonly property var loff: area.layerOffset[layerId] || ({ dx: 0, dy: 0 })
            readonly property bool interacting: (area.dragging && area.dragLayerId === layerId)
                                                || area.resizingLayer === layerId || !!lres
            z: layerIndex * 10 - 1
            x: area.px(lx, area.width) + (lres ? lres.dx : 0) + loff.dx
            y: area.px(ly, area.height) + (lres ? lres.dy : 0) + loff.dy
            width: Math.max(0, area.px(lw, area.width) - area.gap + (lres ? lres.dw : 0))
            height: Math.max(0, area.px(lh, area.height) - area.gap + (lres ? lres.dh : 0))
            Behavior on x { enabled: !Style.reduceMotion && !flShell.interacting; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on y { enabled: !Style.reduceMotion && !flShell.interacting; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on width { enabled: !Style.reduceMotion && !flShell.interacting; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on height { enabled: !Style.reduceMotion && !flShell.interacting; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            RectangularShadow {
                anchors.fill: parent
                radius: Style.radius
                offset.y: 10
                blur: 30
                spread: -4
                color: Qt.rgba(0, 0, 0, Style.t.mode === "light" ? 0.18 : 0.42)
            }
        }
    }

    // The borders between split panes: drag one to move it, as in Rex.
    // While dragging, the new ratio goes to the server every few frames and
    // once more on release; the panes follow the server's layout.
    Repeater {
        model: dividers
        delegate: MouseArea {
            id: div
            required property string splitId
            required property bool horizontal
            required property real ratio
            required property real sx
            required property real sy
            required property real sw
            required property real sh
            required property real lx
            required property real ly
            required property real lw
            required property real lh
            required property int layerIndex
            required property bool floating
            required property string layerId
            // Window fractions to pixels, through the layer's live resize.
            readonly property var lres: area.layerResize[layerId] || null
            readonly property bool inFloating: floating
            readonly property real flX: area.px(lx, area.width) + (lres ? lres.dx : 0)
            readonly property real flY: area.px(ly, area.height) + (lres ? lres.dy : 0)
            readonly property real flW: Math.max(1, area.px(lw, area.width) - area.gap + (lres ? lres.dw : 0))
            readonly property real flH: Math.max(1, area.px(lh, area.height) - area.gap + (lres ? lres.dh : 0))
            function mx(f) {
                if (inFloating) return flX + ((f - lx) / Math.max(1e-6, lw)) * flW;
                const p = area.px(f, area.width);
                if (!lres) return p;
                const L = area.px(lx, area.width), LW = area.px(lw, area.width);
                return L + lres.dx + (p - L) * (LW + lres.dw) / Math.max(1, LW);
            }
            function my(f) {
                if (inFloating) return flY + ((f - ly) / Math.max(1e-6, lh)) * flH;
                const p = area.px(f, area.height);
                if (!lres) return p;
                const L = area.px(ly, area.height), LH = area.px(lh, area.height);
                return L + lres.dy + (p - L) * (LH + lres.dh) / Math.max(1, LH);
            }
            required property string beforeId
            required property string afterId
            // The smallest pane's share of each side along the drag, so a
            // side split again still keeps each of its panes usable.
            required property real beforeShare
            required property real afterShare
            // Where the pointer has put the border, until the server's layout
            // catches up; -1 otherwise.
            property real liveRatio: -1
            // The ratio last sent on release, which the layout has to reach
            // before the border lets go of liveRatio: earlier throttled
            // updates arriving late mustn't pull it back.
            property real finalRatio: -1
            // Where in the grab area the press landed, so the border keeps
            // that point under the pointer instead of jumping to it.
            property real pressOffset: 0
            property point pressAt
            property bool moved: false
            readonly property real shown: liveRatio >= 0 ? liveRatio : ratio
            readonly property real grab: area.gap + 6
            // A floating layer being moved carries its dividers with it.
            readonly property var offset: area.layerOffset[layerId] || ({ dx: 0, dy: 0 })
            z: layerIndex * 10 + 6
            enabled: !area.inputBlocked
            hoverEnabled: true
            preventStealing: true
            cursorShape: horizontal ? Qt.SplitHCursor : Qt.SplitVCursor
            x: (horizontal ? mx(sx + sw * shown) - (inFloating ? 0 : area.gap / 2) - grab / 2 : mx(sx)) + offset.dx
            y: (horizontal ? my(sy) : my(sy + sh * shown) - (inFloating ? 0 : area.gap / 2) - grab / 2) + offset.dy
            width: horizontal ? grab : mx(sx + sw) - mx(sx) - (inFloating ? 0 : area.gap)
            height: horizontal ? my(sy + sh) - my(sy) - (inFloating ? 0 : area.gap) : grab
            function ratioAt(mouse) {
                const p = mapToItem(area, mouse.x, mouse.y);
                // The border's centre is half a grab past the press point's
                // offset into it, and half a gap past where the before pane ends.
                const along = (horizontal ? p.x - offset.dx : p.y - offset.dy) - pressOffset + grab / 2 + (inFloating ? 0 : area.gap / 2);
                const r = horizontal ? (along - mx(sx)) / Math.max(1, mx(sx + sw) - mx(sx))
                                     : (along - my(sy)) / Math.max(1, my(sy + sh) - my(sy));
                // Each side keeps room for a usable terminal: about 12
                // columns across, or 4 rows plus a header down, with the
                // card's padding and the gap. The font's cell is estimated
                // from its size.
                const cellW = area.fontSize * 0.62, cellH = area.fontSize * 1.35;
                const minPx = horizontal ? 12 * cellW + 18 + area.gap : 4 * cellH + 36 + 18 + area.gap;
                const span = Math.max(1, horizontal ? area.px(sw, area.width) : area.px(sh, area.height));
                const lo = minPx / (span * Math.max(0.05, beforeShare));
                const hi = 1 - minPx / (span * Math.max(0.05, afterShare));
                // Both sides fit: anywhere between. They can't both: the
                // border stays where it is rather than squeeze one side.
                if (lo > hi) return ratio;
                return Math.min(hi, Math.max(lo, r));
            }
            function send() {
                Workspace.call("session.resize_pane", JSON.stringify({ session_id: Workspace.sessionId,
                    direction: horizontal ? "horizontal" : "vertical", before_block_id: beforeId,
                    after_block_id: afterId, ratio: liveRatio }));
            }
            Timer { id: throttle; interval: 50; onTriggered: div.send() }
            // Whether this border is holding the panes' animations off.
            property bool holding: false
            function hold(on) {
                if (on === holding) return;
                holding = on;
                area.splitDrags += on ? 1 : -1;
            }
            function letGo() { liveRatio = -1; finalRatio = -1; settle.stop(); hold(false); }
            Component.onDestruction: hold(false)
            onPressed: mouse => {
                moved = false;
                pressAt = Qt.point(mouse.x, mouse.y);
                pressOffset = horizontal ? mouse.x : mouse.y;
            }
            onPositionChanged: mouse => {
                if (!pressed) return;
                // A click isn't a drag: nothing moves until the pointer does,
                // and a click leaves a settling border alone.
                if (!moved && Math.hypot(mouse.x - pressAt.x, mouse.y - pressAt.y) < 3) return;
                if (!moved) {
                    // A new drag: the previous one's timers are done with.
                    throttle.stop();
                    settle.stop();
                    finalRatio = -1;
                    hold(true);
                }
                moved = true;
                liveRatio = ratioAt(mouse);
                if (!throttle.running) throttle.start();
            }
            onReleased: mouse => {
                if (!moved) return;
                throttle.stop();
                liveRatio = ratioAt(mouse);
                finalRatio = liveRatio;
                send();
                // Already there (the last throttled update landed it).
                if (Math.abs(ratio - finalRatio) < 0.002) letGo();
                else settle.restart();
            }
            onCanceled: { throttle.stop(); if (moved) letGo(); moved = false; }
            // Hold the border where it was let go until the layout reaches it.
            onRatioChanged: if (!pressed && finalRatio >= 0 && Math.abs(ratio - finalRatio) < 0.002) letGo()
            Timer { id: settle; interval: 1500; onTriggered: div.letGo() }
            Rectangle {
                anchors.centerIn: parent
                width: div.horizontal ? 2 : parent.width - 16
                height: div.horizontal ? parent.height - 16 : 2
                radius: 1
                color: Style.t.accent
                opacity: div.pressed ? 0.9 : div.containsMouse ? 0.45 : 0
                Behavior on opacity { NumberAnimation { duration: Style.ms(90) } }
            }
        }
    }

    Repeater {
        id: repeater
        model: panes
        onItemRemoved: (index, item) => area.cardRemoved(item)
        delegate: PaneCard {
            id: pane
            required property string blockId
            required property real rx
            required property real ry
            required property real rw
            required property real rh
            required property bool floating
            required property int layerIndex
            required property string layerId
            required property real lx
            required property real ly
            required property real lw
            required property real lh

            // Live offsets while a floating pane is moved or resized, kept
            // until the server's new bounds arrive.
            property real dx: 0
            property real dy: 0
            property real dw: 0
            property real dh: 0
            property real dx0: 0
            property real dy0: 0
            property bool pending: false
            // The whole layer counts while one of its cards is dragged, so none
            // of them animates behind the pointer.
            readonly property bool interacting: (area.dragging && (area.dragBlockId === blockId
                                                  || (floating && area.dragLayerId !== "" && area.dragLayerId === layerId)))
                                                 || pending || resizing
                                                 || (floating && (area.resizingLayer === layerId || !!area.layerResize[layerId]))
            // The layer's live resize, and how much it scales this pane.
            readonly property var lres: floating ? (area.layerResize[layerId] || null) : null
            readonly property real sx: lres ? (area.px(lw, area.width) + lres.dw) / Math.max(1, area.px(lw, area.width)) : 1
            readonly property real sy: lres ? (area.px(lh, area.height) + lres.dh) / Math.max(1, area.px(lh, area.height)) : 1
            property bool resizing: false

            onRxChanged: settle()
            onRyChanged: settle()
            onRwChanged: settle()
            onRhChanged: settle()
            function settle() {
                dx = 0; dy = 0; dw = 0; dh = 0; pending = false;
                if (floating && area.layerOffset[layerId]) area.setLayerOffset(layerId, 0, 0);
                if (floating && area.resizingLayer !== layerId) area.clearLayerResize(layerId);
            }
            function hold() { pending = true; settleTimer.restart(); }

            function commitBounds() {
                const W = area.width, H = area.height;
                // A resize's live bounds, or a move's offsets (`dx`, `dy`).
                const r = area.layerResize[layerId] || { dx: 0, dy: 0, dw: 0, dh: 0 };
                let x = area.px(lx, W) + r.dx + dx, y = area.px(ly, H) + r.dy + dy;
                const ow = area.px(lw, W), oh = area.px(lh, H);
                let w = ow + r.dw, h = oh + r.dh;
                // The minimum only along an axis the drag changed, and never
                // past where it started (as the live preview), so a vertical
                // drag can't widen a narrow layer on release.
                if (r.dw !== 0) w = Math.max(w, Math.min(160, ow));
                if (r.dh !== 0) h = Math.max(h, Math.min(100, oh));
                // Keep it inside the window, as the server requires.
                w = Math.min(w, W + area.gap);
                h = Math.min(h, H + area.gap);
                x = Math.min(Math.max(x, 0), W + area.gap - w);
                y = Math.min(Math.max(y, 0), H + area.gap - h);
                const b = [area.frac(x, W), area.frac(y, H), area.frac(w, W), area.frac(h, H)]
                    .map(v => Math.min(1, Math.max(0, v)));
                if (b[0] + b[2] > 1) b[2] = 1 - b[0];
                if (b[1] + b[3] > 1) b[3] = 1 - b[1];
                pending = true;
                settleTimer.restart();
                Workspace.call("session.resize_layer", JSON.stringify({ session_id: Workspace.sessionId,
                    layer_id: layerId, bounds: b }));
            }
            Timer { id: settleTimer; interval: 1500; onTriggered: pane.settle() }

            paneBlockId: blockId
            info: area.blocks[blockId] || ({})
            focused: blockId === area.focusedBlockId
            floatingPane: floating || (zoomed && area.zoomedFloating)
            zoomed: blockId === area.zoomedBlockId
            // Back to the pane once its menu closes, unless something else
            // took the keyboard meanwhile (the sidebar filter, say).
            onMenuOpenChanged: if (!menuOpen) Qt.callLater(() => {
                const f = area.Window.activeFocusItem;
                for (let p = f; p; p = p.parent) if (p === area) { area.focusActive(); return; }
                if (!f || f === area.Window.contentItem) area.focusActive();
            })
            // Which of this card's edges are its layer's outer edges.
            outerEdges: {
                const e = 0.0005;
                return (rx <= lx + e ? 1 : 0) | (ry <= ly + e ? 2 : 0)
                     | (rx + rw >= lx + lw - e ? 4 : 0) | (ry + rh >= ly + lh - e ? 8 : 0);
            }
            z: layerIndex * 10 + (floating && focused ? 5 : 0)
            fontSize: area.fontSize
            leaderActive: area.leaderActive
            hoverFocus: !area.inputBlocked && !area.dragging
            inputHeld: area.inputHeld
            splitAllowed: name => area.splitRoom(blockId, name)
            requestFocus: (id, explicit) => area.requestFocus(id, explicit)
            focusArrived: id => area.focusArrived(id)
            pasteTarget: forImage => area.pasteTarget(pane.blockId, forImage, pane)
            pasteSizeError: area.pasteSizeError
            confirmPaste: area.confirmPaste
            refusePaste: message => area.refusePaste(message)
            pasteClipboard: area.pasteClipboard
            onCellWChanged: area.reportArea()
            onCellHChanged: area.reportArea()
            canDock: area.canDock
            // Floating the only tiled pane would leave nothing to dock back into.
            canFloat: area.tiledCount > 1
            onLeaderKey: (text, key, modifiers) => area.leaderKey(text, key, modifiers)

            // Floating layers partition their outer box flush without internal
            // gaps so split floating panes form one unified floating window.
            readonly property real flX: area.px(lx, area.width) + (lres ? lres.dx : 0) + dx
            readonly property real flY: area.px(ly, area.height) + (lres ? lres.dy : 0) + dy
            readonly property real flW: Math.max(1, area.px(lw, area.width) - area.gap + (lres ? lres.dw : 0))
            readonly property real flH: Math.max(1, area.px(lh, area.height) - area.gap + (lres ? lres.dh : 0))
            readonly property real flU0: (rx - lx) / Math.max(1e-6, lw)
            readonly property real flU1: (rx + rw - lx) / Math.max(1e-6, lw)
            readonly property real flV0: (ry - ly) / Math.max(1e-6, lh)
            readonly property real flV1: (ry + rh - ly) / Math.max(1e-6, lh)

            x: floating ? flX + Math.round(flU0 * flW) : area.px(rx, area.width) + dx
            y: floating ? flY + Math.round(flV0 * flH) : area.px(ry, area.height) + dy
            width: floating ? Math.max(1, Math.round(flU1 * flW) - Math.round(flU0 * flW)) : area.px(rw, area.width) - area.gap + dw
            height: floating ? Math.max(1, Math.round(flV1 * flH) - Math.round(flV0 * flH)) : area.px(rh, area.height) - area.gap + dh
            opacity: area.dragging && area.dragBlockId === blockId && !floating ? 0.45 : 1

            onHeaderPressed: p => { dx0 = dx; dy0 = dy; area.beginDrag(pane, p); }
            onHeaderDragged: p => area.moveDrag(pane, p)
            onHeaderReleased: p => area.endDrag(pane, p)
            onHeaderCanceled: area.cancelDrag(pane)
            onResizeCanceled: { resizing = false; area.endLayerResize(layerId); area.clearLayerResize(layerId); settle(); }
            onResizeDragged: (edges, ddx, ddy) => {
                resizing = true;
                area.resizeLayer(layerId, edges, ddx, ddy);
            }
            onResizeReleased: { resizing = false; area.endLayerResize(layerId); commitBounds(); }

            Behavior on x { enabled: !Style.reduceMotion && !pane.interacting && area.splitDrags === 0; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on y { enabled: !Style.reduceMotion && !pane.interacting && area.splitDrags === 0; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on width { enabled: !Style.reduceMotion && !pane.interacting && area.splitDrags === 0; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on height { enabled: !Style.reduceMotion && !pane.interacting && area.splitDrags === 0; NumberAnimation { duration: Style.ms(140); easing.type: Easing.OutCubic } }
            Behavior on opacity { NumberAnimation { duration: Style.ms(100) } }
        }
    }

    // Where a dragged pane will land.
    Rectangle {
        id: dropHint
        visible: area.dragging && area.drop !== null
        z: 900
        x: area.drop ? area.drop.rect.x + 4 : 0
        y: area.drop ? area.drop.rect.y + 4 : 0
        width: area.drop ? area.drop.rect.width - 8 : 0
        height: area.drop ? area.drop.rect.height - 8 : 0
        radius: Math.max(0, Style.radius - 4)
        color: Qt.alpha(Style.t.accent, 0.18)
        border.width: 2
        border.color: Qt.alpha(Style.t.accent, 0.8)
        Behavior on x { NumberAnimation { duration: Style.ms(90); easing.type: Easing.OutCubic } }
        Behavior on y { NumberAnimation { duration: Style.ms(90); easing.type: Easing.OutCubic } }
        Behavior on width { NumberAnimation { duration: Style.ms(90); easing.type: Easing.OutCubic } }
        Behavior on height { NumberAnimation { duration: Style.ms(90); easing.type: Easing.OutCubic } }
        Text {
            anchors.centerIn: parent
            visible: area.drop && area.drop.zone === "swap"
            text: "Swap"
            color: Style.t.text
            font.family: Style.uiFont
            font.pixelSize: 13
            font.weight: Font.Medium
        }
    }

    // A small capsule that follows the pointer while a tiled pane is dragged.
    Rectangle {
        id: ghost
        readonly property var info: area.blocks[area.dragBlockId] || ({})
        visible: area.dragging && !!area.dragBlockId && !(repeater.count && ghost.isFloating)
        readonly property bool isFloating: {
            for (let i = 0; i < repeater.count; i++) {
                const c = repeater.itemAt(i);
                if (c && c.blockId === area.dragBlockId) return c.floatingPane;
            }
            return false;
        }
        z: 1000
        x: area.dragPoint.x + 12
        y: area.dragPoint.y + 10
        height: 30
        width: Math.min(240, ghostRow.implicitWidth + 24)
        radius: Style.capsule(30)
        color: Style.t.container
        border.width: 1
        border.color: Style.t.popoverBorder
        Row {
            id: ghostRow
            anchors.verticalCenter: parent.verticalCenter
            x: 10
            spacing: 7
            ProgramIcon { anchors.verticalCenter: parent.verticalCenter; size: 17
                program: ghost.info.program || ""; title: ghost.info.title || "" }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, 190)
                elide: Text.ElideRight
                text: Actions.displayTitle(ghost.info) || "shell"
                textFormat: Text.PlainText
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 13
                renderType: Text.NativeRendering
            }
        }
    }

    // Minimized floating panes, as capsules in a corner of the tab.
    // The capsules scroll sideways inside the pane area once even their
    // icon-only size doesn't fit, so none spills over the sidebar or off the
    // window. The view is taller than the capsules to leave their shadows
    // room.
    Flickable {
        id: taskbarView
        readonly property bool rightSide: taskbar.corner.indexOf("right") >= 0
        readonly property real shadowRoom: 14
        z: 800
        width: Math.min(taskbar.width, Math.max(0, area.width - 20))
        height: 32 + 2 * shadowRoom
        contentWidth: taskbar.width
        contentHeight: height
        flickableDirection: Flickable.HorizontalFlick
        interactive: contentWidth > width
        boundsBehavior: Flickable.StopAtBounds
        clip: contentWidth > width
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        anchors.topMargin: 10 - shadowRoom
        anchors.bottomMargin: 10 - shadowRoom
        anchors.right: rightSide ? parent.right : undefined
        anchors.left: taskbar.corner.indexOf("left") >= 0 ? parent.left : undefined
        anchors.bottom: taskbar.corner.indexOf("bottom") >= 0 ? parent.bottom : undefined
        anchors.top: taskbar.corner.indexOf("top") >= 0 ? parent.top : undefined
        // A right-hand row starts scrolled to its right end, by the corner.
        function settle() { contentX = rightSide ? Math.max(0, contentWidth - width) : 0; }
        onContentWidthChanged: settle()
        onWidthChanged: settle()
        onRightSideChanged: settle()
        WheelHandler {
            enabled: taskbarView.interactive
            onWheel: event => {
                const d = event.angleDelta.x !== 0 ? event.angleDelta.x : event.angleDelta.y;
                taskbarView.contentX = Math.max(0, Math.min(taskbarView.contentWidth - taskbarView.width,
                                                            taskbarView.contentX - d / 2));
            }
        }

        Row {
            id: taskbar
            readonly property string corner: Prefs.floatingTaskbarCorner || "bottom-right"
            // Each capsule's share of the pane area's width; past the 36 px
            // icon-only size the row scrolls instead.
            readonly property real fitWidth: {
                const n = Math.max(1, area.minimized.length);
                return (area.width - 20 - spacing * (n - 1)) / n;
            }
            y: taskbarView.shadowRoom
            spacing: 6
            layoutDirection: corner.indexOf("right") >= 0 ? Qt.RightToLeft : Qt.LeftToRight

            Repeater {
                model: area.minimized
                delegate: Rectangle {
                    id: chip
                    required property var modelData
                    readonly property var info: area.blocks[modelData.blockId] || ({})
                    // The widest this one may be: 220, or its share of the row.
                    readonly property real maxW: Math.max(36, Math.min(220, taskbar.fitWidth))
                    height: 32
                    width: Math.min(maxW, chipRow.implicitWidth + 22)
                    radius: Style.capsule(32)
                    color: chipMouse.containsMouse ? Style.t.containerActive : Style.t.container
                    border.width: 1
                    border.color: Style.t.popoverBorder
                    RectangularShadow {
                        z: -1
                        anchors.fill: parent
                        radius: parent.radius
                        offset.y: 4
                        blur: 14
                        color: Qt.rgba(0, 0, 0, 0.35)
                    }
                    Row {
                        id: chipRow
                        anchors.verticalCenter: parent.verticalCenter
                        x: 8
                        spacing: 7
                        ProgramIcon { anchors.verticalCenter: parent.verticalCenter; size: 19
                            program: chip.info.program || ""; title: chip.info.title || "" }
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            // What's left after the icon and padding (8 + 19 + 7 + 14).
                            width: Math.max(0, Math.min(implicitWidth, 170, chip.maxW - 48))
                            visible: width > 12
                            elide: Text.ElideRight
                            text: Actions.displayTitle(chip.info) || "shell"
                            textFormat: Text.PlainText
                            color: Style.t.text
                            font.family: Style.uiFont
                            font.pixelSize: 13
                            renderType: Text.NativeRendering
                        }
                    }
                    MouseArea {
                        id: chipMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                        onClicked: mouse => {
                            if (mouse.button === Qt.MiddleButton) {
                                // As Close Pane, so Undo Close knows its host.
                                Nav.run("pane.close", { block_id: chip.modelData.blockId });
                                return;
                            }
                            Workspace.call("session.set_layer_state", JSON.stringify({ session_id: Workspace.sessionId,
                                layer_id: chip.modelData.layerId, state: "normal", focus: true }));
                        }
                    }
                }
            }
        }
    }
}
