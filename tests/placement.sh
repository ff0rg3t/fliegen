#!/usr/bin/env bash
# Run under Xvfb with native Wayland and XWayland clients.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
export PATH="$PWD/target/debug:$PATH" GDK_BACKEND=wayland GSK_RENDERER=cairo
unset WAYLAND_DISPLAY WAYLAND_SOCKET
mkdir -p "$XDG_CONFIG_HOME/fliegen"
FLIEGEN_XWAYLAND=1 fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
export DISPLAY=$(sed -n 's/^DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY" && test -n "$DISPLAY"
check_spawn() {
    fliegenctl status >"$tmp/before"
    count=$(jq '.windows | length' "$tmp/before")
    "$@" &
    for i in {1..60}; do
        if fliegenctl status | jq -e --argjson count "$count" '(.windows|length)>$count and .windows[-1].width > 0' >/dev/null; then break; fi
        sleep .1
    done
    sleep .5
    fliegenctl status >"$tmp/after"
    python3 - "$tmp" <<'PY'
import json,sys
before,after=[json.load(open(sys.argv[1]+'/'+name)) for name in ['before','after']]
print(after)
assert len(after['windows'])==len(before['windows'])+1
for key in ('x','y','zoom'):
    assert abs(before[key]-after[key])<.001
for old in before['windows']:
    assert old in after['windows']
w=after['windows'][-1]
for axis,size,expected in [('x','width',640),('y','height',400)]:
    assert abs((w[axis]+w[size]/2-after[axis])*after['zoom']-expected)<=1
PY
}
fliegenctl pan 3100 -2500
check_spawn xterm -e sleep 40
fliegenctl pan -6000 6000
fliegenctl zoom .75
sleep 1
check_spawn kitty --config NONE -o linux_display_server=wayland sleep 40
echo 'floating #true' >"$XDG_CONFIG_HOME/fliegen/config.kdl"
fliegenctl reload
fliegenctl pan 2500 1900
check_spawn kitty --config NONE -o linux_display_server=wayland sleep 40
fliegenctl pan 2600 -1500
check_spawn xterm -e sleep 40
fliegenctl quit
wait "$pid"
