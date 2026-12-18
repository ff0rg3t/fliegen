// EGL setup follows Smithay's Winit backend (LICENSE-Smithay).
use super::*;
use smithay::backend::{
    egl::{
        EGLContext, EGLDisplay, EGLSurface,
        context::{GlAttributes, PixelFormatRequirements},
        native,
    },
    renderer::Bind,
};
use winit::{
    dpi::PhysicalSize,
    event_loop::EventLoop as HostLoop,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window as HostWindow,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub struct Head {
    surface: EGLSurface,
    pub window: Arc<HostWindow>,
    pub output: Output,
    size: Size<i32, Physical>,
    tracker: OutputDamageTracker,
    effects: effects::Effects,
    damage: bool,
}
fn tracker(size: Size<i32, Physical>) -> OutputDamageTracker {
    OutputDamageTracker::new(size, 1., Transform::Flipped180)
}
pub fn open(events: &HostLoop<()>, dh: &DisplayHandle) -> Result<(GlesRenderer, Vec<Head>)> {
    let count = std::env::var("FLIEGEN_OUTPUTS")
        .unwrap_or_else(|_| "1".into())
        .parse::<usize>()?;
    if !(1..=16).contains(&count) {
        return Err("FLIEGEN_OUTPUTS must be 1..16".into());
    }
    let mut windows = Vec::new();
    for i in 1..=count {
        #[allow(deprecated)]
        let w = events.create_window(
            HostWindow::default_attributes()
                .with_title(format!("fliegen · {i}"))
                .with_inner_size(PhysicalSize::new(1280, 800)),
        )?;
        windows.push(Arc::new(w));
    }
    // The Arc pins the native display until all surfaces and the context have dropped.
    let display = unsafe { EGLDisplay::new(windows[0].clone())? };
    let context = EGLContext::new_with_config(
        &display,
        GlAttributes {
            version: (3, 0),
            profile: None,
            debug: cfg!(debug_assertions),
            vsync: false,
        },
        PixelFormatRequirements::_8_bit(),
    )?;
    let format = context.pixel_format().ok_or("missing EGL pixel format")?;
    let config = context.config_id();
    context.unbind()?;
    // Only the event loop thread uses the renderer.
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    let mut heads = Vec::new();
    for (i, window) in windows.into_iter().enumerate() {
        let s = window.inner_size();
        // Head drops the EGL surface before its native window. Both belong to display.
        let surface = unsafe {
            match window.window_handle()?.as_raw() {
                RawWindowHandle::Wayland(h) => {
                    let wl = wayland_egl::WlEglSurface::new_from_raw(
                        h.surface.as_ptr().cast(),
                        s.width as i32,
                        s.height as i32,
                    )?;
                    EGLSurface::new(&display, format, config, wl)?
                }
                RawWindowHandle::Xlib(h) => {
                    EGLSurface::new(&display, format, config, native::XlibWindow(h.window))?
                }
                _ => return Err("unsupported host surface".into()),
            }
        };
        let output = Output::new(
            format!("FLIEGEN-{}", i + 1),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "fliegen".into(),
                model: "nested".into(),
            },
        );
        output.create_global::<App>(dh);
        let effects = effects::Effects::new(&mut renderer)?;
        heads.push(Head {
            window,
            surface,
            output,
            size: Size::default(),
            tracker: tracker((1, 1).into()),
            effects,
            damage: display.supports_damage(),
        });
    }
    Ok((renderer, heads))
}
impl Head {
    pub fn update(&mut self, x: i32) -> bool {
        let s = self.window.inner_size();
        let size = (s.width as i32, s.height as i32).into();
        if s.width == 0
            || s.height == 0
            || self.size == size && self.output.current_location().x == x
        {
            return false;
        }
        self.size = size;
        self.surface.resize(size.w, size.h, 0, 0);
        self.tracker = tracker(size);
        let refresh = self
            .window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .unwrap_or(60000) as i32;
        let mode = Mode { size, refresh };
        self.output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            None,
            Some((x, 0).into()),
        );
        self.output.set_preferred(mode);
        smithay::desktop::layer_map_for_output(&self.output).arrange();
        true
    }
    pub fn size(&self) -> Size<i32, Physical> {
        self.size
    }
    pub fn draw(
        &mut self,
        renderer: &mut GlesRenderer,
        app: &App,
        start: Instant,
        reset: bool,
    ) -> Result<()> {
        let size = self.size;
        if size.w == 0 || size.h == 0 {
            return Ok(());
        }
        if reset {
            self.tracker = tracker(size);
        }
        let effects = &mut self.effects;
        let tracker = &mut self.tracker;
        let output = &self.output;
        // EGL_BUFFER_AGE is defined only for the current draw surface.
        // All heads share this context and are bound sequentially on this thread.
        unsafe {
            renderer
                .egl_context()
                .make_current_with_surface(&self.surface)?;
        }
        let age = if self.damage {
            self.surface.buffer_age().unwrap_or(0) as usize
        } else {
            0
        };
        let elements = scene(app, output, size, renderer, effects, start, Vec::new());
        let mut fb = renderer.bind(&mut self.surface)?;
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
        app.dh.clone().flush_clients()?;
        if let Some(damage) = result.damage {
            self.window.pre_present_notify();
            let mut damage: Vec<_> = damage
                .iter()
                .copied()
                .map(|mut d| {
                    d.loc.y = size.h - d.loc.y - d.size.h;
                    d
                })
                .collect();
            self.surface
                .swap_buffers(self.damage.then_some(damage.as_mut_slice()))?;
        }
        Ok(())
    }
}

