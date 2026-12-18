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
        target: Option<WlOutput>,
        _: Layer,
        namespace: String,
    ) {
        self.pending_layers.push(s.wl_surface().clone());
        let output = target
            .as_ref()
            .and_then(Output::from_resource)
            .unwrap_or_else(|| self.output.clone());
        let _ = layer_map_for_output(&output).map_layer(&LayerSurface::new(s, namespace));
    }
    fn layer_destroyed(&mut self, s: wlr_layer::LayerSurface) {
        self.pending_layers.retain(|w| w != s.wl_surface());
        for output in self.outputs.clone() {
            let mut map = layer_map_for_output(&output);
            let layer = map.layers().find(|l| l.layer_surface() == &s).cloned();
            if let Some(l) = layer {
                map.unmap_layer(&l)
            }
            drop(map);
            self.arrange();
        }
    }
}
impl App {
    pub fn layer_commit(&mut self, s: &WlSurface) {
        for output in self.outputs.clone() {
            let mut map = layer_map_for_output(&output);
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
                    break;
                }
            }
        }
    }
    pub fn layer_hit(&self) -> Option<(WlSurface, P)> {
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            let offset = output.current_location().to_f64();
            for level in [Layer::Overlay, Layer::Top] {
                if self.nav.fullscreen().is_some() && level == Layer::Top {
                    continue;
                }
                // Transparent overlays (e.g. notification hosts) can cover
                // the entire output while accepting input only in a small area.
                for l in map.layers_on(level).rev() {
                    let Some(geometry) = map.layer_geometry(l) else {
                        continue;
                    };
                    let p = geometry.loc.to_f64() + offset;
                    if let Some((s, o)) = l.surface_under(self.cursor - p, WindowSurfaceType::ALL) {
                        return Some((s, p + o.to_f64()));
                    }
                }
            }
        }
        None
    }
    pub fn render_layers(
        &self,
        output: &Output,
        top: bool,
        r: &mut GlesRenderer,
        time: Duration,
        elements: &mut Vec<effects::Scene>,
    ) {
        let map = layer_map_for_output(output);
        for level in if top {
            [Layer::Overlay, Layer::Top]
        } else {
            [Layer::Bottom, Layer::Background]
        } {
            if self.nav.fullscreen().is_some() && level == Layer::Top {
                continue;
            }
            for l in map.layers_on(level).rev() {
                if let Some(g) = map.layer_geometry(l) {
                    let loc = g.loc.to_physical(1);
                    for e in l.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                        r,
                        loc,
                        1.0.into(),
                        1.,
                    ) {
                        elements.push(RescaleRenderElement::from_element(e, loc, 1.).into());
                    }
                    l.send_frame(output, time, None, |_, _| Some(output.clone()));
                }
            }
        }
    }
}

impl App {
    // Layer-shell launchers own the keyboard until dismissed or unmapped.
    pub fn exclusive_layer(&self) -> Option<Focus> {
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            for level in [Layer::Overlay, Layer::Top] {
                if self.nav.fullscreen().is_some() && level == Layer::Top {
                    continue;
                }
                for layer in map.layers_on(level).rev() {
                    if layer.alive()
                        && layer.bbox().size.w > 0
                        && layer.cached_state().keyboard_interactivity
                            == wlr_layer::KeyboardInteractivity::Exclusive
                    {
                        return Some(Focus::Native(layer.wl_surface().clone()));
                    }
                }
            }
        }
        None
    }
    pub fn sync_layer_focus(&mut self) {
        let kb = self.seat.get_keyboard().unwrap();
        let wanted = self.exclusive_layer();
        if wanted.is_none() && !self.layer_focused {
            return;
        }
        self.layer_focused = wanted.is_some();
        let focus = wanted.or_else(|| self.views.iter().rev().find_map(View::keyboard_target));
        if kb.current_focus() != focus {
            kb.set_focus(self, focus, SERIAL.next_serial());
        }
    }
}
