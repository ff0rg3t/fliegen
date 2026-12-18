// Protocol plumbing adapted from Smithay's minimal example. See LICENSE-Smithay.
mod animation;
mod buffers;
mod camera;
mod capture;
mod host;
mod shortcuts;
use std::os::fd::AsFd;
use winit::{
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    platform::{pump_events::EventLoopExtPumpEvents, scancode::PhysicalKeyExtScancode},
};
mod control;
mod effects;
mod keyboard;
mod launch;
use keyboard::Focus;
mod layers;
mod layout;
mod native;
mod navigation;
mod panels;
mod placement;
mod x11;
use camera::{Camera, P};
use smithay::{
    backend::{
        input::*,
        renderer::{
            damage::OutputDamageTracker,
            element::{
                AsRenderElements, surface::WaylandSurfaceRenderElement, utils::RescaleRenderElement,
            },
            gles::GlesRenderer,
            utils::on_commit_buffer_handler,
        },
    },
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm,
    delegate_xdg_shell,
    desktop::{PopupManager, Window, WindowSurfaceType, space::SpaceElement},
    input::{
        Seat, SeatHandler, SeatState,
        keyboard::FilterResult,
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{EventLoop, Interest, Mode as PollMode, PostAction, generic::Generic},
        wayland_server::{
            Client, Display, DisplayHandle, Resource,
            backend::ClientData,
            protocol::{wl_buffer, wl_seat, wl_surface::WlSurface},
        },
    },
    utils::{IsAlive, Physical, SERIAL_COUNTER as SERIAL, Serial, Size, Transform},
    wayland::{
        buffer::BufferHandler,
        compositor::{CompositorClientState, CompositorHandler, CompositorState},
        output::{OutputHandler, OutputManagerState},
        seat::WaylandFocus,
        selection::{
            SelectionHandler, SelectionSource, SelectionTarget,
            data_device::*,
            wlr_data_control::{DataControlHandler, DataControlState},
        },
        shell::xdg::{
            PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
        },
        shm::{ShmHandler, ShmState},
        socket::ListeningSocketSource,
    },
};
use std::{
    os::fd::OwnedFd,
    sync::Arc,
    time::{Duration, Instant},
};
struct View {
    animation: animation::Animation,
    spawn_center: Option<P>,
    tile_offset: P,
    id: u64,
    column: Option<u64>,
    goal: P,
    speed: P,
    requested: Option<(i32, i32)>,
    win: Window,
    pos: P,
}
struct App {
    captures: capture::Captures,
    panels: panels::Panels,
    native: Option<native::Backend>,
    nav: navigation::Navigation,
    layer_focused: bool,
    session: launch::Session,
    skip_release: Option<u32>,
    dma: smithay::wayland::dmabuf::DmabufState,
    renderer: std::cell::RefCell<GlesRenderer>,
    outputs: Vec<Output>,
    x_popups: Vec<View>,
    wm: Option<smithay::xwayland::X11Wm>,
    xshell: smithay::wayland::xwayland_shell::XWaylandShellState,
    output: Output,
    layers: smithay::wayland::shell::wlr_layer::WlrLayerShellState,
    pending_layers: Vec<WlSurface>,
    config: control::Config,
    next_id: u64,
    transition: Option<camera::Transition>,
    overview: Option<Camera>,
    destination: Option<P>,
    pan_speed: P,
    dh: DisplayHandle,
    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    shm_state: ShmState,
    seat_state: SeatState<Self>,
    data_device_state: DataDeviceState,
    clipboard_control: DataControlState,
    event_handle: smithay::reexports::calloop::LoopHandle<'static, App>,
    seat: Seat<Self>,
    popups: PopupManager,
    views: Vec<View>,
    cam: Camera,
    cursor: P,
    drag: Option<(u32, P, Instant)>,
    size: Size<i32, Physical>,
    dirty: bool,
    quit: bool,
}
impl App {
    fn focus(&mut self, index: usize) {
        self.panels.changed = true;
        if self
            .nav
            .fullscreen()
            .is_some_and(|id| self.views[index].id != id)
        {
            self.toggle_fullscreen();
        }
        let v = self.views.remove(index);
        let surface = v.keyboard_target();
        if let (Some(wm), Some(x)) = (&mut self.wm, v.win.x11_surface()) {
            let _ = wm.raise_window(x);
        }
        self.views.push(v);
        for (i, v) in self.views.iter().enumerate() {
            if v.win.set_activated(i + 1 == self.views.len())
                && let Some(t) = v.win.toplevel()
            {
                t.send_pending_configure();
            }
        }
        self.seat.get_keyboard().unwrap().set_focus(
            self,
            self.exclusive_layer().or(surface),
            SERIAL.next_serial(),
        );
        self.dirty = true;
    }
    fn hit(&self) -> Option<(usize, (WlSurface, P))> {
        let at = self.cam.world(self.cursor);
        self.views.iter().enumerate().rev().find_map(|(i, v)| {
            if self.nav.fullscreen().is_some_and(|id| id != v.id) {
                return None;
            }
            let pos = v.visual_position(self.cam.zoom);
            let (s, loc) = v.win.surface_under(at - pos, WindowSurfaceType::ALL)?;
            Some((i, (s, pos + loc.to_f64())))
        })
    }
    fn motion(&mut self, time: u32) {
        let ptr = self.seat.get_pointer().unwrap();
        let layer = self.layer_hit();
        let location = if layer.is_some() {
            self.cursor
        } else {
            self.cam.world(self.cursor)
        };
        let focus = layer
            .or_else(|| self.x_popup_hit())
            .or_else(|| self.hit().map(|(_, f)| f));
        ptr.motion(
            self,
            focus,
            &MotionEvent {
                location,
                serial: SERIAL.next_serial(),
                time,
            },
        );
        ptr.frame(self);
    }
    fn key(
        &mut self,
        code: u32,
        physical: winit::keyboard::PhysicalKey,
        state: ElementState,
        time: u32,
    ) {
        let kb = self.seat.get_keyboard().unwrap();
        let cmd = kb.input::<String, _>(
            self,
            (code + 8).into(),
            state.into(),
            SERIAL.next_serial(),
            time,
            |app, m, key| {
                if state == ElementState::Released {
                    if app.nav.intercepted.remove(&code) {
                        return FilterResult::Intercept(String::new());
                    }
                } else if app.native.is_some()
                    && app.session.has_shell()
                    && let Some(message) = shortcuts::media(code, physical, m)
                {
                    app.nav.intercepted.insert(code);
                    return FilterResult::Intercept(format!("noctalia {message}"));
                } else if let Some(cmd) = shortcuts::binding(physical, m).or_else(|| {
                    if m.alt && !m.logo && !m.ctrl {
                        app.config.binds.get(&key.modified_sym()).cloned()
                    } else {
                        None
                    }
                }) {
                    app.nav.intercepted.insert(code);
                    return FilterResult::Intercept(cmd);
                }
                FilterResult::Forward
            },
        );
        if let Some(cmd) = cmd
            && !cmd.is_empty()
        {
            if let Some(message) = cmd.strip_prefix("noctalia ") {
                if let Err(e) = self.session.message(message) {
                    eprintln!("Noctalia: {e}");
                }
            } else {
                self.action(&cmd);
            }
        }
    }
    fn move_cursor(&mut self, time: u32) {
        if let Some((button, last, when)) = self.drag {
            let delta = (self.cursor - last).downscale(self.cam.zoom);
            if button == 0x110 {
                if let Some(v) = self.views.last_mut() {
                    v.pos += delta;
                }
            } else {
                self.cam.pos -= delta;
                self.cam.velocity = delta.downscale(-when.elapsed().as_secs_f64().max(0.005));
            }
            self.drag = Some((button, self.cursor, Instant::now()));
            self.dirty = true;
        } else {
            self.motion(time);
        }
    }
    fn button(&mut self, button: u32, state: ElementState, time: u32) {
        let kb = self.seat.get_keyboard().unwrap();
        let ptr = self.seat.get_pointer().unwrap();
        let alt = kb.modifier_state().alt;
        let logo = kb.modifier_state().logo;
        if state == ElementState::Pressed {
            let hit = (self.layer_hit().is_none()
                && self.exclusive_layer().is_none()
                && self.x_popup_hit().is_none())
            .then(|| self.hit())
            .flatten();
            if let Some((i, _)) = hit {
                self.focus(i);
                if button == 0x110
                    && !alt
                    && !logo
                    && let Some(old) = self.overview.take()
                {
                    let from = self.cam;
                    self.cam = old;
                    self.reveal(false);
                    if let Some(pos) = self.destination.take() {
                        self.cam.pos = pos;
                    }
                    self.transition = Some(camera::Transition::new(from, self.cam));
                    self.cam = from;
                    self.skip_release = Some(button);
                    return;
                }
            }
            if self.layer_hit().is_none()
                && self.nav.fullscreen().is_none()
                && self.exclusive_layer().is_none()
                && self.x_popup_hit().is_none()
                && ((button == 0x112 && kb.modifier_state().ctrl)
                    || ((alt || logo) && button == 0x110 && self.hit().is_some()))
            {
                self.stop();
                if button == 0x110 {
                    self.overview = None;
                    self.action("float");
                }
                self.drag = Some((button, self.cursor, Instant::now()));
                self.cam.velocity = P::default();
                return;
            }
        } else if self.skip_release == Some(button) {
            self.skip_release = None;
            return;
        } else if let Some((b, _, when)) = self.drag
            && b == button
        {
            self.drag = None;
            if when.elapsed() > Duration::from_millis(60) {
                self.cam.velocity = P::default()
            }
            self.motion(time);
            return;
        }
        ptr.button(
            self,
            &ButtonEvent {
                button,
                state: state.into(),
                serial: SERIAL.next_serial(),
                time,
            },
        );
        ptr.frame(self);
    }
    fn scroll(&mut self, x: f64, y: f64, source: AxisSource, time: u32) {
        let kb = self.seat.get_keyboard().unwrap();
        let ptr = self.seat.get_pointer().unwrap();
        let alt = kb.modifier_state().alt;
        let logo = kb.modifier_state().logo;
        if logo && source == AxisSource::Wheel {
            self.action(if x.abs() > y.abs() {
                if x > 0. { "right" } else { "left" }
            } else if kb.modifier_state().ctrl {
                if y > 0. {
                    "move-workspace-next"
                } else {
                    "move-workspace-prev"
                }
            } else if y > 0. {
                "workspace-next"
            } else {
                "workspace-prev"
            });
        } else if self.nav.fullscreen().is_none() && kb.modifier_state().ctrl {
            self.transition = None;
            self.destination = None;
            self.cam.magnify((-y * 0.012).exp(), self.cursor);
            self.dirty = true;
        } else if self.nav.fullscreen().is_none()
            && (alt || (self.layer_hit().is_none() && self.hit().is_none()))
        {
            self.stop();
            self.cam.pos += P::from((x, y)).downscale(self.cam.zoom);
            self.dirty = true;
        } else {
            let mut f = AxisFrame::new(time).source(source);
            for (a, value) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
                if value != 0. {
                    f = f.value(a, value);
                    if source == AxisSource::Wheel {
                        f = f.v120(a, (value * 8.) as i32);
                    }
                }
            }
            ptr.axis(self, f);
            ptr.frame(self);
        }
    }
    fn input(&mut self, event: WindowEvent, offset: P, time: u32) {
        let kb = self.seat.get_keyboard().unwrap();
        match event {
            WindowEvent::CloseRequested => self.quit = true,
            WindowEvent::Focused(false) => {
                self.drag = None;
                self.skip_release = None;
                self.nav.intercepted.clear();
                for code in kb.pressed_keys() {
                    kb.input::<(), _>(
                        self,
                        code,
                        KeyState::Released,
                        SERIAL.next_serial(),
                        time,
                        |_, _, _| FilterResult::Forward,
                    );
                }
            }
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => self.dirty = true,
            WindowEvent::PinchGesture { delta, .. } if self.nav.fullscreen().is_none() => {
                self.transition = None;
                self.destination = None;
                self.cam.magnify(delta.exp(), self.cursor);
                self.dirty = true;
            }
            WindowEvent::PanGesture { delta, .. } if self.nav.fullscreen().is_none() => {
                self.stop();
                self.cam.pos -= P::from((delta.x as f64, delta.y as f64)).downscale(self.cam.zoom);
                self.dirty = true;
            }
            WindowEvent::DoubleTapGesture { .. } => {
                self.action("overview");
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if !event.repeat => {
                let Some(code) = event.physical_key.to_scancode() else {
                    return;
                };
                self.key(code, event.physical_key, event.state, time);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = offset + P::from((position.x, position.y));
                self.move_cursor(time);
            }
            WindowEvent::MouseInput { button, state, .. } => {
                let button = match button {
                    MouseButton::Left => 0x110,
                    MouseButton::Right => 0x111,
                    MouseButton::Middle => 0x112,
                    MouseButton::Back => 0x116,
                    MouseButton::Forward => 0x115,
                    MouseButton::Other(b) => b as u32,
                };
                self.button(button, state, time);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y, source) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (-15. * x as f64, -15. * y as f64, AxisSource::Wheel)
                    }
                    MouseScrollDelta::PixelDelta(p) => (-p.x, -p.y, AxisSource::Finger),
                };
                self.scroll(x, y, source, time);
            }
            _ => {}
        }
    }
}
impl XdgShellHandler for App {
    fn title_changed(&mut self, _: ToplevelSurface) {
        self.panels.changed = true;
    }
    fn app_id_changed(&mut self, _: ToplevelSurface) {
        self.panels.changed = true;
    }
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let center = self.spawn_center();
        self.next_id += 1;
        let view = View {
            animation: Default::default(),
            spawn_center: Some(center),
            tile_offset: P::default(),
            id: self.next_id,
            column: (!self.config.floating).then_some(self.next_id),
            goal: center,
            speed: P::default(),
            requested: None,
            win: Window::new_wayland_window(surface),
            pos: center,
        };
        self.place_new(view, center);
    }
    fn fullscreen_request(
        &mut self,
        s: ToplevelSurface,
        _: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
        if self.nav.fullscreen().is_none()
            && self
                .views
                .last()
                .is_some_and(|v| v.win.toplevel() == Some(&s))
        {
            self.action("fullscreen");
        } else {
            s.send_configure();
        }
    }
    fn unfullscreen_request(&mut self, s: ToplevelSurface) {
        if self.nav.fullscreen().is_some()
            && self
                .views
                .last()
                .is_some_and(|v| v.win.toplevel() == Some(&s))
        {
            self.toggle_fullscreen();
        } else {
            s.send_configure();
        }
    }
    fn new_popup(&mut self, s: PopupSurface, p: PositionerState) {
        s.with_pending_state(|state| state.geometry = p.get_geometry());
        let _ = self.popups.track_popup(s.into());
    }
    fn grab(&mut self, s: PopupSurface, _: wl_seat::WlSeat, _: Serial) {
        let kb = self.seat.get_keyboard().unwrap();
        if kb
            .current_focus()
            .is_some_and(|f| f.wl_surface().and_then(|w| w.client()) == s.wl_surface().client())
        {
            kb.set_focus(
                self,
                Some(Focus::Native(s.wl_surface().clone())),
                SERIAL.next_serial(),
            );
        }
    }
    fn reposition_request(&mut self, s: PopupSurface, p: PositionerState, token: u32) {
        s.with_pending_state(|state| {
            state.geometry = p.get_geometry();
            state.positioner = p;
        });
        s.send_repositioned(token);
    }
}
impl BufferHandler for App {
    fn buffer_destroyed(&mut self, _: &wl_buffer::WlBuffer) {}
}
impl OutputHandler for App {
    fn output_bound(
        &mut self,
        _: Output,
        o: smithay::reexports::wayland_server::protocol::wl_output::WlOutput,
    ) {
        self.panels.bound(o);
    }
}
delegate_output!(App);
smithay::delegate_data_control!(App);
impl DataControlHandler for App {
    fn data_control_state(&self) -> &DataControlState {
        &self.clipboard_control
    }
}

