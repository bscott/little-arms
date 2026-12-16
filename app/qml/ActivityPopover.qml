import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Effects
import LittleArms
import "Actions.js" as Actions

// The Activity popup that the eye opens when the toolbar is showing.
C.Popup {
    id: pop
    property var sessions: []
    property var blocks: ({})
    property var isUnread: null

    // Narrower than its usual 340 when the window is.
    width: Math.min(340, (parent && parent.Window.width ? parent.Window.width : 400) - 16)
    padding: 6
    modal: false
    focus: true
    // A press on the eye doesn't close it; the eye toggles it.
    // Workspace shortcuts run at ApplicationShortcut scope in Main.qml, which
    // closes this popover automatically when switching tabs, layouts, or views.
    closePolicy: C.Popup.CloseOnEscape | C.Popup.CloseOnPressOutsideParent

    // Below its button, or above it when the toolbar sits at the bottom;
    // `margins` keeps it inside the window either way.
    // The position follows the popup's height as rows come and go.
    margins: 8
    property bool above: false
    property real room: 460
    y: above ? -height - 6 : (parent ? parent.height + 6 : 0)
    x: parent ? Math.min(0, parent.width - width) : 0
    // Where it fits, from the button's place in the window now; measured
    // again whenever the window resizes while it's open.
    function measure() {
        const anchor = parent;
        if (!anchor) return;
        const top = anchor.mapToItem(null, 0, 0).y;
        const winH = anchor.Window.height || 800;
        above = top > winH / 2;
        room = Math.max(140, (above ? top : winH - top - anchor.height) - 22);
    }
    property Connections resizes: Connections {
        target: pop.parent && pop.parent.Window.window ? pop.parent.Window.window : null
        enabled: pop.opened
        function onHeightChanged() { Qt.callLater(pop.measure); }
        function onWidthChanged() { Qt.callLater(pop.measure); }
    }
    function moveSelection(delta) { activity.moveSelection(delta); }
    onOpened: search.forceActiveFocus()
    function openUnder(anchor) {
        search.text = "";
        activity.currentId = "";
        // Opening it, by click or by Ctrl+., is using the window.
        Nav.engaged = true;
        parent = anchor;
        measure();
        open();
    }

    // No exit transition: a fading popup keeps its Qt shortcut scope alive
    // until the animation finishes, which can drop window shortcuts right after close.
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Style.ms(90) } }

    background: Rectangle {
        color: Style.t.container
        radius: Style.r(14)
        border.width: 1
        border.color: Style.t.popoverBorder
        RectangularShadow {
            z: -1
            anchors.fill: parent
            radius: parent.radius
            offset.y: 8
            blur: 24
            color: Qt.rgba(0, 0, 0, 0.4)
        }
    }

    contentItem: Column {
        spacing: 4
        Item {
            width: parent.width
            height: 28
            Text {
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                text: "Activity"
                // Very narrow, the grouping toggles keep the room.
                visible: pop.width >= 250
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 13
                font.weight: Font.DemiBold
            }
            Row {
                anchors.right: parent.right
                anchors.rightMargin: 4
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2
                Repeater {
                    model: [{ id: "priority", title: "Priority" }, { id: "session", title: "Session" }]
                    delegate: Rectangle {
                        required property var modelData
                        readonly property bool on: (Prefs.activityGrouping || "priority") === modelData.id
                        width: label.implicitWidth + 16
                        height: 22
                        radius: Style.capsule(22)
                        color: on ? Style.t.containerActive : "transparent"
                        border.width: on ? 1 : 0
                        border.color: Qt.alpha(Style.t.text, 0.1)
                        Text {
                            id: label
                            anchors.centerIn: parent
                            text: parent.modelData.title
                            textFormat: Text.PlainText
                            color: parent.on ? Style.t.text : Style.t.textSecondary
                            font.family: Style.uiFont
                            font.pixelSize: 11
                        }
                        MouseArea { anchors.fill: parent; onClicked: Prefs.activityGrouping = parent.modelData.id }
                    }
                }
            }
        }
        Rectangle {
            width: parent.width
            height: 30
            radius: Style.r(8)
            color: Style.t.field
            TextInput {
                id: search
                anchors.fill: parent
                anchors.leftMargin: 9; anchors.rightMargin: 9
                verticalAlignment: TextInput.AlignVCenter
                font.family: Style.uiFont; font.pixelSize: 13
                color: Style.t.text
                clip: true
                onTextChanged: { activity.currentId = ""; scroller.contentY = 0; }
                Text {
                    visible: !search.text; text: "Filter activity…"; font: search.font
                    color: Style.t.textPlaceholder; anchors.verticalCenter: parent.verticalCenter
                }
                Keys.onShortcutOverride: event => {
                    if (Actions.listDirection(event, Nav.listBindings)) event.accepted = true;
                }
                Keys.onPressed: event => activity.keyPress(event, search)
            }
        }
        Flickable {
            id: scroller
            width: parent.width
            // The header, search and padding take about 78px of the room.
            height: Math.min(activity.implicitHeight, 420, Math.max(60, pop.room - 78))
            interactive: contentHeight > height
            contentHeight: activity.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ActivityList {
                id: activity
                width: parent.width
                sessions: pop.sessions
                blocks: pop.blocks
                keyboard: true
                filter: search.text
                onReveal: (top, bottom) => {
                    if (top < scroller.contentY) scroller.contentY = top;
                    else if (bottom > scroller.contentY + scroller.height) scroller.contentY = bottom - scroller.height;
                }
                isUnread: pop.isUnread
                onPicked: pop.close()
            }
        }
    }
}
