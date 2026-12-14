#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
export XDG_CONFIG_HOME="$tmp/config" XDG_RUNTIME_DIR="$tmp" GDK_BACKEND=wayland GSK_RENDERER=cairo
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
FLIEGEN_XWAYLAND=1 fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^DISPLAY=' "$tmp/log" && break; sleep .1; done
cat "$tmp/log"
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
host_display=$DISPLAY
host=$(xdotool search --name '^fliegen' | head -1)
xdotool windowfocus "$host"
export DISPLAY=$(sed -n 's/^DISPLAY=//p' "$tmp/log")
test -n "$DISPLAY"
# Inject through the outer display so input must cross both compositor and XWM.
outer() { DISPLAY="$host_display" xdotool "$@"; }
term() {
    xterm -title "$1" -e sh -c 'cat > "$1"' sh "$tmp/$1" &
    for i in {1..100}; do
        if xdotool getwindowfocus getwindowname 2>/dev/null | grep -qx "$1"; then return; fi
        sleep .05
    done
    echo "Missing X input focus for $1" >&2
    exit 1
}
term first
for i in {1..70}; do fliegenctl status | grep -q '"id":2' && break; sleep .1; done
sleep 1
fliegenctl status | grep '"id":2'
term second
sleep .7
outer key b Return
sleep .2
grep -qx b "$tmp/second"
fliegenctl focus 2
sleep .8
xdotool getwindowfocus getwindowname | grep -qx first
outer key a Return
sleep .2
grep -qx a "$tmp/first"
# Pan with two windows present and compare X root coordinates against the canvas.
fliegenctl pan 94 37
sleep .3
eval "$(xdotool getwindowfocus getwindowgeometry --shell)"
fliegenctl status | jq -e --argjson x "$X" --argjson y "$Y" '
    .fullscreen == null and (.windows[-1].x - .x | round) == $x
    and (.windows[-1].y - .y | round) == $y'
outer mousemove --window "$host" "$((X+200))" "$((Y+200))"
sleep .1
outer keydown ctrl mousedown 1
sleep .3
fliegenctl status | jq -e '(.windows | length) == 2 and .windows[-1].id == 2'
outer mouseup 1 keyup ctrl
sleep .2
xdotool getwindowfocus getwindowname | grep -qx first
fliegenctl quit
wait "$pid"