impl SelectionHandler for App {
    type SelectionUserData = smithay::xwayland::xwm::XwmId;
    fn new_selection(
        &mut self,
        ty: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        if ty == SelectionTarget::Clipboard
            && let Some(wm) = self.wm.as_mut()
        {
            let _ = wm.new_selection(ty, source.map(|s| s.mime_types()));
            // Smithay 0.7 queues SetSelectionOwner without flushing. A no-op
            // stacking update flushes the XWM socket even on an idle desktop.
            let _ = wm.update_stacking_order_upwards(std::iter::empty::<&WlSurface>());
        }
    }
    fn send_selection(
        &mut self,
        ty: SelectionTarget,
        mime: String,
        fd: OwnedFd,
        _: Seat<Self>,
        id: &Self::SelectionUserData,
    ) {
        if let Some(wm) = self.wm.as_mut().filter(|wm| wm.id() == *id) {
            let _ = wm.send_selection(ty, mime, fd, self.event_handle.clone());
        }
    }
}

impl DataDeviceHandler for App {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for App {}
impl ServerDndGrabHandler for App {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {}
}

impl CompositorHandler for App {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(x) = client.get_data::<smithay::xwayland::XWaylandClientData>() {
            &x.compositor_state
        } else {
            &client.get_data::<ClientState>().unwrap().compositor_state
        }
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.dirty = true;
        self.popups.commit(surface);
        self.layer_commit(surface);
        if let Some(smithay::desktop::PopupKind::Xdg(p)) = self.popups.find_popup(surface)
            && !p.is_initial_configure_sent()
        {
            let _ = p.send_configure();
        }
        for v in self
            .views
            .iter_mut()
            .chain(&mut self.x_popups)
            .chain(self.nav.hidden.values_mut().flat_map(|(vs, _)| vs))
        {
            if v.win.wl_surface().as_deref() == Some(surface) {
                v.win.on_commit();
                v.place_buffer();
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl SeatHandler for App {
    type KeyboardFocus = Focus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, _seat: &Seat<Self>, focused: Option<&Focus>) {
        set_data_device_focus(
            &self.dh,
            &self.seat,
            focused.and_then(|f| f.wl_surface()?.client()),
        );
    }
    fn cursor_image(
        &mut self,
        _seat: &Seat<Self>,
        _image: smithay::input::pointer::CursorImageStatus,
    ) {
    }
}

#[derive(Default)]
struct ClientState {
    clipboard_tool: bool,
    compositor_state: CompositorClientState,
}
impl ClientData for ClientState {}

// Macros used to delegate protocol handling to types in the app state.
delegate_xdg_shell!(App);
delegate_compositor!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_data_device!(App);
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let display = Display::<App>::new()?;
    let dh = display.handle();
    let mut events = EventLoop::<App>::try_new()?;
    let handle = events.handle();
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "seat0");
    seat.add_keyboard(
        smithay::input::keyboard::XkbConfig {
            layout: "us,ru",
            options: Some("grp:alt_shift_toggle".into()),
            ..Default::default()
        },
        250,
        50,
    )?;
    seat.add_pointer();
    let mut args = std::env::args_os().skip(1).peekable();
    let direct = args.next_if(|s| s == "--drm").is_some();
    let mut host = if direct {
        None
    } else {
        Some(winit::event_loop::EventLoop::new()?)
    };
    smithay::wayland::shell::xdg::decoration::XdgDecorationState::new::<App>(&dh);
    let _outputs = OutputManagerState::new_with_xdg_output::<App>(&dh);
    let start = Instant::now();
    let (renderer, mut heads, native, outputs) = if let Some(host) = host.as_ref() {
        let (renderer, mut heads) = host::open(host, &dh)?;
        let mut x = 0;
        for head in &mut heads {
            head.update(x);
            x += head.size().w;
        }
        let outputs = heads.iter().map(|h| h.output.clone()).collect::<Vec<_>>();
        (renderer, heads, None, outputs)
    } else {
        let (renderer, native, outputs) = native::open(&handle, &dh, start)?;
        (renderer, vec![], Some(native), outputs)
    };
    let mut routing = if !direct
        && args.peek().is_some_and(|s| s == "--noctalia")
        && std::env::var_os("FLIEGEN_HOST_SHORTCUTS").is_none()
    {
        shortcuts::Routing::new(&heads)
    } else {
        None
    };
    let output = outputs[0].clone();
    let size = output.current_mode().unwrap().size;
    let mut app = App {
        captures: capture::Captures::install(&dh),
        panels: panels::Panels::install(&dh),
        native,
        nav: navigation::Navigation::default(),
        layer_focused: false,
        session: launch::Session::default(),
        skip_release: None,
        dma: buffers::setup(&dh, &renderer),
        renderer: std::cell::RefCell::new(renderer),
        outputs,
        x_popups: Vec::new(),
        wm: None,
        xshell: smithay::wayland::xwayland_shell::XWaylandShellState::new::<App>(&dh),
        output: output.clone(),
        layers: smithay::wayland::shell::wlr_layer::WlrLayerShellState::new::<App>(&dh),
        pending_layers: vec![],
        config: control::Config::default(),
        next_id: 1,
        transition: None,
        overview: None,
        destination: None,
        pan_speed: P::default(),
        dh: dh.clone(),
        compositor_state: CompositorState::new::<App>(&dh),
        xdg_shell_state: XdgShellState::new::<App>(&dh),
        shm_state: ShmState::new::<App>(&dh, vec![]),
        data_device_state: DataDeviceState::new::<App>(&dh),
        event_handle: handle.clone(),
        clipboard_control: DataControlState::new::<App, _>(&dh, None, |client| {
            client
                .get_data::<ClientState>()
                .is_some_and(|s| s.clipboard_tool)
        }),
        seat_state,
        seat,
        popups: PopupManager::default(),
        views: vec![],
        cam: Camera::default(),
        cursor: P::default(),
        drag: None,
        size,
        dirty: true,
        quit: false,
    };

