#!/bin/sh
# Run after cargo build, which supplies the CXX bridge header.
set -eu
umask 077
tests=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
src=$tests/../cpp
root=$(cd "$tests"/../.. && pwd)
vt=${LIBGHOSTTY_VT_DIR:-third_party/libghostty-vt}
case "$vt" in /*) ;; *) vt=$root/$vt ;; esac
target=${CARGO_TARGET_DIR:-$root/target}
bridge=$(find "$target" -path '*/out/cxxqtbuild/include/rust/cxx.h' -print -quit)
test -n "$bridge" || { echo 'Run cargo build first.' >&2; exit 1; }
bridge=$(cd "$(dirname "$bridge")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
cflags=$(pkg-config --cflags Qt6Quick xkbcommon wayland-client)
libs=$(pkg-config --libs Qt6Quick xkbcommon wayland-client)
for h in terminal_item notifier; do
    "$(pkg-config --variable=libexecdir Qt6Core)/moc" $cflags "$src/$h.h" -o "moc_$h.cpp"
done
# Drop the unused Rust entry points from terminal_core.
"${CXX:-c++}" -std=c++17 -fPIC -ffunction-sections -Wl,--gc-sections $cflags -UNDEBUG \
    -I"$src" -I"$bridge" -I"$vt/include" "$tests/terminal-item.test.cpp" \
    "$src"/terminal_item.cpp "$src"/terminal_core.cpp "$src"/kitty_images.cpp \
    "$src"/link_detect.cpp "$src"/xkb_keymap.cpp "$src"/notifier.cpp moc_*.cpp \
    "$vt/lib/libghostty-vt.a" $libs -o test
ulimit -c 0
mkdir home run
env -i HOME="$tmp/home" TMPDIR="$tmp" XDG_RUNTIME_DIR="$tmp/run" LANG=C.UTF-8 \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_IM_MODULE=none \
    DBUS_SESSION_BUS_ADDRESS=disabled: DBUS_SYSTEM_BUS_ADDRESS=disabled: ./test
