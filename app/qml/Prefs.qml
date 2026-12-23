pragma Singleton
import QtCore

// Client settings that aren't the server's business (Rex keeps those in
// init.lua). Machine-written, so a plain settings file.
Settings {
    location: StandardPaths.writableLocation(StandardPaths.ConfigLocation) + "/little-arms/settings.ini"

    // Rex's toolbar layouts: "above", "below", "left" (sidebar) or "right".
    property string toolbarLayout: "left"
    property string toolbarBehavior: "always"         // always, hover, hidden
    property bool tabsFillAvailableSpace: false
    property string lastTabBehavior: "keep_session"
    property int undoCloseSeconds: 60
    property string tabIconColorMode: "always"        // always, active_pane, active_tab, never
    property int tabIconCount: 3                      // 0..5
    property bool sidebarVisible: true
    property real sidebarWidth: 240
    property int sidebarTextSize: 0                   // 0 = system, 11..16 px
    property bool showsNavigationButtons: false
    property bool vimMotionsInSearch: true
    property bool useTrackpadGestures: true
    property string sidebarSwipe: "swipe"            // swipe, option_swipe, off

    // Appearance & panes.
    property string colorScheme: "auto"               // auto, light, dark
    property string cornerStyle: "rex"                // rex, hyprland
    property bool tintWithTheme: true
    property string paneDensity: "comfortable"        // comfortable, compact
    property int terminalPaddingX: 10
    property int terminalPaddingY: 8
    property bool highlightFocusedPane: false
    property string activePaneBorderColor: "accent"   // accent, foreground, red, green, yellow, blue, magenta, cyan
    property real activePaneBorderOpacity: 0.9
    property string activePaneBorderAnimation: "fade" // fade, instant
    property bool autobalanceSplits: false
    property string animationStyle: "snappy"          // snappy, natural, off
    property string paneHeaderVisibility: "always"    // always, hover, hidden
    property real inactivePaneContentOpacity: 0.7
    property real inactivePaneSurfaceOpacity: 0.7
    property bool usesInactivePaneStylesInInactiveWindows: false
    // Import v0.1's mode and strength once. A faded surface was the same
    // color as the window, equivalent to zero surface opacity.
    function applyPaneFade(mode, strength) {
        const amount = Math.max(0, Math.min(0.9, strength));
        inactivePaneContentOpacity = mode === "both" || mode === "content" ? 1 - amount : 1;
        inactivePaneSurfaceOpacity = mode === "both" || mode === "surface" ? 0 : 1;
    }
    function importPaneFade() {
        const mode = value("fadeInactivePanes", "");
        if (mode) {
            applyPaneFade(mode, Number(value("inactivePaneFadeStrength", 0.35)));
            setValue("fadeInactivePanes", "");
        }
    }
    property bool focusFollowsMouse: false
    property string floatingTaskbarCorner: "bottom-right" // top-left, top-right, bottom-left, bottom-right

    // Themes.
    property string themeSource: "omarchy"            // omarchy, rex
    property string lightThemeId: "merino-light"
    property string darkThemeId: "merino-dark"
    property bool lightUseExtendedPalette: true
    property bool darkUseExtendedPalette: true

    // Terminal.
    property int fontDelta: 0
    property string terminalFontFamily: ""            // empty = Omarchy / system monospace
    property string terminalFontStyle: ""             // Regular, Light, Medium, etc.
    property string terminalBoldFace: ""
    property string terminalItalicFace: ""
    property string terminalBoldItalicFace: ""
    property int terminalFontWeight: 400              // 100..900
    property int terminalLineHeightPercent: 0         // -20..50
    property real terminalCharacterSpacing: 0         // -2..6 px
    property bool terminalAllowsLigatures: true
    property string terminalBoldItalic: "both"        // both, bold, italic, off
    property bool terminalFontSmoothing: true
    property bool terminalImproveTextContrast: true
    property bool terminalForceThemePalette: false
    property string terminalBoldBright: "off"         // off, always, light_themes, dark_themes
    property string terminalCursorStyle: "block"      // block, bar, underline
    property real terminalCursorThickness: 2
    property bool terminalCursorRounded: false
    property bool terminalCursorSmooth: false
    property string terminalCursorBlinkSpeed: "normal" // off, slow, normal, fast, custom
    property int terminalCursorBlinkIntervalMs: 530
    property bool terminalCursorStyleForced: false
    property bool showsKeySequenceHints: true
    property bool smoothTerminalResizing: true
    property bool terminalCopyOnSelect: false
    property bool terminalCopyAnimation: true
    property string terminalSelectionForeground: "theme" // theme, text, invert
    property string terminalSelectionBackground: "theme" // theme, accent
    property bool terminalSelectionRoundedCorners: true
    property string clipboardReadAccess: "ask"
    property string terminalCustomSchemeLinks: "ask"  // ask, always, never
    property string terminalTrustedSchemes: "[]"      // JSON array of schemes always allowed
    property bool prefersGeneratedTitles: true
    property string terminalStartupCommand: ""
    property string terminalDefaultFolder: ""

    // General & Remote Hosts.
    property string clientLabel: ""                   // rex.client.label; empty = hostname
    property bool remoteControl: false                // rex.client.remoteControl
    property string sshAgentChoice: "system"          // system, custom, none
    property string sshAgentCustomPath: ""

    // Notifications.
    property string notificationPosition: "bottom-right" // top-left, top-center, top-right, bottom-left, bottom-center, bottom-right
    property bool showsProgramStatusInTabs: true
    property bool showsIdleProgramsInActivity: false
    property bool animateBlockedTabs: true
    property string activityGrouping: "priority"      // priority, session
    property bool showsProgramActivityNotifications: true
    property bool playsProgramActivitySounds: false
    property real programActivitySoundVolume: 0.7
    property string programActivityStatusPrefs: "{}"  // JSON per-status overrides for working/blocked/error/done
    property bool allowsTerminalNotifications: true
    property bool notifyTailscaleSignIn: true
    property bool notifyTailscaleApproval: true
    property bool notifyTailscaleFailures: true

    // Integrations, Shortcuts, Developer & Session state.
    property bool agentsNameSessions: false           // rex.agents.names-sessions
    property string customShortcuts: "{}"             // JSON map: actionName -> shortcut string
    property string leaderShortcuts: "{}"             // JSON map: actionName -> key after the leader
    property bool developerModeEnabled: false
    property string terminalAnchor: "top"             // top, bottom
    property bool restoreFullscreen: false
    property string quickHost: "local"
    property string quickSessionId: ""
    property bool quickHideOnBlur: true
    property string quickEdge: "top"
    property string quickToolbar: "hidden"
    property string quickDisplay: "pointer"
    property string quickPaneDensity: "match"
    property real quickOpacity: 1
    property real quickWidth: 0.8
    property real quickHeight: 0.45
    property real windowOpacity: 1
    property real inactiveWindowOpacity: 1
    property string lastSessionId: ""
    property string collapsedSessions: "[]"
    property string collapsedHosts: "[]"
    property bool sidebarShowsActivity: false
    property bool sidebarOnlyOnlineHosts: false
}
