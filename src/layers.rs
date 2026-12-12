use super::*;
use smithay::{
    delegate_layer_shell,
    desktop::{LayerSurface, layer_map_for_output},
    reexports::wayland_server::protocol::wl_output::WlOutput,
    wayland::shell::wlr_layer::{self, Layer, WlrLayerShellHandler, WlrLayerShellState},
};
delegate_layer_shell!(App);
impl WlrLayerShellHandler for App {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layers
    }
    fn new_layer_surface(
        &mut self,
        s: wlr_layer::LayerSurface,
        _: Option<WlOutput>,
        _: Layer,
        namespace: String,
    ) {
        self.pending_layers.push(s.wl_surface().clone());
        let _ = layer_map_for_output(&self.output).map_layer(&LayerSurface::new(s, namespace));
    }
    fn layer_destroyed(&mut self, s: wlr_layer::LayerSurface) {
        self.pending_layers.retain(|w| w != s.wl_surface());
        let mut map = layer_map_for_output(&self.output);
        let layer = map.layers().find(|l| l.layer_surface() == &s).cloned();
        if let Some(l) = layer {
            map.unmap_layer(&l)
        }
        drop(map);
        self.arrange();
    }
}
impl App {
    pub fn layer_commit(&mut self, s: &WlSurface) {
        let mut map = layer_map_for_output(&self.output);
        if let Some(l) = map
            .layer_for_surface(s, WindowSurfaceType::TOPLEVEL)
            .cloned()
        {
            let before = map.non_exclusive_zone();
            map.arrange();
            if let Some(i) = self.pending_layers.iter().position(|w| w == s) {
                self.pending_layers.remove(i);
                l.layer_surface().send_configure();
            }
            if before != map.non_exclusive_zone() {
                drop(map);
                self.arrange();
            }
        }
    }
    pub fn layer_hit(&self) -> Option<(WlSurface, P)> {
        let map = layer_map_for_output(&self.output);
        for level in [Layer::Overlay, Layer::Top] {
            if let Some(l) = map.layer_under(level, self.cursor) {
                let p = map.layer_geometry(l)?.loc.to_f64();
                if let Some((s, o)) = l.surface_under(self.cursor - p, WindowSurfaceType::ALL) {
                    return Some((s, p + o.to_f64()));
                }
            }
        }
        None
    }
    pub fn render_layers(
        &self,
        top: bool,
        r: &mut GlesRenderer,
        time: Duration,
        elements: &mut Vec<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    ) {
        let map = layer_map_for_output(&self.output);
        for level in if top {
            [Layer::Overlay, Layer::Top]
        } else {
            [Layer::Bottom, Layer::Background]
        } {
            for l in map.layers_on(level).rev() {
                if let Some(g) = map.layer_geometry(l) {
                    let loc = g.loc.to_physical(1);
                    for e in l.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                        r,
                        loc,
                        1.0.into(),
                        1.,
                    ) {
                        elements.push(RescaleRenderElement::from_element(e, loc, 1.));
                    }
                    l.send_frame(&self.output, time, None, |_, _| Some(self.output.clone()));
                }
            }
        }
    }
}
