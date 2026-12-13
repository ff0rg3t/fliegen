#!/usr/bin/env bash
# Run in a private Xvfb display, with a Wayland-capable kitty.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
fliegen kitty --config NONE -o linux_display_server=wayland -o remember_window_size=no -o initial_window_width=460 -o initial_window_height=320 sleep 20 >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
host=$(xdotool search --name '^fliegen' | head -1)
xdotool windowfocus "$host"
for i in {1..100}; do fliegenctl status | grep -Eq '"width":[1-9]' && break; sleep .1; done
sleep 1
check() {
    xdotool key "$1"
    sleep .45
    fliegenctl status | python -c 'import json,sys; s=json.load(sys.stdin);w=s["windows"];print(sys.argv[1],s);assert eval(sys.argv[2])' "$1" "$2"
}
check super+a 'w[-1]["column"] is None'
check super+a 'w[-1]["column"] is not None'
check super+f 's["fullscreen"]==w[-1]["id"] and w[-1]["height"]>=800'
check super+f 's["fullscreen"] is None'
check super+d 'w[-1]["width"]>900'
check super+r 'w[-1]["width"]<500'
check super+2 's["workspace"]==2 and not w'
check super+1 'len(w)==1'
check super+ctrl+3 's["workspace"]==3 and len(w)==1'
kitty --config NONE -o linux_display_server=wayland sleep 20 &
sleep 1
check super+h 'len(w)==2 and w[-1]["id"]<w[0]["id"]'
check super+shift+l 'w[-1]["x"]>w[0]["x"]'
check super+bracketleft 'w[-1]["column"]==w[0]["column"]'
check super+shift+equal 'w[-1]["height"]>w[0]["height"]'
check super+bracketright 'w[-1]["column"]!=w[0]["column"]'
check super+Tab 's["overview"]'
check super+Tab 'not s["overview"]'
fliegenctl quit
wait "$pid"
