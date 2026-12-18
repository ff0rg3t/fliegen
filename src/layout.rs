use super::*;
use std::collections::BTreeMap;

fn slots(
    cols: &[(u64, Option<u64>)],
    nav: &navigation::Navigation,
    config: &control::Config,
    width: i32,
    height: i32,
) -> Vec<Option<(P, (i32, i32))>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (i, &(_, c)) in cols.iter().enumerate() {
        if let Some(c) = c {
            groups.entry(c).or_default().push(i)
        }
    }
    let mut out = vec![None; cols.len()];
    let gap = config.gap;
    let mut x = gap;
    let available = (width - 2 * gap).max(1);
    for c in &nav.columns {
        let Some(members) = groups.get(c) else {
            continue;
        };
        let proportional = |fraction: f64| (((width - gap) as f64 * fraction).floor() as i32) - gap;
        let w = if let Some(scale) = nav.widths.get(c) {
            proportional(*scale)
        } else {
            proportional(config.column_width).max(config.min_width)
        }
        .clamp(120, available.max(120));
        let weight = |i: usize| nav.heights.get(&cols[i].0).copied().unwrap_or(1.);
        let mut remaining: f64 = members.iter().map(|&i| weight(i)).sum();
        let mut space = (height - gap * (members.len() as i32 + 1)).max(1);
        let mut y = gap;
        for &i in members {
            let h = ((space as f64 * weight(i) / remaining).round() as i32).max(1);
            out[i] = Some(((x as f64, y as f64).into(), (w, h)));
            remaining -= weight(i);
            space -= h;
            y += h + gap;
        }
        x += w + gap;
    }
    out
}

