import QtQuick
import LittleArms

// A pop-up button: shows the current choice, opens a menu of the others.
Rectangle {
    id: control
    property var choices: []
    property var value: ""
    signal picked(var id)

    readonly property string currentTitle: {
        for (const c of choices)
            if (c.id === value) return c.title;
        return String(value === undefined || value === null ? "" : value);
    }

    implicitHeight: 26
    implicitWidth: Math.max(120, label.implicitWidth + 44)
    radius: Style.r(7)
    color: mouse.containsMouse || menu.opened ? Qt.lighter(Style.t.field, 1.12) : Style.t.field
    border.width: 1
    border.color: Style.t.popoverBorder

    Text {
        id: label
        anchors.left: parent.left
        anchors.leftMargin: 10
        anchors.verticalCenter: parent.verticalCenter
        text: control.currentTitle
        textFormat: Text.PlainText
        color: Style.t.text
        font.family: Style.uiFont
        font.pixelSize: 12
        renderType: Text.NativeRendering
    }
    Icon {
        anchors.right: parent.right
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        name: "chevron-down"
        size: 13
        color: Style.t.textSecondary
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            menu.items = control.choices.map(c => ({
                title: c.title,
                icon: c.id === control.value ? "check" : "",
                run: () => control.picked(c.id)
            }));
            menu.menuWidth = Math.max(control.width, 180);
            menu.openAt(control, 0, control.height + 4);
        }
    }

    ContextMenu { id: menu }
}
