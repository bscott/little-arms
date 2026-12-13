#!/bin/sh
set -eu
umask 077
tests=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
src=$tests/../cpp
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
cflags=$(pkg-config --cflags Qt6Core Qt6Gui Qt6Qml)
libs=$(pkg-config --libs Qt6Core Qt6Gui Qt6Qml)
"$(pkg-config --variable=libexecdir Qt6Core)/moc" $cflags "$src/clipboard_image.h" -o moc_clipboard_image.cpp
"${CXX:-c++}" -std=c++17 -fPIC -Wall -Wextra -Werror $cflags -UNDEBUG -I"$src" \
    "$src/clipboard_image.cpp" moc_clipboard_image.cpp "$tests/clipboard-source.test.cpp" $libs -o test
ulimit -c 0
mkdir home run
env -i HOME="$tmp/home" TMPDIR="$tmp" XDG_RUNTIME_DIR="$tmp/run" LANG=C.UTF-8 QT_QPA_PLATFORM=offscreen \
    QT_IM_MODULE=none DBUS_SESSION_BUS_ADDRESS=disabled: DBUS_SYSTEM_BUS_ADDRESS=disabled: \
    REX_SERVER="$tmp/run/absent-rex.sock" ./test
