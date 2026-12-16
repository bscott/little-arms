import QtQuick
import LittleArms

// A slider with its value to the left: a thin track filled with the accent
// up to a round knob.
Row {
    id: control
    property real from: 0
    property real to: 1
    property real stepSize: 0
    property real value: 0
    property string unit: ""
    signal moved(real value)
    // 0: the usual 150px track. Otherwise the whole control fits this width
    // (a stacked row in a narrow Settings card).
    property real maxWidth: 0
    readonly property real naturalWidth: 48 + spacing + 150

    spacing: 10

    function snap(v) {
        v = Math.max(from, Math.min(to, v));
        if (stepSize > 0) v = from + Math.round((v - from) / stepSize) * stepSize;
        return Math.round(v * 1000) / 1000;
    }
    function display(v) {
        if (unit === "s" && !v) return "Off";
        if (unit === "s" && v % 60 === 0) return (v / 60) + " min";
        if (unit === "%") return Math.round(v * 100) + "%";
        return (stepSize > 0 && stepSize < 1 ? Math.round(v * 100) / 100 : Math.round(v)) + (unit ? " " + unit : "");
    }

    // Too narrow for the number and a usable track: the track keeps the
    // room, and the number goes.
    readonly property bool showsValue: maxWidth <= 0 || maxWidth >= 48 + spacing + 60
    Text {
        visible: control.showsValue
        anchors.verticalCenter: parent.verticalCenter
        width: 48
        horizontalAlignment: Text.AlignRight
        text: control.display(control.value)
        color: Style.t.textSecondary
        font.family: Style.uiFont
        font.pixelSize: 12
        font.features: { "tnum": 1 }
        renderType: Text.NativeRendering
    }

    Item {
        id: track
        width: control.maxWidth <= 0 ? 150
             : control.showsValue ? Math.min(150, control.maxWidth - 48 - control.spacing)
             : Math.max(24, Math.min(150, control.maxWidth))
        height: 20
        anchors.verticalCenter: parent.verticalCenter
        readonly property real fraction: (control.value - control.from) / Math.max(1e-9, control.to - control.from)

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 4
            radius: 2
            color: Style.t.field
            border.width: 1
            border.color: Style.t.cardBorder
            Rectangle {
                width: Math.max(4, parent.width * track.fraction)
                height: parent.height
                radius: 2
                color: Style.t.accent
            }
        }
        Rectangle {
            width: 14
            height: 14
            radius: 7
            anchors.verticalCenter: parent.verticalCenter
            x: (parent.width - width) * track.fraction
            color: "#ffffff"
            border.width: 1
            border.color: Qt.alpha("#000000", 0.25)
        }
        MouseArea {
            anchors.fill: parent
            anchors.margins: -4
            cursorShape: Qt.PointingHandCursor
            function update(mx) {
                // The same endpoints the thumb's center travels between, so a
                // click on the thumb leaves the value where it is.
                const travel = Math.max(1, track.width - 14);
                const f = Math.max(0, Math.min(1, (mx - 4 - 7) / travel));
                control.moved(control.snap(control.from + f * (control.to - control.from)));
            }
            onPressed: mouse => update(mouse.x)
            onPositionChanged: mouse => { if (pressed) update(mouse.x); }
        }
    }
}
