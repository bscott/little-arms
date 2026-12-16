import QtQuick
import LittleArms

// Draw whole pixels and leave the standard four-module white margin.
Canvas {
    id: code
    required property string payload
    readonly property string modules: payload ? Workspace.qrModules(payload) : ""
    readonly property int side: Math.sqrt(modules.length)
    readonly property int scaleFactor: Math.max(1, Math.floor(210 / (side + 8)))
    width: (side + 8) * scaleFactor
    height: width
    visible: !!modules
    onModulesChanged: requestPaint()
    onPaint: {
        const ctx = getContext("2d");
        ctx.fillStyle = "#ffffff";
        ctx.fillRect(0, 0, width, height);
        ctx.fillStyle = "#000000";
        for (let i = 0; i < modules.length; ++i) {
            if (modules[i] === "1")
                ctx.fillRect((i % side + 4) * scaleFactor, (Math.floor(i / side) + 4) * scaleFactor, scaleFactor, scaleFactor);
        }
    }
}
