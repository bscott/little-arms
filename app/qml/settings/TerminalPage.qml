import QtQuick
import LittleArms
import "../SettingsSchema.js" as Schema

// Settings > Terminal: matches Rex for Mac's Typography bar + live preview,
// Colors, Cursor (with live preview), Keyboard, Resizing, Selection (with live
// preview), Links, Titles, and Shell sections.
Flickable {
    id: page
    signal navigate(string pageId)

    property bool showFontPicker: false
    property bool allFontsMode: false
    property string fontSearch: ""
    readonly property string activeFontFamily: Prefs.terminalFontFamily || Style.t.monoFont
    readonly property int effectiveFontSize: Math.max(7, Style.t.monoSize + Prefs.fontDelta)
    readonly property var fontList: {
        const list = Notifier.fontFamilies(!allFontsMode);
        const q = fontSearch.trim().toLowerCase();
        if (!q) return list;
        return list.filter(f => f.toLowerCase().indexOf(q) >= 0);
    }
    readonly property var styleChoices: {
        const styles = Notifier.fontStyles(activeFontFamily);
        const out = [{ id: "", title: "Default" }];
        for (const s of styles) out.push({ id: s, title: s });
        return out;
    }
    function chooseFamily(name) {
        if (name === Prefs.terminalFontFamily) return;
        Prefs.terminalFontFamily = name;
        Prefs.terminalFontStyle = "";
        Prefs.terminalBoldFace = "";
        Prefs.terminalItalicFace = "";
        Prefs.terminalBoldItalicFace = "";
    }
    readonly property var trustedSchemes: {
        try { return JSON.parse(Prefs.terminalTrustedSchemes || "[]"); }
        catch (e) { return []; }
    }
    function removeTrustedScheme(scheme) {
        const next = trustedSchemes.filter(s => s !== scheme);
        Prefs.terminalTrustedSchemes = JSON.stringify(next);
    }

    // Live cursor blink preview.
    property bool previewBlinkOn: true
    Timer {
        interval: Prefs.terminalCursorBlinkSpeed === "slow" ? 800
                : Prefs.terminalCursorBlinkSpeed === "fast" ? 300
                : Prefs.terminalCursorBlinkSpeed === "custom" ? Math.max(150, Math.min(2000, Prefs.terminalCursorBlinkIntervalMs))
                : 530
        repeat: true
        running: Prefs.terminalCursorBlinkSpeed !== "off"
        onTriggered: page.previewBlinkOn = !page.previewBlinkOn
    }

    contentHeight: column.implicitHeight + 40
    clip: true
    boundsBehavior: Flickable.StopAtBounds

    Column {
        id: column
        x: 24
        y: 18
        width: page.width - 48
        spacing: 20

        // Typography
        SettingGroup {
            title: "Typography"

            SettingRow {
                title: "Terminal font"
                Row {
                    spacing: 10
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: page.activeFontFamily + (Prefs.terminalFontFamily ? "" : " (System)")
                        color: Style.t.textSecondary
                        font.family: page.activeFontFamily
                        font.pixelSize: 13
                        renderType: Text.NativeRendering
                    }
                    SettingButton {
                        text: page.showFontPicker ? "Done" : "Choose…"
                        onClicked: { page.showFontPicker = !page.showFontPicker; page.fontSearch = ""; }
                    }
                }
            }

            // Inline font picker drawer.
            Item {
                visible: page.showFontPicker
                width: parent ? parent.width : 400
                height: visible ? 220 : 0
                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 10
                    radius: Style.r(8)
                    color: Style.t.chrome
                    border.width: 1
                    border.color: Style.t.cardBorder
                    Column {
                        anchors.fill: parent
                        anchors.margins: 8
                        spacing: 6
                        Row {
                            width: parent.width
                            spacing: 6
                            Rectangle {
                                width: parent.width - toggleAll.width - resetFont.width - 12
                                height: 26; radius: Style.r(6); color: Style.t.field
                                border.width: 1; border.color: Style.t.cardBorder
                                TextInput {
                                    id: fontSearchInput
                                    anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8
                                    verticalAlignment: TextInput.AlignVCenter
                                    color: Style.t.text; font.family: Style.uiFont; font.pixelSize: 12; clip: true
                                    text: page.fontSearch
                                    onTextChanged: page.fontSearch = text
                                    Text { visible: !fontSearchInput.text; anchors.verticalCenter: parent.verticalCenter
                                           text: "Filter installed fonts…"; color: Style.t.textPlaceholder; font: fontSearchInput.font }
                                }
                            }
                            SettingButton {
                                id: toggleAll
                                text: page.allFontsMode ? "All Fonts" : "Monospace"
                                onClicked: page.allFontsMode = !page.allFontsMode
                            }
                            SettingButton {
                                id: resetFont
                                text: "Default"
                                enabled: Prefs.terminalFontFamily !== ""
                                onClicked: page.chooseFamily("")
                            }
                        }
                        ListView {
                            width: parent.width
                            height: parent.height - 34
                            clip: true
                            model: page.fontList
                            delegate: Rectangle {
                                required property string modelData
                                readonly property bool chosen: Prefs.terminalFontFamily === modelData
                                width: ListView.view.width
                                height: 26
                                radius: Style.r(5)
                                color: chosen ? Qt.alpha(Style.t.accent, 0.22)
                                     : fMouse.containsMouse ? Qt.alpha(Style.t.text, 0.06) : "transparent"
                                Text {
                                    x: 8; anchors.verticalCenter: parent.verticalCenter
                                    width: parent.width - 16; elide: Text.ElideRight
                                    text: modelData
                                    color: chosen ? Style.t.text : Style.t.textSecondary
                                    font.family: modelData
                                    font.pixelSize: 12
                                    renderType: Text.NativeRendering
                                }
                                MouseArea {
                                    id: fMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    onClicked: page.chooseFamily(modelData)
                                }
                            }
                        }
                    }
                }
            }

            // Compact 4-column bar: Font style | Font size | Weight | Line height
            Item {
                width: parent ? parent.width : 400
                implicitHeight: 62
                Rectangle {
                    x: 14; width: parent.width - 14; height: 1
                    color: Style.t.divider; opacity: 0.45
                }
                Row {
                    x: 14; y: 8
                    width: parent.width - 28
                    spacing: 12

                    Column {
                        width: (parent.width - 36) * 0.30
                        spacing: 4
                        Text { text: "Font style"; color: Style.t.textSecondary; font.family: Style.uiFont; font.pixelSize: 11 }
                        SettingMenu {
                            choices: page.styleChoices
                            value: Prefs.terminalFontStyle
                            onPicked: id => Prefs.terminalFontStyle = id
                        }
                    }
                    Column {
                        width: (parent.width - 36) * 0.24
                        spacing: 4
                        Text { text: "Font size"; color: Style.t.textSecondary; font.family: Style.uiFont; font.pixelSize: 11 }
                        Row {
                            spacing: 4
                            SettingButton { text: "−"; implicitWidth: 26
                                onClicked: Prefs.fontDelta = Math.max(Math.max(-8, 7 - Style.t.monoSize), Prefs.fontDelta - 1) }
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 42; horizontalAlignment: Text.AlignHCenter
                                text: page.effectiveFontSize + " px"
                                color: Style.t.text; font.family: Style.uiFont; font.pixelSize: 12
                            }
                            SettingButton { text: "+"; implicitWidth: 26
                                onClicked: Prefs.fontDelta = Math.min(24, Prefs.fontDelta + 1) }
                        }
                    }
                    Column {
                        width: (parent.width - 36) * 0.22
                        spacing: 4
                        Text { text: "Weight"; color: Style.t.textSecondary; font.family: Style.uiFont; font.pixelSize: 11 }
                        SettingMenu {
                            choices: [
                                { id: 300, title: "300" }, { id: 400, title: "400" },
                                { id: 500, title: "500" }, { id: 600, title: "600" }, { id: 700, title: "700" }
                            ]
                            value: Prefs.terminalFontWeight
                            onPicked: id => Prefs.terminalFontWeight = id
                        }
                    }
                    Column {
                        width: (parent.width - 36) * 0.24
                        spacing: 4
                        Text { text: "Line height"; color: Style.t.textSecondary; font.family: Style.uiFont; font.pixelSize: 11 }
                        Row {
                            spacing: 4
                            SettingButton { text: "−"; implicitWidth: 26
                                onClicked: Prefs.terminalLineHeightPercent = Math.max(-20, Prefs.terminalLineHeightPercent - 5) }
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 40; horizontalAlignment: Text.AlignHCenter
                                text: Prefs.terminalLineHeightPercent + "%"
                                color: Style.t.text; font.family: Style.uiFont; font.pixelSize: 12
                            }
                            SettingButton { text: "+"; implicitWidth: 26
                                onClicked: Prefs.terminalLineHeightPercent = Math.min(50, Prefs.terminalLineHeightPercent + 5) }
                        }
                    }
                }
            }

            // Live typography code preview box.
            Item {
                width: parent ? parent.width : 400
                implicitHeight: previewBox.height + 20
                Rectangle {
                    id: previewBox
                    x: 14; y: 6
                    width: parent.width - 28
                    height: previewCol.implicitHeight + 20
                    radius: Style.r(8)
                    color: Style.t.terminalBackground || Style.t.card
                    border.width: 1
                    border.color: Style.t.cardBorder
                    clip: true
                    Column {
                        id: previewCol
                        x: 12; y: 10
                        width: parent.width - 24
                        spacing: Math.max(0, 2 + Math.round(page.effectiveFontSize * Prefs.terminalLineHeightPercent / 100))
                        Text {
                            text: "~/rex main $ cargo build && cargo test"
                            color: Style.t.terminalForeground || Style.t.text
                            font.family: page.activeFontFamily
                            font.pixelSize: Math.min(20, page.effectiveFontSize)
                            font.weight: Prefs.terminalFontWeight
                            font.letterSpacing: Prefs.terminalCharacterSpacing
                            renderType: Text.NativeRendering
                        }
                        Text {
                            text: "main.rs:4: warning: unused variable `pane`"
                            color: Style.t.palette[3]
                            font.family: page.activeFontFamily
                            font.pixelSize: Math.min(20, page.effectiveFontSize)
                            font.weight: Prefs.terminalFontWeight
                            font.letterSpacing: Prefs.terminalCharacterSpacing
                            renderType: Text.NativeRendering
                        }
                        Text {
                            text: "Build complete! (1.24 sec)"
                            color: Style.t.palette[Prefs.terminalBoldBright === "always" ||
                                Prefs.terminalBoldBright === Style.t.mode + "_themes" ? 10 : 2]
                            font.family: page.activeFontFamily
                            font.pixelSize: Math.min(20, page.effectiveFontSize)
                            font.bold: Prefs.terminalBoldItalic === "both" || Prefs.terminalBoldItalic === "bold"
                            font.italic: Prefs.terminalBoldItalic === "both" || Prefs.terminalBoldItalic === "italic"
                            font.styleName: Prefs.terminalBoldItalic === "both" ? Prefs.terminalBoldItalicFace
                                : Prefs.terminalBoldItalic === "bold" ? Prefs.terminalBoldFace
                                : Prefs.terminalBoldItalic === "italic" ? Prefs.terminalItalicFace : Prefs.terminalFontStyle
                            font.letterSpacing: Prefs.terminalCharacterSpacing
                            renderType: Text.NativeRendering
                        }
                    }
                }
            }

            SettingRow {
                title: "Advanced font settings"
                desc: "Font faces, character spacing, ligatures, bold and italic, and font smoothing."
                spec: ({ control: "link", page: "terminal:fonts" })
                onLinkActivated: p => page.navigate(p)
            }
        }

        // Colors
        SettingGroup {
            title: "Colors"
            SettingRow { spec: Schema.row("terminalBoldBright") }
            SettingRow {
                title: "Improve text contrast"
                desc: "Adjust unreadable text against its background."
                SettingSwitch {
                    checked: Prefs.terminalImproveTextContrast
                    onToggled: on => Prefs.terminalImproveTextContrast = on
                }
            }
            SettingRow {
                title: "Force theme palette for text"
                desc: "Map text colors to the nearest theme color."
                SettingSwitch {
                    checked: Prefs.terminalForceThemePalette
                    onToggled: on => Prefs.terminalForceThemePalette = on
                }
            }
        }

        // Cursor
        SettingGroup {
            title: "Cursor"
            Item {
                width: parent ? parent.width : 400
                height: 50
                Rectangle {
                    x: 14; y: 10
                    width: parent.width - 28; height: 32
                    radius: Style.r(7)
                    color: Style.t.terminalBackground || Style.t.card
                    border.width: 1; border.color: Style.t.cardBorder
                    Row {
                        x: 10; anchors.verticalCenter: parent.verticalCenter
                        spacing: 6
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: "~/rex $"
                            color: Style.t.terminalForeground || Style.t.text
                            font.family: page.activeFontFamily
                            font.pixelSize: 13
                        }
                        Item {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 9; height: 16
                            opacity: Prefs.terminalCursorBlinkSpeed === "off" || page.previewBlinkOn ? 1 : 0
                            Rectangle {
                                color: Style.t.accent
                                x: 0
                                y: Prefs.terminalCursorStyle === "underline" ? parent.height - height : 0
                                width: Prefs.terminalCursorStyle === "bar" ? Prefs.terminalCursorThickness : parent.width
                                height: Prefs.terminalCursorStyle === "underline" ? Prefs.terminalCursorThickness : parent.height
                                radius: Prefs.terminalCursorRounded ? Math.min(width / 2, height / 2, 2) : 0
                            }
                        }
                    }
                }
            }
            SettingRow {
                title: "Cursor style"
                SettingMenu {
                    choices: [{ id: "block", title: "Block" }, { id: "bar", title: "Bar" }, { id: "underline", title: "Underline" }]
                    value: Prefs.terminalCursorStyle
                    onPicked: id => Prefs.terminalCursorStyle = id
                }
            }
            SettingRow { spec: Schema.row("terminalCursorThickness") }
            SettingRow { spec: Schema.row("terminalCursorRounded") }
            SettingRow { spec: Schema.row("terminalCursorSmooth") }
            SettingRow {
                title: "Blink speed"
                SettingMenu {
                    choices: [{ id: "off", title: "Off" }, { id: "slow", title: "Slow" }, { id: "normal", title: "Normal" },
                              { id: "fast", title: "Fast" }, { id: "custom", title: "Custom" }]
                    value: Prefs.terminalCursorBlinkSpeed
                    onPicked: id => Prefs.terminalCursorBlinkSpeed = id
                }
            }
            SettingRow {
                visible: Prefs.terminalCursorBlinkSpeed === "custom"
                title: "Blink interval"
                desc: "Time between cursor blinks in milliseconds."
                SettingSlider {
                    from: 150; to: 1500; stepSize: 50; unit: " ms"
                    value: Prefs.terminalCursorBlinkIntervalMs
                    onMoved: v => Prefs.terminalCursorBlinkIntervalMs = Math.round(v)
                }
            }
            SettingRow {
                title: "Force style"
                desc: "Ignore application requests to change cursor shape."
                SettingSwitch {
                    checked: Prefs.terminalCursorStyleForced
                    onToggled: on => Prefs.terminalCursorStyleForced = on
                }
            }
        }

        // Keyboard
        SettingGroup {
            title: "Keyboard"
            SettingRow {
                title: "Show key sequence hints"
                desc: "Show the keys that can come next after the first key of a sequence, such as the leader (Ctrl+Space by default)."
                SettingSwitch {
                    checked: Prefs.showsKeySequenceHints
                    onToggled: on => Prefs.showsKeySequenceHints = on
                }
            }
        }

        // Resizing
        SettingGroup {
            title: "Resizing"
            SettingRow {
                title: "Smooth terminal resizing"
                desc: "Reflow text on the frame a pane changes size, without waiting for the server."
                SettingSwitch {
                    checked: Prefs.smoothTerminalResizing
                    onToggled: on => Prefs.smoothTerminalResizing = on
                }
            }
        }

        // Selection
        SettingGroup {
            title: "Selection"
            Item {
                width: parent ? parent.width : 400
                height: 50
                Rectangle {
                    x: 14; y: 10
                    width: parent.width - 28; height: 32
                    radius: Style.r(7)
                    color: Style.t.terminalBackground || Style.t.card
                    border.width: 1; border.color: Style.t.cardBorder
                    Row {
                        x: 10; anchors.verticalCenter: parent.verticalCenter
                        spacing: 6
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: "On branch"
                            color: Style.t.terminalForeground || Style.t.text
                            font.family: page.activeFontFamily; font.pixelSize: 13
                        }
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: selText.implicitWidth + 8; height: 20
                            radius: Prefs.terminalSelectionRoundedCorners ? 4 : 0
                            color: Prefs.terminalSelectionBackground === "accent" ? Style.t.accent : Style.t.selection
                            Text {
                                id: selText
                                anchors.centerIn: parent
                                text: "feature/tabs"
                                color: Prefs.terminalSelectionForeground === "invert"
                                     ? (Style.t.terminalBackground || Style.t.card)
                                     : Prefs.terminalSelectionBackground === "accent"
                                     ? Style.t.onAccent
                                     : (Style.t.selectionForeground || Style.t.text)
                                font.family: page.activeFontFamily; font.pixelSize: 13
                            }
                        }
                    }
                }
            }
            SettingRow {
                title: "Copy on selection"
                desc: "Automatically copy selected terminal text to the clipboard."
                SettingSwitch {
                    checked: Prefs.terminalCopyOnSelect
                    onToggled: on => Prefs.terminalCopyOnSelect = on
                }
            }
            SettingRow {
                title: "Play animation on copy"
                desc: "Briefly flash the pane when text is copied."
                SettingSwitch {
                    checked: Prefs.terminalCopyAnimation
                    onToggled: on => Prefs.terminalCopyAnimation = on
                }
            }
            SettingRow {
                title: "Foreground"
                SettingMenu {
                    choices: [{ id: "theme", title: "Theme" }, { id: "text", title: "Keep Text" }, { id: "invert", title: "Invert" }]
                    value: Prefs.terminalSelectionForeground
                    onPicked: id => Prefs.terminalSelectionForeground = id
                }
            }
            SettingRow {
                title: "Background"
                SettingMenu {
                    choices: [{ id: "theme", title: "Theme" }, { id: "accent", title: "Accent" }]
                    value: Prefs.terminalSelectionBackground
                    onPicked: id => Prefs.terminalSelectionBackground = id
                }
            }
            SettingRow {
                title: "Rounded corners"
                SettingSwitch {
                    checked: Prefs.terminalSelectionRoundedCorners
                    onToggled: on => Prefs.terminalSelectionRoundedCorners = on
                }
            }
        }

        SettingGroup {
            title: "Permissions"
            SettingRow {
                title: "Clipboard read access"
                desc: "Allow programs in the focused pane to request clipboard text with OSC 52."
                SettingMenu {
                    choices: [{ id: "ask", title: "Ask First" }, { id: "allow", title: "Allow" }, { id: "deny", title: "Deny" }]
                    value: Prefs.clipboardReadAccess
                    onPicked: id => Prefs.clipboardReadAccess = id
                }
            }
        }

        // Links
        SettingGroup {
            title: "Links"
            note: "Web, mail, and file links open directly. Other links, such as ssh://, launch the app registered for them, and any program in a terminal can print one."
            SettingRow {
                title: "Links that open apps"
                SettingMenu {
                    choices: [{ id: "ask", title: "Ask First" }, { id: "always", title: "Always Open" }, { id: "never", title: "Never Open" }]
                    value: Prefs.terminalCustomSchemeLinks
                    onPicked: id => Prefs.terminalCustomSchemeLinks = id
                }
            }
            SettingRow {
                visible: page.trustedSchemes.length > 0
                title: "Trusted links"
                desc: "Schemes you chose to always open."
                Flow {
                    spacing: 6
                    Repeater {
                        model: page.trustedSchemes
                        delegate: Rectangle {
                            required property string modelData
                            width: trRow.implicitWidth + 14; height: 22; radius: 11
                            color: Style.t.field; border.width: 1; border.color: Style.t.popoverBorder
                            Row {
                                id: trRow; anchors.centerIn: parent; spacing: 5
                                Text { text: modelData + "://"; color: Style.t.text; font.family: Style.uiFont; font.pixelSize: 11 }
                                Icon { anchors.verticalCenter: parent.verticalCenter; name: "x"; size: 10; color: Style.t.textSecondary
                                       MouseArea { anchors.fill: parent; anchors.margins: -3; onClicked: page.removeTrustedScheme(modelData) } }
                            }
                        }
                    }
                }
            }
        }

        // Titles
        SettingGroup {
            title: "Titles"
            note: "Show the running program and its directory instead of titles that shells set. Titles that programs set for themselves, and names you give tabs, still appear."
            SettingRow {
                title: "Prefer generated titles"
                SettingSwitch {
                    checked: Prefs.prefersGeneratedTitles
                    onToggled: on => Prefs.prefersGeneratedTitles = on
                }
            }
        }

        SettingGroup {
            title: "New Sessions"
            SettingRow { spec: Schema.row("terminalDefaultFolder") }
        }

        // Shell
        SettingGroup {
            title: "Shell"
            note: "Executable and arguments. Applies to new terminals on this computer. Remote hosts use their own default shell."
            SettingRow {
                title: "Startup command"
                Rectangle {
                    width: 260; height: 28; radius: Style.r(7)
                    color: Style.t.field; border.width: 1
                    border.color: shellInput.activeFocus ? Qt.alpha(Style.t.accent, 0.8) : Style.t.popoverBorder
                    TextInput {
                        id: shellInput
                        anchors.fill: parent; anchors.leftMargin: 9; anchors.rightMargin: 9
                        verticalAlignment: TextInput.AlignVCenter
                        text: Prefs.terminalStartupCommand
                        color: Style.t.text; font.family: Style.monoFont; font.pixelSize: 12; clip: true
                        onEditingFinished: Prefs.terminalStartupCommand = text.trim()
                        Text {
                            visible: !shellInput.text
                            anchors.verticalCenter: parent.verticalCenter
                            text: "Default login shell"
                            color: Style.t.textPlaceholder
                            font: shellInput.font
                        }
                    }
                }
            }
        }
    }
}
