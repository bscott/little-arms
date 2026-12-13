const vm = require('vm'), assert = require('assert/strict');
const {env, qml, method, prepareTimeoutMs} = require('./clipboard-qml');
const noticeSource = qml('LinkNotice');
const uncertain = 'May already be pasted. Check the terminal before retrying.';
const notices = new vm.Script(['show', 'progress', 'imageResult', 'uncertain'].map(k => method(noticeSource, k)).join('\n'));
const timer = () => ({running: false, stop() { this.running = false }, restart() { this.running = true }});
function imageEnv() {
  const c = env(); c.image = true;
  c.linkNotice = vm.createContext({Accessible: {announce() {}}, hideTimer: timer(), copiedTimer: timer()});
  notices.runInContext(c.linkNotice);
  return c;
}
const bytes = Buffer.from([0, 0xff, 0x80]);
const deliver = (c, token, error = '') => c.ready(token, 'clip.png', bytes, error);
const uploads = c => c.events.filter(e => e[0] === 'image');
const upload = (token, revision) => ['image', token, 'host', 'session', 'block', '7:1', revision, 'clip.png', bytes];
function prepare(c) {
  c.keyboard(); assert(c.preparingImage && c.imagePasteToken); return c.imagePasteToken;
}
{
  const c = imageEnv(), original = c.card.pasteTarget(true);
  c.panes.pasteTarget = () => original;
  c.clipboardImage.prepareClipboardImage = (_, allow) => {
    assert(allow); c.view.revision++; c.panes.focusedBlockId = 'other'; original.address = {...original.address, block: 'other'}; return true;
  };
  const token = prepare(c), n = c.linkNotice;
  assert.deepEqual(c.events, []); assert.equal(n.message, 'Preparing clipboard image.'); assert(n.detailed && !n.hideTimer.running);
  deliver(c, 'stale'); c.onImagePasteStatus('stale', 'error', 'stale');
  assert(c.preparingImage); assert.deepEqual(c.events, []);
  deliver(c, token); deliver(c, token); deliver(c, token, 'late error');
  assert.deepEqual(c.events, [upload(token, '17')]); assert.equal(c.imagePasteToken, token); assert(!c.preparingImage);
  c.onImagePasteStatus(token, 'uploading', 'Uploading image to the terminal.'); assert.equal(n.message, 'Uploading image to the terminal.');
  c.onImagePasteStatus(token, 'success', 'Image uploaded to the terminal.'); assert.equal(n.message, 'Image uploaded to the terminal.');
  assert.equal(c.imagePasteToken, ''); assert(n.detailed && !n.failed && n.hideTimer.running);
}
for (const [view, focus, expected] of [
  ...[0, Number.MAX_SAFE_INTEGER].map(n => [{session_id: 'session', revision: n}, 'block', String(n)]),
  ...[undefined, null, '17', -1, 1.5, Number.MAX_SAFE_INTEGER + 1].map(n => [{session_id: 'session', revision: n}, 'block', 'invalid']),
  [null, 'block', 'invalid'], [{session_id: 'other', revision: 9}, 'block', 'invalid'],
  [{session_id: 'session', revision: 9}, 'other', 'invalid']
]) {
  const c = imageEnv(); c.view = view; c.panes.focusedBlockId = focus;
  c.clipboardImage.prepareClipboardImage = () => { c.view = {session_id: 'session', revision: 21}; c.panes.focusedBlockId = 'block'; return true };
  const token = prepare(c); deliver(c, token); assert.deepEqual(uploads(c), [upload(token, expected)]);
}
for (const key of ['hostKey', 'sessionId']) {
  const c = imageEnv(); c.Workspace[key] = '';
  c.clipboardImage.prepareClipboardImage = (_, allow) => { assert(!allow); return true; };
  c.keyboard(); assert(!c.preparingImage); assert.deepEqual(c.events, []); assert.match(c.linkNotice.message, /original terminal/);
}
for (const [menu, focus, expected] of [[true, 'other', ''], [false, 'block', '17'], [false, 'other', 'invalid']]) {
  const c = imageEnv(); c.panes.focusedBlockId = focus;
  c.clipboardImage.prepareClipboardImage = () => { c.view.revision++; c.panes.focusedBlockId = 'other'; return true; };
  if (menu) c.menu()(); else c.keyboard();
  assert(c.preparingImage); assert.equal(c.linkNotice.message, 'Preparing clipboard image.'); assert.deepEqual(uploads(c), []);
  const token = c.imagePasteToken; deliver(c, token); assert.deepEqual(uploads(c), [upload(token, expected)]);
}
console.log('PASS: one post-capture call, gesture-time typed revision, explicit menu, stale and duplicate results');

