#!/bin/sh
# Folding hosts in the real sidebar, offscreen, with stand-ins for the app's
# native types. Needs qmltestrunner (qt6-declarative), not a build of the app.
# Set SHOTS to a directory to keep pictures of it.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd -P)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
module=$tmp/LittleArms
mkdir -p "$module" "$tmp/config"
cp "$root"/app/qml/*.qml "$root"/app/qml/*.js "$module/"
rm "$module/Main.qml"

cat > "$module/Theme.qml" <<'QML'
pragma Singleton
import QtQuick
QtObject {
    property string tokensJson: JSON.stringify({
        mode: "dark", text: "#e6edf3", textSecondary: "#a0a8b0", textTertiary: "#6e7681", textPlaceholder: "#6e7681",
        chrome: "#161b22", field: "#21262d", accent: "#58a6ff", containerActive: "#2b313a", container: "#21262d", card: "#0d1117", divider: "#30363d", popoverBorder: "#30363d", onAccent: "#0d1117",
        palette: ["#484f58", "#ff7b72", "#3fb950", "#d29922", "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4", "#6e7681", "#ffa198", "#56d364", "#e3b341", "#79c0ff", "#d2a8ff", "#56d4dd", "#ffffff"],
        hyprRadius: 0, radius: 10, uiFont: "sans-serif", monoFont: "monospace", reduceMotion: true })
}
QML
cat > "$module/Desktop.qml" <<'QML'
pragma Singleton
import QtQuick
QtObject { property bool quick: false; property bool persistentScrollbars: false }
QML
cat > "$module/Workspace.qml" <<'QML'
pragma Singleton
import QtQuick
QtObject {
    readonly property string localOnly: '[{"key":"local","local":true,"state":"online","label":"here"}]'
    readonly property string twoHosts: '[{"key":"local","local":true,"state":"online","label":"here"},{"key":"host:build","local":false,"state":"online","label":"build"}]'
    property string hostsJson: twoHosts
    property string hostKey: "local"
    property string sessionId: "notes"
    property string defaultTailscaleHostname: ""
    property string retried: ""
    signal reply(string id, bool ok, string json)
    function retryHost(key) { retried = key; }
    function runAction(name, args) {}
    function switchSession(host, session, window) {}
}
QML
{
  echo "module LittleArms"
  for f in "$module"/*.qml; do
    name=$(basename "$f" .qml)
    if grep -q '^pragma Singleton' "$f"; then echo "singleton $name 1.0 $name.qml"; else echo "$name 1.0 $name.qml"; fi
  done
} > "$module/qmldir"

sed "s|^    id: window\$|    id: window\n    readonly property string shotDir: \"${SHOTS:-}\"|" \
  "$root/app/tests/tst_sidebar_hosts.qml" > "$tmp/tst_sidebar_hosts.qml"
runner=$(command -v qmltestrunner6 || echo "$(qmake6 -query QT_INSTALL_BINS 2>/dev/null || echo /usr/lib/qt6/bin)/qmltestrunner")
XDG_CONFIG_HOME="$tmp/config" QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_FORCE_STDERR_LOGGING=1 \
  "$runner" -import "$tmp" -input "$tmp/tst_sidebar_hosts.qml"
