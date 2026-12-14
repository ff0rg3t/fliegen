//! On-demand wlr-screencopy v1 for grim. No readback on ordinary frames.
use super::*;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{Bind, ExportMem, Offscreen, gles::GlesTexture},
    },
    reexports::wayland_server::{
        DataInit, Dispatch, GlobalDispatch, New,
        protocol::{wl_buffer::WlBuffer, wl_shm::Format},
    },
    utils::Rectangle,
    wayland::shm::with_buffer_contents_mut,
};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};
use wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1 as Frame},
    zwlr_screencopy_manager_v1::{self as manager, ZwlrScreencopyManagerV1 as Manager},
};
type Area = Rectangle<i32, Physical>;

struct Request {
    output: Option<Output>,
    region: Option<Area>,
    cursor: bool,
    used: AtomicBool,
}
struct Pending {
    frame: Frame,
    buffer: WlBuffer,
    output: Output,
    region: Area,
    cursor: bool,
}
#[derive(Default)]
pub struct Captures(RefCell<Vec<Pending>>);

fn clip(size: Size<i32, Physical>, rect: Option<Area>) -> Option<Area> {
    let Some(rect) = rect else {
        return Some(Rectangle::from_size(size));
    };
    let x = rect.loc.x.max(0);
    let y = rect.loc.y.max(0);
    let w = rect
        .loc
        .x
        .saturating_add(rect.size.w)
        .min(size.w)
        .saturating_sub(x);
    let h = rect
        .loc
        .y
        .saturating_add(rect.size.h)
        .min(size.h)
        .saturating_sub(y);
    (w > 0 && h > 0).then(|| Rectangle::new((x, y).into(), (w, h).into()))
}
impl GlobalDispatch<Manager, ()> for App {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        new: New<Manager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(new, ());
    }
}
impl Dispatch<Manager, ()> for App {
    fn request(
        _: &mut Self,
        client: &Client,
        _: &Manager,
        req: manager::Request,
        _: &(),
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let (new, output, region, cursor) = match req {
            manager::Request::CaptureOutput {
                frame,
                output,
                overlay_cursor,
            } => (frame, output, None, overlay_cursor),
            manager::Request::CaptureOutputRegion {
                frame,
                output,
                x,
                y,
                width,
                height,
                overlay_cursor,
            } => (
                frame,
                output,
                Some(Rectangle::new((x, y).into(), (width, height).into())),
                overlay_cursor,
            ),
            _ => return,
        };
        // Limit this global's frame data to the installed screenshot tool.
        let allowed = client
            .get_credentials(dh)
            .ok()
            .and_then(|c| std::fs::read_link(format!("/proc/{}/exe", c.pid)).ok())
            .is_some_and(|p| p == std::path::Path::new("/usr/bin/grim"));
        let output = Output::from_resource(&output).filter(|_| allowed);
        let region = output
            .as_ref()
            .and_then(Output::current_mode)
            .and_then(|mode| clip(mode.size, region));
        let f = init.init(
            new,
            Request {
                output,
                region,
                cursor: cursor != 0,
                used: AtomicBool::new(false),
            },
        );
        if let Some(area) = region {
            let w = area.size.w as u32;
            f.buffer(Format::Xrgb8888, w, area.size.h as u32, w * 4);
        } else {
            f.failed();
        }
    }
}
impl Dispatch<Frame, Request> for App {
    fn request(
        app: &mut Self,
        _: &Client,
        f: &Frame,
        req: frame::Request,
        data: &Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let frame::Request::Copy { buffer } = req else {
            return;
        };
        if data.used.swap(true, Ordering::Relaxed) {
            f.post_error(frame::Error::AlreadyUsed, "frame already used");
            return;
        }
        let (Some(output), Some(region)) = (&data.output, data.region) else {
            f.failed();
            return;
        };
        let mut jobs = app.captures.0.borrow_mut();
        if jobs.len() >= 32 {
            f.failed();
            return;
        }
        jobs.push(Pending {
            frame: f.clone(),
            buffer,
            output: output.clone(),
            region,
            cursor: data.cursor,
        });
        app.dirty = true;
    }
}
impl Captures {
    pub fn install(dh: &DisplayHandle) -> Self {
        dh.create_global::<App, Manager, _>(1, ());
        Self::default()
    }
    pub fn deliver(
        &self,
        output: &Output,
        renderer: &mut GlesRenderer,
        elements: &[effects::Scene],
        background: [f32; 3],
        elapsed: Duration,
    ) {
        self.0.borrow_mut().retain(|job| {
            if !job.frame.is_alive() || !job.buffer.is_alive() {
                return false;
            }
            if &job.output != output {
                return true;
            }
            if let Err(e) = job.copy(renderer, elements, background) {
                eprintln!("screencopy: {e}");
                job.frame.failed();
            } else {
                job.frame.flags(frame::Flags::empty());
                job.frame.ready(
                    (elapsed.as_secs() >> 32) as u32,
                    elapsed.as_secs() as u32,
                    elapsed.subsec_nanos(),
                );
            }
            job.buffer.release();
            false
        });
    }
}
impl Pending {
    fn copy(
        &self,
        renderer: &mut GlesRenderer,
        elements: &[effects::Scene],
        background: [f32; 3],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let size = self.output.current_mode().ok_or("missing output")?.size;
        if clip(size, Some(self.region)) != Some(self.region) {
            return Err("output resized".into());
        }
        // A separate target also handles idle outputs with undefined back-buffer contents.
        let mut texture: GlesTexture =
            renderer.create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())?;
        let mut fb = renderer.bind(&mut texture)?;
        let mut tracker = OutputDamageTracker::new(size, 1., Transform::Normal);
        let [r, g, b] = background;
        use smithay::backend::renderer::element::{Element, Kind};
        let elements = if !self.cursor && elements.first().is_some_and(|e| e.kind() == Kind::Cursor)
        {
            &elements[1..]
        } else {
            elements
        };
        tracker.render_output(renderer, &mut fb, 0, elements, [r, g, b, 1.])?;
        let Rectangle { loc, size } = self.region;
        let area = Rectangle::new((loc.x, loc.y).into(), (size.w, size.h).into());
        let mapping = renderer.copy_framebuffer(&fb, area, Fourcc::Abgr8888)?;
        let pixels = renderer.map_texture(&mapping)?;
        let stride = size.w as usize * 4;
        let bytes = stride * size.h as usize;
        if pixels.len() != bytes {
            return Err("unexpected pixel layout".into());
        }
        let mut rgb = pixels.to_vec();
        for pixel in rgb.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let valid = with_buffer_contents_mut(&self.buffer, |ptr, len, meta| {
            let offset = meta.offset as usize;
            if meta.format != Format::Xrgb8888
                || meta.width != size.w
                || meta.height != size.h
                || meta.stride as usize != stride
                || offset > len
                || bytes > len - offset
            {
                return false;
            }
            // The compositor owns rgb and the checked SHM span stays mapped for this callback.
            unsafe {
                std::ptr::copy_nonoverlapping(rgb.as_ptr(), ptr.add(offset), bytes);
            }
            true
        })?;
        if !valid {
            return Err("invalid SHM buffer".into());
        }
        Ok(())
    }
}
impl App {
    pub fn screenshot(&mut self, mode: &str) -> Result<(), String> {
        if !std::path::Path::new("/usr/bin/grim").is_file() {
            return Err("Install grim to capture screenshots".into());
        }
        let option = match mode {
            "screen" | "region" | "interactive" => mode.to_string(),
            "window" => {
                let view = self.views.last().ok_or("no focused window")?;
                let g = view.win.geometry();
                let p = self.cam.screen(view.pos + g.loc.to_f64());
                let size = g.size.to_f64().upscale(self.cam.zoom).to_i32_round::<i32>();
                format!(
                    "{},{} {}x{}",
                    p.x.round() as i32,
                    p.y.round() as i32,
                    size.w,
                    size.h
                )
            }
            _ => return Err("expected screenshot [screen|region|window]".into()),
        };
        self.session
            .spawn(
                "/bin/sh".into(),
                [
                    "-c".into(),
                    include_str!("screenshot.sh").into(),
                    "fliegen-screenshot".into(),
                    option.into(),
                    include_str!("screenshot_ui.py").into(),
                    self.cursor.x.round().to_string().into(),
                    self.cursor.y.round().to_string().into(),
                ],
            )
            .map_err(|e| e.to_string())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_partial_requests_and_rejects_empty_or_overflowing_regions() {
        let size = (800, 600).into();
        let region = |x, y, w, h| Some(Rectangle::new((x, y).into(), (w, h).into()));
        assert_eq!(clip(size, region(-5, 12, 25, 650)), region(0, 12, 20, 588));
        assert_eq!(clip(size, region(2, 2, 0, 20)), None);
        assert_eq!(clip(size, region(i32::MAX, 0, 42, 42)), None);
    }
}
