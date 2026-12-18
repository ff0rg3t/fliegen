# fliegen

A Wayland compositor written in Rust with Smithay. Place windows on a two-dimensional canvas, scroll through tiled columns or detach a window and drag it anywhere. Each host window shows an adjacent region of the same canvas.

**Status** · Experimental. Run nested for development or use an experimental native DRM/KMS session. Keep a working desktop available. See the [roadmap](ROADMAP.md).

## Run

Use Rust 1.95 or later, pkg-config, libxkbcommon, Wayland development files and an EGL driver with OpenGL ES 3. On Arch, install the build dependencies with `sudo pacman -S --needed base-devel rust wayland libxkbcommon libxkbcommon-x11 libglvnd libdrm mesa seatd libinput systemd-libs`. An existing rustup toolchain also works.

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
fliegen kitty
```

The optional command and its arguments run with the new display environment. The compositor prints its own socket name. From a separate shell, prefix each command with the printed value, for example `WAYLAND_DISPLAY=wayland-2 fliegenctl status`. Avoid changing the display globally.

- `FLIEGEN_OUTPUTS=2 fliegen kitty` opens two host windows. Move them to different monitors using the host desktop. Their logical order is left to right.
- `FLIEGEN_XWAYLAND=1 fliegen xterm` starts a rootless XWayland server. Install Xwayland and xterm first.
- `fliegen waybar -c examples/waybar.jsonc -s examples/waybar.css` runs the example panel. It uses jq and fliegenctl from PATH. Click the module for overview or scroll to change focus.
- To build the Arch package from this checkout, run `cd packaging/arch` and then `FLIEGEN_REPO="file://$(git rev-parse --show-toplevel)" makepkg -s`. The package uses committed files. Omitting FLIEGEN_REPO builds upstream HEAD.

## Native session

The Arch package installs `fliegen-session` and `/usr/share/wayland-sessions/fliegen.desktop`. Install Noctalia 5 and Kitty for the full desktop. Select **fliegen** in your display manager at the next login. Alternatively run `fliegen-session` as your regular user from a fresh local text login with an active logind or seatd seat. Noctalia starts automatically when present. Without it, the script launches Kitty if installed. Xwayland starts when installed unless `FLIEGEN_XWAYLAND=0`.

For an unpackaged build, add the release directory to PATH as above and run `packaging/fliegen-session`. The lower-level command is `fliegen --drm --noctalia` or `fliegen --drm kitty`. Never remove the display variables to bypass the nested session guard. Super + Shift + E exits the session and disconnects its clients. Save work first. Ctrl + Alt + F1 through F12 request a VT switch.

In native Noctalia sessions, hardware audio and playback keys, Super + Shift + M (mute), P (play/pause), N (next) and B (previous) use Noctalia and its on-screen display. Notifications are enabled only in the native profile. The nested profile leaves the host notification service alone.

The backend uses libseat, libinput, GBM and EGL. It selects a single primary GPU, uses the fastest advertised refresh at the preferred resolution, and places connected monitors left to right at startup. A page flip paces each output. There is no display hotplug or session locker yet. Test from a local console before relying on the session. Virtual hardware testing uses QEMU/KVM, a virtio-gpu-gl display, seatd and an EGL Wayland client. Xvfb tests the separate nested backend.

## Navigation

With `--noctalia`, fliegen asks the Wayland host to route shortcuts to the focused nested window. Use your host’s shortcut inhibition toggle (Super + Escape in the tested Niri configuration) to release them, or set `FLIEGEN_HOST_SHORTCUTS=1` before launch to keep host shortcuts. The Super bindings use physical key positions across the US and Russian layouts. Alt + Shift switches layouts.

| Input | Action |
| --- | --- |
| Super + Space / Tab | Launcher / overview |
| Super + T or Return / E / W | Kitty / Nautilus / Zen Browser |
| Super + G / comma | Noctalia control center / settings |
| Super + Q / Shift + Super + E | Close window / quit fliegen |
| Alt + Tab / Alt + Shift + Tab | Next / previous window |
| Super + H J K L or arrows | Focus left, down, up, right. Add Shift to reorder |
| Super + Home / End | First / last column. Add Ctrl to move the column |
| Super + A / Shift + Super + V | Toggle floating / switch between floating and tiled windows |
| Super + left drag | Detach without resizing and move |
| Super + D / F / C | Maximize column / fullscreen / center column |
| Super + R / minus / equal | Cycle widths / narrow / widen |
| Super + Shift + minus or equal / Super + Ctrl + R | Adjust a stacked window’s height / reset it |
| Super + [ or ] | Join the adjacent column or split off on that side |
| Super + 1–9, Page Up/Down, vertical wheel | Switch workspace. Add Ctrl to bring the column |
| Super + horizontal wheel | Focus adjacent column |

Each workspace keeps its own windows and camera. IPC examples include `fliegenctl workspace-2`, `fliegenctl move-workspace-3`, `fliegenctl toggle-floating`, `fliegenctl fullscreen` and `fliegenctl preset`. Status reports the visible workspace and fullscreen window ID.

### Canvas controls and alternative shortcuts

| Input | Action |
| --- | --- |
| Alt + Space / Return | Open the app launcher / start Kitty |
| Ctrl + middle drag | Pan with inertia. Plain middle-click goes to the client |
| Alt + scroll, or scroll on empty space | Pan on both axes |
| Ctrl + scroll | Zoom toward the pointer |
| Alt + left drag | Detach and move a window |
| Alt + Left / Right | Focus the previous / next tile and center it |
| Alt + F / T | Float / tile the active window |
| Alt + G / U | Join the previous column / split into a separate column |
| Alt + O / Home | Toggle overview / reset the camera |
| Alt + Q | Ask the focused client to close |

Overview animates to 75% scale or further out to fit the canvas. The minimap shows the primary viewport in mint and the focused window in blue. Host pinch, pan and double-tap events control zoom, pan and overview when delivered by the backend. On Linux, two-finger scrolling is the most portable gesture. The host may reserve some shortcuts.

## Screenshots

Press **Print** to freeze the desktop. Drag to select an area, then press **Ctrl+C** for clipboard only or **Space / Enter** to copy and save. Use **Ctrl+V** in a chat to paste the PNG. Escape cancels. The selector remembers the last rectangle, accepts a new drag and supports holding Space during a drag to move the selection. P toggles a pointer marker.

**Ctrl+Print** captures the desktop and **Alt+Print** captures the visible rectangle of the focused window. **Super+Shift+S** and **Ctrl+Shift+S** capture immediately after a drag. These shortcuts copy and save under XDG Pictures/Screenshots unless GRIM_DEFAULT_DIR is set.

Install `grim`, `wl-clipboard` and `slurp`. The interactive selector uses Python 3, PyGObject, Pycairo, GTK 4 and gtk4-layer-shell. Without them Print falls back to slurp. The compositor exposes clipboard control to the installed wl-copy and wl-paste binaries and bridges the clipboard to focused XWayland clients.

The CLI commands are `fliegenctl screenshot`, `fliegenctl screenshot window` and `fliegenctl screenshot region`. The reply acknowledges launching the helper. Capture uses wlr-screencopy v1 with shared memory, limited to /usr/bin/grim on Linux. It captures the composed image, including overlapping surfaces. This does not implement a screencast portal.

## Configuration

Copy [config.kdl](config.kdl) to `$XDG_CONFIG_HOME/fliegen/config.kdl` (normally `~/.config/fliegen/config.kdl`). The compositor checks for edits every 500 ms. A failed parse keeps the previous configuration. Use `fliegenctl reload` for immediate diagnostics.

```kdl
column-width 0.55
gap 16
floating #false
minimap #true
blur 1.5
```

KDL v2 booleans use `#true` and `#false`. A `binds` block replaces the alternative Alt bindings. Super shortcuts and Alt + Tab are built in. Use a single ASCII letter or digit, Space, Return, Left, Right or Home. The example lists all bindable actions. Width is a fraction from 0.1 to 1.0. Gap is 0–200 pixels. Radius is 0–100 pixels. Opacity is 0.05–1. Background takes three values from 0 to 1. Blur samples inactive window textures at a radius of 0–12 pixels and defaults to zero. Shadows can be disabled with `shadows #false`.

