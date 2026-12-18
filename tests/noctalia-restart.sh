#!/usr/bin/env bash
# Run with dbus-run-session and Xvfb.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_STATE_HOME="$tmp/state" XDG_CACHE_HOME="$tmp/cache"
unset WAYLAND_DISPLAY WAYLAND_SOCKET FLIEGEN_XWAYLAND
export PATH="$PWD/target/debug:$PATH"
fliegen --noctalia >"$tmp/log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
wait_for_shell() {
    for i in {1..100}; do
        if timeout 1 noctalia msg config-get dock.auto_hide 2>/dev/null | grep -qx "$1"; then return; fi
        sleep .1
    done
    tail -12 "$tmp/log"
    exit 1
}
wait_for_shell true
noctalia msg config-set dock.auto_hide false
wait_for_shell false
sleep .5
child=$(pgrep -P "$pid" -f "/noctalia( |$)")
kill -TERM "$child"
sleep .6
wait_for_shell false
fliegenctl quit
wait "$pid"
