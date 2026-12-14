#!/usr/bin/env bash
# Run in a private Xvfb display, with a Wayland-capable kitty.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
WAYLAND_DEBUG=server fliegen kitty --config NONE -o linux_display_server=wayland -o remember_window_size=no -o initial_window_width=460 -o initial_window_height=320 sleep 20 >"$tmp/log" 2>"$tmp/trace" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
host=$(xdotool search --name '^fliegen' | head -1)
xdotool windowfocus "$host"
for i in {1..100}; do fliegenctl status | grep -Eq '"width":[1-9]' && break; sleep .1; done
sleep 1
xdotool mousemove --window "$host" 480 350
sleep .15
fliegenctl status >"$tmp/before"
xdotool mousedown 2
sleep .1
xdotool mousemove --window "$host" 560 390
sleep .2
xdotool mouseup 2
sleep .2
fliegenctl status >"$tmp/plain"
xdotool keydown ctrl mousedown 2
sleep .1
xdotool mousemove --window "$host" 640 430
sleep .2
xdotool mouseup 2 keyup ctrl
sleep .2
fliegenctl status >"$tmp/ctrl"
python - "$tmp" <<'PY'
import json,sys
before,plain,ctrl=[json.load(open(sys.argv[1]+'/'+name)) for name in ['before','plain','ctrl']]
for axis,delta in [('x',80),('y',40)]:
    assert before[axis] == plain[axis], (before,plain)
    assert abs(plain[axis]-ctrl[axis]-delta)<=1, (plain,ctrl)
assert before['windows']==ctrl['windows']
PY
# Only the plain button press and release should reach Kitty (BTN_MIDDLE=274).
test "$(grep -cE 'wl_pointer@[0-9]+\.button\(.*274, ' "$tmp/trace")" = 2
fliegenctl quit
wait "$pid"
