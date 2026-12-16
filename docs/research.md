# Rex research for Little Arms

Rex is a terminal multiplexer with a server/client split; Little Arms is a Linux GUI client for that server. Everything a client needs is in the server's own API docs, and the terminal stream is built on libghostty-vt, which Omarchy already ships.

Research done 2026-11-25 against Rex server `0.1.0-snapshot.2629` (API revision 23) and Rex for Mac `0.1.0-preview.34` (build 2116).

For changes since the first Little Arms release, see the [December 15 Mac client comparison](research/mac-changes-2026-12-15.md). The inventory below describes the November baseline.

Deep-dive appendices:

- [research/api-protocol.md](research/api-protocol.md): the full server API, every event, and how clients connect.
- [research/client-features.md](research/client-features.md): all 224 Mac actions, 113 Mac settings, and a client checklist taken from the docs.

## Sources

| Source | What it gave us |
| --- | --- |
| [Rex docs](https://www.superlogical.com/rex/docs/), all pages, via [llms-full.txt](https://www.superlogical.com/rex/docs/llms-full.txt) | Config, keymaps, actions, Custom UI, CLI, Lua, server modes, remote access, Mac/iOS action and settings references, OSC 7501, privacy |
| Live server `GET /llms.txt` and `GET /api/help` over the local socket | The wire protocol (control + data WebSockets) and JSON Schema for every method and event |
| [Rex community MCP](https://www.superlogical.com/rex/docs/beta/community-mcp) | Changelog for every platform, and the bug and feature discussions from the Rex Beta Discord |
| `Rex.dmg` (static analysis only, nothing executed) | Mac app architecture, frameworks, URL scheme, default shortcuts, connection flow |
| `/usr/include/ghostty/vt/*.h` (Omarchy `ghostty 1.4.0` package) | libghostty-vt C API: terminal, snapshot decoder, render state, key/mouse encoders, selection, search |
| A probe client written for this research | Proof that the system libghostty-vt decodes a real Rex terminal stream |

Raw notes (the Mac teardown and the Discord research) live outside the repo in `~/Work/little-arms-research/notes/`. They stay out of git on purpose: one is a teardown of a proprietary app and the other quotes a private Discord.

## What Rex is

Rex calls itself "the multiplexer for all work." A server runs your terminals and keeps them alive whether or not anything is looking at them; clients connect to show and drive them.

- **Official clients:** macOS and the `rex` CLI (public beta), iOS and Windows (enrolled testers). The [installation page](https://www.superlogical.com/rex/docs/installation) says "We have a Rex client for Linux that isn't part of testing yet."
- **Servers:** Linux, FreeBSD, Windows. On Linux it's a package with systemd user and system units, a socket-activated `rex.socket`, and the `xterm-rex` terminfo.
- **Privacy stance:** no telemetry, no crash reporting, no accounts or license checks ([privacy](https://www.superlogical.com/rex/docs/reference/privacy)). Little Arms should match that exactly.

### Data model

From the server's `llms.txt` ("How Rex Is Organized"):

| Thing | What it is | Shows up in a client as |
| --- | --- | --- |
| Session | A group of related work, such as a project. Lives on the server. | Sidebar entry / session picker |
| Window | A tab inside a session, holding a layout | Tab |
| Layout | A tree of splits dividing the window between blocks, with normalized rects | Split panes |
| Layer | `tiled` (the layout) or floating, with bounds; floating layers can be minimized | Floating pane |
| Block | One application, made by a creator (`com.superlogical.terminal`) with a flavor (`...terminal.shell`) | Pane |
| Client | A connected program (app, CLI, agent) with an ID and optional label | `rex client ls` row |

IDs never change and are never reused (`block:01a10d99-...`). Labels are human names. A client can claim a block with `session.own_block`; while it owns a terminal, the terminal takes its size and colors from that client.

Config lives **on the server**: one Lua file, `~/.config/rex/init.lua`. It holds key bindings, key sequences (`ctrl+b>c`), key modes, custom actions and declared hosts ([config](https://www.superlogical.com/rex/docs/customize/config)). Everything visual (fonts, themes, chrome, notifications) is client-side.

## How a client talks to the server

Two kinds of WebSocket on the same address. Full detail is in [research/api-protocol.md](research/api-protocol.md).

### Control connection: `GET /api/control`, subprotocol `rex.control.v1`

- JSON text messages. The client sends `hello` (with `api_revision`, plus `client` = kind/platform/name/version/label), then gets a `welcome` with a `reconnect_token` and limits (1 MiB messages).
- Requests carry a string `id`; responses carry the same `id` plus a `seq`. Events arrive with `seq` 1, 2, 3...; apply a result, then only events with a higher `seq`.
- `session.bootstrap` is the first call: it subscribes to events, lists sessions, attaches, and can issue data tickets for every visible terminal in one round trip.
- Some methods (keys, focus, layout changes) run strictly in order per connection; everything else can run concurrently.
- Drops without a close frame keep the client alive for 60s; resume by sending the token in the next `hello`.
- API revisions are negotiated. Prompts need revision 17 or later; undo-close is revision 20; this server speaks 0 to 23.

### Data connections: `GET /api/data`, subprotocol `rex.data.terminal.v1`

- `data.connect` (or bootstrap) gives a single-use 16-byte ticket that's valid for 60s.
- Binary handshake: `HELLO` (0x01 + ticket) → `WELCOME` (0x81 + reconnect token + resume grace + 64-bit channel nonce) or `REJECT` (0x82 + reason).
- **The stream starts with a Ghostty snapshot**, then raw VT bytes. Rex's own messages are APC sequences, `ESC _ rex1;<nonce>;<json> ESC \`, for `resize`, `theme` and `child_exited`. The nonce stops a program from forging them.
- Resume after a drop sends `RESUME` with the exact byte count received.
- Bytes only flow server → client. Input goes over the control connection: `client.key` (structured key events, Lua bindings get the first look), `block.event` (key/paste/mouse/wheel/focus), or `com.superlogical.terminal.write`.

### Transports and auth

There are no tokens or passwords. Rex trusts the transport ([remote access](https://www.superlogical.com/rex/docs/linux/remote-access)):

| Transport | Address | Who you are |
| --- | --- | --- |
| Local Unix socket | `$XDG_RUNTIME_DIR/rex/server.sock` | Peer credentials (uid) |
| SSH (recommended) | `ssh://[USER@]HOST[:PORT][/SOCKET]` | Your SSH login |
| Built-in Tailscale / Tailscale Serve / tailnet address | `https://rex.<tailnet>.ts.net` | Tailscale identity |
| Plain HTTP + `--allow-anonymous` | `http://10.0.0.5:7297` | Nobody; full access for anyone who can reach it |

SSH works by running the system `ssh` (so `~/.ssh/config`, agents and keys all apply) and, on the remote, `rex __internal dial-stdio`, which bridges stdin/stdout to that machine's Rex server and starts it if needed. Rex.app and the CLI both do this. `__internal` is undocumented, so that's a dependency we should keep an eye on.

A bare hostname tries HTTPS on 443, then HTTPS on 7297, then HTTP on 7297. `user@host` picks an account on a [login server](https://www.superlogical.com/rex/docs/linux/login-server).

The keyring matters less than expected: Rex has no credentials of its own today. What's worth storing is SSH key passphrases (opt-in, the way Rex.app offers "Add Key to ssh-agent?"), Tailscale auth keys, and whatever tokens arrive with the [planned auth system](https://www.superlogical.com/rex/docs/linux/remote-access).

## The terminal engine question (settled)

This was the biggest risk, so I tested it instead of guessing.

The Mac app doesn't embed GhosttyKit (Ghostty's full app library). It links **libghostty-vt** (the C library, ABI version 1.0.1) through a Swift package called `swift-ghostty`, keeps a local terminal replica (snapshot decode, then live bytes), and draws it with its own Metal renderer. Keys that aren't bound get encoded locally with libghostty's key encoder.

Omarchy's `ghostty 1.4.0` package ships `/usr/lib/libghostty-vt.so` with headers for the same pieces: `snapshot.h` (decoder), `render.h` (dirty rows and cells for a renderer), `key/encoder.h`, `mouse/encoder.h`, `selection.h`, `search.h`, `formatter.h` and `kitty_graphics.h`.

The probe (in `~/Work/little-arms-research/probe/`) did this against the local server:

1. Opened a control WebSocket over the Unix socket with a hand-rolled client, created a throwaway session, resized it to 80x12 and typed a command.
2. Got a data ticket, did the binary handshake, and captured 5,028 stream bytes (`GHOSTSNP`, format version 1).
3. Decoded it in C with `ghostty_snapshot_decoder_decode` (4,910 snapshot bytes), fed the remaining 118 live bytes through `ghostty_terminal_vt_write`, and formatted the screen as plain text.
4. Compared that with the server's own `com.superlogical.terminal.format` output: **identical**, including Nerd Font glyphs and the colored prompt.
5. Destroyed the session.

One caveat: `snapshot.h` says "Snapshot format version 1 is a work in progress and does not yet carry a binary-compatibility guarantee." The Rex server embeds its own libghostty (`go.mitchellh.com/libghostty`, 2026-11-23). If a future server's snapshot stops decoding with Arch's library, we need a plan:

- A build option that vendors libghostty-vt from a pinned Ghostty commit (Zig 0.17 is already on the box).
- A runtime fallback: the record framing is simple (tag, length, CRC32C), so we can skip to `FINISH` without decoding the contents, seed a fresh terminal from `format` with VT output, and carry on with live bytes.

## The Mac app (what parity means)

Static teardown of `Rex.app` 0.1.0-preview.34. Nothing in it was run.

- **Bundle:** `com.superlogical.rex`, macOS 15+, universal. Only URL scheme is `rex://` (`rex://settings/server`). Not sandboxed; no Keychain use.
- **Bundled bits:** the Go `rex` CLI and server under `Contents/Helpers`, Sparkle 2.10.1 with stable/preview/snapshot channels, and swift-nio for WebSockets over Unix sockets.
- **Local server:** the app runs `rex server start --json` and connects over the Unix socket.
- **SSH:** the app runs `rex ssh-tunnel`, which drives the system `ssh`, relays prompts (passphrase, PIN, security key touch, host key trust) back as native dialogs, and falls back to `dial-stdio`.
- **Hello:** `kind: app`, `platform: macos`. `session.bootstrap` asks for terminal data tickets up front.

### Screens

1. **Workspace window:** a sessions sidebar grouped by host; horizontal tabs or a vertical tab sidebar; split panes with optional headers; floating panes with a minimized-pane taskbar; tab tear-off.
2. **Command palette:** every action and every setting, plus pages for themes, hosts, key modes, port forwards, Lua prompts, SSH answers and the pane navigator.
3. **Session picker** (`cmd+k`, "Filter or create..."), Go to Anything, Go to Directory, Insert Path.
4. **Find bar and vi copy mode** per pane.
5. **Activity sidebar** for OSC 7501 program status: working, blocked (permission, question, auth), error, done.
6. **Settings** in 10 sections: General, Interface, Themes, Terminal, Notifications, Server, Remote Hosts, Integrations, Shortcuts, Developer.
7. **Diagnostics** (API and event transcripts), onboarding, a menu bar item, Dock badge and menu.

### Feature highlights

- Multi-host in one window; lazy connection to remote hosts until you open one of their sessions.
- Program activity: tab spinners and progress pies, notifications that open the tab when clicked, badge counts, synthesized sounds, per-state switches, mute and mark unread.
- Undo close (`shift+cmd+t`), focus history back/forward, close confirmation.
- Port forwarding through server tunnel blocks; links to `localhost` in remote terminals open through a forward.
- File drop and image paste upload to the terminal's machine and type the path; remote download and Quick Look.
- 41 built-in themes, Ghostty and iTerm2 theme import, OKLCH theme editor, cursor trail shaders.
- Agent integration (`rex skill setup` for Claude Code, Codex, OpenCode, Pi) and config migration from Ghostty, iTerm2, kitty, Alacritty, WezTerm, tmux, zellij and Herdr through a generated agent prompt.
- Global "Toggle Visibility" hotkey. There's no Quake-style quick terminal.

### Default shortcuts (Mac)

The full table is in [research/client-features.md](research/client-features.md). The ones that shape muscle memory:

| Action | Mac default |
| --- | --- |
| Command palette | `shift+cmd+p` |
| Session picker | `cmd+k` |
| New session / new tab | `cmd+n` / `cmd+t` |
| Split right / down | `cmd+d` / `shift+cmd+d` |
| Focus pane | `alt+cmd+arrows` |
| Next / previous pane | `cmd+]` / `cmd+[` |
| Zoom pane / float pane | `shift+cmd+enter` / `alt+cmd+enter` |
| Close (pane, else tab, else window) | `cmd+w` |
| Undo close | `shift+cmd+t` |
| Go to tab 1-9 | `cmd+1`...`cmd+9` |
| Find / copy mode | `cmd+f` / `shift+cmd+c` |
| Font size | `cmd+=` / `cmd+-` / `cmd+0` |

## What the community says

Pulled from the changelog and Discord feedback through the community MCP.

- **Versions right now:** Mac 0.1.0-preview.34 (Nov 24), Windows 0.1.1-preview.39 (Nov 25), Server & CLI 0.1.0-preview.24. Mac ships every 2 to 3 days; Windows did 16 releases in its first 10 days.
- **Nobody has asked for a Linux GUI client.** The Linux forum (138 items) is about the server, mostly filed from the Mac app. What Linux users want is for the desktop client to handle the local end of remote work: SSH instead of Tailscale (103 👍, shipped), OSC 52 clipboard, image paste and file transfer, xdg-open forwarding, SSH agent forwarding.
- **The Windows client is the warning label.**
  - Mac `cmd` shortcuts became plain `ctrl+letter`, so `ctrl+d` (EOF) splits the pane.
  - A run of key-encoding bugs: Alt, `ctrl+space`, Caps Lock not masked, numpad double typing.
  - Most of week one went to rendering: blank windows, blocky glyphs, missing bold and italic.
  - It still ignores `init.lua` bindings, which its developer calls the biggest TODO.
- **Tiling window managers:** the Mac app fights AeroSpace and Rift by moving its own window back on screen. On Hyprland we must never touch our own geometry.
- **IME and keyboard layouts** are a steady bug class on every platform: Chinese IME candidates, dead keys, Ctrl shortcuts with non-Latin layouts.
- **Team stances worth following:**
  - Program status comes only from OSC 7501, never guessed from the screen.
  - Remote clipboard goes through OSC 52/5522.
  - No tmux `-CC`.
  - Desktop clients use the system `ssh`.
  - Scrollback isn't persisted because it holds secrets.
  - Lua is for human-written config and JSON for machine-written settings.
- **Third-party clients:** a user built an unofficial Safari client on Ghostty WASM, and the streaming API discussion has no team reply yet. The protocol is documented by the server itself, but treat it as subject to change and pin to the API revision.

## What this means for Little Arms

### Things a Linux client has to own

Rex keeps very little UI state on the server, so the client owns more than you'd guess:

1. **The keymap engine.** The client ships default bindings, sends them as `defaults` to `client.keymap` along with its own action list, and gets back the merged keymap with `init.lua` applied. Key sequence and mode state live entirely in the client ("The server keeps no mode state"). Lua-bound keys come back as `client.key.forward` and go to `client.key`.
2. **Action names.** Use the Mac names (`pane.split`, `session.select`, `client.font.increase`...). `rex do`, shared `init.lua` files and the agent skill all assume them.
3. **Prompts.** `rex.ui.input` / `rex.ui.pick` arrive as `client_prompt_requested`; we draw them in the command palette and answer with `client.reply`.
4. **Remote Control.** `client_perform_requested` lets `rex do` and agents drive the app. It sits behind a setting, the way it does on Mac.
5. **Program activity.** Track OSC 7501 records per block, draw indicators, send notifications (rate-limited, bidi-stripped, source attributed) and remember the "seen" state.
6. **Clipboard and files.** OSC 52 writes arrive as `terminal.clipboard_written`; uploads and downloads use `rex.data.bytes.v1` streams.

### The modifier problem

The docs treat `super`, `meta` and `win` as aliases of `cmd`. So a shared `init.lua` with `cmd+d` means `super+d` on Linux, which Hyprland owns.

My recommendation:

- Ship Linux defaults on `ctrl+shift` (Ghostty's convention, safe inside terminals).
- Keep plain `ctrl+letter` out of the defaults; that's the Windows `ctrl+d` mistake.
- Still honor `cmd`/`super` bindings from `init.lua` for people who free up Super.
- Make everything rebindable, and add a raw input toggle.

### Omarchy integration

| Need | How |
| --- | --- |
| Follow the theme | Read `~/.local/state/omarchy/current/theme/colors.toml` (semantic palette: `background`, `foreground`, `accent`, 16 ANSI colors, `mode`). Watch the directory, since `omarchy-theme-set` replaces it, and retint live. Push the palette to the server with `com.superlogical.terminal.set_theme` for blocks we own. Outside Omarchy, fall back to the libadwaita light/dark preference. |
| Tiled windows | Never move or resize our own window, no saved frames, a compact optional header, and re-layout on every configure. |
| Keyboard-first | Command palette as the hub, every action bindable, visible key-sequence hints and a mode indicator. |
| `.desktop` entry | `.desktop` + AppStream metainfo + icon, single-instance GApplication with command-line actions (`little-arms --toggle`). |
| Wayland native | GTK4 is Wayland-first; text-input-v3 IME through `GtkIMContext`; fractional scaling handled by GTK. |
| Notifications | `GNotification` → `org.freedesktop.Notifications` (mako on Omarchy), with a default action that focuses the pane. |
| Keyring | Secret Service through `oo7` (talks to gnome-keyring or the portal). |
| Global hotkey | XDG GlobalShortcuts portal (xdg-desktop-portal-hyprland supports it), plus a documented Hyprland bind calling `little-arms --toggle`. |
| Packaging | A `PKGBUILD` in the repo, depending on `gtk4`, `libadwaita`, `ghostty` (for `libghostty-vt`) and `rex`. omarchy-pkgs can pick that up directly. |

## Open questions

1. Does `rex.data.bytes.v1` (uploads, downloads, tunnels) signal half-close with a close code or a frame? Tracing `rex cp` against the local socket would settle it.
2. Which mouse and wheel fields are required in `block.event`? The schema came from binary strings, not docs.
3. What does the welcome's `carriers` field (QUIC) advertise, and is it worth supporting for latency?
4. Will `ssh://host/SOCKET` map to `rex -S SOCKET __internal dial-stdio` on the remote?
5. Do we want to be the second "app" client? With a Mac and Little Arms both connected, `rex do` with no `-C` becomes ambiguous; the label setting matters more than it looks.
