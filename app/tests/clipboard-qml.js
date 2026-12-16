// Run the QML handlers against a replaceable pane, without a Qt renderer.
const fs = require('fs'), vm = require('vm');
const qml = name => fs.readFileSync(require('path').join(__dirname, '../qml', name + '.qml'), 'utf8');
const main = qml('Main'), pane = qml('PaneCard'), area = qml('PaneArea');
// QML blocks here end with a closing brace at the declaration's indentation.
const body = (s, prefix) => s.match(new RegExp(`^( *)${prefix}([^\\n]*\\{(?:[^\\n]*\\}|\\n[\\s\\S]*?^\\1\\}))$`, 'm'))[2];
const method = (s, name) => 'function ' + name + body(s, 'function ' + name);
const confirm = qml('PasteConfirm');
const expr = (s, prop) => s.match(new RegExp(`^ *${prop}: (.+)$`, 'm'))[1];
const timer = main.match(/interval: (\d+)\s+running: root\.preparingImage\s+onTriggered: (.+)/);
const handlers = new vm.Script(`
  ${main.slice(main.indexOf('    function validPasteTarget'), main.indexOf('    function run(name'))}
  ${['displaysConnection', 'paste'].map(k => method(pane, k)).join('\n')}
  ${['performFor', 'run', 'onPerformRequested', 'onImagePasteStatus', 'onHostKeyChanged', 'onHostConnectionChanged', 'onSessionIdChanged'].map(k => method(main, k)).join('\n')}
  ready = ${expr(main, 'onClipboardImageReady')};
  panes.cardRemoved = ${expr(main, 'onCardRemoved')};
  itemRemoved = ${expr(area, 'onItemRemoved')};
  function timeout() { ${timer[2]} }
  Object.defineProperty(root, 'preparingImage', {get: () => ${expr(main, 'readonly property bool preparingImage')}});
  panes.pasteTarget = ${method(area, 'pasteTarget')};
  panes.pasteSizeError = ${method(area, 'pasteSizeError')};
  pasteTarget = ${expr(area, 'pasteTarget')};
  pasteSizeError = ${expr(area, 'pasteSizeError')};
  Object.assign(card, {paste, pasteTarget, displaysConnection, pasteClipboard: ${expr(main, 'pasteClipboard')}});
  confirmPaste = ${body(main, 'confirmPaste: ')};
  openMenu = ${body(pane, 'onContextMenuRequested: ')};
  function keyboard() { run('pane.paste'); }
  function primary() ${body(main.split('sequence: "Shift+Insert"')[1], 'onActivated: ')}
  middle = ${expr(pane, 'onPasteRequested')};
`);
function env() {
  const c = vm.createContext({sshPrompt: {visible: false}, Desktop: {quick: false}, events: [], blockId: 'block', keyboardBlockId: 'block', displayed: '7:1',
    text: 'plain', image: false, imagePasteSerial: 0, imagePasteToken: '', imagePasteProbing: false,
    pendingImageTarget: null, view: {session_id: 'session', revision: 17}, Prefs: {remoteControl: true},
    maxPasteBytes: Number(expr(area, 'readonly property int maxPasteBytes')), Nav: {}, topBar: {closeActivity() {}},
    paneMenu: {openAt() {}}, card: {blockId: 'block', shortcutFor() {}}});
  const log = name => (...args) => c.events.push([name, ...args]);
  // Qt's JSON encoder can visit QObject links even with a property-list replacer.
  c.card.parent = c.card;
  c.JSON = {stringify: value => JSON.stringify(value), parse: JSON.parse};
  c.root = c; c.currentCard = c.pane = c.card;
  c.cardFor = b => b === 'block' ? c.currentCard : null; c.panes = c.area = {focusedBlockId: 'block', cardFor: c.cardFor};
  const route = json => { const t = JSON.parse(json); return [t.host, t.session, t.block, t.connection]; };
  c.Workspace = {hostKey: 'host', sessionId: 'session', hostConnection: '7:1',
    callHost: (host, method, json) => log('rpc')(host, method, JSON.parse(json)),
    uploadImage: (token, target, ...image) => log('image')(token, ...route(target), ...image),
    paste: log('paste'), pasteTyped: log('typed')};
  c.term = {displaysConnection: id => !!id && id === c.displayed, bracketedPaste: () => c.bracketed, userInput() {}, hasSelection() {}};
  c.clipboardImage = {prepareClipboardImage: () => c.image};
  c.clipboardProbe = {clipboardText: () => c.text, primaryText: () => 'selection', swallowHeldKey: log('held')};
  c.linkNotice = {failure: log('refuse'), imageResult: log('lost'), progress: log('progress')}; c.panes.refusePaste = c.refusePaste = log('refuse');
  handlers.runInContext(c);
  c.pasteConfirm = {open: false, card: {forceActiveFocus() {}}, closed() {}};
  vm.runInNewContext(method(confirm, 'ask') + '\n' + method(confirm, 'finish'), c.pasteConfirm);
  c.menu = () => { c.openMenu(0, 0); return c.paneMenu.items.find(item => item.title === 'Paste').run };
  c.performPaste = (block_id = 'block', session_id) => c.onPerformRequested('host', JSON.stringify({action: 'pane.paste', call_id: '123', block_id, session_id}));
  return c;
}
module.exports = {env, qml, method, prepareTimeoutMs: Number(timer[1])};
