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
fliegenctl status >"$tmp/before"
xdotool mousemove --window "$host" 480 350 keydown super mousedown 1
sleep .3
xdotool mousemove --window "$host" 590 410
sleep .35
fliegenctl status >"$tmp/during"
xdotool mouseup 1 keyup super
sleep .3
fliegenctl status >"$tmp/after"
python - "$tmp" <<'PY'
import json,sys
a,b,c=[json.load(open(sys.argv[1]+'/'+name))['windows'][0] for name in ['before','during','after']]
print(a,b,c)
assert a['width']>0 and b['column'] is None
for v in [b,c]:
    assert v['width']==a['width'] and v['height']==a['height']
    assert abs(v['x']-a['x']-110)<2 and abs(v['y']-a['y']-60)<2
PY
fliegenctl quit
wait "$pid"
