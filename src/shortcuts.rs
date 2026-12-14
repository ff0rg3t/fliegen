//! Ask the host for shortcut routing while a nested window has keyboard focus.
use crate::host::Head;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat::WlSeat, wl_surface::WlSurface},
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1 as Manager,
    zwp_keyboard_shortcuts_inhibitor_v1::{
        self as protocol, ZwpKeyboardShortcutsInhibitorV1 as Inhibitor,
    },
};
use winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};

struct State;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore Manager);
impl Dispatch<Inhibitor, ()> for State {
    fn event(
        _: &mut Self,
        _: &Inhibitor,
        event: protocol::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        eprintln!("Host shortcut routing: {event:?}");
    }
}

pub struct Routing {
    queue: EventQueue<State>,
    inhibitors: Vec<Inhibitor>,
    manager: Manager,
    seat: WlSeat,
    _window: std::sync::Arc<winit::window::Window>,
}
impl Routing {
    pub fn new(heads: &[Head]) -> Option<Self> {
        let window = heads.first()?.window.clone();
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        // Winit owns the display. Keep its window alive and dispatch only our private queue.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let manager: Manager = globals.bind(&qh, 1..=1, ()).ok()?;
        let seat: WlSeat = globals.bind(&qh, 1..=5, ()).ok()?;
        let mut inhibitors = Vec::new();
        for h in heads {
            let RawWindowHandle::Wayland(handle) = h.window.window_handle().ok()?.as_raw() else {
                continue;
            };
            // This pointer is the wl_surface in the same live winit display. Do not destroy it.
            let id = unsafe {
                ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast())
            }
            .ok()?;
            let surface = WlSurface::from_id(&conn, id).ok()?;
            inhibitors.push(manager.inhibit_shortcuts(&surface, &seat, &qh, ()));
        }
        conn.flush().ok()?;
        Some(Self {
            queue,
            inhibitors,
            manager,
            seat,
            _window: window,
        })
    }
    pub fn pump(&mut self) {
        let _ = self.queue.dispatch_pending(&mut State);
    }
}
impl Drop for Routing {
    fn drop(&mut self) {
        for inhibitor in &self.inhibitors {
            inhibitor.destroy();
        }
        self.manager.destroy();
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

use smithay::input::keyboard::ModifiersState;
use winit::keyboard::{KeyCode::*, PhysicalKey};

// Match physical positions so the same shortcuts work on the Russian layout.
pub fn binding(key: PhysicalKey, m: &ModifiersState) -> Option<String> {
    let PhysicalKey::Code(k) = key else {
        return None;
    };
    if k == PrintScreen {
        return Some(
            if m.alt {
                "capture-window"
            } else if m.ctrl {
                "capture-screen"
            } else {
                "capture-interactive"
            }
            .into(),
        );
    }
    if k == KeyS && m.shift && (m.logo || m.ctrl) && !m.alt {
        return Some("capture-region".into());
    }
    if m.alt && !m.ctrl && !m.logo && k == Tab {
        return Some(if m.shift { "prev" } else { "next" }.into());
    }
    if !m.logo || m.alt {
        return None;
    }
    let digits = [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    if !m.shift
        && let Some(n) = digits.iter().position(|&d| d == k)
    {
        return Some(format!(
            "{}workspace-{}",
            if m.ctrl { "move-" } else { "" },
            n + 1
        ));
    }
    Some(
        match (m.ctrl, m.shift, k) {
            (true, false, PageUp) => "move-workspace-prev",
            (true, false, PageDown) => "move-workspace-next",
            (true, false, Home) => "move-first",
            (true, false, End) => "move-last",
            (true, false, KeyR) => "reset-height",
            (true, _, _) => return None,
            (_, true, KeyE) => "quit",
            (_, true, KeyV) => "other-layer",
            (_, true, Minus) => "shorter",
            (_, true, Equal) => "taller",
            (_, true, KeyH | ArrowLeft) => "move-left",
            (_, true, KeyL | ArrowRight) => "move-right",
            (_, true, KeyK | ArrowUp) => "move-up",
            (_, true, KeyJ | ArrowDown) => "move-down",
            (_, true, _) => return None,
            (_, _, Tab) => "overview",
            (_, _, Space) => "launcher",
            (_, _, KeyT | Enter | NumpadEnter) => "terminal",
            (_, _, KeyE) => "files",
            (_, _, KeyW) => "browser",
            (_, _, KeyQ) => "close",
            (_, _, KeyD) => "maximize",
            (_, _, KeyF) => "fullscreen",
            (_, _, KeyA) => "toggle-floating",
            (_, _, KeyC) => "center",
            (_, _, KeyR) => "preset",
            (_, _, Minus) => "narrower",
            (_, _, Equal) => "wider",
            (_, _, BracketLeft) => "stack-left",
            (_, _, BracketRight) => "stack-right",
            (_, _, KeyH | ArrowLeft) => "left",
            (_, _, KeyL | ArrowRight) => "right",
            (_, _, KeyK | ArrowUp) => "up",
            (_, _, KeyJ | ArrowDown) => "down",
            (_, _, Home) => "first",
            (_, _, End) => "last",
            (_, _, PageUp) => "workspace-prev",
            (_, _, PageDown) => "workspace-next",
            (_, _, KeyG) => "control-center",
            (_, _, Comma) => "settings",
            _ => return None,
        }
        .into(),
    )
}

// Linux input-event codes also cover the microphone key missing from winit.
pub fn media(code: u32, physical: PhysicalKey, m: &ModifiersState) -> Option<&'static str> {
    match code {
        113 => return Some("volume-mute"),
        114 => return Some("volume-down"),
        115 => return Some("volume-up"),
        248 => return Some("mic-mute"),
        163 => return Some("media next"),
        165 => return Some("media previous"),
        164 | 200 | 201 => return Some("media toggle"),
        _ => {}
    }
    if !m.logo {
        return None;
    }
    match physical {
        PhysicalKey::Code(KeyM) if m.shift => Some("volume-mute"),
        PhysicalKey::Code(KeyP) if m.shift => Some("media toggle"),
        PhysicalKey::Code(Space) if m.ctrl => Some("media toggle"),
        PhysicalKey::Code(KeyN) if m.shift || m.alt => Some("media next"),
        PhysicalKey::Code(KeyP) if m.alt => Some("media previous"),
        PhysicalKey::Code(KeyB) if m.shift => Some("media previous"),
        _ => None,
    }
}
