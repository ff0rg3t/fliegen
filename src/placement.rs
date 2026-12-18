use super::*;
use smithay::utils::{Logical, Rectangle};

fn center(camera: Camera, origin: P, area: Rectangle<i32, Logical>) -> P {
    camera.world(
        origin + area.loc.to_f64() + P::from((area.size.w as f64, area.size.h as f64)).upscale(0.5),
    )
}

impl App {
    pub fn spawn_center(&mut self) -> P {
        if self.nav.fullscreen().is_some() {
            self.toggle_fullscreen();
        }
        self.stop();
        let output = self
            .outputs
            .iter()
            .rev()
            .find(|o| o.current_location().x as f64 <= self.cursor.x)
            .unwrap_or(&self.output);
        let area = smithay::desktop::layer_map_for_output(output).non_exclusive_zone();
        center(self.cam, output.current_location().to_f64(), area)
    }

    pub fn place_new(&mut self, view: View, center: P) {
        let index = self.views.len();
        if let Some(column) = view.column {
            self.nav.centers.insert(column, center);
        }
        self.views.push(view);
        self.arrange();
        let view = &mut self.views[index];
        if view.column.is_some() {
            view.pos = view.goal;
        }
        if view.win.x11_surface().is_some() && view.column.is_none() {
            view.place_buffer();
        }
        self.focus(index);
    }
}

impl View {
    // XDG clients choose a size on the first buffered commit. Only apply the
    // initial placement once, so later repaints and resizes never undo a drag.
    pub fn place_buffer(&mut self) {
        if self.spawn_center.is_none() && self.column.is_none() {
            return;
        }
        let g = self.win.geometry();
        if g.size.w <= 0 || g.size.h <= 0 {
            return;
        }
        // A fixed-size dialog can be smaller than its slot. Recompute the
        // inset from each actual commit, never from a pending configure.
        if let Some(size) = self.requested.filter(|_| self.column.is_some()) {
            self.tile_offset = P::from(((size.0 - g.size.w) as f64, (size.1 - g.size.h) as f64))
                .upscale(0.5)
                - g.loc.to_f64();
        }
        let Some(center) = self.spawn_center.take() else {
            return;
        };
        self.animation.enter((0., 18.).into());
        if self.column.is_some() {
            self.pos = self.goal + self.tile_offset;
        } else {
            self.pos =
                center - g.loc.to_f64() - P::from((g.size.w as f64, g.size.h as f64)).upscale(0.5);
            self.goal = self.pos;
        }
    }
}

// Keep the new column fixed. Pack only intersecting columns to its left,
// preserving separate parts of the canvas and the spacing within each stack.
pub fn anchor_columns(
    cols: &[(u64, Option<u64>)],
    boxes: &mut [Option<(P, (i32, i32))>],
    nav: &mut navigation::Navigation,
    area: Rectangle<i32, Logical>,
    gap: i32,
) {
    let mut placed: Vec<(P, f64)> = Vec::new();
    let height = area.size.h as f64;
    let gap = gap as f64;
    let mut offsets = std::collections::HashMap::new();
    for ((_, column), slot) in cols.iter().zip(boxes.iter()) {
        if let (Some(c), Some((pos, (w, _)))) = (column, slot) {
            offsets.insert(*c, (pos.x, *w as f64));
        }
    }
    for c in nav.columns.iter().rev() {
        let Some(&(x, width)) = offsets.get(c) else {
            continue;
        };
        let mut mid = nav
            .centers
            .get(c)
            .copied()
            .unwrap_or_else(|| area.loc.to_f64() + P::from((x + width / 2., height / 2.)));
        // Sorted right to left so a displacement can only hit later entries.
        for &(other, w) in &placed {
            let distance = (width + w) / 2. + gap;
            if (other.y - mid.y).abs() < height - gap && (other.x - mid.x).abs() < distance {
                mid.x = other.x - distance;
            }
        }
        let i = placed.partition_point(|(p, _)| p.x > mid.x);
        placed.insert(i, (mid, width));
        nav.centers.insert(*c, mid);
        offsets.insert(*c, (mid.x - width / 2. - x, mid.y - height / 2.));
    }
    for ((_, column), slot) in cols.iter().zip(boxes) {
        if let (Some(c), Some((pos, _))) = (column, slot) {
            *pos += P::from(offsets[c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn center_uses_camera_zoom_output_offset_and_reserved_edges() {
        let camera = Camera {
            pos: (-3000., 1200.).into(),
            zoom: 2.,
            ..Camera::default()
        };
        let area = Rectangle::new((10, 40).into(), (1500, 960).into());
        let p = center(camera, (1920., 0.).into(), area);
        assert_eq!(camera.screen(p), (2680., 520.).into());
    }
}
