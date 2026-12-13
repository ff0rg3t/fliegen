use super::*;
use std::collections::BTreeMap;

fn slots(cols: &[Option<u64>], width: i32, height: i32, gap: i32) -> Vec<Option<(P, (i32, i32))>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (i, c) in cols.iter().enumerate() {
        if let Some(c) = c {
            groups.entry(c).or_default().push(i)
        }
    }
    let mut out = vec![None; cols.len()];
    for (col, members) in groups.values().enumerate() {
        let n = members.len() as i32;
        let h = ((height - gap * (n + 1)) / n).max(1);
        for (row, i) in members.iter().enumerate() {
            out[*i] = Some((
                (
                    (gap + col as i32 * (width + gap)) as f64,
                    (gap + row as i32 * (h + gap)) as f64,
                )
                    .into(),
                (width, h),
            ));
        }
    }
    out
}

// Exact critically damped spring solution, stable even when a frame is missed.
fn spring(pos: &mut P, speed: &mut P, target: P, dt: f64) -> bool {
    let d = *pos - target;
    if d.x.hypot(d.y) < 0.02 && speed.x.hypot(speed.y) < 0.5 {
        let changed = *pos != target;
        *pos = target;
        *speed = P::default();
        return changed;
    }
    let k = 20.;
    let e = (-k * dt).exp();
    let b = *speed + d.upscale(k);
    *pos = target + (d + b.upscale(dt)).upscale(e);
    *speed = (*speed - b.upscale(k * dt)).upscale(e);
    true
}
impl App {
    pub fn arrange(&mut self) {
        let mut order: Vec<_> = self.views.iter_mut().collect();
        order.sort_by_key(|v| v.id);
        let cols: Vec<_> = order.iter().map(|v| v.column).collect();
        let area = smithay::desktop::layer_map_for_output(&self.output).non_exclusive_zone();
        let boxes = slots(
            &cols,
            ((self.size.w as f64 * self.config.column_width) as i32)
                .max(self.config.min_width.min(self.size.w - 2 * self.config.gap))
                .max(120),
            area.size.h,
            self.config.gap,
        );
        for (v, slot) in order.into_iter().zip(boxes) {
            if let Some((pos, size)) = slot {
                v.goal = pos + area.loc.to_f64();
                if let Some(x) = v.win.x11_surface() {
                    let _ = x.configure(smithay::utils::Rectangle::new(
                        v.goal.to_i32_round(),
                        size.into(),
                    ));
                }
                if v.requested != Some(size) {
                    if let Some(t) = v.win.toplevel() {
                        t.with_pending_state(|s| s.size = Some(size.into()));
                        t.send_pending_configure();
                    }
                    v.requested = Some(size);
                }
            }
        }
        self.dirty = true;
    }
    pub fn animate(&mut self, dt: f64) -> bool {
        let mut active = false;
        for v in &mut self.views {
            if v.column.is_some() {
                active |= spring(&mut v.pos, &mut v.speed, v.goal, dt);
            }
        }
        if let Some(goal) = self.destination {
            if !spring(&mut self.cam.pos, &mut self.pan_speed, goal, dt) {
                self.destination = None;
            }
            active = true;
        }
        active
    }
    pub fn stop(&mut self) {
        self.destination = None;
        self.pan_speed = P::default();
        self.cam.velocity = P::default();
        self.cam.target = self.cam.zoom;
    }
    pub fn center(&mut self) {
        self.stop();
        if let Some(v) = self.views.last() {
            let (w, h) = v.requested.unwrap_or_else(|| v.win.geometry().size.into());
            let area = smithay::desktop::layer_map_for_output(&self.output).non_exclusive_zone();
            let mid = if v.column.is_some() { v.goal } else { v.pos };
            self.destination = Some(
                mid + P::from((w as f64, h as f64)).upscale(0.5)
                    - (area.loc.to_f64()
                        + P::from((area.size.w as f64, area.size.h as f64)).upscale(0.5))
                    .downscale(self.cam.zoom),
            );
        }
    }
    pub fn extents(&self) -> Option<(P, P)> {
        let mut lo = P::from((f64::INFINITY, f64::INFINITY));
        let mut hi = P::from((f64::NEG_INFINITY, f64::NEG_INFINITY));
        for v in &self.views {
            let b = v.win.bbox_with_popups();
            let p = v.pos + b.loc.to_f64();
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x + b.size.w as f64);
            hi.y = hi.y.max(p.y + b.size.h as f64);
        }
        (!self.views.is_empty()).then_some((lo, hi))
    }
    pub fn action(&mut self, cmd: &str) -> bool {
        match cmd {
            "launcher" => {
                if let Err(err) = self.launch() {
                    eprintln!("launcher: {err}");
                }
            }
            "terminal" => {
                if let Err(err) = self.session.spawn("kitty".into(), []) {
                    eprintln!("kitty: {err}");
                }
            }

            "home" => {
                self.stop();
                self.cam = Camera::default();
                self.overview = None;
            }
            "overview" => {
                self.stop();
                if let Some(old) = self.overview.take() {
                    self.cam = old
                } else if let Some((lo, hi)) = self.extents() {
                    self.overview = Some(self.cam);
                    let size = P::from((self.size.w as f64, self.size.h as f64));
                    let z = (size.x / (hi.x - lo.x + 80.))
                        .min(size.y / (hi.y - lo.y + 80.))
                        .clamp(0.001, 1.);
                    self.cam.zoom = z;
                    self.cam.target = z;
                    self.cam.pos = (lo + hi - size.downscale(z)).upscale(0.5);
                }
            }
            "next" | "prev" => {
                let mut ids: Vec<_> = self
                    .views
                    .iter()
                    .map(|v| (v.column.unwrap_or(u64::MAX), v.id))
                    .collect();
                if let Some(last) = ids.last().copied() {
                    ids.sort();
                    let i = ids.iter().position(|v| *v == last).unwrap();
                    let n = ids.len();
                    let next = ids[(i + if cmd == "next" { 1 } else { n - 1 }) % n].1;
                    self.focus(self.views.iter().position(|v| v.id == next).unwrap());
                    self.center();
                }
            }
            "float" | "tile" | "group" | "ungroup" => {
                // A column may still hold peers after its original owner leaves.
                if cmd == "ungroup"
                    && let Some(view) = self.views.last()
                    && view.column == Some(view.id)
                {
                    let id = view.id;
                    if let Some(peer) = self
                        .views
                        .iter()
                        .find(|other| other.id != id && other.column == Some(id))
                        .map(|v| v.id)
                    {
                        for other in &mut self.views {
                            if other.id != id && other.column == Some(id) {
                                other.column = Some(peer);
                            }
                        }
                    }
                }
                let previous = self.views.last().and_then(|v| {
                    self.views
                        .iter()
                        .filter_map(|other| other.column)
                        .filter(|c| *c < v.column.unwrap_or(u64::MAX))
                        .max()
                });
                if let Some(v) = self.views.last_mut() {
                    v.column = match cmd {
                        "float" => None,
                        "group" => previous.or(v.column),
                        _ => Some(v.id),
                    };
                    if v.column.is_none() {
                        // An unspecified XDG size lets Kitty restore its startup size.
                        // Pin the committed logical content size, independent of camera zoom.
                        let size = v.win.geometry().size;
                        v.speed = P::default();
                        if size.w > 0 && size.h > 0 {
                            v.requested = Some(size.into());
                            if let Some(t) = v.win.toplevel() {
                                t.with_pending_state(|s| s.size = Some(size));
                                t.send_pending_configure();
                            }
                        }
                    }
                    self.arrange();
                    if cmd != "float" {
                        self.center();
                    }
                }
            }
            "close" => {
                if let Some(t) = self.views.last().and_then(|v| v.win.toplevel()) {
                    t.send_close();
                } else if let Some(x) = self.views.last().and_then(|v| v.win.x11_surface()) {
                    let _ = x.close();
                }
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_share_one_column() {
        let r = slots(&[Some(4), None, Some(4), Some(8)], 500, 800, 10);
        assert_eq!(r[0], Some(((10., 10.).into(), (500, 385))));
        assert_eq!(r[1], None);
        assert_eq!(r[2].unwrap().0.y, 405.);
        assert_eq!(r[3].unwrap().0.x, 520.);
    }
    #[test]
    fn spring_settles() {
        let mut p = P::default();
        let mut v = p;
        let end = (500., -105.).into();
        for _ in 0..120 {
            spring(&mut p, &mut v, end, 1. / 60.);
        }
        assert_eq!(p, end);
    }
}
