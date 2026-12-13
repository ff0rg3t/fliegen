#!/usr/bin/env bash
# Run only under a private Xvfb display.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache"
export GDK_BACKEND=wayland GSK_RENDERER=cairo FLIEGEN_FUZZEL_CONFIG="$PWD/examples/fuzzel.ini"
unset WAYLAND_DISPLAY
export PATH="$PWD/target/debug:$PATH"
mkdir -p "$XDG_DATA_HOME/applications"
cat >"$XDG_DATA_HOME/applications/fliegenprobe.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Fliegenprobe
Exec=$tmp/probe
Icon=utilities-terminal
DESKTOP
cat >"$tmp/probe" <<'SH'
#!/bin/sh
printf "%s" "$WAYLAND_DISPLAY" > "$XDG_RUNTIME_DIR/launched"
exec zenity --info --text=fliegenprobe
SH
chmod +x "$tmp/probe"
fliegen "$@" >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
host=$(xdotool search --name '^fliegen' | head -1)
if [[ "${1:-}" == --noctalia ]]; then sleep 3; fi
xdotool windowfocus "$host"
sleep .2
if [[ "${1:-}" == --noctalia ]]; then
    # Click workspace 2 on the actual Noctalia bar, then return using the keyboard.
    xdotool mousemove --window "$host" 93 27 click 1
    sleep .4
    fliegenctl status | grep -q '"workspace":2'
    xdotool key super+1
    sleep .4
    fliegenctl status | grep -q '"workspace":1'
    xdotool key super+space
else
    xdotool key alt+space
fi
sleep 1
xdotool type --delay 25 fliegenprobe
xdotool key Return
for i in {1..60}; do
    if [[ -f "$tmp/launched" ]] && [[ "$(cat "$tmp/launched")" == "$WAYLAND_DISPLAY" ]] && fliegenctl status | grep -Eq '"width":[1-9]'; then
        fliegenctl status
        fliegenctl quit
        wait "$pid"
        exit 0
    fi
    sleep .1
done
exit 1
