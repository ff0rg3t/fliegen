//! Single GPU, one GBM swapchain per connected CRTC. Only --drm opens a seat.
use super::*;
use smithay::{
    backend::{
        allocator::{
            Fourcc,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{DrmDevice, DrmDeviceFd, DrmEvent, GbmBufferedSurface},
        egl::{EGLContext, EGLDisplay},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{Bind, element::Kind, gles::element::PixelShaderElement},
        session::{Event as SeatEvent, Session, libseat::LibSeatSession},
        udev::primary_gpu,
    },
    reexports::{
        calloop::LoopHandle,
        drm::control::{Device as ControlDevice, ModeTypeFlags, connector},
        input::{Libinput, TapButtonMap},
        rustix::fs::OFlags,
    },
    utils::Rectangle,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Head {
    buffers: GbmBufferedSurface<GbmAllocator<DrmDeviceFd>, ()>,
    output: Output,
    effects: effects::Effects,
    tracker: OutputDamageTracker,
    cursor: PixelShaderElement,
    pending: bool,
    redraw: bool,
}
pub struct Backend {
    heads: Vec<Head>,
    drm: DrmDevice,
    seat: LibSeatSession,
    active: bool,
    pinch: f64,
}
pub fn open(
    handle: &LoopHandle<'static, App>,
    dh: &DisplayHandle,
    start: Instant,
) -> Result<(GlesRenderer, Backend, Vec<Output>)> {
    if ["WAYLAND_DISPLAY", "DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
    {
        return Err("start --drm from a login session without an existing display".into());
    }
    let (mut seat, notifier) = LibSeatSession::new()?;
    if !seat.is_active() {
        return Err("seat is not active".into());
    }
    let path = primary_gpu(seat.seat())?.ok_or("no DRM card on this seat")?;
    let fd = DrmDeviceFd::new(
        seat.open(&path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK)?
            .into(),
    );
    let (mut drm, events) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;
    // EGL retains the GBM device. All rendering and buffer swaps stay on this thread.
    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new(&display)?;
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    let cursor = renderer.compile_custom_pixel_shader(include_str!("cursor.frag"), &[])?;
    let resources = drm.resource_handles()?;
    let mut outputs = Vec::new();
    let mut heads = Vec::<Head>::new();
    let mut x = 0;
    for &conn in resources.connectors() {
        let info = drm.get_connector(conn, true)?;
        if info.state() != connector::State::Connected {
            continue;
        }
        let Some(mode) = info
            .modes()
            .iter()
            .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
            .or_else(|| info.modes().first())
            .copied()
        else {
            continue;
        };
        // Preserve the preferred resolution, using the fastest advertised refresh.
        let mode = info
            .modes()
            .iter()
            .filter(|m| m.size() == mode.size())
            .max_by_key(|m| m.vrefresh())
            .copied()
            .unwrap_or(mode);
        let crtc = info
            .encoders()
            .iter()
            .filter_map(|&e| drm.get_encoder(e).ok())
            .flat_map(|e| resources.filter_crtcs(e.possible_crtcs()))
            .find(|&c| !heads.iter().any(|h| h.buffers.crtc() == c));
        let Some(crtc) = crtc else { continue };
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
        );
        let buffers = GbmBufferedSurface::new(
            drm.create_surface(crtc, mode, &[conn])?,
            allocator,
            &[Fourcc::Xrgb8888, Fourcc::Argb8888],
            renderer
                .egl_context()
                .dmabuf_render_formats()
                .iter()
                .copied(),
        )?;
        let mode = Mode::from(mode);
        let (w, h) = info.size().unwrap_or_default();
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        eprintln!(
            "DRM {} {name} {}x{} @ {} mHz",
            path.display(),
            mode.size.w,
            mode.size.h,
            mode.refresh
        );
        let output = Output::new(
            name,
            PhysicalProperties {
                size: (w as i32, h as i32).into(),
                subpixel: Subpixel::Unknown,
                make: "DRM".into(),
                model: info.to_string(),
            },
        );
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            None,
            Some((x, 0).into()),
        );
        output.set_preferred(mode);
        output.create_global::<App>(dh);
        smithay::desktop::layer_map_for_output(&output).arrange();
        x += mode.size.w;
        outputs.push(output.clone());
        heads.push(Head {
            buffers,
            output,
            tracker: OutputDamageTracker::new(mode.size, 1., Transform::Normal),
            effects: effects::Effects::new(&mut renderer)?,
            cursor: PixelShaderElement::new(
                cursor.clone(),
                Rectangle::default(),
                None,
                1.,
                vec![],
                Kind::Cursor,
            ),
            pending: false,
            redraw: true,
        });
    }
    if outputs.is_empty() {
        return Err("no connected KMS output".into());
    }
    let mut input = Libinput::new_with_udev(LibinputSessionInterface::from(seat.clone()));
    input
        .udev_assign_seat(&seat.seat())
        .map_err(|_| "libinput could not assign seat")?;
    handle.insert_source(
        LibinputInputBackend::new(input.clone()),
        move |event, _, app| {
            if app.native.as_ref().is_some_and(|b| b.active) {
                app.device_input(event, start.elapsed().as_millis() as u32);
            }
        },
    )?;
    handle.insert_source(events, |event, _, app| {
        let Some(b) = app.native.as_mut() else { return };
        match event {
            DrmEvent::VBlank(c) => {
                if let Some(h) = b
                    .heads
                    .iter_mut()
                    .find(|h| h.buffers.crtc() == c && h.pending)
                {
                    h.pending = false;
                    if let Err(e) = h.buffers.frame_submitted() {
                        eprintln!("page flip: {e}");
                        h.buffers.reset_buffers();
                        h.redraw = true;
                    }
                    app.dirty |= h.redraw;
                }
            }
            DrmEvent::Error(e) => eprintln!("DRM: {e}"),
        }
    })?;
    handle.insert_source(notifier, move |event, _, app| {
        if matches!(event, SeatEvent::PauseSession) {
            app.input(
                WindowEvent::Focused(false),
                P::default(),
                start.elapsed().as_millis() as u32,
            );
        }
        let Some(b) = app.native.as_mut() else { return };
        match event {
            SeatEvent::PauseSession => {
                b.active = false;
                input.suspend();
                b.drm.pause();
            }
            SeatEvent::ActivateSession => {
                if b.drm.activate(true).is_err() || input.resume().is_err() {
                    eprintln!("failed to resume seat");
                    app.quit = true;
                    return;
                }
                b.active = true;
                for h in &mut b.heads {
                    // A page-flip event may have been lost while the VT was inactive.
                    if h.pending {
                        let _ = h.buffers.frame_submitted();
                    }
                    h.buffers.reset_buffers();
                    h.pending = false;
                    h.redraw = true;
                }
                app.dirty = true;
            }
        }
    })?;
    Ok((
        renderer,
        Backend {
            heads,
            drm,
            seat,
            active: true,
            pinch: 1.,
        },
        outputs,
    ))
}

impl Backend {
    pub fn draw(&mut self, app: &App, start: Instant, reset: bool) -> Result<()> {
        if !self.active {
            return Ok(());
        }
        let renderer = &mut *app.renderer.borrow_mut();
        for h in &mut self.heads {
            let size = h.output.current_mode().unwrap().size;
            if reset {
                h.tracker = OutputDamageTracker::new(size, 1., Transform::Normal);
            }
            if h.pending {
                h.redraw = true;
                continue;
            }
            h.redraw = false;
            let pos = (app.cursor - h.output.current_location().to_f64()).to_i32_round::<i32>();
            h.cursor.resize(Rectangle::new(pos, (24, 30).into()), None);
            let elements = host::scene(
                app,
                &h.output,
                size,
                renderer,
                &mut h.effects,
                start,
                vec![h.cursor.clone().into()],
            );
            let (mut buffer, age) = h.buffers.next_buffer()?;
            let mut frame = renderer.bind(&mut buffer)?;
            let [r, g, b] = app.config.background;
            let result = h.tracker.render_output(
                renderer,
                &mut frame,
                age as usize,
                &elements,
                [r, g, b, 1.],
            )?;
            drop(frame);
            if let Some(damage) = result.damage {
                h.buffers
                    .queue_buffer(Some(result.sync), Some(damage.to_vec()), ())?;
                h.pending = true;
            }
        }
        app.dh.clone().flush_clients()?;
        Ok(())
    }
}
impl App {
    fn device_input(&mut self, event: InputEvent<LibinputInputBackend>, time: u32) {
        let state = |down| {
            if down {
                ElementState::Pressed
            } else {
                ElementState::Released
            }
        };
        match event {
            InputEvent::DeviceAdded { mut device } if device.config_tap_finger_count() > 0 => {
                let _ = device.config_tap_set_enabled(true);
                let _ = device.config_tap_set_button_map(TapButtonMap::LeftRightMiddle);
            }
            InputEvent::Keyboard { event } => {
                let code = event.key_code().raw() - 8;
                let down = event.state() == KeyState::Pressed;
                let m = self.seat.get_keyboard().unwrap().modifier_state();
                if let Some(vt) = vt_number(code)
                    && m.ctrl
                    && m.alt
                {
                    if down && let Err(e) = self.native.as_mut().unwrap().seat.change_vt(vt) {
                        eprintln!("change VT: {e}");
                    }
                    return;
                }
                self.key(
                    code,
                    winit::keyboard::PhysicalKey::from_scancode(code),
                    state(down),
                    time,
                );
            }
            InputEvent::PointerMotion { event } => {
                self.pointer_position(self.cursor + event.delta(), time)
            }
            InputEvent::PointerMotionAbsolute { event } => self.pointer_position(
                event.position_transformed((self.size.w, self.size.h).into()),
                time,
            ),
            InputEvent::PointerButton { event } => self.button(
                event.button_code(),
                state(event.state() == ButtonState::Pressed),
                time,
            ),
            InputEvent::PointerAxis { event } => {
                let amount = |axis| {
                    event
                        .amount_v120(axis)
                        .map(|v| v / 8.)
                        .or_else(|| event.amount(axis))
                        .unwrap_or_default()
                };
                self.scroll(
                    amount(Axis::Horizontal),
                    amount(Axis::Vertical),
                    event.source(),
                    time,
                );
            }
            InputEvent::GesturePinchBegin { .. } => self.native.as_mut().unwrap().pinch = 1.,
            InputEvent::GesturePinchUpdate { event } if self.nav.fullscreen().is_none() => {
                let scale = event.scale().max(0.01);
                let old = std::mem::replace(&mut self.native.as_mut().unwrap().pinch, scale);
                self.transition = None;
                self.destination = None;
                self.cam.magnify(scale / old, self.cursor);
                self.dirty = true;
            }
            InputEvent::GestureSwipeUpdate { event } if self.nav.fullscreen().is_none() => {
                self.stop();
                self.cam.pos -=
                    P::from((event.delta_x(), event.delta_y())).downscale(self.cam.zoom);
                self.dirty = true;
            }
            _ => {}
        }
    }
    fn pointer_position(&mut self, mut pos: P, time: u32) {
        let last = self.outputs.last().unwrap();
        let right = last.current_location().x + last.current_mode().unwrap().size.w;
        pos.x = pos.x.clamp(0., (right - 1) as f64);
        let output = self
            .outputs
            .iter()
            .rev()
            .find(|o| o.current_location().x as f64 <= pos.x)
            .unwrap();
        pos.y = pos
            .y
            .clamp(0., (output.current_mode().unwrap().size.h - 1) as f64);
        self.cursor = pos;
        self.move_cursor(time);
        self.dirty = true;
    }
}

fn vt_number(code: u32) -> Option<i32> {
    match code {
        59..=68 => Some(code as i32 - 58),
        87 | 88 => Some(code as i32 - 76),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn function_keys_skip_the_keypad() {
        for (code, vt) in [
            (59, Some(1)),
            (68, Some(10)),
            (69, None),
            (86, None),
            (87, Some(11)),
            (88, Some(12)),
        ] {
            assert_eq!(super::vt_number(code), vt);
        }
    }
}