pub fn scene(
    app: &App,
    output: &Output,
    size: Size<i32, Physical>,
    renderer: &mut GlesRenderer,
    effects: &mut effects::Effects,
    start: Instant,
    mut elements: Vec<effects::Scene>,
) -> Vec<effects::Scene> {
    let mut cam = app.cam;
    cam.pos += output.current_location().to_f64().downscale(cam.zoom);
    app.render_layers(output, true, renderer, start.elapsed(), &mut elements);
    if output == &app.output && app.overview.is_some() {
        effects.minimap(app, &mut elements);
    }
    for v in app.x_popups.iter().rev().chain(app.views.iter().rev()) {
        let popup = v
            .win
            .x11_surface()
            .is_some_and(|x| x.is_override_redirect());
        if !popup && app.nav.fullscreen().is_some_and(|id| id != v.id) {
            v.win.output_leave(output);
            continue;
        }
        let bounds = v.win.bbox_with_popups();
        let pos = v.visual_position(cam.zoom);
        let p = cam.screen(pos + bounds.loc.to_f64());
        let z = cam.zoom;
        if p.x >= size.w as f64
            || p.y >= size.h as f64
            || p.x + bounds.size.w as f64 * z <= 0.
            || p.y + bounds.size.h as f64 * z <= 0.
        {
            v.win.output_leave(output);
            continue;
        }
        v.win.output_enter(output, bounds);
        let loc = cam.screen(pos).to_physical_precise_round(1.);
        let opacity = if popup {
            1.
        } else {
            v.animation.opacity(app.config.inactive_opacity)
        };
        for e in v
            .win
            .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                loc,
                1.0.into(),
                app.config.opacity * opacity,
            )
        {
            let blur = if popup {
                0.
            } else {
                app.config.blur * (1. - v.animation.focus)
            };
            elements.push(
                effects::Styled {
                    inner: RescaleRenderElement::from_element(e, loc, z),
                    shader: effects.shader.clone(),
                    effect: (
                        if popup || app.nav.fullscreen().is_some() {
                            0.
                        } else {
                            app.config.radius * z as f32
                        },
                        blur,
                    ),
                }
                .into(),
            );
        }
        if !popup && app.config.shadows && app.nav.fullscreen().is_none() {
            effects.shade(v, cam, &mut elements);
        }
        v.win
            .send_frame(output, start.elapsed(), None, |_, _| Some(output.clone()));
    }
    app.render_layers(output, false, renderer, start.elapsed(), &mut elements);
    app.captures.deliver(
        output,
        renderer,
        &elements,
        app.config.background,
        start.elapsed(),
    );

    elements
}
