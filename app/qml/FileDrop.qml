import QtQuick
import LittleArms

// OS file drags only. A drop is always a copy, even if the file manager
// offered a move. Never ask the source to delete anything.
Item {
    id: area
    required property var pane
    readonly property bool menuOpen: uploads.visible
    readonly property var transfers: JSON.parse(Workspace.dropsJson || "[]").filter(t =>
        t.host === Workspace.hostKey && t.session === Workspace.sessionId &&
        t.connection === Workspace.hostConnection && t.block === pane.blockId)
    readonly property bool uploading: transfers.length > 0
    readonly property var current: transfers.find(t => t.percent >= 0 && t.percent < 100) || null
    onUploadingChanged: if (!uploading) uploads.close()

    function pathsFor(urls) {
        if (!urls.length || urls.length > 64) return [];
        const paths = [];
        for (const url of urls) {
            const match = /^file:\/\/(?:localhost)?(\/[^?#]*)$/i.exec(String(url));
            if (!match || /^\/\//.test(match[1]) || /%2f/i.test(match[1])) return [];
            try {
                paths.push(decodeURIComponent(match[1]));
            } catch (e) {
                return [];
            }
        }
        return paths;
    }

    DropArea {
        id: dropZone
        anchors.fill: parent
        enabled: !area.pane.inputHeld && area.pane.hoverFocus && !area.uploading && !Nav.openMenus
        property string target: ""
        function address() {
            const capture = area.pane.pasteTarget(true);
            return capture && capture.displayed ? JSON.stringify(capture.address) : "";
        }
        onEntered: drag => {
            target = address();
            if (target && drag.hasUrls && (drag.supportedActions & Qt.CopyAction))
                drag.accept(Qt.CopyAction);
            else
                drag.accepted = false;
        }
        onPositionChanged: drag => drag.accept(Qt.CopyAction)
        onExited: target = ""
        onDropped: drop => {
            drop.accepted = false;
            const captured = target;
            const paths = area.pathsFor(drop.urls);
            if (!paths.length) {
                area.pane.refusePaste("Drop up to 64 local files or folders.");
                return;
            }
            if (!enabled || !captured || captured !== address() || !(drop.supportedActions & Qt.CopyAction)) return;
            Workspace.dropFiles(captured, JSON.stringify(paths));
            drop.accept(Qt.CopyAction);
        }
    }

    Rectangle {
        anchors.fill: parent
        visible: dropZone.containsDrag
        radius: Style.radius
        color: Qt.alpha(Style.t.accent, 0.12)
        border.color: Style.t.accent
        border.width: 2
        Rectangle {
            anchors.centerIn: parent
            width: Math.min(Math.max(0, parent.width - 20), hint.implicitWidth + 24)
            height: 32
            radius: Style.capsule(height)
            color: Style.t.container
            Text {
                id: hint
                anchors.centerIn: parent
                width: Math.max(0, parent.width - 24)
                readonly property var host: Remote.host(Workspace.hostKey)
                text: host && host.local_files ? "Paste file paths"
                    : "Copy to " + (host && !host.local ? Remote.hostName(host) : "server") + " and paste paths"
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 12
            }
        }
    }

    IconButton {
        id: button
        visible: area.uploading
        x: 6
        y: Style.compactPanes ? 2 : 6
        width: 24; height: 24
        icon: "upload"
        iconSize: 14
        active: true
        tint: Style.t.accentText
        Accessible.role: Accessible.Button
        Accessible.name: "Show uploads"
        onClicked: uploads.openAt(button, 0, height)
        Rectangle {
            anchors.bottom: parent.bottom
            width: area.current ? Math.round(parent.width * area.current.percent / 100) : 0
            height: 2
            color: Style.t.accent
        }
    }

    ContextMenu {
        id: uploads
        menuWidth: 320
        items: area.transfers.map(t => ({
            title: t.name,
            shortcut: t.percent === 100 ? "Copied" : (t.percent < 0 ? "Queued" : t.percent + "%") + " · Cancel",
            icon: t.percent === 100 ? "check" : "x",
            enabled: t.percent !== 100,
            run: () => Workspace.cancelDrop(t.id)
        }))
    }
}
