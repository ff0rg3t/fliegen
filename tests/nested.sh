#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" GDK_BACKEND=wayland GSK_RENDERER=cairo
unset WAYLAND_DISPLAY
mkdir -p "$XDG_CONFIG_HOME/fliegen"
export PATH="$PWD/target/debug:$PATH"
fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
zenity --info --text=first &
zenity --info --text=second &
for i in {1..100}; do fliegenctl status | grep -q '"id":3' && break; sleep .1; done
sleep 1
fliegenctl status
fliegenctl status | grep -q "\"outputs\":${FLIEGEN_OUTPUTS:-1}"
if command -v xdotool >/dev/null; then
    host=$(xdotool search --name "^fliegen" | head -1)
    xdotool windowfocus "$host" key alt+o
    sleep .2
    fliegenctl status | grep -q '"overview":true'
    xdotool key alt+o
    sleep .2
    fliegenctl status | grep -q '"overview":false'
fi
fliegenctl group
sleep 1
fliegenctl status | python -c 'import json,sys; a,b=json.load(sys.stdin)["windows"];assert a["column"]==b["column"] and a["height"]>0 and b["y"]>a["y"]'
fliegenctl float
fliegenctl home
fliegenctl pan 123 -4
fliegenctl save test
fliegenctl home
fliegenctl restore test
fliegenctl status | grep '"x":123.0'
fliegenctl zoom 2
echo 'gap 37' >"$XDG_CONFIG_HOME/fliegen/config.kdl"
sleep 1
fliegenctl status | grep '"gap":37' | grep '"zoom":2.0'
echo 'gap -1' >"$XDG_CONFIG_HOME/fliegen/config.kdl"
sleep 1
fliegenctl status | grep '"gap":37'
fliegenctl quit
wait "$pid"
