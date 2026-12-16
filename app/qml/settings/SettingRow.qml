import QtQuick
import LittleArms

// One settings row: title and description on the left, a control on the
// right. Give it a schema row (`spec`) and it builds and wires the control
// to Prefs; or set title/desc and put your own control inside it.
Item {
    id: row
    property var spec: null
    property string title: spec ? spec.title : ""
    // Notification switches can't do anything without notify-send.
    readonly property bool unavailable: !!spec && !!spec.needsNotifySend && !Notifier.available
    readonly property bool fixedUndo: !!spec && spec.key === "undoCloseSeconds"
        && !Remote.supportsUndoTime(Workspace.hostKey)
    property string desc: spec ? (spec.desc || "") + (unavailable ? " Needs notify-send from libnotify, which isn't installed." : "")
        + (fixedUndo ? " This server only supports Off or one minute." : "") : ""
    property bool lit: false
    // A value the control won't save, and why, shown under the description.
    property string problem: ""
    default property alias trailing: slot.data
    signal linkActivated(string page)

    readonly property var value: spec && spec.control === "login" ? Desktop.atLogin : spec && spec.key ? Prefs[spec.key] : undefined
    function set(v) { if (spec && spec.key) Prefs[spec.key] = v; }

    width: parent ? parent.width : 400
    // In a narrow Settings card the control goes under the text, so the
    // description (and any problem) keeps the row's full width.
    // The control's own width decides it, never the laid-out slot, which
    // moves with this and would loop.
    // Controls that narrow report the width they want (naturalWidth), which
    // doesn't change as they narrow.
    // Custom content (buttons, keycaps) is measured as laid out in the slot;
    // it doesn't change size when the row stacks.
    readonly property real controlWidth: !control.item ? slot.childrenRect.width
        : control.item.naturalWidth !== undefined ? control.item.naturalWidth
        : Math.max(control.item.implicitWidth, control.item.width)
    readonly property bool stacked: controlWidth > 0 && width - controlWidth - 50 < 220
    // The shortest the row is when it isn't stacked.
    property real minHeight: 46
    implicitHeight: stacked ? texts.implicitHeight + slot.height + 28 : Math.max(minHeight, texts.implicitHeight + 20)

    Rectangle {
        visible: !row.Positioner.isFirstItem
        x: 14
        width: parent.width - 14
        height: 1
        color: Style.t.divider
        opacity: 0.45
    }
    Rectangle {
        anchors.fill: parent
        anchors.margins: 3
        radius: Style.r(7)
        color: Qt.alpha(Style.t.accent, 0.12)
        visible: row.lit
    }

    Column {
        id: texts
        // Placed by x/y, not anchors: switching anchors between layouts
        // left stale geometry behind.
        x: 14
        width: row.stacked ? row.width - 28 : Math.max(0, row.width - 14 - 18 - slot.width - 12)
        y: row.stacked ? 10 : (row.height - height) / 2
        spacing: 2
        Text {
            width: parent.width
            text: row.title
            textFormat: Text.PlainText
            color: Style.t.text
            font.family: Style.uiFont
            font.pixelSize: 13
            wrapMode: Text.Wrap
            renderType: Text.NativeRendering
        }
        Text {
            visible: !!row.desc
            width: parent.width
            text: row.desc
            textFormat: Text.PlainText
            color: Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 11
            lineHeight: 1.1
            wrapMode: Text.Wrap
            renderType: Text.NativeRendering
        }
        Text {
            visible: !!row.problem
            width: parent.width
            text: row.problem
            textFormat: Text.PlainText
            color: Style.t.palette[1]
            font.family: Style.uiFont
            font.pixelSize: 11
            wrapMode: Text.Wrap
            renderType: Text.NativeRendering
        }
    }

    Item {
        id: slot
        x: row.stacked ? 14 : row.width - 12 - width
        y: row.stacked ? texts.y + texts.height + 8 : (row.height - height) / 2
        width: Math.max(childrenRect.width, 1)
        height: childrenRect.height

        // A control that can narrow (segmented) fits the stacked row.
        Binding {
            target: control.item
            property: "maxWidth"
            value: row.stacked ? row.width - 28 : 0
            when: !!control.item && control.item.maxWidth !== undefined
        }
        Loader {
            id: control
            active: !!row.spec && !!row.spec.control
            enabled: !row.unavailable
            opacity: row.unavailable ? 0.45 : 1
            sourceComponent: {
                if (row.fixedUndo) return fixedUndoControl;
                switch (row.spec ? row.spec.control : "") {
                case "host": return hostControl;
                case "login": return loginControl;
                case "switch": return switchControl;
                case "segmented": return segmentedControl;
                case "menu": return menuControl;
                case "face": return faceControl;
                case "slider": return sliderControl;
                case "stepper": return stepperControl;
                case "link": return linkControl;
                case "text": return textControl;
                }
                return null;
            }
        }
    }

    Component {
        id: hostControl
        SettingMenu {
            choices: [{id: "local", title: "This Computer"}].concat(Remote.remoteHosts
                .filter(h => h.state !== "duplicate" && h.state !== "this_computer")
                .map(h => ({ id: h.key, title: Remote.hostName(h) })))
            value: row.value
            onPicked: id => { if (id !== row.value) { Prefs.quickSessionId = ""; row.set(id); } }
        }
    }
    Component {
        id: loginControl
        SettingSwitch {
            checked: Desktop.atLogin
            onToggled: enabled => {
                row.problem = Desktop.setAtLogin(enabled) ? "" : "Couldn’t update the autostart entry.";
            }
        }
    }
    Component {
        id: switchControl
        SettingSwitch { checked: !!row.value; onToggled: c => row.set(c) }
    }
    Component {
        id: segmentedControl
        SettingSegmented { choices: row.spec.choices; value: row.value; onPicked: id => row.set(id) }
    }
    Component {
        id: menuControl
        SettingMenu { choices: row.spec.choices; value: row.value; onPicked: id => row.set(id) }
    }
    Component {
        id: faceControl
        SettingMenu {
            choices: [{ id: "", title: "Automatic" }].concat(
                Notifier.fontStyles(Style.monoFont).map(face => ({ id: face, title: face })))
            value: row.value
            onPicked: id => row.set(id)
        }
    }
    Component {
        id: fixedUndoControl
        SettingSegmented {
            choices: [{ id: "0", title: "Off" }, { id: "60", title: "1 min" }]
            value: row.value > 0 ? "60" : "0"
            onPicked: id => row.set(Number(id))
        }
    }
    Component {
        id: sliderControl
        SettingSlider {
            from: row.spec.min
            to: row.spec.max
            stepSize: row.spec.step || 0
            unit: row.spec.unit || ""
            value: row.value
            onMoved: v => row.set(v)
        }
    }
    Component {
        id: stepperControl
        // The font size: the base size from the theme plus Prefs.fontDelta,
        // never below the 7 px the terminal draws at least.
        Row {
            id: stepper
            spacing: narrow ? 4 : 6
            readonly property int lo: Math.max(row.spec.min, 7 - Style.t.monoSize)
            // Narrowed to a stacked row's width, Reset becomes an icon so +
            // stays inside the group.
            property real maxWidth: 0
            readonly property bool narrow: maxWidth > 0 && maxWidth < 190
            SettingButton {
                text: "Reset"
                visible: row.value !== 0 && !parent.narrow
                onClicked: row.set(0)
            }
            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: row.value !== 0 && parent.narrow
                implicitWidth: 26; implicitHeight: 26; iconSize: 14; icon: "rotate-ccw"
                onClicked: row.set(0)
            }
            SettingButton { text: "−"; implicitWidth: 30; enabled: row.value > parent.lo; onClicked: row.set(Math.max(parent.lo, row.value - 1)) }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                // Narrow: whatever the buttons and gaps leave.
                width: stepper.narrow ? Math.max(30, stepper.maxWidth - (row.value !== 0 ? 30 : 0) - 68) : 46
                horizontalAlignment: Text.AlignHCenter
                text: Math.max(7, Style.t.monoSize + row.value) + " px"
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 12
                renderType: Text.NativeRendering
            }
            SettingButton { text: "+"; implicitWidth: 30; enabled: row.value < row.spec.max
                            onClicked: row.set(Math.min(row.spec.max, Math.max(parent.lo, row.value) + 1)) }
        }
    }
    Component {
        id: textControl
        Rectangle {
            // Narrows to a stacked row's width.
            property real maxWidth: 0
            readonly property real naturalWidth: 190
            width: maxWidth > 0 ? Math.min(190, maxWidth) : 190
            height: 26
            radius: Style.r(7)
            color: Style.t.field
            border.width: 1
            border.color: input.tooLong ? Style.t.palette[1] : input.activeFocus ? Qt.alpha(Style.t.accent, 0.8) : Style.t.popoverBorder
            TextInput {
                id: input
                anchors.fill: parent
                anchors.leftMargin: 9
                anchors.rightMargin: 9
                verticalAlignment: TextInput.AlignVCenter
                text: row.value || ""
                color: Style.t.text
                selectionColor: Style.t.accent
                selectedTextColor: Style.t.onAccent
                font.family: Style.uiFont
                font.pixelSize: 12
                clip: true
                maximumLength: row.spec.maxBytes ? 1024 : (row.spec.maxLength || 256)
                // Rex counts a label's UTF-8 bytes, not characters, so "é" uses
                // two. Too long a value isn't saved; the field says why.
                // Counted without encodeURIComponent, which throws on a lone
                // surrogate (an emoji cut in half at the length limit).
                readonly property int bytes: {
                    const t = text.trim();
                    let n = 0;
                    for (let k = 0; k < t.length; k++) {
                        const c = t.charCodeAt(k);
                        if (c < 0x80) n += 1;
                        else if (c < 0x800) n += 2;
                        else if (c >= 0xD800 && c <= 0xDBFF && k + 1 < t.length) { n += 4; k++; }
                        else n += 3;
                    }
                    return n;
                }
                readonly property bool tooLong: !!row.spec.maxBytes && bytes > row.spec.maxBytes
                onTooLongChanged: row.problem = tooLong ? "Too long to save: Rex allows " + row.spec.maxBytes + " bytes, and accented letters and emoji take more than one." : ""
                onEditingFinished: if (!tooLong && text !== row.value) row.set(text)
                Text {
                    visible: !input.text
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width
                    elide: Text.ElideRight
                    text: row.spec.placeholderSource === "hostName"
                        ? (Workspace.hostName || row.spec.placeholder || "")
                        : (row.spec.placeholder || "")
                    color: Style.t.textPlaceholder
                    font: input.font
                }

            }
        }
    }
    Component {
        id: linkControl
        Icon { name: "chevron-right"; size: 15; color: Style.t.textTertiary }
    }

    MouseArea {
        visible: !!row.spec && row.spec.control === "link"
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: row.linkActivated(row.spec.targetPage || row.spec.page)
    }
}
