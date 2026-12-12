#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" GDK_BACKEND=wayland GSK_RENDERER=cairo
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
FLIEGEN_XWAYLAND=1 fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^DISPLAY=' "$tmp/log" && break; sleep .1; done
cat "$tmp/log"
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
export DISPLAY=$(sed -n 's/^DISPLAY=//p' "$tmp/log")
test -n "$DISPLAY"
xterm -e sleep 15 &
for i in {1..70}; do fliegenctl status | grep -q '"id":2' && break; sleep .1; done
sleep 1
fliegenctl status | grep '"id":2'
fliegenctl quit
wait "$pid"
