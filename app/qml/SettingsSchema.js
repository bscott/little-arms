.pragma library

// Every client setting Little Arms shows, laid out like Rex for Mac's
// Settings window (same sidebar order, grouped sections, sub-pages, and
// wording where they apply on Linux). The Settings overlay renders pages from
// these rows, its search spotlight filters them, and the command palette gets
// a `client.setting.*` command for each row that has an `action`.

var pages = [
    { id: "server", title: "Server", icon: "server", tint: 2, file: "ServerPage.qml", group: 0, header: true },
    { id: "general", title: "General", icon: "settings", tint: 8, group: 1 },
    { id: "remoteHosts", title: "Remote Hosts", icon: "globe", tint: 5, file: "RemoteHostsPage.qml", group: 1 },
    { id: "interface", title: "Interface", icon: "app-window", tint: 4, group: 2 },
    { id: "themes", title: "Themes", icon: "palette", tint: 6, file: "ThemesPage.qml", group: 2 },
    { id: "terminal", title: "Terminal", icon: "square-terminal", tint: 0, file: "TerminalPage.qml", group: 3 },
    { id: "shortcuts", title: "Shortcuts", icon: "command", tint: 8, file: "ShortcutsPage.qml", group: 3 },
    { id: "integrations", title: "Integrations", icon: "puzzle", tint: 5, file: "IntegrationsPage.qml", group: 3 },
    { id: "notifications", title: "Notifications", icon: "bell", tint: 1, file: "NotificationsPage.qml", group: 3 },
    { id: "developer", title: "Developer", icon: "wrench", tint: 8, group: 4 },
];

var subpages = {
    "interface:tabs": { id: "interface:tabs", parent: "interface", title: "Customize Tabs" },
    "interface:panes": { id: "interface:panes", parent: "interface", title: "Customize Panes" },
    "terminal:fonts": { id: "terminal:fonts", parent: "terminal", title: "Advanced Font Settings" },
};

