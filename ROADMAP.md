# Roadmap

## Nested desktop

- [x] XDG windows, pointer and keyboard input, clipboard focus, shared memory and DMA-BUF import
- [x] Two-axis camera, cursor-relative zoom, inertia, spring transitions, overview, minimap and bookmarks
- [x] Scrolling columns, stacked groups and floating windows
- [x] Niri-style keyboard navigation, workspace cameras, column sizing and fullscreen
- [x] Native Noctalia 5 integration with launcher, dock and wallpaper profile
- [x] EGL damage tracking per host window, visibility culling, rounded textures, shadows and inactive-window blur
- [x] KDL v2 live reload, custom Alt bindings, IPC, fliegenctl, Waybar example and optional XWayland
- [x] Nested integration tests, CI workflow and Arch packaging

## Compatibility and performance

- [ ] Cover popup grabs, X11 clipboard bridging and interactive resize with protocol tests.
- [ ] Add background blur behind translucent surfaces and clip entire subsurface trees as one shape.
- [ ] Add independent output scales, hotplug and arbitrary monitor placement.
- [ ] Measure input-to-present latency, idle wakeups and GPU memory across integrated and discrete graphics. Test sustained load with hundreds of windows.
- [ ] Test physical touchpads across hosts and expose configurable multi-finger gestures.
- [ ] Add screen capture protocols and desktop portal integration.

## Standalone sessions

- [ ] Build a native DRM/KMS and libinput backend with session ownership, VT switching and safe device loss handling.
- [ ] Add explicit synchronization, presentation feedback and direct scan-out where eligible.
- [ ] Validate lock-screen isolation and session recovery before shipping a display-manager entry.
