# Clipboard paste regressions

From the workspace root, with the normal build dependencies and Node.js:

```sh
cargo test --locked --workspace
app/tests/clipboard-source.test.sh
node app/tests/text-paste-qml.test.js
node app/tests/clipboard-reentrancy.test.js
node app/tests/desktop-qml.test.js
```

The native test uses Qt’s offscreen clipboard and synthetic files; it doesn’t read your desktop clipboard. The Node tests exercise the QML handlers with mock objects. The desktop test covers link approval, Quick Terminal settings read back from INI strings and matching session IDs on different hosts.

For a desktop check, use a disposable Rex terminal and a non-sensitive photo. Copy the file in your file manager, copy its path as text, then copy a crop from an editor. Expect the original bytes, only the path text, and only the cropped pixels, respectively. Try both the shortcut and the pane menu. Each upload should insert one path without Enter or an image dialog, and switching panes must never redirect it. See [Image paste](../../README.md#image-paste) for limits and caveats.

# Collapsing hosts

`app/tests/sidebar-hosts.test.sh` loads the real sidebar offscreen with made-up hosts and clicks through it. It needs `qmltestrunner` from Qt 6 but no build of the app. Set `SHOTS` to a directory to keep pictures.

# Terminal rendering and input

Run `app/tests/terminal-item.test.sh` after `cargo build --locked` creates the CXX bridge headers. The test uses a private offscreen Qt window and clipboard. It checks cursor and ANSI colors in rendered pixels, keyboard copy mode, IME input, trackpad gestures and scrolling through real Ghostty history.

For a desktop check, scroll back, press Ctrl+Shift+X and select text with Shift+arrows. Moving without Shift should clear that selection. Press v and move again to keep extending it. Enter copies and Esc cancels. Both should restore the previous scroll position.

# Rex integration

With `rex`, Bash and Python 3 on PATH, run the following from the workspace root.

```sh
cargo build --locked
python3 app/tests/rex-workspace.test.py
```

Pass the path to another build as the first argument. The test starts a server on a private Unix socket and an offscreen client in a temporary home. It verifies cold session links, signed scroll commands, list scope, OSC 52 Allow and Deny from a real foreground process, tab identity across transfers, undo after closing the last tab and both session policies when the last shell exits. Run with both stable and preview Rex.

For a desktop pass, use two disposable sessions with different labels. Open Activity in the sidebar and top toolbar, filter by session, move with Tab and Shift+Tab and press Enter. Check that custom list shortcuts still reach the terminal outside the filter. With automatic hints disabled, bind Show Key Hints to a leader sequence and follow it with a new-tab key. One tab should open. Test the compositor’s Quick Terminal binding twice, change the size in the workspace while hidden, then toggle again. Check the shell stayed alive and the new size was applied.

For a second-window check, open the same workspace twice with **New Window**, then close the original window. Open a saved session link and verify it reaches the remaining window. In Quick Terminal, switch to a browser during SSH approval and check that the prompt stays open. Disable **Hide when focus is lost**, hide Quick Terminal, change its width in the workspace and reopen it. Verify the new width and that the switch stays off.