    if direct {
        app.cursor = (size.w as f64 / 2., size.h as f64 / 2.).into();
    }
    app.nav.workspace = 1;
    let mut background = app.config.background;

    let mut prev_style = None;
    let socket = ListeningSocketSource::new_auto()?;
    let _endpoint = control::install(&handle, &socket.socket_name().to_string_lossy())?;
    println!("WAYLAND_DISPLAY={}", socket.socket_name().to_string_lossy());
    let xdisplay = if std::env::var_os("FLIEGEN_XWAYLAND").is_some() {
        let x = x11::start(&handle, &dh)?;
        println!("DISPLAY={x}");
        Some(x)
    } else {
        None
    };
    app.session.socket = socket.socket_name().to_owned();
    app.session.xdisplay = xdisplay;

    if args.peek().is_some_and(|s| s == "--noctalia") {
        args.next();
        app.session.start_noctalia(direct)?;
    }
    if let Some(cmd) = args.next() {
        app.session.spawn(cmd, args)?;
    }
    handle.insert_source(socket, |stream, _, app| {
        // Global filters run under the Wayland backend lock. Resolve peer
        // credentials before insertion to avoid re-entering the display.
        let clipboard_tool = smithay::reexports::rustix::net::sockopt::socket_peercred(&stream)
            .ok()
            .and_then(|c| std::fs::read_link(format!("/proc/{}/exe", c.pid.as_raw_nonzero())).ok())
            .is_some_and(|exe| {
                exe == std::path::Path::new("/usr/bin/wl-copy")
                    || exe == std::path::Path::new("/usr/bin/wl-paste")
            });
        let client = ClientState {
            clipboard_tool,
            ..Default::default()
        };
        if let Err(e) = app.dh.insert_client(stream, Arc::new(client)) {
            eprintln!("{e}");
        }
    })?;
    handle.insert_source(
        Generic::new(display, Interest::READ, PollMode::Level),
        |_, d, app| {
            // The display stays registered at a fixed address for the duration of dispatch.
            unsafe { d.get_mut() }.dispatch_clients(app)?;
            Ok(PostAction::Continue)
        },
    )?;
    if let Some(host) = host.as_ref() {
        // Wake calloop on host input. Drain the actual winit queue on this same thread.
        handle.insert_source(
            Generic::new(
                host.as_fd().try_clone_to_owned()?,
                Interest::READ,
                PollMode::Level,
            ),
            |_, _, _| Ok(PostAction::Continue),
        )?;
    }
    let mut last = start;
    let mut moving = false;
    while !app.quit {
        if let Some(r) = routing.as_mut() {
            r.pump();
        }
        if let Some(host) = host.as_mut() {
            #[allow(deprecated)]
            host.pump_events(Some(Duration::ZERO), |ev, _| {
                if let winit::event::Event::WindowEvent { window_id, event } = ev
                    && let Some(h) = heads.iter().find(|h| h.window.id() == window_id)
                {
                    app.input(
                        event,
                        h.output.current_location().to_f64(),
                        start.elapsed().as_millis() as u32,
                    );
                }
            });
        }
        if app.quit {
            break;
        }

        // A key press may be the last event before idle. Flush before polling.
        app.dh.flush_clients()?;
        events.dispatch(
            if app.dirty {
                Some(Duration::ZERO)
            } else if moving {
                Some(Duration::from_millis(7))
            } else {
                None
            },
            &mut app,
        )?;
        let now = Instant::now();
        let dt = (now - last).as_secs_f64().min(0.05);
        last = now;
        moving = app.drag.is_none() && app.cam.step(dt);
        moving |= app.animate(dt);
        app.dirty |= moving;
        app.session.reap();
        app.popups.cleanup();
        app.sync_layer_focus();
        for (vs, _) in app.nav.hidden.values_mut() {
            app.panels.changed |= vs.iter().any(|v| !v.win.alive());
            vs.retain(|v| v.win.alive());
        }
        let count = app.views.len();
        app.views.retain(|v| v.win.alive());
        if count != app.views.len() {
            if app
                .nav
                .fullscreen()
                .is_some_and(|id| !app.views.iter().any(|v| v.id == id))
            {
                app.toggle_fullscreen();
            }
            app.arrange();
            app.dirty = true;
            if !app.views.is_empty() {
                app.focus(app.views.len() - 1);
            }
        }
        let mut x = 0;
        let mut changed = false;
        for head in &mut heads {
            changed |= head.update(x);
            x += head.size().w;
        }
        if changed {
            app.size = heads[0].size();
            app.arrange();
        }
        app.panels
            .update(&app.views, &app.nav, &app.outputs, &app.dh);
        let size = app.size;
        app.dh.flush_clients()?;
        if !app.dirty || size.w <= 0 || size.h <= 0 {
            continue;
        }
        app.dirty = false;

        app.sync_x_geometry();
        app.motion(start.elapsed().as_millis() as u32);
        let style = (
            app.config.radius,
            app.config.blur,
            app.views.last().map(|v| v.id),
        );

        let reset = background != app.config.background || prev_style != Some(style);
        prev_style = Some(style);
        background = app.config.background;
        if let Some(mut backend) = app.native.take() {
            backend.draw(&app, start, reset)?;
            app.native = Some(backend);
        }
        for head in &mut heads {
            head.draw(&mut app.renderer.borrow_mut(), &app, start, reset)?;
        }
    }
    Ok(())
}

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
impl smithay::wayland::shell::xdg::decoration::XdgDecorationHandler for App {
    fn new_decoration(&mut self, surface: ToplevelSurface) {
        surface.with_pending_state(|s| s.decoration_mode = Some(Decoration::ServerSide));
        surface.send_pending_configure();
    }
    fn request_mode(&mut self, surface: ToplevelSurface, mode: Decoration) {
        surface.with_pending_state(|s| s.decoration_mode = Some(mode));
        surface.send_pending_configure();
    }
    fn unset_mode(&mut self, surface: ToplevelSurface) {
        self.new_decoration(surface);
    }
}
smithay::delegate_xdg_decoration!(App);