## IPC

`fliegenctl` sends a whitespace-separated command to a Unix datagram socket in XDG_RUNTIME_DIR scoped to WAYLAND_DISPLAY. Replies are JSON. A rejected command exits with a nonzero status.

```sh
fliegenctl status
fliegenctl save desk
fliegenctl pan 320 -160
fliegenctl zoom 1.25
fliegenctl restore desk
fliegenctl focus 2
```

Use IDs from status. Pan uses canvas coordinates and zoom takes a positive multiplier. Bookmarks persist under the configuration directory in `cameras/`. Other commands include `next`, `prev`, `float`, `tile`, `group`, `ungroup`, `overview`, `home`, `close`, `reload` and `quit`.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
FLIEGEN_OUTPUTS=2 xvfb-run -a bash tests/nested.sh
xvfb-run -a bash tests/x11.sh
xvfb-run -a bash tests/waybar.sh
```

These tests require Xvfb, xauth, Python 3, zenity, Xwayland, xterm, Waybar and jq. They create temporary runtime directories. Xvfb exercises software rendering. Test DMA-BUF separately on a GPU-backed Wayland host.

The event loop sleeps between input, client work, configuration checks and animation ticks. Each output owns an EGL surface and a Smithay damage tracker. The compositor rejects offscreen bounding boxes before assembling render elements. Clients can use shared memory or DMA-BUF where the EGL driver supports import.

The canvas design draws on [vxwm's per-tag offsets](https://github.com/wh1tepearll/vxwm/tree/e3c929a/modules/infinitetags) and [Niri's scrolling columns](https://github.com/YaLTeR/niri/blob/87b8944/src/layout/scrolling.rs). fliegen keeps camera transforms separate from window coordinates and tracks column membership independently of stacking order. Smithay example and EGL integration code are covered by [LICENSE-Smithay](LICENSE-Smithay). See [LICENSE](LICENSE) for project licensing.

## Application launcher

Install Fuzzel and use Alt + Space or `fliegenctl launcher`. Start typing, press Enter to launch or Escape to cancel. Alt + Return opens Kitty. Both commands inherit the nested display. Existing single-instance applications may reuse their host process over D-Bus.

Set `launcher "rofi" "-show" "drun"` for a Wayland-capable Rofi or `launcher "wofi" "--show" "drun"` for Wofi in config.kdl. Arguments are passed directly without shell evaluation. Fuzzel uses its own settings by default. To use the bundled theme set `FLIEGEN_FUZZEL_CONFIG="$PWD/examples/fuzzel.ini"` before launching fliegen.

With Fuzzel 1.15+, xdotool and the nested test dependencies, run `xvfb-run -a bash tests/launcher.sh` to check keyboard input, application search and display inheritance.

## Noctalia desktop

Install native Noctalia 5 and run `FLIEGEN_WALLPAPER="$HOME/Pictures/Wallpapers/waves.png" fliegen --noctalia`. The shell runs on the nested socket, using [a dedicated profile](examples/noctalia.toml) with a 38 px bar, auto-hiding dock, monochrome palette and application grid. The compositor reads KDL. Noctalia uses its own TOML format. Nested sessions generate a temporary profile under XDG_RUNTIME_DIR. Native sessions initialize ~/.config/fliegen/noctalia/config.toml once and keep panel settings under ~/.local/state/fliegen/noctalia/ (respecting XDG overrides). After a shell exit fliegen restarts Noctalia with a delay of one to thirty seconds. The launcher shortcut and `fliegenctl launcher` use the Noctalia panel while it runs.

The bar uses `ext-workspace-v1` for the nine workspaces and `wlr-foreign-toplevel-management` for the focused window and dock. Click a workspace number to activate it. Switch back to a running application with its dock icon. Like other desktop task-list protocols, these interfaces expose window titles and controls to clients on the same display.

When available, `fliegen-session` reads the pinned desktop IDs, main font, dock icon size, bar height and margins from the local iNiR config. To use the same preferences in a nested window, set `FLIEGEN_IRIS="$HOME/.config/inir/config.json"` before launch. Set it to `/dev/null` to skip this import. No iNiR services are required and fliegen never writes to the source file.

The default gap is 25 px, corner radius is 16 px and inactive opacity is 0.9. The minimap appears in overview. Columns default to half the available width after gaps. Set `minimum-column-width` in pixels to enforce a lower bound. For a private integration test use `dbus-run-session -- xvfb-run -a bash tests/launcher.sh --noctalia`.
