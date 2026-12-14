#!/usr/bin/env bash
# Run only under Xvfb. Send events via the outer display to a focused X client.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
export PATH="$PWD/target/debug:$PATH" GRIM_DEFAULT_DIR="$tmp/shots"
unset WAYLAND_DISPLAY NIRI_SOCKET
export DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/no-bus"
FLIEGEN_XWAYLAND=1 fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
outer=$DISPLAY
xdotool windowfocus "$(xdotool search --name '^fliegen' | head -1)"
export DISPLAY=$(sed -n 's/^DISPLAY=//p' "$tmp/log")
test -n "$DISPLAY" && test -n "$WAYLAND_DISPLAY"
xterm -title paste -e sleep 25 &
for i in {1..80}; do
    if xdotool getwindowfocus getwindowname 2>/dev/null | grep -qx paste; then break; fi
    sleep .1
done
sleep .8
DISPLAY=$outer xdotool key ctrl+Print
for i in {1..50}; do
    if timeout 1 wl-paste -l 2>/dev/null | grep -qx image/png; then break; fi
    sleep .1
done
timeout 3 wl-paste -n -t image/png >"$tmp/wayland"
timeout 3 xclip -selection clipboard -o -t TARGETS | grep -x image/png
timeout 5 xclip -selection clipboard -o -t image/png >"$tmp/x11"
cmp "$tmp/wayland" "$tmp/shots/"*.png
cmp "$tmp/x11" "$tmp/wayland"
xdotool getwindowfocus getwindowname | grep -qx paste
# Exercise X11 INCR transfers used by full-resolution photographs.
head -c 2097152 /dev/urandom >"$tmp/large"
wl-copy -t image/png <"$tmp/large"
sleep .2
timeout 8 xclip -selection clipboard -o -t image/png | cmp "$tmp/large" -
printf 'from x11' | xclip -selection clipboard -in
sleep .3
test "$(timeout 3 wl-paste -n)" = 'from x11'
fliegenctl quit
wait "$pid"