function awayAndBack(c, key) {
  if (key === 'card') { c.currentCard = null; c.itemRemoved(0, c.card); c.currentCard = c.card; return; }
  const changed = {hostKey: c.onHostKeyChanged, sessionId: c.onSessionIdChanged, hostConnection: c.onHostConnectionChanged}[key];
  const original = c.Workspace[key]; c.Workspace[key] = ''; changed(); c.Workspace[key] = original; changed();
}
for (const key of ['hostKey', 'sessionId', 'hostConnection', 'card']) {
  for (const stage of ['probe', 'preparing', 'dispatched']) {
    const c = imageEnv(); let token;
    c.clipboardImage.prepareClipboardImage = t => {
      token = t; if (stage === 'probe') awayAndBack(c, key); return true;
    };
    c.keyboard();
    if (stage === 'dispatched') deliver(c, token);
    if (stage !== 'probe') awayAndBack(c, key);
    deliver(c, token); c.timeout();
    if (stage === 'dispatched') {
      assert.deepEqual(c.events, [upload(token, '17')]); assert.equal(c.imagePasteToken, token);
      c.onImagePasteStatus(token, 'uncertain', uncertain); assert.match(c.linkNotice.message, /Check the terminal before retrying/);
    } else {
      assert.deepEqual(c.events, []);
      assert.match(c.linkNotice.message, /original terminal/); assert.equal(c.imagePasteToken, '');
    }
  }
}
{
  const c = imageEnv(), token = prepare(c); c.itemRemoved(1, {}); assert(c.preparingImage);
  c.displayed = ''; deliver(c, token); assert.deepEqual(c.events, []); assert.match(c.linkNotice.message, /original terminal/);
}
{
  const c = imageEnv(), late = prepare(c); assert.equal(prepareTimeoutMs, 90000);
  c.timeout(); assert.equal(c.imagePasteToken, ''); assert.equal(c.linkNotice.message, 'Clipboard image preparation timed out.');
  const next = prepare(c); deliver(c, late); assert.equal(c.imagePasteToken, next); assert(c.preparingImage);
  const literal = 'Another clipboard image is still being prepared.';
  deliver(c, next, literal); deliver(c, next); assert.equal(c.linkNotice.message, literal); assert(c.linkNotice.failed);
  assert(!c.imagePasteToken && !c.preparingImage); assert.deepEqual(c.events, []);
  const other = prepare(c); deliver(c, other, 'A new local <capture> diagnostic.');
  assert.equal(c.linkNotice.message, 'A new local <capture> diagnostic.'); assert.deepEqual(c.events, []);
}
console.log('PASS: irreversible loss before dispatch, native error, 90s timeout and late callbacks');

for (const [state, image] of [['uncertain', true], ['success', true], ['error', true], ['uncertain', false]]) {
  const c = imageEnv(), previous = prepare(c); deliver(c, previous); let late;
  c.clipboardImage.prepareClipboardImage = (t, allow) => {
    late = t; assert.equal(allow, false); c.onImagePasteStatus(previous, state, state === 'uncertain' ? uncertain : 'Previous result'); return image;
  };
  c.keyboard(); deliver(c, late, 'late'); assert.equal(c.imagePasteToken, '');
  assert.deepEqual(uploads(c), [upload(previous, '17')]);
  if (!image) assert.deepEqual(c.events[1], ['typed', 'block', 'plain']);
  if (state === 'uncertain') { assert.match(c.linkNotice.message, /May already be pasted.*Check the terminal before retrying/); assert(!c.linkNotice.hideTimer.running); }
  else assert.equal(c.linkNotice.message, 'Previous result');
}
{
  const c = imageEnv(), token = prepare(c); c.keyboard(); assert.match(c.linkNotice.message, /in progress/);
  c.image = false; c.keyboard(); assert.deepEqual(c.events, [['typed', 'block', 'plain']]); assert.equal(c.imagePasteToken, token);
}
for (const nested of ['image', 'text', 'remote']) {
  const c = imageEnv(); let probes = 0, outer;
  c.clipboardImage.prepareClipboardImage = (token, allow) => {
    if (++probes === 1) { outer = token; assert(allow); if (nested === 'remote') c.performPaste(); else c.keyboard(); return true; }
    assert(!allow); return nested === 'image';
  };
  assert.equal(prepare(c), outer); deliver(c, outer); assert.deepEqual(uploads(c), [upload(outer, '17')]);
  assert.equal(probes, nested === 'remote' ? 1 : 2);
  if (nested !== 'image') assert.deepEqual(c.events[0], ['typed', 'block', 'plain']);
}
{
  const c = imageEnv(); c.clipboardImage.prepareClipboardImage = () => {throw Error('probe failed')};
  assert.throws(() => c.keyboard(), /probe failed/); assert(!c.pendingImageTarget && !c.imagePasteProbing);
  c.clipboardImage.prepareClipboardImage = () => true;
  const send = c.Workspace.uploadImage;
  c.Workspace.uploadImage = (...args) => { send(...args); deliver(c, args[0]); c.onImagePasteStatus(args[0], 'error', 'Invalid image paste target.'); };
  const token = prepare(c), displayed = c.term.displaysConnection;
  c.term.displaysConnection = id => { c.term.displaysConnection = displayed; deliver(c, token); return displayed(id); };
  deliver(c, token); assert.deepEqual(uploads(c), [upload(token, '17')]);
  assert(!c.imagePasteToken); assert.equal(c.linkNotice.message, 'Invalid image paste target.');
}
console.log('PASS: reentrant and busy probes preserve previous results, text routing and synchronous status');
