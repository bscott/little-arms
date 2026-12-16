import QtQuick
import QtQuick.Controls.Basic as C
import LittleArms

// Only one host asks at a time. The next question never inherits a response
// or keyboard focus from the previous one.
C.Popup {
    id: dialog
    parent: C.Overlay.overlay
    anchors.centerIn: parent
    width: parent ? Math.min(510, parent.width - 32) : 510
    height: content.implicitHeight + 36
    padding: 18
    focus: true
    modal: true
    closePolicy: C.Popup.NoAutoClose
    C.Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.4) }
    background: Rectangle {
        color: Style.t.container
        radius: Style.r(14)
        border.color: Style.t.popoverBorder
    }

    property var pending: []
    readonly property var current: pending[0] || null
    readonly property bool asking: !!current && !!current.question
    readonly property bool retry: !!current && !!current.retryHost
    property bool submitted: false
    function update(id, host, message, question, retryHost) {
        const rows = pending.slice();
        const index = rows.findIndex(item => item.id === id);
        const next = { id, host, message, question, retryHost };
        if (!host && index >= 0) rows.splice(index, 1);
        else if (host && index >= 0) rows[index] = next;
        else if (host) rows.push(next);
        const reset = !current || !rows.length || current.id !== rows[0].id || current.question !== rows[0].question;
        pending = rows;
        if (!rows.length) close();
        else if (!visible) open();
        if (reset) {
            submitted = false;
            response.clear();
            scroll.contentY = 0;
            if (rows.length) content.forceActiveFocus();
        }
    }
    function respond(cancel) {
        if (retry) {
            if (!cancel) Workspace.retryHost(current.retryHost);
            update(current.id, "", "", "");
            return;
        }
        if (!current || (!cancel && (!asking || submitted))) return;
        submitted = true;
        Workspace.answerSsh(current.id, cancel, cancel ? "" : response.text);
        response.clear();
        content.forceActiveFocus();
    }
    contentItem: Column {
        id: content
        spacing: 12
        Keys.onEscapePressed: dialog.respond(true)
        Keys.onTabPressed: if (response.enabled) response.forceActiveFocus()
        Text {
            width: parent.width
            text: dialog.retry ? "SSH couldn’t connect" : dialog.asking ? "SSH sign-in" : "Waiting for SSH approval…"
            color: Style.t.text
            font.family: Style.uiFont
            font.pixelSize: 16
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            text: dialog.current ? dialog.current.host : ""
            textFormat: Text.PlainText
            color: Style.t.textSecondary
            font.family: Style.uiFont
            font.pixelSize: 13
            elide: Text.ElideRight
        }
        Flickable {
            id: scroll
            width: parent.width
            height: Math.min(Math.max(48, dialog.parent ? dialog.parent.height - 235 : 280), 280, detail.implicitHeight)
            contentHeight: detail.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            C.ScrollBar.vertical: C.ScrollBar {}
            TextEdit {
                id: detail
                width: parent.width - 12
                text: dialog.current ? [dialog.current.message, dialog.current.question].filter(Boolean).join("\n").trim() : ""
                readOnly: true
                selectByMouse: true
                wrapMode: TextEdit.Wrap
                textFormat: TextEdit.PlainText
                color: Style.t.text
                selectionColor: Style.t.accent
                selectedTextColor: Style.t.onAccent
                font.family: Style.uiFont
                font.pixelSize: 13
            }
        }
        Rectangle {
            width: parent.width
            height: 32
            visible: dialog.asking
            radius: Style.r(7)
            color: Style.t.field
            border.color: response.activeFocus ? Style.t.accent : Style.t.popoverBorder
            TextInput {
                id: response
                anchors.fill: parent
                anchors.leftMargin: 10
                anchors.rightMargin: 10
                enabled: dialog.asking && !dialog.submitted
                clip: true
                maximumLength: 1024
                verticalAlignment: TextInput.AlignVCenter
                color: Style.t.text
                font.family: Style.uiFont
                font.pixelSize: 13
                echoMode: TextInput.Password
                passwordMaskDelay: 0
                inputMethodHints: Qt.ImhHiddenText | Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                onAccepted: dialog.respond(false)
                Text {
                    visible: !response.text && !response.activeFocus
                    text: "Click or press Tab to enter your response"
                    font: response.font
                    color: Style.t.textPlaceholder
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }
        Row {
            anchors.right: parent.right
            spacing: 8
            SettingButton { text: "Cancel"; onClicked: dialog.respond(true) }
            SettingButton {
                text: dialog.retry ? "Retry" : "Continue"
                primary: true
                visible: dialog.asking || dialog.retry
                enabled: response.enabled || dialog.retry
                onClicked: dialog.respond(false)
            }
        }
    }
}
