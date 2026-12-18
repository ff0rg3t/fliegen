use super::*;
use smithay::{
    delegate_xwayland_shell,
    reexports::calloop::LoopHandle,
    utils::{Logical, Rectangle},
    wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    xwayland::{
        X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler,
        xwm::{Reorder, ResizeEdge, X11Window, XwmId},
    },
};
use std::process::Stdio;

pub fn start(handle: &LoopHandle<'static, App>, dh: &DisplayHandle) -> std::io::Result<String> {
    let (server, client) = XWayland::spawn(
        dh,
        None,
        std::iter::empty::<(&str, &str)>(),
        true,
        Stdio::null(),
        Stdio::inherit(),
        |_| {},
    )?;
    let display = format!(":{}", server.display_number());
    let h = handle.clone();
    handle
        .insert_source(server, move |ev, _, app| match ev {
            XWaylandEvent::Ready { x11_socket, .. } => {
                match X11Wm::start_wm(h.clone(), x11_socket, client.clone()) {
                    Ok(wm) => app.wm = Some(wm),
                    Err(e) => eprintln!("XWM: {e}"),
                }
            }
            XWaylandEvent::Error => eprintln!("Xwayland startup failed"),
        })
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(display)
}
impl XWaylandShellHandler for App {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xshell
    }
    fn surface_associated(&mut self, _: XwmId, _: WlSurface, x: X11Surface) {
        if self
            .views
            .last()
            .is_some_and(|v| v.win.x11_surface() == Some(&x))
            && !x.is_override_redirect()
            && self.exclusive_layer().is_none()
        {
            self.seat.get_keyboard().unwrap().set_focus(
                self,
                Some(Focus::X11(x)),
                SERIAL.next_serial(),
            );
        }
    }
}
delegate_xwayland_shell!(App);
impl App {
    // X clients place menus in root coordinates. Keep the root in logical
    // pixels relative to the camera, with zoom applied only by the renderer.
    pub fn sync_x_geometry(&mut self) {
        if self.wm.is_none() {
            return;
        }
        for v in &self.views {
            let Some(x) = v.win.x11_surface() else {
                continue;
            };
            let mut rect = x.geometry();
            let mut loc = (v.pos - self.cam.pos).to_i32_round::<i32>();
            loc.x = loc.x.clamp(i16::MIN.into(), i16::MAX.into());
            loc.y = loc.y.clamp(i16::MIN.into(), i16::MAX.into());
            if rect.loc != loc {
                rect.loc = loc;
                let _ = x.configure(rect);
            }
        }
        for v in &mut self.x_popups {
            if let Some(x) = v.win.x11_surface() {
                v.pos = self.cam.pos + x.geometry().loc.to_f64();
            }
        }
    }

    pub fn x_popup_hit(&self) -> Option<(WlSurface, P)> {
        let at = self.cam.world(self.cursor);
        self.x_popups.iter().rev().find_map(|v| {
            let (s, loc) = v.win.surface_under(at - v.pos, WindowSurfaceType::ALL)?;
            Some((s, v.pos + loc.to_f64()))
        })
    }

