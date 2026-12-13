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
- Tiled splits, multi-pane floating windows, pane zoom, drag-and-drop tabs/panes, and session/tab activity tracking
- Automatic Omarchy theme sync plus built-in Rex themes and Ghostty/iTerm theme import
- Command Palette, interactive Settings window, and customizable keyboard shortcuts

## Installing

Little Arms is a client only and requires a Rex server (either installed locally or reachable on a remote host). The Rex server is not distributed in public package repositories — follow the [Rex installation guide](https://www.superlogical.com/rex/docs/installation) (account sign-in required) to install it.

### Omarchy

Install `little-arms` from the Omarchy package repository:

```sh
sudo pacman -S little-arms
```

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

Install it into your user profile:

```sh
nix profile install github:ryanrhughes/little-arms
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
- Qt 6.9+ development packages: Base, Declarative (Qt Quick), Wayland, SVG, and ShaderTools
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
little-arms -S /path/to/rex.sock             # Connect to a specific Rex socket or endpoint
little-arms -e nvim                          # Open a command in a new pane
```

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
| `Ctrl+Shift+V` | Paste Clipboard |
| `Shift+Insert` | Paste Primary Selection |
| `Shift+PgUp` / `Shift+PgDown` | Scroll Page Up / Down (primary screen) |

#### Image paste

Use **Ctrl+Shift+V** or the pane menu’s **Paste** on a local or remote Rex terminal:

- **Copy a file:** When the file manager marks one local PNG, JPEG, GIF, or WebP as copied, Paste uploads the original, including metadata, without prompting. Cut works like Copy; the source file stays in place.
- **Copy pixels:** A screenshot or editor crop uploads as PNG, even if it comes with a link to its source file rather than a file-manager copy marker.
- **Copy a path:** Path text and bare, unmarked file links paste as text without opening the file. Non-image and multiple-file selections also paste as text when available. Primary selection and Remote Control stay text-only.

Rex inserts the uploaded path once, without pressing Enter. If the shortcut can’t verify focus, use **Paste** from the intended pane’s menu. A coding agent needs access to the file on the Rex server and may need to be asked to read it.

**Limits:** 16 MiB each for encoded input and upload, 128 MiB decoded, 16,384 pixels per side, and 33,554,432 pixels total. Qt can fetch a larger clipboard offer before these checks run. Slow clipboard or filesystem access can stall capture, and a stuck file read can delay shutdown.

Use a trusted server and transport: the server may retain uploads, and Little Arms doesn’t verify that the data and control connections reach the same Rex instance. If the outcome is uncertain, check the pane before retrying; Little Arms won’t retry automatically.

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
