#!/bin/bash
set -eu
# Exercise the refusal path using a synthetic display. Never acquire a real seat.
export WAYLAND_DISPLAY=wayland-guard
for command in "target/debug/fliegen --drm" "packaging/fliegen-session"; do
    if message=$($command 2>&1); then exit 1; fi
    grep -q 'login' <<<"$message"
done