    fn map_x(&mut self, x: X11Surface) {
        if self
            .views
            .iter()
            .chain(&self.x_popups)
            .any(|v| v.win.x11_surface() == Some(&x))
        {
            return;
        }
        self.next_id += 1;
        let popup = x.is_override_redirect();
        let pos = if popup {
            self.cam.pos + x.geometry().loc.to_f64()
        } else {
            self.spawn_center()
        };
        let column = (!popup && !self.config.floating).then_some(self.next_id);
        let view = View {
            animation: Default::default(),
            tile_offset: P::default(),
            spawn_center: (!popup && column.is_none()).then_some(pos),
            win: Window::new_x11_window(x),
            pos,
            goal: pos,
            speed: P::default(),
            id: self.next_id,
            column,
            requested: None,
        };
        if popup {
            self.x_popups.push(view);
            self.dirty = true;
            return;
        }
        self.place_new(view, pos);
    }
    fn remove_x(&mut self, x: &X11Surface) {
        if x.is_override_redirect() {
            self.x_popups.retain(|v| v.win.x11_surface() != Some(x));
            self.dirty = true;
            return;
        }
        for (vs, _) in self.nav.hidden.values_mut() {
            vs.retain(|v| v.win.x11_surface() != Some(x));
        }
        let Some(i) = self
            .views
            .iter()
            .position(|v| v.win.x11_surface() == Some(x))
        else {
            return;
        };
        self.views.remove(i);
        if self
            .nav
            .fullscreen()
            .is_some_and(|id| !self.views.iter().any(|v| v.id == id))
        {
            self.toggle_fullscreen();
        }
        self.arrange();
        if i == self.views.len() && !self.views.is_empty() {
            self.focus(self.views.len() - 1);
        }
    }
}
impl XwmHandler for App {
    fn allow_selection_access(&mut self, id: XwmId, ty: SelectionTarget) -> bool {
        ty == SelectionTarget::Clipboard
            && matches!(
                self.seat.get_keyboard().and_then(|kb| kb.current_focus()),
                Some(Focus::X11(x)) if x.xwm_id() == Some(id)
            )
    }

    fn send_selection(&mut self, _: XwmId, _: SelectionTarget, mime: String, fd: OwnedFd) {
        let _ = request_data_device_client_selection(&self.seat, mime, fd);
    }

    fn new_selection(&mut self, id: XwmId, ty: SelectionTarget, types: Vec<String>) {
        if ty == SelectionTarget::Clipboard {
            set_data_device_selection(&self.dh, &self.seat, types, id);
        }
    }

    fn cleared_selection(&mut self, id: XwmId, ty: SelectionTarget) {
        if ty == SelectionTarget::Clipboard
            && current_data_device_selection_userdata(&self.seat).as_deref() == Some(&id)
        {
            clear_data_device_selection(&self.dh, &self.seat);
        }
    }

    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.wm
            .as_mut()
            .expect("XWM dispatch before initialization")
    }
    fn new_window(&mut self, _: XwmId, _: X11Surface) {}
    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}
    fn map_window_request(&mut self, _: XwmId, x: X11Surface) {
        if x.set_mapped(true).is_ok() {
            self.map_x(x)
        }
    }
    fn mapped_override_redirect_window(&mut self, _: XwmId, x: X11Surface) {
        self.map_x(x)
    }
    fn unmapped_window(&mut self, _: XwmId, x: X11Surface) {
        self.remove_x(&x);
        if !x.is_override_redirect() {
            let _ = x.set_mapped(false);
        }
    }
    fn destroyed_window(&mut self, _: XwmId, x: X11Surface) {
        self.remove_x(&x)
    }
    fn configure_request(
        &mut self,
        _: XwmId,
        x: X11Surface,
        px: Option<i32>,
        py: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _: Option<Reorder>,
    ) {
        let mut g = x.geometry();
        if !self
            .views
            .iter()
            .any(|v| v.win.x11_surface() == Some(&x) && v.column.is_some())
        {
            if let Some(a) = px {
                g.loc.x = a
            }
            if let Some(a) = py {
                g.loc.y = a
            }
            if let Some(a) = w {
                g.size.w = a as i32
            }
            if let Some(a) = h {
                g.size.h = a as i32
            }
        }
        let _ = x.configure(g);
    }
    fn configure_notify(
        &mut self,
        _: XwmId,
        x: X11Surface,
        g: Rectangle<i32, Logical>,
        _: Option<X11Window>,
    ) {
        if x.is_override_redirect()
            && let Some(v) = self
                .x_popups
                .iter_mut()
                .find(|v| v.win.x11_surface() == Some(&x))
        {
            v.pos = self.cam.pos + g.loc.to_f64();
            self.dirty = true;
        }
    }
    fn resize_request(&mut self, _: XwmId, x: X11Surface, _: u32, _: ResizeEdge) {
        let _ = x.configure(x.geometry());
    }
    fn move_request(&mut self, _: XwmId, x: X11Surface, _: u32) {
        if let Some(i) = self
            .views
            .iter()
            .position(|v| v.win.x11_surface() == Some(&x))
        {
            self.focus(i);
            self.action("float");
        }
    }
}
