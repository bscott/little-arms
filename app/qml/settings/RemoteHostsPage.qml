import QtQuick
import LittleArms

// Settings > Remote Hosts: matches Rex for Mac's empty-state card, host list,
// and SSH agent selector with live key status.
Flickable {
    id: page
    signal navigate(string pageId)

    readonly property var hosts: Remote.remoteHosts
    property string error: ""
    property string sshStatus: ""
    property int probeSeq: 0
    property string pendingProbeId: ""

    function refreshSshStatus() {
        Workspace.setSshAgent(Prefs.sshAgentChoice, Prefs.sshAgentCustomPath);
        probeSeq++;
        pendingProbeId = "ssh-agent-probe-" + probeSeq;
        sshStatus = "Checking SSH agent…";
        Workspace.probeSshAgent(pendingProbeId, Prefs.sshAgentChoice, Prefs.sshAgentCustomPath);
    }
    Component.onCompleted: refreshSshStatus()
    Connections {
        target: Workspace
        function onReply(id, ok, result) {
            if (id !== page.pendingProbeId) return;
            try {
                const parsed = JSON.parse(result);
                page.sshStatus = parsed.status || "";
            } catch (e) {}
        }
    }

    function tone(h) {
        return h.state === "online" ? "#3fb950"
             : h.state === "offline" ? "#e5534b"
             : h.state === "this_computer" || h.state === "duplicate" ? Style.t.textTertiary : "#e0a030";
    }
    function addressOf(h) {
        return h.endpoint || (h.endpoints && h.endpoints.length ? h.endpoints.join(", ") : "");
    }

    contentHeight: column.implicitHeight + 40
    clip: true
    boundsBehavior: Flickable.StopAtBounds

    Column {
        id: column
        x: 24
        y: 18
        width: page.width - 48
        spacing: 16

        // Empty state card matching Mac.
        Rectangle {
            visible: page.hosts.length === 0
            width: parent.width
            height: emptyCol.implicitHeight + 56
            radius: Style.r(10)
            color: Style.t.container
            border.width: 1
            border.color: Style.t.cardBorder
            Column {
                id: emptyCol
                anchors.centerIn: parent
                width: parent.width - 48
                spacing: 8
                Icon {
                    anchors.horizontalCenter: parent.horizontalCenter
                    name: "globe"
                    size: 32
                    stroke: 1.5
                    color: Style.t.textTertiary
                }
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "No Remote Hosts"
                    color: Style.t.text
                    font.family: Style.uiFont
                    font.pixelSize: 17
                    font.weight: Font.DemiBold
                    renderType: Text.NativeRendering
                }
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: Math.min(340, parent.width)
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: "Add a Rex HTTP, HTTPS, or SSH address to use its sessions in every window."
                    color: Style.t.textSecondary
                    font.family: Style.uiFont
                    font.pixelSize: 12
                    renderType: Text.NativeRendering
                }
            }
        }

        // Populated hosts list.
        SettingGroup {
            visible: page.hosts.length > 0
            title: "Remote hosts"
            note: page.error
            Repeater {
                model: page.hosts
                delegate: SettingRow {
                    id: hostRow
                    required property var modelData
                    title: modelData.label + (modelData.state === "online"
                           ? "  ·  " + modelData.session_count + (modelData.session_count === 1 ? " session" : " sessions") : "")
                    desc: page.addressOf(modelData) + "\n" + Remote.stateLabel(modelData)
                          + (modelData.error && modelData.state !== "online" ? ": " + modelData.error : "")
                          + (modelData.source ? "\nDeclared in " + modelData.source : "")
                    Row {
                        spacing: 6
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 8; height: 8; radius: 4
                            color: page.tone(hostRow.modelData)
                        }
                        SettingButton {
                            visible: ["online", "this_computer", "duplicate"].indexOf(hostRow.modelData.state) < 0
                            text: "Retry"
                            icon: "refresh-cw"
                            onClicked: Workspace.retryHost(hostRow.modelData.key)
                        }
                        SettingButton {
                            text: "Edit"
                            icon: "pencil"
                            onClicked: Remote.editHost(hostRow.modelData)
                        }
                        SettingButton {
                            text: "Remove"
                            icon: "trash-2"
                            onClicked: Remote.removeHost(hostRow.modelData.key, (ok, result) => {
                                page.error = ok ? "" : Remote.errorText(result);
                            })
                        }
                    }
                }
            }
        }

        // Add Remote Host button right-aligned beneath the card (like Mac).
        Item {
            width: parent.width
            height: Math.max(addBtn.height, missingNote.visible ? missingNote.implicitHeight : 0)
            Text {
                id: missingNote
                visible: !!(Remote.localHost && Remote.localHost.missing)
                anchors.left: parent.left
                anchors.right: addBtn.left
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                wrapMode: Text.WordWrap
                text: "Install the local Rex server to save remote hosts, or launch with REX_SERVER=<address>."
                color: Style.t.textSecondary
                font.family: Style.uiFont
                font.pixelSize: 11
                renderType: Text.NativeRendering
            }
            SettingButton {
                id: addBtn
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: "Add Remote Host…"
                enabled: !!Remote.localHost && Remote.localHost.state === "online"
                onClicked: Remote.addHost()
            }
        }

        SettingGroup {
            id: install
            title: "Install Rex on Other Devices"
            property bool showCode: false
            readonly property string storeUrl: "https://apps.apple.com/us/app/rex-by-superlogical/id6813649254"
            SettingRow {
                title: "Use on iOS and iPadOS"
                desc: "Scan with the Camera app to open the App Store."
                SettingButton {
                    text: install.showCode ? "Hide QR" : "Set Up…"
                    onClicked: install.showCode = !install.showCode
                }
            }
            QrCode {
                x: (parent.width - width) / 2
                payload: install.showCode ? install.storeUrl : ""
            }
            SettingRow {
                visible: install.showCode
                title: "After installing Rex"
                desc: "Select a server and scan its code in Rex."
                SettingButton { text: "Pair…"; onClicked: page.navigate("server") }
            }
            SettingRow {
                title: "Set up another server"
                SettingButton {
                    text: "Installation Guide"
                    icon: "external-link"
                    onClicked: Qt.openUrlExternally(Remote.rexInstallUrl)
                }
            }
        }

        // SSH agent configuration section.
        SettingGroup {
            title: "SSH"
            note: page.sshStatus

            SettingRow {
                title: "SSH agent"
                desc: "Where ssh finds keys for ssh:// hosts."
                SettingMenu {
                    choices: [
                        { id: "system", title: "System" },
                        { id: "custom", title: "Custom socket" },
                        { id: "none", title: "None" }
                    ]
                    value: Prefs.sshAgentChoice
                    onPicked: id => {
                        Prefs.sshAgentChoice = id;
                        page.refreshSshStatus();
                    }
                }
            }
            SettingRow {
                visible: Prefs.sshAgentChoice === "custom"
                title: "SSH agent socket"
                desc: "Path to the SSH_AUTH_SOCK socket to pass to ssh."
                Rectangle {
                    width: 240
                    height: 28
                    radius: Style.r(7)
                    color: Style.t.field
                    border.width: 1
                    border.color: sockInput.activeFocus ? Qt.alpha(Style.t.accent, 0.8) : Style.t.popoverBorder
                    TextInput {
                        id: sockInput
                        anchors.fill: parent
                        anchors.leftMargin: 9
                        anchors.rightMargin: 9
                        verticalAlignment: TextInput.AlignVCenter
                        text: Prefs.sshAgentCustomPath
                        color: Style.t.text
                        font.family: Style.uiFont
                        font.pixelSize: 12
                        clip: true
                        onEditingFinished: {
                            Prefs.sshAgentCustomPath = text.trim();
                            page.refreshSshStatus();
                        }
                        Text {
                            visible: !sockInput.text
                            anchors.verticalCenter: parent.verticalCenter
                            text: "/run/user/1000/ssh-agent.socket"
                            color: Style.t.textPlaceholder
                            font: sockInput.font
                        }
                    }
                }
            }
        }
    }
}