// Advance using the analytic solution even when a frame is missed.
fn spring(pos: &mut P, speed: &mut P, target: P, dt: f64) -> bool {
    let d = *pos - target;
    if d.x.hypot(d.y) < 0.02 && speed.x.hypot(speed.y) < 0.5 {
        let changed = *pos != target;
        *pos = target;
        *speed = P::default();
        return changed;
    }
    let (decay, sin, cos) = camera::spring_terms(dt);
    *pos = target + d.upscale(cos + decay * sin) + speed.upscale(sin);
    *speed = speed.upscale(cos - decay * sin) - d.upscale(300. * sin);
    true
}
impl App {
    pub fn arrange(&mut self) {
        self.panels.changed = true;
        self.nav.sync(&self.views);
        let mut order: Vec<_> = self.views.iter_mut().collect();
        order.sort_by_key(|v| self.nav.rows.iter().position(|&n| n == v.id));
        let cols: Vec<_> = order.iter().map(|v| (v.id, v.column)).collect();
        let area = smithay::desktop::layer_map_for_output(&self.output).non_exclusive_zone();
        let mut boxes = slots(&cols, &self.nav, &self.config, area.size.w, area.size.h);
        placement::anchor_columns(&cols, &mut boxes, &mut self.nav, area, self.config.gap);
        for (v, slot) in order.into_iter().zip(boxes) {
            let fullscreen = self.nav.fullscreen() == Some(v.id);
            let slot = if fullscreen {
                Some((P::default(), self.size.into()))
            } else {
                slot
            };
            if let Some((pos, size)) = slot {
                v.goal = if fullscreen { P::default() } else { pos };
                if v.requested != Some(size) {
                    v.tile_offset = P::default();
                }
                if let Some(x) = v.win.x11_surface() {
                    let _ = x.configure(smithay::utils::Rectangle::new(
                        (v.goal - self.cam.pos).to_i32_round(),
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
        let focused = self.views.last().map(|v| v.id);
        for v in &mut self.views {
            active |= v.animation.step(dt, focused == Some(v.id));
            if v.column.is_some() && self.nav.fullscreen() != Some(v.id) {
                active |= spring(&mut v.pos, &mut v.speed, v.goal + v.tile_offset, dt);
            }
        }
        if let Some(t) = self.transition.as_mut() {
            if !t.step(&mut self.cam, dt) {
                self.transition = None;
            }
            active = true;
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
        self.transition = None;
        self.destination = None;
        self.pan_speed = P::default();
        self.cam.velocity = P::default();
        self.cam.target = self.cam.zoom;
    }
    pub fn center(&mut self) {
        self.reveal(true);
    }
    // Keep an already visible column still. Stack focus must not pan the column vertically.
    pub fn reveal(&mut self, force: bool) {
        if self.nav.fullscreen().is_some() {
            return;
        }
        self.stop();
        let Some(v) = self.views.last() else { return };
        let (w, h) = v.requested.unwrap_or_else(|| v.win.geometry().size.into());
        let area = smithay::desktop::layer_map_for_output(&self.output).non_exclusive_zone();
        let zoom = self.cam.zoom;
        let tiled = v.column.is_some();
        let pos = if tiled { v.goal } else { v.pos };
        let mut target = pos + P::from((w as f64, h as f64)).upscale(0.5)
            - (area.loc.to_f64() + P::from((area.size.w as f64, area.size.h as f64)).upscale(0.5))
                .downscale(zoom);
        if tiled {
            if zoom <= 1.
                && let Some(mid) = v.column.and_then(|c| self.nav.centers.get(&c))
            {
                target.y = mid.y - (area.loc.y as f64 + area.size.h as f64 / 2.) / zoom;
            }
            if !force
                && self
                    .views
                    .iter()
                    .any(|o| o.column.is_some() && o.column != v.column)
            {
                let left = pos.x - (area.loc.x + self.config.gap) as f64 / zoom;
                let right =
                    pos.x + w as f64 - (area.loc.x + area.size.w - self.config.gap) as f64 / zoom;
                if right <= left {
                    target.x = self.cam.pos.x.clamp(right, left);
                }
            }
        }
        self.destination = Some(target);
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
        if let Some(mode) = cmd.strip_prefix("capture-") {
            if let Err(e) = self.screenshot(mode) {
                eprintln!("screenshot: {e}");
                return false;
            }
            return true;
        }
        if self.nav.fullscreen().is_some()
            && !matches!(
                cmd,
                "fullscreen"
                    | "launcher"
                    | "terminal"
                    | "close"
                    | "quit"
                    | "settings"
                    | "control-center"
                    | "files"
                    | "browser"
            )
        {
            self.toggle_fullscreen();
        }
        if self.overview.is_some() && cmd != "overview" && cmd != "launcher" {
            self.stop();
            self.cam = self.overview.take().unwrap();
        }
        match cmd {
            "quit" => self.quit = true,
            "fullscreen" => self.toggle_fullscreen(),
            "center" => self.center(),
            "files" | "browser" => {
                let exe = if cmd == "files" {
                    "nautilus"
                } else {
                    "zen-browser"
                };
                if let Err(e) = self.session.spawn(exe.into(), []) {
                    eprintln!("{exe}: {e}")
                }
            }
            "settings" | "control-center" => {
                if let Err(e) = self.session.panel(cmd) {
                    eprintln!("{cmd}: {e}")
                }
            }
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
                    self.transition = Some(camera::Transition::new(self.cam, old));
                } else if let Some((lo, hi)) = self.extents() {
                    self.overview = Some(self.cam);
                    let size = P::from((self.size.w as f64, self.size.h as f64));
                    let z = (size.x / (hi.x - lo.x + 80.))
                        .min(size.y / (hi.y - lo.y + 80.))
                        .clamp(0.001, 0.75);
                    let goal = Camera {
                        zoom: z,
                        target: z,
                        pos: (lo + hi - size.downscale(z)).upscale(0.5),
                        ..Camera::default()
                    };
                    self.transition = Some(camera::Transition::new(self.cam, goal));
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
                    self.reveal(false);
                }
            }
            "float" | "tile" | "group" | "ungroup" => {
                // A column may still hold peers after its original owner leaves.
                if matches!(cmd, "ungroup" | "tile")
                    && let Some(view) = self.views.last()
                {
                    let id = view.id;
                    let g = view.win.geometry();
                    let mid = view
                        .column
                        .and_then(|c| self.nav.centers.get(&c).copied())
                        .unwrap_or_else(|| {
                            view.pos
                                + g.loc.to_f64()
                                + P::from((g.size.w as f64, g.size.h as f64)).upscale(0.5)
                        });
                    self.nav.centers.insert(id, mid);
                    if let Some(peer) = self
                        .views
                        .iter()
                        .find(|other| other.id != id && other.column == Some(id))
                        .map(|v| v.id)
                    {
                        self.nav.centers.insert(peer, mid);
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
                        self.reveal(false);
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
            cmd if self.navigate(cmd) => {}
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
        let mut nav = navigation::Navigation::default();
        nav.columns = vec![4, 8];
        let config = control::Config {
            gap: 10,
            min_width: 0,
            ..Default::default()
        };
        let r = slots(
            &[(4, Some(4)), (5, None), (6, Some(4)), (8, Some(8))],
            &nav,
            &config,
            1030,
            800,
        );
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