var rows = [
    // General
    { key: "clientLabel", page: "general", section: "Client Info", control: "text", maxLength: 64, maxBytes: 64,
      placeholder: "This computer's name", placeholderSource: "hostName",
      title: "Label", desc: "Name this computer in client lists and for targeting it from rex commands." },
    { key: "remoteControl", page: "general", section: "Client Info", control: "switch",
      title: "Remote Control", desc: "Let Rex and other clients perform actions in this app." },

    { key: "startAtLogin", page: "general", section: "Startup", control: "login",
      title: "Open Little Arms at login", desc: "Add a desktop autostart entry for this user." },

    // Interface
    { key: "quickHost", page: "interface", section: "Quick Terminal", control: "host",
      title: "Host", desc: "Choose the server for a separate terminal. Bind little-arms --quick-terminal in your desktop for a global shortcut." },
    { key: "quickHideOnBlur", page: "interface", section: "Quick Terminal", control: "switch",
      title: "Hide when focus is lost", desc: "Return to your previous window without closing the shell." },
    { key: "quickEdge", page: "interface", section: "Quick Terminal", control: "menu",
      title: "Pin to", desc: "Window placement depends on your window manager.",
      choices: [{id: "top", title: "Top"}, {id: "left", title: "Left"}, {id: "bottom", title: "Bottom"}, {id: "right", title: "Right"}] },
    { key: "quickDisplay", page: "interface", section: "Quick Terminal", control: "menu", title: "Display",
      desc: "Some Wayland desktops choose the display and position.",
      choices: [{id: "pointer", title: "Under Pointer"}, {id: "primary", title: "Primary"}] },
    { key: "quickWidth", page: "interface", section: "Quick Terminal", control: "slider",
      title: "Width", min: 0.25, max: 1, step: 0.05, unit: "%" },
    { key: "quickHeight", page: "interface", section: "Quick Terminal", control: "slider",
      title: "Height", min: 0.2, max: 1, step: 0.05, unit: "%" },
    { key: "quickToolbar", page: "interface", section: "Quick Terminal", control: "menu", title: "Toolbar",
      choices: [{ id: "always", title: "Always Show" }, { id: "hover", title: "On Hover" }, { id: "hidden", title: "Hidden" }] },
    { key: "quickPaneDensity", page: "interface", section: "Quick Terminal", control: "menu", title: "Pane style",
      choices: [{id: "match", title: "Match Workspace"}, {id: "comfortable", title: "Comfortable"}, {id: "compact", title: "Compact"}] },
    { key: "quickOpacity", page: "interface", section: "Quick Terminal", control: "slider",
      title: "Window opacity", desc: "Where supported by the compositor.", min: 0.4, max: 1, step: 0.05, unit: "%" },
    { key: "colorScheme", page: "interface", section: "Appearance", control: "segmented",
      title: "Color scheme", desc: "Follow the system or Omarchy appearance, or lock Light or Dark mode.",
      choices: [{ id: "auto", title: "Auto" }, { id: "light", title: "Light" }, { id: "dark", title: "Dark" }],
      action: "client.setting.interface.appearance.scheme", paletteTitle: "Color Scheme" },
    { key: "windowOpacity", page: "interface", section: "Appearance", control: "slider",
      title: "Window opacity", desc: "Affects the whole window on supported desktops.", min: 0.4, max: 1, step: 0.05, unit: "%" },
    { key: "inactiveWindowOpacity", page: "interface", section: "Appearance", control: "slider",
      title: "Inactive window opacity", min: 0.4, max: 1, step: 0.05, unit: "%" },
    { key: "cornerStyle", page: "interface", section: "Appearance", control: "segmented",
      title: "Corner style", desc: "Use Rex's soft corners, or match Hyprland's decoration:rounding.",
      choices: [{ id: "rex", title: "Rex" }, { id: "hyprland", title: "Match Hyprland" }],
      action: "client.setting.interface.appearance.corners", paletteTitle: "Corner Style" },
    { key: "tintWithTheme", page: "interface", section: "Appearance", control: "switch",
      title: "Tint with theme", desc: "Apply the selected theme's colors to interface surfaces.",
      action: "client.setting.interface.appearance.tint", paletteTitle: "Tint with Theme" },

    { key: "toolbarLayout", page: "interface", section: "Toolbar", control: "segmented",
      title: "Toolbar layout", desc: "Place the toolbar and its tabs above or below the panes, or on the left or right of the window.",
      choices: [{ id: "above", title: "Above", icon: "panel-top" }, { id: "left", title: "Left", icon: "panel-left" },
                { id: "right", title: "Right", icon: "panel-right" }, { id: "below", title: "Below", icon: "panel-bottom" }],
      action: "client.setting.interface.toolbar.layout", paletteTitle: "Toolbar Layout" },
    { key: "toolbarBehavior", page: "interface", section: "Toolbar", control: "menu",
      title: "Toolbar behavior", desc: "Always show the toolbar, show it when the pointer reaches the edge, or keep it hidden.",
      choices: [{ id: "always", title: "Always show" }, { id: "hover", title: "Show on hover" }, { id: "hidden", title: "Hidden" }],
      action: "client.setting.interface.toolbar.auto_hide_toolbar", paletteTitle: "Toolbar Behavior" },
    { page: "interface", targetPage: "interface:tabs", section: "Toolbar", control: "link",
      title: "Customize tabs", desc: "Last tab behavior, tab width, and tab icon colors and counts." },

    { key: "undoCloseSeconds", page: "interface", section: "Undo Close", control: "slider",
      min: 0, max: 300, step: 5, unit: "s", title: "Time limit",
      desc: "How long a closed pane, tab or session keeps running for Undo Close. Choose Off to close immediately.",
      action: "client.setting.interface.undo_close.time_limit", paletteTitle: "Change Undo Close Time" },

    { key: "paneDensity", page: "interface", section: "Panes", control: "segmented",
      title: "Pane style", desc: "Choose Comfortable or Compact pane surfaces and spacing.",
      choices: [{ id: "comfortable", title: "Comfortable", icon: "layout-grid" }, { id: "compact", title: "Compact", icon: "grid-2x2" }],
      action: "client.setting.interface.panes.density", paletteTitle: "Pane Style" },
    { key: "paneHeaderVisibility", page: "interface", section: "Panes", control: "menu",
      title: "Pane header behavior", desc: "Show the title and controls above each pane.",
      choices: [{ id: "always", title: "Always show" }, { id: "hover", title: "Show on hover" }, { id: "hidden", title: "Hidden" }],
      action: "client.setting.interface.panes.headers", paletteTitle: "Pane Header Behavior" },
    { page: "interface", targetPage: "interface:panes", section: "Panes", control: "link",
      title: "Customize panes", desc: "Padding, active pane highlight, fading, splits, and floating windows." },

    { key: "sidebarTextSize", page: "interface", section: "Window", control: "menu",
      title: "Sidebar text size", desc: "Set the size of session and tab titles in the sidebar.",
      choices: [{ id: 0, title: "System" }, { id: 11, title: "Small" }, { id: 13, title: "Medium" }, { id: 15, title: "Large" }],
      showIf: function (p) { return p.toolbarLayout === "left" || p.toolbarLayout === "right"; },
      action: "client.setting.interface.window.sidebar_text_size", paletteTitle: "Sidebar Text Size" },
    { key: "sidebarVisible", page: "interface", section: "Window", control: "switch",
      title: "Show sidebar", desc: "Show the sidebar in the Left and Right toolbar layouts.",
      showIf: function (p) { return p.toolbarLayout === "left" || p.toolbarLayout === "right"; } },
    { key: "sidebarWidth", page: "interface", section: "Window", control: "slider", min: 200, max: 360, step: 4,
      unit: "px", title: "Sidebar width", desc: "How wide the sidebar is in the Left and Right toolbar layouts.",
      showIf: function (p) { return p.toolbarLayout === "left" || p.toolbarLayout === "right"; } },
    { key: "showsNavigationButtons", page: "interface", section: "Window", control: "switch",
      title: "Show Back and Forward buttons", desc: "Step through the panes you've focused, like a browser." },

    { key: "sidebarSwipe", page: "interface", section: "Window", control: "menu",
      title: "Swipe to show or hide the sidebar", desc: "Swipe horizontally over a terminal with a trackpad.",
      choices: [{ id: "swipe", title: "Swipe" }, { id: "option_swipe", title: "Alt + Swipe" }, { id: "off", title: "Off" }],
      showIf: p => p.useTrackpadGestures && (p.toolbarLayout === "left" || p.toolbarLayout === "right"),
      action: "client.setting.interface.window.sidebar_swipe", paletteTitle: "Sidebar Swipe Gesture" },
    { key: "useTrackpadGestures", page: "interface", section: "Keyboard and Trackpad", control: "switch",
      title: "Use trackpad gestures", desc: "Spread two fingers over a pane to zoom it, pinch to restore it or swipe to toggle the sidebar.",
      action: "client.setting.interface.keyboard_trackpad.use_gestures", paletteTitle: "Use Trackpad Gestures" },
    { key: "vimMotionsInSearch", page: "interface", section: "Keyboard and Trackpad", control: "switch",
      title: "Vim motions in list search fields", desc: "Ctrl+J and Ctrl+K move the highlight in the command palette and pickers." },

    { key: "animationStyle", page: "interface", section: "Animation", control: "segmented",
      title: "Animation style", desc: "How panes move, open and close. Off while Hyprland's animations are off.",
      choices: [{ id: "snappy", title: "Snappy" }, { id: "natural", title: "Natural" }, { id: "off", title: "Off" }],
      action: "client.setting.interface.animation.style", paletteTitle: "Animation Style" },

    // Interface > Customize Tabs
    { key: "lastTabBehavior", page: "interface:tabs", section: "Closing tabs", control: "menu",
      title: "Closing last tab", desc: "What happens when you close the last tab or its program exits.",
      choices: [{ id: "keep_session", title: "Keep session" }, { id: "close_session", title: "Close session" }],
      action: "client.setting.interface.tab_closing.last_tab", paletteTitle: "Closing Last Tab" },
    { key: "tabsFillAvailableSpace", page: "interface:tabs", section: "Tab behavior", control: "switch",
      title: "Tabs fill available space", desc: "In horizontal toolbars, expand tabs equally to fill the bar.",
      action: "client.setting.interface.tab_behavior.fill", paletteTitle: "Tabs Fill Available Space" },
    { key: "tabIconColorMode", page: "interface:tabs", section: "Tab icons", control: "menu",
      title: "Use color for tab icons", desc: "When program icons in tabs keep their brand colors.",
      choices: [{ id: "always", title: "Always" }, { id: "active_tab", title: "For active tabs" }, { id: "never", title: "Never" }],
      action: "client.setting.interface.tabs.color", paletteTitle: "Use Color for Tab Icons" },
    { key: "tabIconCount", page: "interface:tabs", section: "Tab icons", control: "menu",
      title: "Show tab icons", desc: "How many stacked program icons each tab can display.",
      choices: [{ id: 0, title: "None" }, { id: 1, title: "Up to 1" }, { id: 2, title: "Up to 2" },
                { id: 3, title: "Up to 3" }, { id: 4, title: "Up to 4" }, { id: 5, title: "Up to 5" }],
      action: "client.setting.interface.tabs.count", paletteTitle: "Show Tab Icons" },

    // Interface > Customize Panes
    { key: "terminalPaddingX", page: "interface:panes", section: "Padding", control: "slider", min: 0, max: 24, step: 2,
      unit: "px", title: "Padding X", desc: "Space to the left and right of terminal text.",
      action: "client.setting.interface.pane_padding.horizontal", paletteTitle: "Pane Padding X" },
    { key: "terminalPaddingY", page: "interface:panes", section: "Padding", control: "slider", min: 0, max: 24, step: 2,
      unit: "px", title: "Padding Y", desc: "Space below terminal text, and above it when pane headers are hidden.",
      action: "client.setting.interface.pane_padding.vertical", paletteTitle: "Pane Padding Y" },
    { key: "highlightFocusedPane", page: "interface:panes", section: "Active Pane", control: "switch",
      title: "Highlight active pane edges", desc: "Highlight the edges of the focused pane, following focus.",
      action: "client.setting.interface.active_panes.active_border", paletteTitle: "Highlight Active Pane Edges" },
    { key: "activePaneBorderColor", page: "interface:panes", section: "Active Pane", control: "menu",
      title: "Highlight color", desc: "Draw the active pane highlight in the accent, text, or a palette color.",
      choices: [{ id: "accent", title: "Accent" }, { id: "foreground", title: "Text" }, { id: "blue", title: "Blue" },
                { id: "cyan", title: "Cyan" }, { id: "green", title: "Green" }, { id: "yellow", title: "Yellow" },
                { id: "magenta", title: "Magenta" }, { id: "red", title: "Red" }],
      showIf: function (p) { return !!p.highlightFocusedPane; },
      action: "client.setting.interface.active_panes.active_border_color", paletteTitle: "Active Pane Highlight Color" },
    { key: "activePaneBorderOpacity", page: "interface:panes", section: "Active Pane", control: "slider",
      min: 0.2, max: 1.0, step: 0.05, unit: "%", title: "Highlight opacity",
      desc: "How strongly the active pane edge highlight draws.",
      showIf: function (p) { return !!p.highlightFocusedPane; },
      action: "client.setting.interface.active_panes.active_border_opacity", paletteTitle: "Active Pane Highlight Opacity" },
    { key: "activePaneBorderAnimation", page: "interface:panes", section: "Active Pane", control: "menu",
      title: "Animate active pane highlight", desc: "Fade the highlight to the newly focused pane, or switch it at once.",
      choices: [{ id: "fade", title: "Fade" }, { id: "instant", title: "Instant" }],
      showIf: function (p) { return !!p.highlightFocusedPane; },
      action: "client.setting.interface.active_panes.active_border_animation", paletteTitle: "Animate Active Pane Highlight" },
    { key: "inactivePaneContentOpacity", page: "interface:panes", section: "Inactive Panes", control: "slider",
      min: 0.1, max: 1, step: 0.05, unit: "%", title: "Content opacity",
      desc: "How strongly text and images appear in unfocused panes.",
      action: "client.setting.interface.inactive_panes.content_opacity", paletteTitle: "Inactive Pane Content Opacity" },
    { key: "inactivePaneSurfaceOpacity", page: "interface:panes", section: "Inactive Panes", control: "slider",
      min: 0, max: 1, step: 0.05, unit: "%", title: "Surface opacity",
      desc: "At zero, unfocused panes blend into the window.",
      action: "client.setting.interface.inactive_panes.surface_opacity", paletteTitle: "Inactive Pane Surface Opacity" },
    { key: "usesInactivePaneStylesInInactiveWindows", page: "interface:panes", section: "Inactive Panes", control: "switch",
      title: "Fade panes for inactive windows", desc: "Apply these values to every pane while another window has focus.",
      action: "client.setting.interface.active_panes.inactive_window", paletteTitle: "Fade Panes for Inactive Windows" },
    { key: "autobalanceSplits", page: "interface:panes", section: "Splits & Focus", control: "switch",
      title: "Autobalance splits", desc: "Evenly resize a tab's panes when a split opens or closes.",
      action: "client.setting.interface.splits_focus.autobalance", paletteTitle: "Autobalance Splits" },
    { key: "focusFollowsMouse", page: "interface:panes", section: "Splits & Focus", control: "switch",
      title: "Focus follows mouse", desc: "Focus a pane by moving the pointer over it, without clicking.",
      action: "client.setting.interface.splits_focus.focus_follows_mouse", paletteTitle: "Focus Follows Mouse" },
    { key: "floatingTaskbarCorner", page: "interface:panes", section: "Floating Windows", control: "menu",
      title: "Minimized floating windows", desc: "The corner of a tab where minimized floating windows line up.",
      choices: [{ id: "top-left", title: "Top Left" }, { id: "top-right", title: "Top Right" },
                { id: "bottom-left", title: "Bottom Left" }, { id: "bottom-right", title: "Bottom Right" }],
      paletteTitle: "Minimized Floating Windows" },

    // Terminal > Advanced Font Settings (sub-page)
    { key: "terminalBoldFace", page: "terminal:fonts", section: "Font Faces", control: "face", title: "Bold face" },
    { key: "terminalItalicFace", page: "terminal:fonts", section: "Font Faces", control: "face", title: "Italic face" },
    { key: "terminalBoldItalicFace", page: "terminal:fonts", section: "Font Faces", control: "face", title: "Bold italic face" },
    { key: "terminalCharacterSpacing", page: "terminal:fonts", section: "Spacing", control: "slider",
      min: -2, max: 6, step: 0.5, unit: "px", title: "Character spacing",
      desc: "Tighten or widen terminal character spacing.",
      action: "client.setting.terminal.advanced_fonts.character_spacing", paletteTitle: "Character Spacing" },
    { key: "terminalAllowsLigatures", page: "terminal:fonts", section: "Rendering", control: "switch",
      title: "Ligatures", desc: "Join characters like -> and != into single symbols when the font supports them.",
      action: "client.setting.terminal.advanced_fonts.ligatures", paletteTitle: "Ligatures" },
    { key: "terminalBoldItalic", page: "terminal:fonts", section: "Rendering", control: "menu",
      title: "Render bold and italic", desc: "Draw bold and italic text, only one of them, or neither.",
      choices: [{ id: "both", title: "Bold & Italic" }, { id: "bold", title: "Bold Only" },
                { id: "italic", title: "Italic Only" }, { id: "off", title: "Off" }],
      action: "client.setting.terminal.advanced_fonts.bold_italic", paletteTitle: "Render Bold and Italic" },
    { key: "terminalFontSmoothing", page: "terminal:fonts", section: "Rendering", control: "switch",
      title: "Font smoothing", desc: "Smooth the edges of terminal text.",
      action: "client.setting.terminal.advanced_fonts.smoothing", paletteTitle: "Font Smoothing" },

    // Searchable / palette-indexed rows for custom pages (Themes, Terminal, Notifications, Integrations, Shortcuts, Server, Remote Hosts)
    { key: "terminalDefaultFolder", page: "terminal", section: "New Sessions", control: "text", customOnly: true,
      title: "Default folder", desc: "Use an absolute path on the selected host. Leave blank to start in its home folder.",
      placeholder: "Home folder", maxLength: 4096,
      action: "client.setting.terminal.new_sessions.default_folder", paletteTitle: "New Session Default Folder" },
    { key: "themeSource", page: "themes", section: "Colors", control: "segmented", customOnly: true,
      title: "Theme source", desc: "Follow the current Omarchy theme, or choose from Rex's Light and Dark theme galleries.",
      choices: [{ id: "omarchy", title: "Omarchy" }, { id: "rex", title: "Rex Themes" }],
      action: "client.setting.themes.source", paletteTitle: "Theme Source" },
    { key: "fontDelta", page: "terminal", section: "Typography", control: "stepper", min: -8, max: 24, customOnly: true,
      title: "Font size", desc: "Terminal text size.",
      action: "client.setting.terminal.typography.size", paletteTitle: "Terminal Font Size" },
    { key: "terminalImproveTextContrast", page: "terminal", section: "Colors", control: "switch", customOnly: true,
      title: "Improve text contrast", desc: "Adjust unreadable text against its background.",
      action: "client.setting.terminal.colors.contrast", paletteTitle: "Improve Text Contrast" },
    { key: "terminalForceThemePalette", page: "terminal", section: "Colors", control: "switch", customOnly: true,
      title: "Force theme palette for text", desc: "Map text colors to the nearest theme color.",
      action: "client.setting.terminal.colors.palette", paletteTitle: "Force Theme Palette for Text" },
    { key: "terminalBoldBright", page: "terminal", section: "Colors", control: "menu", customOnly: true,
      title: "Bold text uses bright colors", desc: "Use the bright ANSI palette for bold text.",
      choices: [{ id: "off", title: "Off" }, { id: "always", title: "Always" },
                { id: "light_themes", title: "Light Themes" }, { id: "dark_themes", title: "Dark Themes" }],
      action: "client.setting.terminal.colors.bold_bright", paletteTitle: "Bold Text Uses Bright Colors" },
    { key: "terminalCursorThickness", page: "terminal", section: "Cursor", control: "slider", customOnly: true,
      min: 0.5, max: 3, step: 0.5, unit: "px", title: "Adjust thickness",
      desc: "Width of the bar, underline and outline cursors." },
    { key: "terminalCursorRounded", page: "terminal", section: "Cursor", control: "switch", customOnly: true,
      title: "Rounded cursor" },
    { key: "terminalCursorSmooth", page: "terminal", section: "Cursor", control: "switch", customOnly: true,
      title: "Smooth movement", desc: "Glide between cells unless motion is reduced." },
    { key: "terminalCursorStyle", page: "terminal", section: "Cursor", control: "menu", customOnly: true,
      title: "Cursor style", desc: "Choose a block, bar, or underline cursor.",
      choices: [{ id: "block", title: "Block" }, { id: "bar", title: "Bar" }, { id: "underline", title: "Underline" }],
      action: "client.setting.terminal.cursor.style", paletteTitle: "Cursor Style" },
    { key: "terminalCursorBlinkSpeed", page: "terminal", section: "Cursor", control: "menu", customOnly: true,
      title: "Blink speed", desc: "How fast the terminal cursor blinks.",
      choices: [{ id: "off", title: "Off" }, { id: "slow", title: "Slow" }, { id: "normal", title: "Normal" },
                { id: "fast", title: "Fast" }, { id: "custom", title: "Custom" }],
      action: "client.setting.terminal.cursor.blink", paletteTitle: "Cursor Blink Speed" },
    { key: "terminalCursorStyleForced", page: "terminal", section: "Cursor", control: "switch", customOnly: true,
      title: "Force cursor style", desc: "Ignore application requests to change cursor shape.",
      action: "client.setting.terminal.cursor.force", paletteTitle: "Force Cursor Style" },
    { key: "showsKeySequenceHints", page: "terminal", section: "Keyboard", control: "switch", customOnly: true,
      title: "Show key sequence hints", desc: "Show the keys that can come next after the first key of a sequence.",
      action: "client.setting.terminal.keyboard.sequence_hints", paletteTitle: "Show Key Sequence Hints" },
    { key: "smoothTerminalResizing", page: "terminal", section: "Resizing", control: "switch", customOnly: true,
      title: "Smooth terminal resizing", desc: "Reflow text on the frame a pane changes size.",
      action: "client.setting.terminal.resizing.smooth", paletteTitle: "Smooth Terminal Resizing" },
    { key: "terminalCopyOnSelect", page: "terminal", section: "Selection", control: "switch", customOnly: true,
      title: "Copy on selection", desc: "Automatically copy selected terminal text to the clipboard.",
      action: "client.setting.terminal.selection.copy_on_select", paletteTitle: "Copy on Selection" },
    { key: "terminalCustomSchemeLinks", page: "terminal", section: "Links", control: "menu", customOnly: true,
      title: "Links that open apps", desc: "Ask before, always, or never open links such as ssh:// that launch another app.",
      choices: [{ id: "ask", title: "Ask First" }, { id: "always", title: "Always" }, { id: "never", title: "Never" }],
      action: "client.setting.terminal.links.custom_schemes", paletteTitle: "Links That Open Apps" },
    { key: "prefersGeneratedTitles", page: "terminal", section: "Titles", control: "switch", customOnly: true,
      title: "Prefer generated titles", desc: "Show the running program and its directory instead of titles that shells set.",
      action: "client.setting.terminal.titles.prefer_generated", paletteTitle: "Prefer Generated Titles" },

    { key: "notificationPosition", page: "notifications", section: "In-App Notifications", control: "menu", customOnly: true,
      title: "Notification position", desc: "Choose where floating notifications appear in the window.",
      choices: [{ id: "top-left", title: "Top Left" }, { id: "top-center", title: "Top Center" }, { id: "top-right", title: "Top Right" },
                { id: "bottom-left", title: "Bottom Left" }, { id: "bottom-center", title: "Bottom Center" }, { id: "bottom-right", title: "Bottom Right" }],
      action: "client.setting.notifications.overview.position", paletteTitle: "Notification Position" },
    { key: "showsProgramStatusInTabs", page: "notifications", section: "Program Activity", control: "switch", customOnly: true,
      title: "Show activity in tabs", desc: "Show working dots, progress pies, and needs-attention dots on tabs.",
      action: "client.setting.notifications.activity.tab_activity", paletteTitle: "Show Activity in Tabs" },
    { key: "showsIdleProgramsInActivity", page: "notifications", section: "Program Activity", control: "switch", customOnly: true,
      title: "Include idle processes in activity", desc: "Keep tabs whose programs report idle in the Activity list.",
      action: "client.setting.notifications.activity.idle_in_activity", paletteTitle: "Include Idle Processes in Activity" },
    { key: "showsProgramActivityNotifications", page: "notifications", needsNotifySend: true, section: "Program Activity", control: "switch", customOnly: true,
      title: "Show system notifications", desc: "Send a desktop notification when a program reports status in the background.",
      action: "client.setting.notifications.activity.system_notifications", paletteTitle: "Show System Notifications" },
    { key: "playsProgramActivitySounds", page: "notifications", section: "Program Activity", control: "switch", customOnly: true,
      title: "Play sounds", desc: "Play a sound when a program in a tab is blocked, errors, or finishes.",
      action: "client.setting.notifications.activity.sounds", paletteTitle: "Play Activity Sounds" },
    { key: "allowsTerminalNotifications", page: "notifications", needsNotifySend: true, section: "System Notifications", control: "switch", customOnly: true,
      title: "Terminal notifications", desc: "Let programs send desktop notifications with OSC 9 or OSC 777.",
      action: "client.setting.notifications.macos.terminal_notifications", paletteTitle: "Terminal Notifications" },

    // Developer
    { key: "developerModeEnabled", page: "developer", section: "Developer", control: "switch",
      title: "Developer Mode", desc: "Show settings for development and debugging.",
      action: "client.setting.developer.mode.enabled", paletteTitle: "Developer Mode" },
    { key: "terminalAnchor", page: "developer", section: "Experimental Features", control: "segmented",
      title: "Terminal anchoring", desc: "Pin terminal text to the top or the bottom of each pane.",
      choices: [{ id: "top", title: "Top" }, { id: "bottom", title: "Bottom" }],
      showIf: function (p) { return !!p.developerModeEnabled; },
      action: "client.setting.developer.experimental.terminal_anchor", paletteTitle: "Terminal Anchoring" },

    // Search links for custom pages
    { page: "integrations", section: "Coding Agents", control: "link",
      title: "Integrate with available agents", desc: "Install Rex's skill and session hooks for Claude Code, Codex, OpenCode and Pi." },
    { page: "shortcuts", section: "Shortcuts", control: "link",
      title: "Keyboard shortcuts", desc: "Record, search, and reset keyboard shortcuts for every action." },
    { page: "server", section: "Rex Server", control: "link",
      title: "Server status", desc: "Manage the local Rex server, version, and Remote Address." },
    { page: "server", section: "Devices", control: "link",
      title: "Pair from Another Device", desc: "Show a QR code, check device policy, or remove paired devices." },
    { page: "remoteHosts", section: "Install Rex", control: "link",
      title: "Install Rex on Other Devices", desc: "Get Rex for iOS and iPadOS or set up another server." },
    { page: "server", section: "Tailscale", control: "link",
      title: "Serve over Tailscale", desc: "Reach this server from your other devices over your tailnet." },
    { page: "remoteHosts", section: "Remote hosts", control: "link",
      title: "Remote hosts", desc: "Add, edit, and manage remote Rex hosts and SSH agent settings." },
    { page: "themes", section: "Import Theme", control: "link",
      title: "Import a Ghostty or iTerm theme file", desc: "Add a custom theme matched to Light or Dark mode." },
];

