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
{
  const remote = qml('Remote');
  const context = vm.createContext({
    canInstallRex: false, installingRex: false, installError: '', localHost: {missing: true},
    requests: 0, retries: [],
    Workspace: {installRex: () => context.requests++, retryHost: host => context.retries.push(host)},
  });
  context.remote = context;
  vm.runInContext([method(remote, 'installRex'), method(remote, 'onRexInstallFinished')].join('\n'), context);
  context.installRex();
  assert.equal(context.requests, 0);
  context.canInstallRex = true;
  context.installRex();
  context.installRex();
  assert.equal(context.requests, 1);
  context.onRexInstallFinished('Cancelled');
  assert.equal(context.installError, 'Cancelled');
  assert.deepEqual(context.retries, []);
  context.installRex();
  assert.equal(context.requests, 2);
  assert.equal(context.installError, '');
  context.onRexInstallFinished('');
  assert.deepEqual(context.retries, ['local']);
}
console.log('Desktop link approval, Quick Terminal preferences, session links and Rex installation passed.');
