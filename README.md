<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/little-arms-lockup-dark.svg">
  <img alt="Little Arms" src="docs/brand/little-arms-lockup-light.svg" width="320">
</picture>

A native Linux desktop client for [Rex](https://www.superlogical.com/rex/docs/), built with Qt 6 Quick, Rust, and `libghostty-vt` for Wayland and Omarchy.

> **Disclaimer:** Little Arms is an unofficial, independent project and is not affiliated with, endorsed by, or maintained by Superlogical or the official Rex project. Little Arms is **only a client** for Rex — it does not include or bundle the Rex server.

## Features

- Native Wayland client for local and remote (`ssh://`, `http://`, `https://`, Tailscale) Rex servers
- Terminal rendering backed by statically linked `libghostty-vt` (Kitty graphics, ligatures, cursor styles, OSC 52 clipboard, clickable links with automatic SSH port forwarding)
- Paste a local screenshot or image file into a Rex terminal: the image is uploaded to that server and its path pasted into the pane
- Tiled splits, floating windows, pane zoom, transfers between sessions, and searchable Activity
- Quick Terminal, session links, keyboard copy mode, and file and folder drops into remote shells
- Automatic Omarchy theme sync plus built-in Rex themes and Ghostty/iTerm theme import
- Command Palette, interactive Settings window, and customizable keyboard shortcuts

## Installing

Little Arms starts your local Rex server when needed. See the steps below or the [Rex Linux guide](https://www.superlogical.com/rex/docs/linux/installation#install) for setup. To use a remote server directly, launch with `REX_SERVER=ssh://user@host little-arms`.

### Omarchy

Install the client from the Omarchy package repository.

```sh
sudo pacman -S --needed little-arms
```

If Rex is missing, pacman or yay asks whether to install it. Press Enter to skip it. Unattended installs skip it automatically.

Starting with `little-arms 0.2.0-4`, the prompt names the release channel. Fresh installs use stable. If you already have an official stable, preview or snapshot repository, the helper keeps that channel, even if an Omarchy update removed its include from pacman’s configuration. The prompt also appears when upgrading from `0.2.0-2` or `0.2.0-3` with Rex missing.

Type `y` to install Rex after pacman finishes. The helper refreshes only [Superlogical’s signed Rex repository](https://www.superlogical.com/rex/docs/linux/installation#omarchy) and enables it for updates after installation succeeds. Follow progress with `journalctl -fu little-arms-install-rex`.

To install Rex later or retry with `0.2.0-4` or newer, run the packaged helper.

```sh
sudo /usr/lib/little-arms/install-rex
```

If you have an older package and automatic setup failed or was unavailable, you can run Superlogical’s installer directly.

```sh
curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh
```

`omarchy update` keeps Rex current. If `omarchy refresh pacman` or `omarchy channel set` removes the Rex repository, rerun the installer to restore updates.

### Arch Linux

On standard Arch Linux (without the Omarchy repository), download the included [PKGBUILD](packaging/arch/PKGBUILD) and build/install it with `makepkg`:

```sh
mkdir -p /tmp/little-arms-pkg && cd /tmp/little-arms-pkg
curl -fsSLO https://raw.githubusercontent.com/ryanrhughes/little-arms/main/packaging/arch/PKGBUILD
makepkg -si
```

### Nix / NixOS

The repository is a Nix flake (flakes must be enabled). It builds `libghostty-vt` and the app, so you don't need Zig or Qt installed.

Run it without installing:

```sh
nix run github:ryanrhughes/little-arms
```

Install Little Arms into your user profile with flakes enabled. Older versions of Nix use `nix profile install` in place of `nix profile add`.

```sh
nix profile add github:ryanrhughes/little-arms
```

For local sessions, add [Rex’s stable package](https://www.superlogical.com/rex/docs/linux/installation#nix-and-nixos) to the same profile.

```sh
nix profile add https://pkgs.superlogical.com/rex/nix/stable.tar.gz
```

On NixOS, add the flake as an input and the package to your system:

```nix
# flake.nix
inputs.little-arms.url = "github:ryanrhughes/little-arms";

# configuration.nix (with `inputs` passed in through specialArgs)
environment.systemPackages = [ inputs.little-arms.packages.${pkgs.system}.default ];
```

For development, `nix develop` in a clone opens a shell with Rust, Zig, Qt, and a prebuilt `libghostty-vt`, so `cargo build -p little-arms` works without running `scripts/build-libghostty-vt.sh`.

### Other Linux distributions (build from source)

Little Arms targets Wayland and builds on any modern Linux distribution with Qt 6.9+ and Rust 1.90+.

Dependencies:

- Rust 1.90+ (`cargo`)
- Qt 6.9+ development packages: Base (including D-Bus), Declarative (Qt Quick), Wayland, SVG, and ShaderTools
  - **Arch:** `qt6-base qt6-declarative qt6-wayland qt6-svg qt6-shadertools pkgconf`
  - **Fedora:** `qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtwayland-devel qt6-qtsvg-devel qt6-qtshadertools-devel pkgconf-pkg-config`
  - **Debian / Ubuntu:** `qt6-base-dev qt6-declarative-dev qt6-wayland-dev libqt6svg6-dev libqt6shadertools6-dev pkg-config`
- System libraries: `fontconfig`, `libnotify`, `libxkbcommon`, `wayland` (plus their `-dev`/`-devel` headers on Fedora/Debian/Ubuntu)
- Zig 0.17+ (only required to build `libghostty-vt`)

To paste WebP files, install the optional Qt 6 WebP runtime plugin: `qt6-imageformats` on Arch, `qt6-qtimageformats` on Fedora, or `qt6-image-formats-plugins` on Debian/Ubuntu.

Clone the repo, build `libghostty-vt` once (downloaded from Ghostty's release archive and checked against pinned SHA-256 hashes), then build the app:

```sh
git clone https://github.com/ryanrhughes/little-arms.git
cd little-arms
scripts/build-libghostty-vt.sh
cargo build --release -p little-arms
```

Run it directly from `./target/release/little-arms`, or install the binary, desktop entry, and icon for your user:

```sh
install -Dm755 target/release/little-arms ~/.local/bin/little-arms
install -Dm644 packaging/little-arms.desktop ~/.local/share/applications/little-arms.desktop
install -Dm644 packaging/icons/little-arms.svg ~/.local/share/icons/hicolor/scalable/apps/little-arms.svg
```

To link against a prebuilt `libghostty-vt`, set `LIBGHOSTTY_VT_DIR` to a prefix containing `include/ghostty/vt.h` and `lib/libghostty-vt.a`.

## Running

Little Arms connects to your local Rex server by default. You can also pass a server endpoint or launch a command directly:

```sh
little-arms                                  # Connect to the default local Rex server
REX_SERVER=/path/to/rex.sock little-arms     # Connect to a specific Rex socket or endpoint
little-arms --quick-terminal                  # Toggle the separate Quick Terminal window
little-arms -e nvim                          # Open a command in a new pane
```

### Quick Terminal and session links

Bind `little-arms --quick-terminal` in your desktop or compositor to toggle the window from another app. You can also bind **Toggle Quick Terminal** in Little Arms for use while the app has focus. A desktop session bus lets repeated launches reach the same window. Hiding it keeps its Rex session running. **Settings → Interface → Quick Terminal** controls the host, pinning edge, display, size, toolbar, pane style, opacity and focus behavior. Wayland compositors can override placement and opacity. The window can appear in screen recordings.

Use **New Window** in the palette to open the current session in a second window. Right-click a session and choose **Copy Session Link** to return to it later. Little Arms opens links of the form `rex://session/<encoded-session-id>?host=<server-host-id>` using already configured servers. A link never adds a host or creates a session. You can enable desktop autostart in **Settings → General**.

### Sessions, tabs and undo

Drag a tab onto a session in the sidebar or choose **Move Tab to Session** in the palette. Both sessions must be on the same server. Moving the last tab leaves the source session empty. **Settings → Interface → Customize Tabs** lets you decide whether closing the last tab or exiting its shell should also close the session. By default the session stays open with a New Tab button.

Use **Change Undo Close Time** in the palette to choose how long closed panes, tabs and sessions keep running. Choose **Off** for immediate closure. Older servers offer Off or one minute. Newer servers support up to five minutes in Little Arms. **Settings → Terminal → New Sessions** takes an absolute folder on the target server. New tabs and splits inherit the focused pane’s working directory.

### Links and SSH

Enable **Settings → General → Remote Control** only for trusted servers to let `rex open` request links. Remote localhost pages use `rex forward open`. When the server supplies a sign-in callback address, Little Arms opens the original URL and forwards one loopback connection for up to five minutes. **Close Port Forward** in the palette lists listeners across hosts and lets you stop one or all. Remote files require approval and the `rex` CLI. For a confirmation requested by `rex open`, click **Open** to approve or press Escape to decline. Enter leaves the prompt open. A private temporary copy opens in your desktop’s default application and may remain on disk until temporary files are cleaned up.

OpenSSH approval prompts appear inside Little Arms during connection. You can select the approval URL, cancel, or retry a failed challenge. Quick Terminal stays open while you switch to a browser for approval. Prompt verification requires Linux procfs and the same OpenSSH executable on each local ProxyJump hop. Use an SSH agent for connections that require authentication on additional data channels.

## Keyboard Shortcuts

Defaults follow Rex for Mac using `Ctrl+Shift` and `Ctrl+Alt` so `Super` stays free for your window manager and terminal control keys (`Ctrl+C`, `Ctrl+D`, `Ctrl+R`, `Alt+Left/Right`, etc.) pass through to shells and editors.

You can rebind or clear any shortcut in **Settings > Shortcuts** (`Ctrl+,`).

### App & Window

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+P` | Command Palette |
| `Ctrl+,` | Settings |
| `F11` | Toggle Full Screen |
| `Ctrl+Space` | Leader key (press twice to send it to the terminal) |

### Sessions

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+N` | New Session |
| `Ctrl+Shift+K` | Change Session |
| `Alt+Shift+1` - `Alt+Shift+9` | Switch to Session 1 - 9 |
| `Alt+Shift+]` | Next Session |
| `Alt+Shift+[` | Previous Session |
| `Ctrl+Shift+R` | Refresh Sessions |

### Tabs

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+T` | New Tab |
| `Ctrl+Alt+W` | Close Tab |
| `Ctrl+Tab`, `Ctrl+Shift+]`, `Ctrl+PgDown` | Show Next Tab |
| `Ctrl+Shift+Tab`, `Ctrl+Shift+[`, `Ctrl+PgUp` | Show Previous Tab |
| `Alt+1` - `Alt+8` | Go to Tab 1 - 8 |
| `Alt+9` | Go to Last Tab |
| `Ctrl+Shift+PgUp` | Move Tab Backward |
| `Ctrl+Shift+PgDown` | Move Tab Forward |

### Panes & Splits

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+D`, `Ctrl+Shift+Right`, `Ctrl+Shift+O`, `Alt+Shift+Enter` | Split Right |
| `Ctrl+Shift+E`, `Ctrl+Shift+Down`, `Alt+Enter` | Split Down |
| `Ctrl+Shift+Left` | Split Left |
| `Ctrl+Shift+Up` | Split Up |
| `Ctrl+Alt+D` | Split Pane Best Fit |
| `Ctrl+Shift+Enter` | Zoom / Unzoom Pane |
| `Ctrl+Alt+=` | Balance Splits |
| `Ctrl+Shift+W` | Close Pane |
| `Ctrl+Shift+Z` | Undo Close |
| `Ctrl+Alt+Left/Right/Up/Down` | Focus Pane Left / Right / Up / Down |
| `Alt+]` / `Alt+[` | Focus Next / Previous Pane |
| `Ctrl+Alt+Shift+Left/Right/Up/Down` | Move / Swap Pane Left / Right / Up / Down |
| `Ctrl+Alt+[` / `Ctrl+Alt+]` | Navigate Back / Forward (pane focus history) |

### Floating Windows

| Shortcut | Action |
| --- | --- |
| `Ctrl+Alt+Enter` | Float / Dock Pane |
| `Ctrl+Alt+N` | New Floating Pane |
| `Ctrl+Alt+M` | Minimize / Restore Floating Window |
| `Ctrl+Alt+Shift+Enter` | Minimize / Restore All Floating Windows |

### View & Sidebar

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+/` (`Ctrl+?`) | Toggle Sidebar |
| `Ctrl+Shift+S` | Switch Tab Layout (sidebar / top bar) |
| `Ctrl+.` | Toggle Activity View |
| `Ctrl+Alt+F` | Focus Tab Filter |
| `Ctrl+Alt+T` | Reveal Toolbar (when hidden or hover-only) |
| `Ctrl+=` (`Ctrl++`) | Increase Font Size |
| `Ctrl+-` | Decrease Font Size |
| `Ctrl+0` | Reset Font Size |

### Terminal & Clipboard

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+C` | Copy Selection |
| `Ctrl+Shift+X` | Enter Copy Mode |
| `Ctrl+Shift+V` | Paste Clipboard |
| `Shift+Insert` | Paste Primary Selection |
| `Shift+PgUp` / `Shift+PgDown` | Scroll Page Up / Down (primary screen) |

In copy mode, move with the arrows or `h j k l`. Shift extends a selection until you move without it. Use `v`, `V`, or `Ctrl+V` for persistent character, line, or rectangular selection. Enter or `y` copies and returns to the previous scroll position. Esc cancels.

**Settings → Terminal → Permissions** controls programs requesting desktop clipboard text over OSC 52. The default is **Ask First**. Only a focused terminal in the active window can request text. **Allow** shares clipboard text with the focused program without prompting, including on a remote server.

#### Image paste

Use **Ctrl+Shift+V** or the pane menu’s **Paste** on a local or remote Rex terminal:

- **Copy a file:** When the file manager marks one local PNG, JPEG, GIF, or WebP as copied, Paste uploads the original, including metadata, without prompting. Cut works like Copy; the source file stays in place.
- **Copy pixels:** A screenshot or editor crop uploads as PNG, even if it comes with a link to its source file rather than a file-manager copy marker.
- **Copy a path:** Path text and bare, unmarked file links paste as text without opening the file. Non-image and multiple-file selections also paste as text when available. Primary selection and Remote Control stay text-only.

Rex inserts the uploaded path once, without pressing Enter. If the shortcut can’t verify focus, use **Paste** from the intended pane’s menu. A coding agent needs access to the file on the Rex server and may need to be asked to read it.

**Limits:** 16 MiB each for encoded input and upload, 128 MiB decoded, 16,384 pixels per side, and 33,554,432 pixels total. Qt can fetch a larger clipboard offer before these checks run. Slow clipboard or filesystem access can stall capture, and a stuck file read can delay shutdown.

Use a trusted server and transport: the server may retain uploads, and Little Arms doesn’t verify that the data and control connections reach the same Rex instance. If the outcome is uncertain, check the pane before retrying; Little Arms won’t retry automatically.

#### Dropping files and folders

Drop up to 64 local files or folders onto a shell prompt. Little Arms quotes the paths and leaves Enter to you. On the default local Unix socket, it uses the original paths. For saved hosts and remote connections, it copies each item to the shell’s current directory first. This requires Rex’s filesystem service. Each copy gets a random suffix and Little Arms checks that the destination is free before uploading. Rex has no atomic no-replace option.

Open the upload icon in the pane header to check progress or cancel individual items. A folder includes hidden files. Remote uploads reject symbolic links, special files and trees with more than 65,536 entries. Supported shells are `sh`, `bash`, `zsh`, `dash`, `ash`, `ksh` and `fish`. If the shell or working directory changes during a transfer, check the original directory for completed copies.

### Pairing devices

Open **Settings → Server → Pair from Another Device**. Select a connected server and choose **Show QR** or **Copy URL** to share its address. The other device still needs network access. For a local Tailscale server, the address appears once HTTPS is ready. **Settings → Remote Hosts → Install Rex on Other Devices** has a separate App Store code and the server installation guide.

On supported Unix sockets, **Create Invitation** starts Rex’s experimental pairing network for one device. The private link expires after five minutes. Copy it only if you trust your clipboard history. Choose **Codes Match** only after checking all six digits on the device in your hand. **Close** ends the invitation. To revoke an existing device’s access, choose **Remove… → Revoke Access** under **Paired Devices**.

Rex servers with API revision 39 or newer can also report device policy. The Server page shows restrictions, features disabled at startup and any changes that need a server restart.

### Lists and key hints

Use Tab and Shift+Tab or the next and previous tab shortcuts to move through filtered Activity, then press Enter to visit a pane. **Select Next Row** and **Select Previous Row** in Shortcuts apply inside lists. With Vim motions disabled, Ctrl+K deletes from the cursor to the end of the search field. Bind **Show Key Hints** to a leader key to see available commands and keep the sequence open.

### Leader Sequences (`Ctrl+Space`, then key)

The leader key and the keys after it can be changed under **Leader** in **Settings > Shortcuts**: `Ctrl+S` as the leader for a tmux prefix, say, or `h` / `j` / `k` / `l` to focus panes.

| Key | Action |
| --- | --- |
| `v` | Split Right |
| `h` | Split Down |
| `x` | Close Pane |
| `z` | Zoom / Unzoom Pane |
| `f` | Float / Dock Pane |
| `=` | Balance Splits |
| `c` | New Tab |
| `k` | Close Tab |
| `r` | Rename Tab |
| `1` - `9` | Go to Tab 1 - 9 |
| `s` | Change Session |
| `C` | New Session |
| `R` | Rename Session |
| `K` | Close Session |
| `P` / `N` | Previous / Next Session |
| `?` | Command Palette |
| `Ctrl+Space` | Send literal `Ctrl+Space` to terminal |

## License

MIT. See [LICENSE](LICENSE). Bundled third-party notices for `libghostty-vt` and Lucide icons are in `LICENSES/`.
