# Rex for Mac changes since Little Arms launched

Reviewed December 15, 2026 against [Little Arms v0.1.3](https://github.com/ryanrhughes/little-arms/tree/v0.1.3).

## Implementation follow-up

The findings below describe the v0.1.3 baseline. The subsequent Linux implementation covers all 18 additional action IDs in this inventory. Each was exercised through `rex do` on stable 1.0.1 and preview 1.0.2-preview.3. See the [usage guide](../../README.md#quick-terminal-and-session-links) and [regression checks](../../app/tests/README.md#rex-integration).

| Area | Tested in Little Arms | Remaining limits |
| --- | --- | --- |
| Links and files | `rex open` files and URLs, explicit approval and Escape cancellation, desktop launch without Rex on PATH, localhost rewriting, callback setup and teardown, individual and bulk close, directory drops, partial batch failure, cancellation and a transfer longer than a minute | Stable omits sign-in callback metadata. The browser was a local test handler. Rex has no atomic create-only operation for these uploads, so copies use random suffixes and a destination check. |
| Desktop | Quick Terminal on two hosts, size and focus preference changes, missing server, hide and reuse, cold and warm session links, missing session, session links after closing the first window, fullscreen and autostart entry | The session URL format has been round-tripped between Little Arms instances only. Placement, global shortcuts and opacity depend on the desktop. No capture exclusion, Apple Glass, HDR or compositor blur. |
| Sessions | Preserved tab and block IDs, shell exit, close and undo on both API generations, folder inheritance and direct CLI split ratios | Last-tab session deletion requires a separate check for remaining blocks. Another client can change the session between that check and deletion. |
| Terminal and lists | Rendering, scrolling, composition events, copy mode, activity navigation in both layouts, Ctrl+Tab in modal lists, explicit hints, clipboard permissions, prompt cancellation and a foreground process change | Qt input tests use synthetic events. Real IMEs, GPU cursor corners and compositor behavior still need desktop testing. |
| Connections | Real OpenSSH host-key cancellation including ProxyJump, ordinary HTTPS banners, simulated approval delay, browser focus change and retry, policy restrictions, decoded QR images and a simulated device approval flow | No live account login or physical mobile device. Neither Linux server advertised a control method for outbound embedded Tailscale routing. Device audio and general Superlogical Networking remain outside this implementation. |

## Original findings

**Start with `rex open`.** A tool running in a remote shell can ask Rex to open the user's browser. Little Arms rejects that request even with Remote Control enabled. The basic action predates launch, and the new sign-in callback support depends on it. Next come file and folder drops, last-tab behavior and configurable undo. Quick Terminal is the largest missing desktop feature.

| Evidence | What it establishes |
| --- | --- |
| Public release posts and reference pages | The published Mac changes since launch and the action and settings changes since the November inventory |
| Changelog export | All 99 post-launch Mac bullets match the public posts. The stable announcement adds no new features. |
| Offscreen Little Arms with stable and preview Linux servers | Action dispatch, terminal snapshots, cursor color and last-tab behavior |
| Direct server tests | Which close payloads preserve undo, what survives a tab transfer and which fields reach the client on `rex open` |
| Mac packages and read-only VM inspection | Installed versions, bundled resources and action names in the executable. No live Mac UI tests. |

## Which releases count

[Little Arms v0.1.0](https://github.com/ryanrhughes/little-arms/releases/tag/v0.1.0) shipped November 28 at 06:13 UTC. Mac preview 37 was already out. The [original inventory](client-features.md) used preview 34, so changes from previews 35–37 have their own section below.

The [Mac changelog](https://www.superlogical.com/rex/changelog?platform=mac) has **99 bullets in eight preview posts** after launch. These include fixes, release preparation and bundled server versions. Of 62 post-launch messages in the December 15 export, nine were Mac release announcements. The eight preview lists match after normalizing formatting and server wording. The ninth identifies the December 3 stable release as equivalent to 1.0.0-preview.3. A review of message text, embeds and attachment captions found no additional Mac feature claims. The 41 bullets in the three pre-launch previews also match.

**The VM has [stable Mac 1.0.0 build 2275](https://blob.superlogical.com/public/rex-app/stable/appcast.xml) and Rex Server 1.0.1.** This covers the first 46 post-launch bullets by release date. The installed app contains identifiers for Quick Terminal, URL opening, tab transfer, forwarding, undo, pairing, copy mode and pane appearance. The guest was unavailable for live action enumeration. These identifiers establish what is in the binary, without confirming how the controls behave.

**The remaining 53 bullets require a newer Mac build to test.** Builds 2304, 2338 and 2420 account for 8, 13 and 32 respectively. The [preview feed](https://blob.superlogical.com/public/rex-app/preview/appcast.xml) ends at **1.0.1-preview.3 build 2420** with server **1.0.2-preview.3**. The [snapshot feed](https://blob.superlogical.com/public/rex-app/snapshot/appcast.xml) goes to 2422 without a further public feature list.

## What to implement first

### 1. Open links from Rex and manage forwards

[Little Arms handles a Ctrl-click](../../app/src/workspace/hub.rs#L817) on a remote localhost link. It forwards the web address itself and explicitly declines remote files. [Remote Control](../../app/qml/Main.qml#L479) lacks `client.url.open`. This also affects tools using the server’s default `BROWSER=rex-open`.

- Handle a request on its originating host, even if the selected tab changes. Respect Remote Control, scheme preferences and the user's choice to decline. Keep downloaded remote files distinct from local paths.
- Test a normal HTTPS URL, a remote localhost page and a public sign-in URL that redirects to a loopback port. For the last case the browser must keep the original URL and the temporary callback forward must close when sign-in ends.
- Expose running [forwards](../../app/src/workspace/forward.rs#L242) across hosts. Closing one must leave unrelated forwards alive. Also test closing all, disconnecting the host and an upstream that closes first.

### 2. Treat file drops separately from image paste

[The existing upload](../../crates/rex-client/src/upload.rs#L99) sends one clipboard image through the terminal service. [The pane drag code](../../app/qml/PaneArea.qml#L604) rearranges the layout. Neither implements a desktop file or folder drop into a remote shell’s working directory.

Test a file, a directory tree, spaces in names, a pre-existing destination, cancellation, a transfer over a minute and a tab switch mid-transfer. Show progress and cancel per file in the pane header. Never overwrite an existing file or type a path into another pane. Preserve the current rules for screenshots, copied paths and primary selection. The preview server’s terminal upload schema accepts batches but has no destination field. Its filesystem upload accepts directories and can replace files, so it needs an explicit no-overwrite strategy.

### 3. Last tab, undo time and the starting directory

I [closed the last tab](../../app/src/workspace.rs#L2168) and separately typed `exit` in its shell. Both servers returned a session with zero windows. Both paths left the same blank workspace, with the session in the sidebar and no New Tab prompt in the empty area. The toolbar plus button and Ctrl+Shift+T remain available. Add a choice between closing the session and keeping it with a New Tab button. Cover manual close, program exit and transfer of the last window separately. A transient empty view while connecting must never destroy a session. Offer the Mac undo range of Off through five minutes for panes, tabs and sessions in Settings and via Change Undo Close Time in the command palette.

[New sessions](../../app/src/workspace.rs#L1519) supply no initial directory. [New tabs and splits](../../app/src/workspace.rs#L1891) already inherit the focused directory. Keep that behavior when adding a new-session default. Test local and remote paths independently, including an unavailable folder and an explicit `-e` launch.

### 4. Clipboard reads and input

[OSC 52 writes](../../app/qml/Main.qml#L437) already reach the desktop from the focused pane. The similarly named [terminal.clipboard_read](../../app/src/workspace/hub.rs#L773) retrieves a large copy **from the server**. A program asking for the desktop clipboard needs the opposite direction. There is no read-permission setting or prompt. Verify the request and reply mechanism before implementing it. Test ask, allow, deny, background panes, a focus change during the prompt and disconnect. Never silently grant access.

[Qt input handling](../../app/cpp/terminal_item.cpp#L2033) handles preedit and committed text. Verify dead keys, Japanese composition, Vietnamese replacement input and Shift+keypad Enter against a Kitty keyboard application. In [wheel handling](../../app/cpp/terminal_item.cpp#L2088), the alternate-screen arrow path clears selection but the mouse-reporting branch sends wheel events without clearing it. Cover both paths and ordinary history scrolling.

### 5. Lists, the quick terminal and the workspace

- [Activity](../../app/qml/ActivityPopover.qml) has grouping and mouse activation. Add a focused filter, highlighted row, Tab/Shift+Tab, next/previous-tab keys and Return. Scope user bindings to the open list. The [palette](../../app/qml/CommandPalette.qml#L243) consumes the outside click, while the pickers use popups. Check one-click dismissal and activation of the intended target. Add “reopen last tab” and “reopen last pane” to Undo Close search.
- [Leader hints](../../app/qml/Main.qml#L1004) cover the local leader. An explicit hint action inside a sequence must keep the next key pending even with automatic hints off.
- [Page scrolling](../../app/qml/Main.qml#L869) moves one page at a time. Test signed line counts, fractional pages, top and bottom, including the boundary at an empty history. Check whether the desktop requests persistent scrollbars in terminals and the sidebar. Otherwise avoid flashing scrollbars on every output burst.
- [Autobalance](../../app/src/workspace.rs#L2292) runs after local split and close actions. Test a CLI split requesting a ratio separately. Show a notice only if a requested ratio was actually overridden.
- Quick Terminal needs an optional global shortcut, a chosen host, startup command, independent session and size, edge/display selection, toolbar and style, focus-loss behavior and a way to return to the previous application. Use compositor-supported controls. Offer capture exclusion only where the compositor can enforce it. A floating Rex pane stays inside the workspace.
- [Main.qml](../../app/qml/Main.qml#L8) creates one workspace and remembers a session. It lacks New Window targeting the current session, fullscreen restoration before first paint and a login-start setting. Test cold start, restart, a missing saved host and two windows displaying the same session.

### 6. Appearance and connections

- [Fonts and cursor](../../app/qml/settings/TerminalPage.qml) offer one face, weight, style switches, cursor shape and blink. Add separate bold, italic and bold-italic faces, bright ANSI text for bold (off, always, light or dark), cursor stroke, rounded corners and smooth movement with reduced motion respected. I set [program cursor color](../../app/cpp/terminal_item.cpp#L1676) to magenta with OSC 12 before connecting. Both offscreen captures showed the requested color. Check reset and the contrast fallback separately.
- [Pane fading](../../app/qml/PaneCard.qml#L54) uses a mode and content fade amount. The Mac now has independent content and surface opacity, initially 70% each, with surface allowed down to zero. Preserve customized preferences when migrating. Test an inactive window separately. Glass, HDR and blur are compositor-dependent.
- [SSH](../../crates/rex-client/src/transport.rs#L363) uses batch mode and [sends messages to stderr](../../crates/rex-client/src/transport.rs#L852). There is no interactive waiting sheet with a selectable approval link, multiline prompt or manual retry after an answered challenge fails. Test delayed approval, failure, cancellation and reconnect without duplicate prompts.
- [Tailscale settings](../../app/qml/settings/ServerPage.qml) manage the local server. QR pairing, pairing URLs for saved hosts, device management and outbound routing through the server are separate features. Check server capability and device policy before offering them. Superlogical networking and device audio are experimental. Keep them separate from ordinary SSH and Tailscale support.

## Compatibility checks

All 58 workspace tests passed on tag v0.1.3. I launched the app offscreen with Remote Control enabled in a temporary profile and sent every new action below with `rex -C check do`. **All 18 returned “Little Arms has no action” on both servers.** Seven controls were accepted on each server — page up, page down, scroll to bottom under the Linux name, new tab, close tab, undo close and the older pane fade action. This tests command dispatch. A local shortcut can still provide some of the same behavior.

A direct `rex open` request also failed on both servers with the missing `client.url.open` action. Little Arms rendered shell output captured before attaching to either server, including the preview server that moved to libghostty-vt 1.1.0 while Little Arms uses 1.0.2. This exercises a basic snapshot, without establishing compatibility with every snapshot record.

I used disposable Linux servers from the [official packages](https://www.superlogical.com/rex/docs/linux/installation), verified each archive against its published SHA-256, and made control calls over isolated Unix sockets. Each close test created and attached a session, closed a pane, window or session, called `client.undo_close`, reattached when needed and compared the restored window and block IDs.

| Server and negotiated API | Result |
| --- | --- |
| Stable 1.0.1 (maximum 31) and preview 1.0.2-preview.3 (maximum 41), both at 23 | [Little Arms’ current revision](../../crates/rex-client/src/control.rs#L16) and `undoable: true` restored all three kinds of close. Closing the last pane or tab left zero windows in the session. |
| Stable at 31 | The boolean worked. Sending only `undoable_for_secs` closed successfully but left nothing to undo. |
| Preview at 32 and 33 | The boolean worked at 32. At 33 all three close calls still succeeded, but undo returned `not_found`. A positive `undoable_for_secs` worked at both revisions. |
| Preview at 41 | The same results as 33. A one-second hold expired before a retry at 1.35 seconds. |

**Keep the close payload and API upgrade together.** Check the server’s supported revision in addition to the negotiated one. Retain the boolean on older servers, disable unsupported time choices, and omit the hold when undo is off. Never issue a second close to discover whether the first one kept an undo record.

At revision 23 both servers accepted [`session.transfer_window`](https://www.superlogical.com/rex/docs/reference/api#sessiontransfer_window) between attached sessions and preserved the window and focused block IDs. Reopen terminal streams through the destination session. Do not turn a transfer into a close and recreate.

Using the same test URL and a recording client, both CLIs sent `client.url.open`. Preview additionally sent `args.forward` with the loopback host and port from the redirect. Stable sent only the URL. No browser or real sign-in was involved.

### Related server and mobile changes

These affect Linux compatibility and sit outside the 99 Mac bullets.

- [Server 1.0.2-preview.1](https://www.superlogical.com/rex/changelog#server-1.0.2-preview.1) supports up to ten minutes of undo. The Mac slider stops at five minutes. Use the shorter limit for Mac parity.
- [Device policy](https://www.superlogical.com/rex/docs/server/device-policy) can restrict pairing, Tailscale and other remote access. Server 1.0.2-preview.2 introduced the policy and [preview.3](https://www.superlogical.com/rex/changelog#server-1.0.2-preview.3) added reporting to `rex server status --json`. Little Arms [reads server status](../../app/src/workspace/hub.rs#L421) but has no policy-specific UI. Check which fields the control API exposes. Distinguish an administrator restriction or pending restart from a connection failure.
- [Program Resume](https://www.superlogical.com/rex/docs/features/session-restore) uses server rules and reports such as OSC 7577. Little Arms [refreshes program information on reconnect](../../app/src/workspace/hub.rs#L1021). Test a server restart with a resumable program separately from a network interruption. Leave the decision to relaunch a program to the server.
- [iOS build 2419](https://www.superlogical.com/rex/changelog#ios-1.0.3-preview.2419) describes the Mac side of `rex://pair` as forthcoming. Mac 2420 lists experimental Superlogical Networking. Verify the complete approval flow on matching builds before assuming pairing works. A pairing link adds a host and needs its own handling, separate from opening an existing session.

## Session links and desktop integration

The Mac session context menu now copies a `rex://session` link. The [Linux desktop entry](../../packaging/little-arms.desktop) passes URLs with `%U`, but declares no `x-scheme-handler/rex`. [Startup](../../app/src/main.rs#L16) and the [sidebar](../../app/qml/Sidebar.qml#L383) have no corresponding session-link handling. Capture a real link from preview before specifying its format. Test cold and warm launches, duplicate session names on different hosts, unsaved hosts and missing sessions. A link should never silently add a host or create a session. Treat separate iOS and Windows announcements as outside the Mac release count.

## Action and settings inventory

The [Mac action reference](https://www.superlogical.com/rex/docs/reference/mac-actions) went from 224 to 238 IDs since the November inventory. These are the 18 additions, including one renamed action. Some predate launch.

| Area | New identifiers | Little Arms v0.1.3 |
| --- | --- | --- |
| Desktop | `client.quick_terminal.toggle` | Missing |
| Links | `client.url.open`, `client.host.close_port_forward` | Clicked links and host-lifetime forwards only |
| Transfer | `client.tab.move_to_previous_session`, `client.tab.move_to_next_session` | In-session reorder only |
| Scroll | `client.scroll.lines`, `client.scroll.pages`, `client.scroll.top`, `client.scroll.bottom` | Integer page steps and a differently named `client.scroll.to_bottom` |
| Lists and sequences | `client.list.next`, `client.list.previous`, `client.key_hints.show` | Local list shortcuts and automatic leader hints |
| Session policy | `client.setting.interface.tab_closing.last_tab`, `client.setting.terminal.new_sessions.default_folder` | Missing |
| Inactive panes | `client.setting.interface.inactive_panes.content_opacity`, `client.setting.interface.inactive_panes.surface_opacity` | Older fade controls |
| Gestures | `client.setting.interface.keyboard_trackpad.use_gestures` | No equivalent preference |
| Color | `client.setting.terminal.colors.bold_bright` | Missing |

Four IDs disappeared under `client.setting.interface.` — `appearance.glass`, `active_panes.fade`, `active_panes.inactive_window` and `gestures.use_gestures`. Preserve existing Little Arms bindings when introducing replacements. Verify [Rust dispatch](../../app/src/workspace.rs#L1752), [QML dispatch](../../app/qml/Main.qml#L481), the [palette](../../app/qml/Actions.js) and [settings schema](../../app/qml/SettingsSchema.js) together. Menu-only features such as copying a session link are absent from this ID diff.

Five existing actions changed their default keys. The Mac now moves tabs with Ctrl+Shift+Up/Down. Those keys already [split panes in Little Arms](../../app/qml/Main.qml#L1656), so keep Ctrl+Shift+PgUp/PgDown for reordering. Page Up and Page Down gained Command shortcuts on Mac. Linux already uses [Shift+PgUp/PgDown](../../app/qml/Main.qml#L1693). The fifth change adds Shift selection to `pane.copy_mode.move`.

The [Mac settings reference](https://www.superlogical.com/rex/docs/reference/mac-settings) grew from 113 to 150 rows. Comparing visible labels with repetitions gives **43 additions and six removals** since the November inventory. The counts include renames and repeated labels. For example, Quick Terminal adds its own Pane style and the cursor gains Rounded corners alongside the [existing selection setting](../../app/qml/settings/TerminalPage.qml#L492).

| Area | Added rows | What changed and where Little Arms stands |
| --- | ---: | --- |
| Window effects | 8 | Advanced appearance and its customization switch, transparency, blur, saturation, brightness, inactive appearance and specular highlights. Check compositor support first. |
| Tabs and panes | 4 | Last-tab policy, undo time and separate content and surface opacity. Little Arms has fixed close behavior and the older fade controls. |
| List search | 1 | [Vim motions](../../app/qml/SettingsSchema.js#L87) already exist. Verify Ctrl+K editing when disabled. |
| Quick Terminal | 12 | Shortcut, host, focus loss, display, toolbar, edge, width, height, screen sharing, style, pane style and transparency. The whole window is missing. |
| Startup | 2 | Login start and the renamed launch visibility setting. Little Arms opens its workspace on startup. |
| Fonts and colors | 4 | Three independent faces and bright colors for bold text. The current bold and italic switches only control which styles render. |
| Cursor | 4 | Thickness, rounded corners, smooth movement and the renamed shader picker. Selection rounding has no effect on the cursor. |
| Terminal permissions and sessions | 2 | Clipboard read access and default folder. Both are missing. |
| Devices and setup | 3 | Paired devices, iOS and iPadOS install link and server setup guide. Local server settings cover a different workflow. |
| Experimental connections | 3 | Routing through the server's Tailscale, device audio and Superlogical Networking. Check support independently for each. |

The six labels that went away were Use glass for panes, Show Back and Forward buttons, Fade inactive panes, Fade panes for inactive windows, Show window on launch and Shader. Keep [Linux navigation controls](../../app/qml/SettingsSchema.js#L83) and migrate customized fades if the new opacity controls land.

Across Mac builds 2275, 2420 and 2422 the packaged palettes and program icon catalogs match each other. The 41 palettes after Little Arms’ theme conversion and all 173 glyph names match v0.1.3. The glyph check compares names only. Builds 2420 and 2422 also contain the same set of standalone names starting with `client.`, `session.` or `pane.` in the main executable. That static comparison cannot establish runtime behavior.

## Release-by-release coverage

Numbers refer to bullet order within each linked post. “Check” marks a Linux regression test worth running. It does not mean a Mac-specific bug also occurs here. Build numbers distinguish the app from its bundled server.

| Mac build (UTC) | Changes to carry over or already covered | Checks and platform-specific items |
| --- | --- | --- |
| [2200 · Nov 30](https://www.superlogical.com/rex/changelog#mac-0.1.0-preview.38) | 1 pairing QR presentation depends on pairing support. 3 check smooth collapse near the bottom of a scrolled sidebar. | 2 profile redraws when obscured. 4 Mac launch fix. 5 server preview 25. |
| [2235 · Dec 2](https://www.superlogical.com/rex/changelog#mac-0.1.0-preview.39) | 1 fullscreen restore. 2 font faces. 3, 5–6 SSH waiting, prompt and retry. 4 cursor color already handled. 7, 15 Quick Terminal startup and sizing. 8 Activity navigation. 12 Undo Close synonyms. | 9–10 window drag regions. 11 comet shader. 13 forward teardown. 14 split/zoom/resize after transfer. 16 pane drop after hovering a tab. 17 disconnect during remote action. 18 Apple artwork. 19 server preview 27. |
| [2251 · Dec 2](https://www.superlogical.com/rex/changelog#mac-1.0.0-preview.1) | 2 opacity controls. 3 pairing and install links. 4 Shift extends a copy-mode selection. Moving again without Shift ends it, while a selection started with `v` keeps growing. Little Arms lacks keyboard copy mode. 5 advanced window effects. | 1 Glass materials. 6 floating minimize/restore animation. 7 unfocused Settings appearance. 8–9 disk image and Sparkle during sleep. 10 server 1.0.0-preview.1. |
| [2256 · Dec 3](https://www.superlogical.com/rex/changelog#mac-1.0.0-preview.2) | 1–2 release preparation and the same server. | No new client behavior listed. |
| [2272 · Dec 3](https://www.superlogical.com/rex/changelog#mac-1.0.0-preview.3) | 1 Quick Terminal graduates from experimental with no default shortcut. 5 allow zero surface opacity. | 2 stable update channels. 3 zoom and header movement. 4, 6, 9 Mac materials, light themes and HDR. 7–8 check resize trails and divider/border stacking. 10 server 1.0.0-preview.3. |
| [2304 · Dec 5](https://www.superlogical.com/rex/changelog#mac-1.0.1-preview.1) | 1 login start. 2–3 last-tab choice and undo duration. 4 outbound embedded Tailscale. 5–6 multi-host pairing, copy URL and iOS setup. 7 explicit key hints. | 8 server 1.0.2-preview.1. |
| [2338 · Dec 8](https://www.superlogical.com/rex/changelog#mac-1.0.1-preview.2) | 1 New Window uses current or last session. 3, 9 IME and keypad input. 4 scrollbar visibility. 5 warn when autobalance overrides a requested ratio. 7 wait for a successful scheme-less host connection before generating its code. 8 accent and unclipped field carets. | 2 check first frame and selected tab. 6 embedded-server web origins are managed outside Little Arms. 10 Apple Fn menus. 11 check clicks after changing layout in fullscreen. 12 inactive dimming. 13 server 1.0.2-preview.2. |
| [2420 · Dec 15](https://www.superlogical.com/rex/changelog#mac-1.0.1-preview.3) | 1 shell file drops. 2 cursor controls. 3, 7 callback forwarding and controls to close forwards. 4–6 bright bold, folder and clipboard permission. 8 copy and open `rex://session` links. 11–14 scoped lists, Activity filter, click-through and persistent scrollbars. 16–17 Vietnamese input and selection clearing. 21–22 experimental audio and pairing network. | 9–10 updater cadence and deltas. 15 Apple icons. 18 onboarding navigation. 19–20 profile long settings pages and rapid title changes. 23–25 prolonged tailnet failure, slow SSH uploads and startup notifications. 26–28 fast tab changes, initial stream and repeated layout switches. 29 long palette input. 30–31 window corners and toolbar reveal. 32 server 1.0.2-preview.3. |

## Changes between the November inventory and launch

These 41 items explain why the action and settings comparison includes features that already existed on launch day. The numbers follow the same convention as the post-launch table.

| Mac preview (UTC) | Changes to carry over or already covered | Checks and platform-specific items |
| --- | --- | --- |
| [Preview 35 · Nov 25 · build 2147](https://www.superlogical.com/rex/changelog#mac-0.1.0-preview.35) | 1–2 existing navigation and filter shortcuts. 3 SSH compression. 4 fallback symbols. 6 [one New Session row](../../app/qml/SessionPicker.qml#L355) already exists. Check creating a session on a host with none. | 5 zoom under a floating pane. 7 reconnect during pane creation. 8–9 window title and floating borders. 10–13 wide-character selection, paths ending in dots, same-cell clicks and Windows title formatting. 14 version warning. 15 server preview 25. |
| [Preview 36 · Nov 27 · build 2165](https://www.superlogical.com/rex/changelog#mac-0.1.0-preview.36) | 1 tab transfer by menu, shortcut and drag. [Pane drops](../../app/qml/Main.qml#L978) currently stay in the same session. Check same-host transfers and rejection across hosts. 2 remote URL and file opening. 3 experimental Quick Terminal. | 4 launch while the local server stalls. 5–6 initial program colors and padding. 7 hover toolbar backdrop. 8 empty filter message after a theme change. 9 host status dots. 10 server preview 25. |
| [Preview 37 · Nov 27 · build 2181](https://www.superlogical.com/rex/changelog#mac-0.1.0-preview.37) | 1–3 scrolling, tab keys and Vim list navigation. 4 Quick Terminal shortcut. 7 [tab fill](../../app/qml/SettingsSchema.js#L95) already exists. 12 restrict actions that would hide a Quick Terminal or detached window's content. | 5 previous-tab focus after close. 6 Mac permissions. 8 Metal fallback. 9–11 tiling resize, drag across displays and find bar movement. 13 obscured windows. 14 Mac window corners. 15 stopping an already stopped server. 16 server preview 25. |
