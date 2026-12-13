const assert = require('assert/strict');
const {env} = require('./clipboard-qml');
const reply = message => ['rpc', 'host', 'client.reply', message ? {call_id: '123', error: {code: 'refused', message}} : {call_id: '123', result: null}];
const kinds = c => c.events.map(e => e[0]);

for (const [connection, display] of [['7:1', '7:1'], ['7:1', ''], ['', '']]) {
  const c = env(); c.Workspace.hostConnection = connection; c.displayed = display;
  c.clipboardImage.prepareClipboardImage = (_, allow) => {assert.equal(allow, !!display); return false};
  c.keyboard(); c.menu()();
  c.clipboardImage.prepareClipboardImage = () => assert.fail('text-only route inspected images');
  c.performPaste(); c.primary(); c.middle('selection');
  assert.deepEqual(c.events, ['typed', 'paste', 'typed'].map(k => [k, 'block', 'plain'])
    .concat([reply(), ['typed', 'block', 'selection'], ['paste', 'block', 'selection']]));
}
for (const [text, bracketed, reason] of [['a\rb', false, 'lines'], ['a\nb', true, ''],
                                        ['a\x1b[201~b', true, 'marker'], ['a\x1b[201~b', false, '']]) {
  for (const origin of ['keyboard', 'menu', 'remote', 'primary', 'middle']) {
    const c = env(); c.displayed = ''; c.text = text; c.bracketed = bracketed; // A live raw-VT fallback.
    c.clipboardProbe.primaryText = () => text;
    const rpc = origin === 'remote' ? [reply()] : [];
    if (origin === 'keyboard') c.keyboard(); else if (origin === 'menu') c.menu()();
    else {
      c.clipboardImage.prepareClipboardImage = () => assert.fail('text-only route inspected images');
      if (origin === 'remote') c.performPaste(); else if (origin === 'primary') c.primary(); else c.middle(text);
    }
    assert.equal(c.pasteConfirm.open, !!reason);
    if (reason) {
      assert.equal(c.pasteConfirm.reason, reason); assert.deepEqual(c.events, rpc);
      c.keyboardBlockId = c.panes.focusedBlockId = 'other'; // Approval still addresses the original pane.
      c.pasteConfirm.finish(true, 13);
      assert.deepEqual(c.events, [...rpc, ['held', 13, 0], ['paste', 'block', text]]);
    } else assert.deepEqual(c.events, [[['menu', 'middle'].includes(origin) ? 'paste' : 'typed', 'block', text], ...rpc]);
  }
}
{
  const c = env(); c.text = '\\'.repeat(500001); c.menu()();
  assert.deepEqual(kinds(c), ['refuse']); // Escaped bytes exceed the wire limit.
}
{
  const c = env(); c.displayed = ''; const menu = c.menu(); c.displayed = '7:1'; c.text = 'a\nb'; c.bracketed = true;
  menu(); assert.deepEqual(c.events, [['paste', 'block', c.text]], 'menu text checks the live paste mode');
  c.clipboardImage.prepareClipboardImage = (_, allow) => { assert(!allow); return true; };
  menu(); assert.deepEqual(kinds(c), ['paste', 'lost'], 'a new display cannot authorize a menu image paste');
}
console.log('PASS: ordinary shortcut/menu/remote/primary routing, wire size, and both paste modes');

