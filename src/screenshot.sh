# Embedded by the compositor. Keep unconfirmed images in the session runtime.
set -eu
umask 077
tmp=$(mktemp "$XDG_RUNTIME_DIR/fliegen-shot-XXXXXX.png")
trap 'rm -f -- "$tmp"' EXIT
action=save
if [ "$1" = interactive ]; then
    if action=$(LD_PRELOAD=libgtk4-layer-shell.so.0 GDK_BACKEND=wayland GSK_RENDERER=cairo /usr/bin/python -c "$2" "$tmp" "$3" "$4"); then
        [ -s "$tmp" ] || exit 0
    else
        # A minimal install can still capture a region using slurp.
        action=save
        set -- region
    fi
fi
if [ "$1" != interactive ]; then
    case "$1" in
        screen) set -- ;;
        region) geometry=$(slurp) || exit 0; set -- -g "$geometry" ;;
        *) set -- -g "$1" ;;
    esac
    /usr/bin/grim "$@" "$tmp"
fi
message='Screenshot copied'
if ! wl-copy --type image/png < "$tmp"; then
    message='Clipboard unavailable'
    action=save
fi
if [ "$action" != copy ]; then
    pictures=$(xdg-user-dir PICTURES 2>/dev/null || true)
    dir=${GRIM_DEFAULT_DIR:-${pictures:-$HOME/Pictures}/Screenshots}
    mkdir -p -- "$dir"
    base="$dir/Screenshot from $(date '+%Y-%m-%d %H-%M-%S')"
    file="$base.png"
    (set -C; : > "$file") 2>/dev/null || file=$(mktemp "$base-XXXXXX.png")
    cp -- "$tmp" "$file"
    printf 'Screenshot saved to %s\n' "$file"
fi
if command -v notify-send >/dev/null 2>&1; then
    notify-send -a fliegen "$message" "${file:-}" || true
fi
