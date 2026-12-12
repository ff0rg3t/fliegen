// Protocol plumbing adapted from Smithay's minimal example. See LICENSE-Smithay.
mod camera;
mod control;
mod effects;
mod layers;
mod layout;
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
        winit::{self, WinitEvent, WinitInput},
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
        selection::{SelectionHandler, data_device::*},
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
    id: u64,
    column: Option<u64>,
    goal: P,
    speed: P,
    requested: Option<(i32, i32)>,
    win: Window,
    pos: P,
}
struct App {
    wm: Option<smithay::xwayland::X11Wm>,
    xshell: smithay::wayland::xwayland_shell::XWaylandShellState,
    output: Output,
    layers: smithay::wayland::shell::wlr_layer::WlrLayerShellState,
    pending_layers: Vec<WlSurface>,
    config: control::Config,
    next_id: u64,
    overview: Option<Camera>,
    destination: Option<P>,
    pan_speed: P,
    dh: DisplayHandle,
    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    shm_state: ShmState,
    seat_state: SeatState<Self>,
    data_device_state: DataDeviceState,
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
        let v = self.views.remove(index);
        let surface = v.win.wl_surface().map(|s| s.into_owned());
        self.views.push(v);
        for (i, v) in self.views.iter().enumerate() {
            if v.win.set_activated(i + 1 == self.views.len()) {
                if let Some(t) = v.win.toplevel() {
                    t.send_pending_configure();
                }
            }
        }
        self.seat
            .get_keyboard()
            .unwrap()
            .set_focus(self, surface, SERIAL.next_serial());
        self.dirty = true;
    }
    fn hit(&self) -> Option<(usize, (WlSurface, P))> {
        let at = self.cam.world(self.cursor);
        self.views.iter().enumerate().rev().find_map(|(i, v)| {
            let (s, loc) = v.win.surface_under(at - v.pos, WindowSurfaceType::ALL)?;
            Some((i, (s, v.pos + loc.to_f64())))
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
        let focus = layer.or_else(|| self.hit().map(|(_, f)| f));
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
    fn input(&mut self, event: InputEvent<WinitInput>) {
        let kb = self.seat.get_keyboard().unwrap();
        let ptr = self.seat.get_pointer().unwrap();
        let alt = kb.modifier_state().alt;
        match event {
            InputEvent::Keyboard { event } => {
                kb.input::<(), _>(
                    self,
                    event.key_code(),
                    event.state(),
                    SERIAL.next_serial(),
                    event.time_msec(),
                    |app, m, key| {
                        if m.alt {
                            use smithay::input::keyboard::Keysym as K;
                            let cmd = match key.modified_sym() {
                                K::Right => "next",
                                K::Left => "prev",
                                K::o => "overview",
                                K::Home => "home",
                                K::f => "float",
                                K::t => "tile",
                                K::g => "group",
                                K::u => "ungroup",
                                K::q => "close",
                                _ => return FilterResult::Forward,
                            };
                            if event.state() == KeyState::Pressed {
                                app.action(cmd);
                            }
                            return FilterResult::Intercept(());
                        }
                        FilterResult::Forward
                    },
                );
            }
            InputEvent::PointerMotionAbsolute { event } => {
                self.cursor = (
                    event.x_transformed(self.size.w),
                    event.y_transformed(self.size.h),
                )
                    .into();
                if let Some((button, last, when)) = self.drag {
                    let delta = (self.cursor - last).downscale(self.cam.zoom);
                    if button == 0x110 {
                        if let Some(v) = self.views.last_mut() {
                            v.pos += delta;
                        }
                    } else {
                        self.cam.pos -= delta;
                        self.cam.velocity =
                            delta.downscale(-when.elapsed().as_secs_f64().max(0.005));
                    }
                    self.drag = Some((button, self.cursor, Instant::now()));
                    self.dirty = true;
                } else {
                    self.motion(event.time_msec());
                }
            }
            InputEvent::PointerButton { event } => {
                let button = event.button_code();
                if event.state() == ButtonState::Pressed {
                    let hit = self.layer_hit().is_none().then(|| self.hit()).flatten();
                    if let Some((i, _)) = hit {
                        self.focus(i)
                    }
                    if button == 0x112 || (alt && button == 0x110 && self.hit().is_some()) {
                        self.stop();
                        if button == 0x110 {
                            self.action("float");
                        }
                        self.drag = Some((button, self.cursor, Instant::now()));
                        self.cam.velocity = P::default();
                        return;
                    }
                } else if let Some((b, _, when)) = self.drag
                    && b == button
                {
                    self.drag = None;
                    if when.elapsed() > Duration::from_millis(60) {
                        self.cam.velocity = P::default()
                    }
                    self.motion(event.time_msec());
                    return;
                }
                ptr.button(
                    self,
                    &ButtonEvent {
                        button,
                        state: event.state(),
                        serial: SERIAL.next_serial(),
                        time: event.time_msec(),
                    },
                );
                ptr.frame(self);
            }
            InputEvent::PointerAxis { event } => {
                let amount = |a| {
                    event
                        .amount(a)
                        .unwrap_or_else(|| event.amount_v120(a).unwrap_or(0.) / 8.)
                };
                let x = amount(Axis::Horizontal);
                let y = amount(Axis::Vertical);
                if kb.modifier_state().ctrl {
                    self.destination = None;
                    self.cam.magnify((-y * 0.012).exp(), self.cursor);
                } else if alt || (self.layer_hit().is_none() && self.hit().is_none()) {
                    self.stop();
                    self.cam.pos += P::from((x, y)).downscale(self.cam.zoom);
                    self.dirty = true;
                } else {
                    let mut f = AxisFrame::new(event.time_msec()).source(event.source());
                    for a in [Axis::Horizontal, Axis::Vertical] {
                        if amount(a) != 0. {
                            f = f.value(a, amount(a));
                            if let Some(v) = event.amount_v120(a) {
                                f = f.v120(a, v as i32);
                            }
                        }
                    }
                    ptr.axis(self, f);
                    ptr.frame(self);
                }
            }
            _ => {}
        }
    }
}
impl XdgShellHandler for App {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let n = self.views.len();
        let d = 48. + 32. * (n % 10) as f64;
        self.next_id += 1;
        self.views.push(View {
            id: self.next_id,
            column: (!self.config.floating).then_some(self.next_id),
            goal: P::default(),
            speed: P::default(),
            requested: None,
            win: Window::new_wayland_window(surface),
            pos: self.cam.world((d, d).into()),
        });
        self.arrange();
        self.focus(n);
        if !self.config.floating {
            self.center();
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
            .is_some_and(|f| f.client() == s.wl_surface().client())
        {
            kb.set_focus(self, Some(s.wl_surface().clone()), SERIAL.next_serial());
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
impl OutputHandler for App {}
delegate_output!(App);
impl SelectionHandler for App {
    type SelectionUserData = ();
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
        for v in &self.views {
            if v.win.wl_surface().as_deref() == Some(surface) {
                v.win.on_commit();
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
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, _seat: &Seat<Self>, focused: Option<&WlSurface>) {
        set_data_device_focus(&self.dh, &self.seat, focused.and_then(Resource::client));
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
    let mut seat = seat_state.new_wl_seat(&dh, "fliegen");
    seat.add_keyboard(Default::default(), 350, 30)?;
    seat.add_pointer();
    let (mut backend, winit) = winit::init::<GlesRenderer>()?;
    backend.window().set_title("fliegen");
    let size = backend.window_size();
    let _outputs = OutputManagerState::new_with_xdg_output::<App>(&dh);
    let output = Output::new(
        "FLIEGEN-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "fliegen".into(),
            model: "nested".into(),
        },
    );
    output.create_global::<App>(&dh);
    let mut app = App {
        wm: None,
        xshell: smithay::wayland::xwayland_shell::XWaylandShellState::new::<App>(&dh),
        output: output.clone(),
        layers: smithay::wayland::shell::wlr_layer::WlrLayerShellState::new::<App>(&dh),
        pending_layers: vec![],
        config: control::Config::default(),
        next_id: 1,
        overview: None,
        destination: None,
        pan_speed: P::default(),
        dh: dh.clone(),
        compositor_state: CompositorState::new::<App>(&dh),
        xdg_shell_state: XdgShellState::new::<App>(&dh),
        shm_state: ShmState::new::<App>(&dh, vec![]),
        data_device_state: DataDeviceState::new::<App>(&dh),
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
    let mut tracker = OutputDamageTracker::new(size, 1., Transform::Flipped180);
    let mut previous = Size::default();
    let mut background = app.config.background;
    let mut effects = effects::Effects::new(backend.renderer())?;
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
    if let Some(cmd) = std::env::args_os().nth(1) {
        std::process::Command::new(cmd)
            .args(std::env::args_os().skip(2))
            .env("WAYLAND_DISPLAY", socket.socket_name())
            .env_remove("DISPLAY")
            .envs(xdisplay.map(|x| ("DISPLAY", x)))
            .spawn()?;
    }
    handle.insert_source(socket, |stream, _, app| {
        if let Err(e) = app
            .dh
            .insert_client(stream, Arc::new(ClientState::default()))
        {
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
    handle.insert_source(winit, |ev, _, app| match ev {
        WinitEvent::CloseRequested => app.quit = true,
        WinitEvent::Input(e) => app.input(e),
        WinitEvent::Resized { size, .. } => {
            app.size = size;
            app.dirty = true;
        }
        WinitEvent::Redraw => app.dirty = true,
        _ => {}
    })?;
    let start = Instant::now();
    let mut last = start;
    let mut moving = false;
    while !app.quit {
        events.dispatch(
            if moving {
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
        app.popups.cleanup();
        let count = app.views.len();
        app.views.retain(|v| v.win.alive());
        if count != app.views.len() {
            app.arrange();
            app.dirty = true;
            if !app.views.is_empty() {
                app.focus(app.views.len() - 1);
            }
        }
        let size = backend.window_size();
        if size != previous && size.w > 0 && size.h > 0 {
            let mode = Mode {
                size,
                refresh: 60000,
            };
            output.change_current_state(
                Some(mode),
                Some(Transform::Normal),
                None,
                Some((0, 0).into()),
            );
            output.set_preferred(mode);
            tracker = OutputDamageTracker::new(size, 1., Transform::Flipped180);
            previous = size;
            smithay::desktop::layer_map_for_output(&output).arrange();
            app.arrange();
            app.dirty = true;
        }
        app.dh.flush_clients()?;
        if !app.dirty || size.w <= 0 || size.h <= 0 {
            continue;
        }
        app.dirty = false;
        app.motion(start.elapsed().as_millis() as u32);
        let style = (
            app.config.radius,
            app.config.blur,
            app.views.last().map(|v| v.id),
        );
        if background != app.config.background || prev_style != Some(style) {
            prev_style = Some(style);
            tracker = OutputDamageTracker::new(size, 1., Transform::Flipped180);
            background = app.config.background;
        }
        let age = backend.buffer_age().unwrap_or(0);
        let (renderer, mut fb) = backend.bind()?;
        let mut elements = Vec::new();
        effects.minimap(&app, &mut elements);
        app.render_layers(true, renderer, start.elapsed(), &mut elements);
        for v in app.views.iter().rev() {
            let bounds = v.win.bbox_with_popups();
            let p = app.cam.screen(v.pos + bounds.loc.to_f64());
            let z = app.cam.zoom;
            if p.x >= size.w as f64
                || p.y >= size.h as f64
                || p.x + bounds.size.w as f64 * z <= 0.
                || p.y + bounds.size.h as f64 * z <= 0.
            {
                v.win.output_leave(&output);
                continue;
            }
            v.win.output_enter(&output, bounds);
            let loc = app.cam.screen(v.pos).to_physical_precise_round(1.);
            for e in v
                .win
                .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                    renderer,
                    loc,
                    1.0.into(),
                    app.config.opacity,
                )
            {
                let blur = if app.views.last().is_some_and(|last| last.id == v.id) {
                    0.
                } else {
                    app.config.blur
                };
                elements.push(
                    effects::Styled {
                        inner: RescaleRenderElement::from_element(e, loc, z),
                        shader: effects.shader.clone(),
                        effect: (app.config.radius * z as f32, blur),
                    }
                    .into(),
                );
            }
            if app.config.shadows {
                effects.shade(v, app.cam, &mut elements);
            }
            v.win
                .send_frame(&output, start.elapsed(), None, |_, _| Some(output.clone()));
        }
        app.render_layers(false, renderer, start.elapsed(), &mut elements);
        let result = tracker.render_output(
            renderer,
            &mut fb,
            age,
            &elements,
            [
                app.config.background[0],
                app.config.background[1],
                app.config.background[2],
                1.,
            ],
        )?;
        drop(fb);
        app.dh.flush_clients()?;
        if let Some(damage) = result.damage {
            backend.submit(Some(damage))?;
        }
    }
    Ok(())
}
