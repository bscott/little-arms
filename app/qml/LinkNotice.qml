import QtQuick
import LittleArms

// A quiet capsule at the bottom of the panes, for links: one when a click
// starts a forward from a remote host (with Copy Link, as in Rex), or when a
// link can't be opened. It goes away by itself unless the pointer is on it.
Rectangle {
    id: notice
    property string message: ""
    // What fits a compact notice.
    property string shortMessage: ""
    property string link: ""
    property bool failed: false
    property string noticeIcon: "link"
    property bool detailed: false
    property bool shown: false
    Accessible.role: Accessible.StaticText
    Accessible.name: message

    // host:port of a URL: past the scheme and any user, up to the path,
    // query or fragment, with the scheme's port when the URL leaves it out.
    function authority(url) {
        const scheme = (url.match(/^([a-z][a-z0-9+.-]*):\/\//i) || ["", ""])[1].toLowerCase();
        const rest = url.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "");
        let hostport = rest.split(/[\/?#]/)[0];
        hostport = hostport.slice(hostport.lastIndexOf("@") + 1);
        if (/:\d+$/.test(hostport)) return hostport;
        const port = scheme === "https" ? 443 : 80;
        return hostport.replace(/:$/, "") + ":" + port;
    }
    function forwarded(hostLabel, original, url) {
        show(false, "Forwarding " + authority(original) + " from " + hostLabel, "Forwarded", url);
    }
    function failure(text, short) { show(true, text, short || "Can't open", ""); }
    function progress(text) {
        show(false, text, "Uploading", "");
        noticeIcon = "upload";
        detailed = true;
        Accessible.announce(text);
        hideTimer.stop();
    }
    function imageResult(isError, text) {
        show(isError, text, isError ? "Image paste failed" : "Image pasted", "");
        detailed = true;
        Accessible.announce(text);
    }
    function uncertain(text) {
        show(true, text, "Check terminal", "");
        detailed = true;
        Accessible.announce(text);
        hideTimer.stop();
    }
    function show(isError, text, short, url) {
        failed = isError;
        detailed = false;
        noticeIcon = isError ? "circle-alert" : "link";
        message = text;
        shortMessage = short;
        link = url;
        copiedTimer.stop();
        shown = true;
        hideTimer.restart();
    }

    // The widest it may be; Main sizes it to the pane area it centers on.
    property real maxWidth: 400
    // Too narrow for the Copy Link label: an icon does instead.
    readonly property bool compact: maxWidth < 300
    width: Math.max(0, detailed ? Math.min(label.implicitWidth + 28 + (lead.visible ? 22 : 0) + close.width + 8, maxWidth, 400)
                                : Math.min(row.implicitWidth + 28, maxWidth))
    clip: true
    height: detailed ? Math.max(34, label.implicitHeight + 18) : 34
    radius: Style.capsule(34)
    color: Style.t.container
    border.width: 1
    border.color: Style.t.popoverBorder
    opacity: shown ? 1 : 0
    // Link notices may be skipped in a tiny pane; image results need the full message.
    visible: opacity > 0.01 && (detailed || maxWidth >= 150)
    Behavior on opacity { NumberAnimation { duration: Style.ms(160) } }

    Timer {
        id: hideTimer
        interval: notice.failed ? 6000 : 8000
        running: false
        onTriggered: if (!hover.hovered) notice.shown = false; else restart()
    }
    Timer { id: copiedTimer; interval: 1400 }
    HoverHandler { id: hover }

    // Qt Quick has no clipboard API; a hidden editor copies for us.
    TextEdit { id: clip; visible: false; textFormat: TextEdit.PlainText }

    Row {
        id: row
        anchors.verticalCenter: parent.verticalCenter
        x: 14
        spacing: 8
        Icon {
            id: lead
            visible: !notice.compact
            anchors.verticalCenter: parent.verticalCenter
            name: notice.noticeIcon
            size: 14
            color: notice.failed ? Style.t.dangerText : Style.t.textSecondary
        }
        Text {
            id: label
            anchors.verticalCenter: parent.verticalCenter
            // Whatever the icon, buttons and gaps leave of the widest it may be.
            width: Math.max(0, notice.detailed ? notice.width - 28 - (lead.visible ? 22 : 0) - close.width - 8
                   : Math.min(implicitWidth, notice.maxWidth - 28 - (lead.visible ? 22 : 0) - (copy.visible ? copy.width + 8 : 0) - close.width - 8))
            text: notice.compact && !notice.detailed ? notice.shortMessage : notice.message
            textFormat: Text.PlainText
            wrapMode: notice.detailed ? Text.Wrap : Text.NoWrap
            elide: notice.detailed ? Text.ElideNone : Text.ElideRight
            color: notice.compact && notice.failed ? Style.t.dangerText : Style.t.text
            font.family: Style.uiFont
            font.pixelSize: 12
            renderType: Text.NativeRendering
        }
        Rectangle {
            id: copy
            visible: notice.link !== ""
            anchors.verticalCenter: parent.verticalCenter
            width: notice.compact ? 22 : copyLabel.implicitWidth + 16
            height: 22
            radius: Style.capsule(22)
            color: copyMouse.pressed ? Qt.alpha(Style.t.text, 0.16)
                 : copyMouse.containsMouse ? Qt.alpha(Style.t.text, 0.1) : Qt.alpha(Style.t.text, 0.06)
            Icon {
                visible: notice.compact
                anchors.centerIn: parent
                name: copiedTimer.running ? "check" : "copy"
                size: 12
                color: Style.t.text
            }
            Text {
                id: copyLabel
                visible: !notice.compact
                anchors.centerIn: parent
                text: copiedTimer.running ? "Copied" : "Copy Link"
                textFormat: Text.PlainText
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 11
                font.weight: Font.Medium
                renderType: Text.NativeRendering
            }
            MouseArea {
                id: copyMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: {
                    clip.text = notice.link;
                    clip.selectAll();
                    clip.copy();
                    clip.text = "";
                    copiedTimer.restart();
                    hideTimer.restart();
                }
            }
        }
        IconButton {
            id: close
            anchors.verticalCenter: parent.verticalCenter
            implicitWidth: 20
            implicitHeight: 20
            icon: "x"
            iconSize: 12
            onClicked: notice.shown = false
        }
    }
}
