// Run the desktop handlers with the same QML method loader as the paste tests.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const {qml, method} = require('./clipboard-qml');
const main = qml('Main');
const handlers = new vm.Script([
  'requestedLink', 'isStandardScheme', 'isTrustedScheme', 'handleLinkKey',
  'openPendingExternalLink', 'cancelPendingExternalLink', 'showQuick', 'openLinkedSession',
].map(name => method(main, name)).join('\n'));

function window() {
  const context = vm.createContext({
    Qt: {Key_Return: 1, Key_Enter: 2, Key_Escape: 3, NoModifier: 0, KeypadModifier: 8},
    Workspace: {sessionId: 'session:1234', hostKey: 'a', callHost() {}},
    Prefs: {remoteControl: true, terminalCustomSchemeLinks: 'ask', sync() {}},
    Remote: {
      host: key => ({key, connection: '1', state: 'online', status: {host_id: key}}),
      hostName: h => h.key, request: () => context.opens++,
    },
    Nav: {holdKey() {}, switchSession: (id, host) => context.target = [id, host]},
    linkDeadline: {restart() {}, stop() {}}, linkTimeout: {stop() {}}, linkNotice: {failure() {}},
    opens: 0, modalOpen: false, pendingExternalLink: '', pendingLinkDecision: null,
    visible: true, visibility: 2, Window: {Minimized: 1},
    refocus() {}, placeQuick() {}, show() {}, raise() {}, requestActivate() {},
  });
  context.root = context;
  handlers.runInContext(context);
  return context;
}

for (const url of ['file:///notes.txt', 'example://document']) {
  const w = window();
  const key = (key, modifiers = 0) => {
    const event = {key, modifiers};
    w.handleLinkKey(event);
    assert(event.accepted);
  };
  const request = {args: {url}, call_id: 'open', connection: '1'};
  w.requestedLink('b', request, true);
  key(w.Qt.Key_Return);
  key(w.Qt.Key_Enter, w.Qt.KeypadModifier);
  assert.equal(w.opens, 0);
  assert.equal(w.pendingExternalLink, url);
  key(w.Qt.Key_Escape);
  assert.equal(w.pendingExternalLink, '');
  assert.equal(w.opens, 0);
  w.requestedLink('b', request, true);
  w.openPendingExternalLink(false); // explicit Open button
  assert.equal(w.opens, 1);
  w.requestedLink('a', {args: {url}, connection: '1'}, false);
  key(w.Qt.Key_Return);
  assert.equal(w.opens, 2);
}

for (const value of [false, true, 'false', 'true']) {
  const w = window();
  w.startedQuickHost = 'local';
  w.Prefs.value = (key, fallback) => key === 'quickHideOnBlur' ? value : fallback;
  w.showQuick();
  assert.equal(w.Prefs.quickHideOnBlur, String(value) === 'true');
}

{
  const w = window();
  w.sessions = ['a', 'b'].map(host => ({host, session_id: w.Workspace.sessionId}));
  w.pendingSessionLink = 'rex://session/session%3A1234?host=b';
  w.openLinkedSession();
  assert.deepEqual(w.target, ['session:1234', 'b']);
}
// Rename Tab… in a tab's menu renames that tab, not the one showing.
{
  const palette = qml('CommandPalette');
  const rename = (sessionId, windowId, closed) => {
    const tab = (id, label) => ({window_id: id, label});
    const sessions = [
      {host: 'a', host_online: true, session_id: 's1', active_window_id: 'w1', windows: [tab('w1', 'shell'), tab('w2', 'logs')]},
      {host: 'b', host_online: true, session_id: 's2', active_window_id: 'w3', windows: [tab('w3', 'build')]},
    ];
    const sent = [];
    const query = {text: '', selectAll() {}, forceActiveFocus() {}};
    const commandPalette = vm.createContext({
      Workspace: {hostKey: 'a', runAction: (name, args) => sent.push([name, JSON.parse(args)])},
      Actions: {windowLabel: w => w ? w.label : ''},
      sessions, currentSessionId: 's1', targetSessionId: '', targetWindowId: '', query, rebuild() {}, hide() {},
    });
    Object.defineProperty(commandPalette, 'inputPage', {get: () => commandPalette.page === 'rename-tab'});
    vm.runInContext(['sessionById', 'currentSession', 'activeWindow', 'show', 'activate']
      .map(name => method(palette, name)).join('\n'), commandPalette);
    const main = vm.createContext({
      Desktop: {quick: false}, Actions: {}, topBar: {closeActivity() {}}, commandPalette, Nav: {},
    });
    vm.runInContext(method(qml('Main'), 'run'), main);
    const nav = vm.createContext({Nav: {run: (name, args) => main.run(name, args)}});
    vm.runInContext(method(qml('Nav'), 'openTabMenu'), nav);
    const menu = {openAt() {}};
    nav.openTabMenu(menu, null, {x: 0, y: 0}, sessions, sessionId, windowId);
    if (closed) sessions[0].windows.pop();
    menu.items.find(item => item.title === 'Rename Tab…').run();
    const was = query.text;
    query.text = 'new name';
    commandPalette.activate(-1);
    assert.deepEqual(sent, [['client.tab.rename', {session_id: sessionId, window_id: windowId, label: 'new name'}]]);
    return was;
  };
  assert.equal(rename('s1', 'w2'), 'logs');
  assert.equal(rename('s2', 'w3'), 'build');
  // Closed while its menu was open: Rex is still asked for that tab.
  assert.equal(rename('s1', 'w2', true), '');
}
console.log('Desktop link approval, Quick Terminal preferences, host-specific session links and tab renaming passed.');
