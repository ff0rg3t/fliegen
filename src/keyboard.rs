use super::*;
use smithay::{
    input::keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    xwayland::X11Surface,
};
use std::borrow::Cow;

// A raw wl_keyboard.enter isn't enough for Xwayland. Smithay also negotiates
// the client's ICCCM input model (SetInputFocus and/or WM_TAKE_FOCUS).
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    Native(WlSurface),
    X11(X11Surface),
}

impl View {
    pub fn keyboard_target(&self) -> Option<Focus> {
        let surface = self.win.wl_surface()?;
        match self.win.x11_surface() {
            Some(x) => (!x.is_override_redirect()).then(|| Focus::X11(x.clone())),
            None => Some(Focus::Native(surface.into_owned())),
        }
    }
}

impl IsAlive for Focus {
    fn alive(&self) -> bool {
        match self {
            Self::Native(s) => s.alive(),
            Self::X11(x) => x.alive(),
        }
    }
}
impl WaylandFocus for Focus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Native(s) => Some(Cow::Borrowed(s)),
            Self::X11(x) => x.wl_surface().map(Cow::Owned),
        }
    }
}
impl KeyboardTarget<App> for Focus {
    fn enter(&self, seat: &Seat<App>, app: &mut App, keys: Vec<KeysymHandle<'_>>, serial: Serial) {
        match self {
            Self::Native(s) => KeyboardTarget::enter(s, seat, app, keys, serial),
            Self::X11(x) => KeyboardTarget::enter(x, seat, app, keys, serial),
        }
    }
    fn leave(&self, seat: &Seat<App>, app: &mut App, serial: Serial) {
        match self {
            Self::Native(s) => KeyboardTarget::leave(s, seat, app, serial),
            Self::X11(x) => KeyboardTarget::leave(x, seat, app, serial),
        }
    }
    fn key(
        &self,
        seat: &Seat<App>,
        app: &mut App,
        key: KeysymHandle<'_>,
        state: KeyState,
        serial: Serial,
        time: u32,
    ) {
        match self {
            Self::Native(s) => s.key(seat, app, key, state, serial, time),
            Self::X11(x) => x.key(seat, app, key, state, serial, time),
        }
    }
    fn modifiers(&self, seat: &Seat<App>, app: &mut App, mods: ModifiersState, serial: Serial) {
        match self {
            Self::Native(s) => s.modifiers(seat, app, mods, serial),
            Self::X11(x) => x.modifiers(seat, app, mods, serial),
        }
    }
}
