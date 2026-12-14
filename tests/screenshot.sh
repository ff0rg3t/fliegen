#!/usr/bin/env bash
# Use a private Xvfb host. No data from the login display is read.
set -euo pipefail
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
export PATH="$PWD/target/debug:$PATH" GRIM_DEFAULT_DIR="$tmp/shots"
unset WAYLAND_DISPLAY NIRI_SOCKET
export DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/no-bus"
mkdir -p "$XDG_CONFIG_HOME/kitty"
printf 'shell /usr/bin/sleep 20\nbackground #e92035\nlinux_display_server wayland\n' >"$XDG_CONFIG_HOME/kitty/kitty.conf"
fliegen >"$tmp/log" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for i in {1..100}; do grep -q '^WAYLAND_DISPLAY=' "$tmp/log" && break; sleep .1; done
export WAYLAND_DISPLAY=$(sed -n 's/^WAYLAND_DISPLAY=//p' "$tmp/log")
test -n "$WAYLAND_DISPLAY"
host=$(xdotool search --name '^fliegen' | head -1)
xdotool windowfocus "$host"
sleep .25
xdotool key Super_L+Return
for i in {1..80}; do fliegenctl status | grep -Eq '"width":[1-9]' && break; sleep .1; done
sleep 1
fliegenctl status
fliegenctl pan 0 -115
sleep .3
grim -t ppm -g "600,30 20x200" "$tmp/sample.ppm"
fliegenctl pan 0 115
sleep .3
grim -g "0,0 100x80" "$tmp/crop.png"
xdotool key ctrl+Print
sleep .8
xdotool key alt+Print
sleep .8
xdotool key super+shift+s
sleep .6
xdotool mousemove --window "$host" 120 90 mousedown 1
sleep .15
xdotool mousemove --window "$host" 360 270
sleep .2
xdotool mouseup 1
sleep 1
python - "$tmp" <<'PY'
import sys,pathlib,struct
def size(path):
    with open(path,'rb') as f:
        assert f.read(8)==b'\x89PNG\r\n\x1a\n'
        f.read(8)
        return struct.unpack('>II',f.read(8))
tmp=pathlib.Path(sys.argv[1])
ppm=(tmp/'sample.ppm').read_bytes()[-20*200*3:]
# The top is desktop background and the bottom is red terminal content.
assert ppm[0] < 60 and ppm[-3] > 170 and ppm[-1] < 100, (ppm[:3],ppm[-3:])
assert size(tmp/'crop.png')==(100,80)
sizes=[size(p) for p in (tmp/'shots').glob('*.png')]
print(sizes)
assert (1280,800) in sizes and (602,750) in sizes
assert any(abs(w-240)<=1 and abs(h-180)<=1 for w,h in sizes)
PY
xdotool key Print
sleep 1
xdotool mousemove --window "$host" 280 150 mousedown 1
sleep .1
xdotool mousemove --window "$host" 639 369
sleep .15
xdotool mouseup 1 key ctrl+c
sleep .6
timeout 3 wl-paste -n -t image/png > "$tmp/copied"
python - "$tmp" <<'PY2'
import sys,pathlib,struct
tmp=pathlib.Path(sys.argv[1])
assert len(list((tmp/'shots').glob('*.png')))==3
assert struct.unpack('>II',(tmp/'copied').read_bytes()[16:24])==(360,220)
PY2
xdotool key Print
sleep 1
xdotool key space
sleep .6
timeout 3 wl-paste -n -t image/png > "$tmp/saved"
cmp "$tmp/copied" "$tmp/saved"
test "$(find "$tmp/shots" -name '*.png' | wc -l)" = 4
xdotool key Print
sleep .9
xdotool key Escape
sleep .4
timeout 3 wl-paste -n -t image/png | cmp "$tmp/saved" -
test "$(find "$tmp/shots" -name '*.png' | wc -l)" = 4
fliegenctl close
sleep .3
fliegenctl quit
wait "$pid"