for (const change of [c => c.Workspace.hostKey = 'other', c => c.Workspace.sessionId = 'other',
                       c => c.Workspace.hostConnection = '7:2', c => c.currentCard = {blockId: 'block'}]) {
  const c = env(); c.middle('a\nb'); change(c); c.pasteConfirm.finish(true, 13);
  assert.deepEqual(kinds(c), ['held', 'lost'], 'ordinary confirmation still requires its original pane');
}
{
  const c = env(), menu = c.menu(); c.Workspace.hostConnection = '7:2';
  c.clipboardImage.prepareClipboardImage = () => assert.fail('stale menu read clipboard');
  menu(); assert.deepEqual(kinds(c), ['lost']);
}
{
  const c = env(); let reads = 0;
  c.clipboardImage.prepareClipboardImage = () => assert.fail('remote/primary inspected images');
  c.clipboardProbe.clipboardText = () => { reads++; return c.text; };
  const owner = {host: 'host', host_online: true, session_id: 'other', windows: [{block_ids: ['background']}]};
  c.sessions = [owner];
  c.performPaste('background', 'other'); assert.deepEqual(c.events, [['typed', 'background', 'plain'], reply()]);
  for (const text of ['a\nb', 'end\x1b[201~']) {
    c.events.length = 0; c.text = text; c.performPaste('background');
    assert.deepEqual(kinds(c), ['refuse', 'rpc']); assert.match(c.events[0][1], /visible/);
    assert.deepEqual(c.events[1], reply(c.events[0][1])); assert(!c.pasteConfirm.open);
  }
  c.events.length = 0; c.text = '\\'.repeat(500001); c.performPaste('background');
  assert.deepEqual(kinds(c), ['refuse', 'rpc']); assert.match(c.events[0][1], /Too big/);
  assert.deepEqual(c.events[1], reply(c.events[0][1])); assert(!c.pasteConfirm.open);
  assert.equal(reads, 4); // One receipt per request, even when the card is missing.
  for (const [listed, id, session] of [
    [[], 'unknown', 'other'], [[owner], 'background', 'wrong'], [[{...owner, host: 'elsewhere'}], 'background', 'other'],
    [[owner, {...owner, host: 'duplicate'}], 'background', 'other'], [[{...owner, host_online: false}], 'background', 'other'],
    [[owner], 'block', 'other'] // Same ID as a visible card, but explicitly addressed to another session.
  ]) {
    c.events.length = 0; c.sessions = listed; c.text = 'plain'; c.performPaste(id, session);
    assert.deepEqual(kinds(c), ['lost', 'rpc']); assert.deepEqual(c.events[1], reply(c.events[0][2]));
  }
  c.currentCard = null; c.events.length = 0; c.primary(); assert.deepEqual(c.events, [['typed', 'block', 'selection']]);
}
for (const read of ['prepareClipboardImage', 'clipboardText', 'primaryText', 'bracketedPaste']) {
  const c = env(); c.text = 'a\nb';
  if (read === 'bracketedPaste') c.term.bracketedPaste = () => { c.Workspace.hostConnection = '7:2'; return false; };
  else (read === 'prepareClipboardImage' ? c.clipboardImage : c.clipboardProbe)[read] = () => {
    c.currentCard = {blockId: 'block'}; return read === 'prepareClipboardImage' ? false : 'a\nb';
  };
  if (read === 'prepareClipboardImage') c.clipboardProbe.clipboardText = () => assert.fail('read after stale probe');
  if (read === 'primaryText') c.primary(); else c.menu()();
  assert.deepEqual(kinds(c), ['lost']); assert(!c.pasteConfirm.open);
}
{
  const c = env(); c.clipboardProbe.clipboardText = () => {c.middle('a\nb'); return 'plain'};
  c.performPaste(); assert(c.pasteConfirm.open); assert.deepEqual(c.events, [reply('A paste is awaiting a decision.')]);
  c.currentCard = null; c.pasteConfirm.finish(true, 13); assert.deepEqual(kinds(c), ['rpc', 'held', 'lost']);
}
{
  const c = env(); c.image = true; c.displayed = ''; c.keyboard(); assert.deepEqual(kinds(c), ['lost']);
}
{
  const c = env(); c.middle('a\nb'); assert(c.pasteConfirm.open);
  c.clipboardProbe.clipboardText = () => assert.fail('competing remote paste read clipboard'); c.performPaste();
  assert.deepEqual(c.events, [reply('A paste is awaiting a decision.')]);
  c.pasteConfirm.finish(false);
  c.clipboardImage.prepareClipboardImage = () => {c.middle('a\nb'); return true}; c.keyboard();
  assert(c.pasteConfirm.open && !c.pendingImageTarget && !c.imagePasteToken); assert.deepEqual(kinds(c), ['rpc']);
}
console.log('PASS: remote dispatch/refusal, stale targets, replacement during reads, image display checks and competing pastes');
