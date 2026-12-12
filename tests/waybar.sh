#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" GDK_BACKEND=wayland
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
waybar -c examples/waybar.jsonc -s examples/waybar.css &
bar=$!
sleep 2
kill -0 "$bar"
GSK_RENDERER=cairo zenity --info --text=fliegen &
sleep 2
fliegenctl status | python -c 'import json,sys; s=json.load(sys.stdin);v=s["windows"][0];print(v);assert v["y"]-s["y"]>=46'
fliegenctl quit
wait "$pid"