function page(id) {
    for (var i = 0; i < pages.length; i++)
        if (pages[i].id === id) return pages[i];
    if (subpages[id]) return subpages[id];
    return null;
}

function topPageId(id) {
    if (subpages[id]) return subpages[id].parent;
    return id;
}

function row(key) {
    for (var i = 0; i < rows.length; i++)
        if (rows[i].key === key) return rows[i];
    return null;
}

function rowForAction(name) {
    for (var i = 0; i < rows.length; i++)
        if (rows[i].action === name) return rows[i];
    return null;
}

function visible(r, prefs) {
    return !r.showIf || r.showIf(prefs);
}

// How a value reads on the right of a palette row.
function label(key, value) {
    var r = row(key);
    if (!r) return "";
    if (r.control === "switch") return value ? "On" : "Off";
    if (r.choices) {
        for (var i = 0; i < r.choices.length; i++)
            if (r.choices[i].id === value) return r.choices[i].title;
    }
    return "";
}

// Rows whose title, description, section or page match every word.
function search(query, prefs) {
    var words = String(query).toLowerCase().split(/\s+/).filter(function (w) { return w.length > 0; });
    if (!words.length) return [];
    return rows.filter(function (r) {
        if (!visible(r, prefs)) return false;
        var p = page(r.page);
        var hay = [r.title, r.desc, r.section, p ? p.title : "", r.paletteTitle || ""].join(" ").toLowerCase();
        return words.every(function (w) { return hay.indexOf(w) >= 0; });
    });
}
