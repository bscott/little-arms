# Clipboard paste regressions

From the workspace root, with the normal build dependencies and Node.js:

```sh
cargo test --locked --workspace
app/tests/clipboard-source.test.sh
node app/tests/text-paste-qml.test.js
node app/tests/clipboard-reentrancy.test.js
```

The native test uses Qt’s offscreen clipboard and synthetic files; it doesn’t read your desktop clipboard. The Node tests exercise the QML handlers with mock objects, not a renderer.

For a desktop check, use a disposable Rex terminal and a non-sensitive photo. Copy the file in your file manager, copy its path as text, then copy a crop from an editor. Expect the original bytes, only the path text, and only the cropped pixels, respectively. Try both the shortcut and the pane menu. Each upload should insert one path without Enter or an image dialog, and switching panes must never redirect it. See [Image paste](../../README.md#image-paste) for limits and caveats.
