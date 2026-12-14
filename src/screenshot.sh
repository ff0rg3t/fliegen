# Embedded by the compositor. The only parameter is a mode or numeric geometry.
set -eu
umask 077
case "$1" in
    screen) set -- ;;
    region) geometry=$(slurp) || exit 0; set -- -g "$geometry" ;;
    *) set -- -g "$1" ;;
esac
pictures=$(xdg-user-dir PICTURES 2>/dev/null || true)
dir=${GRIM_DEFAULT_DIR:-${pictures:-$HOME/Pictures}/Screenshots}
mkdir -p -- "$dir"
file=$(mktemp "$dir/fliegen-$(date +%Y%m%d-%H%M%S)-XXXXXX.png")
if ! /usr/bin/grim "$@" "$file"; then
    unlink "$file"
    exit 1
fi
printf 'Screenshot saved to %s\n' "$file"
if command -v notify-send >/dev/null 2>&1; then
    notify-send -a fliegen 'Screenshot saved' "$file" || true
fi
if command -v wl-copy >/dev/null 2>&1; then
    wl-copy --type image/png < "$file" || true
fi
