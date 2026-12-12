use super::*;
use smithay::{
    backend::{allocator::dmabuf::Dmabuf, egl::EGLDevice, renderer::ImportDma},
    delegate_dmabuf, delegate_viewporter,
    wayland::{
        dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        viewporter::ViewporterState,
    },
};
use std::os::unix::fs::MetadataExt;

pub fn setup(dh: &DisplayHandle, renderer: &GlesRenderer) -> DmabufState {
    ViewporterState::new::<App>(dh);
    let mut state = DmabufState::new();
    let formats = renderer.dmabuf_formats();
    if formats.iter().next().is_none() {
        return state;
    }
    let device = EGLDevice::device_for_display(renderer.egl_context().display())
        .ok()
        .and_then(|d| d.render_device_path().ok())
        .and_then(|p| p.metadata().ok());
    if let Some(node) = device
        && let Ok(feedback) = DmabufFeedbackBuilder::new(node.rdev(), formats.clone()).build()
    {
        state.create_global_with_default_feedback::<App>(dh, &feedback);
    } else {
        state.create_global::<App>(dh, formats);
    }
    state
}
impl DmabufHandler for App {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dma
    }
    fn dmabuf_imported(&mut self, _: &DmabufGlobal, buf: Dmabuf, notifier: ImportNotifier) {
        match self.renderer.get_mut().import_dmabuf(&buf, None) {
            Ok(_) => {
                let _ = notifier.successful::<Self>();
            }
            Err(e) => {
                eprintln!("DMA-BUF import: {e}");
                notifier.failed();
            }
        }
    }
}
delegate_dmabuf!(App);
delegate_viewporter!(App);
