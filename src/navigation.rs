use super::*;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Fullscreen;
use std::collections::{HashMap, HashSet};

struct Restore {
    id: u64,
    pos: P,
    size: (i32, i32),
    camera: Camera,
}

#[derive(Default)]
pub struct Navigation {
    pub columns: Vec<u64>,
    pub centers: HashMap<u64, P>,
    pub rows: Vec<u64>,
    pub widths: HashMap<u64, f64>,
    pub heights: HashMap<u64, f64>,
    pub workspace: u8,
    pub hidden: HashMap<u8, (Vec<View>, Camera)>,
    pub intercepted: HashSet<u32>,
    restore: Option<Restore>,
}
impl Navigation {
    pub fn fullscreen(&self) -> Option<u64> {
        self.restore.as_ref().map(|r| r.id)
    }
    pub fn sync(&mut self, views: &[View]) {
        let mut columns = HashSet::new();
        let mut rows = HashSet::new();
        for v in views
            .iter()
            .chain(self.hidden.values().flat_map(|(vs, _)| vs))
        {
            if let Some(c) = v.column {
                columns.insert(c);
            }
            rows.insert(v.id);
        }
        self.columns.retain(|c| columns.contains(c));
        self.rows.retain(|id| rows.contains(id));
        self.centers.retain(|c, _| columns.contains(c));
        self.widths.retain(|c, _| columns.contains(c));
        self.heights.retain(|id, _| rows.contains(id));
        for v in views {
            if let Some(c) = v.column
                && !self.columns.contains(&c)
            {
                self.columns.push(c);
            }
            if !self.rows.contains(&v.id) {
                self.rows.push(v.id);
            }
        }
    }
}

impl App {
    pub fn toggle_fullscreen(&mut self) {
        let (id, pos, size, enter) = if let Some(r) = self.nav.restore.take() {
            self.cam = r.camera;
            (r.id, r.pos, r.size, false)
        } else {
            let Some(v) = self.views.last() else { return };
            self.nav.restore = Some(Restore {
                id: v.id,
                pos: v.pos,
                size: v.requested.unwrap_or_else(|| v.win.geometry().size.into()),
                camera: self.cam,
            });
            self.cam = Camera::default();
            (v.id, P::default(), self.size.into(), true)
        };
        self.stop();
        if let Some(v) = self.views.iter_mut().find(|v| v.id == id) {
            v.pos = pos;
            v.speed = P::default();
            v.requested = Some(size);
            if let Some(t) = v.win.toplevel() {
                t.with_pending_state(|s| {
                    if enter {
                        s.states.set(Fullscreen);
                    } else {
                        s.states.unset(Fullscreen);
                    }
                    s.size = Some(size.into());
                });
                t.send_pending_configure();
            }
            if let Some(x) = v.win.x11_surface() {
                let _ = x.set_fullscreen(enter);
                let _ = x.configure(smithay::utils::Rectangle::new(
                    pos.to_i32_round(),
                    size.into(),
                ));
            }
        }
        self.arrange();
    }

    fn workspace(&mut self, n: u8, transfer: bool) {
        if n == self.nav.workspace || self.drag.is_some() {
            return;
        }
        let (mut dest, cam) = self.nav.hidden.remove(&n).unwrap_or_default();
        for v in &self.views {
            for o in &self.outputs {
                v.win.output_leave(o);
            }
            if v.win.set_activated(false)
                && let Some(t) = v.win.toplevel()
            {
                t.send_pending_configure();
            }
        }
        if transfer && let Some(v) = self.views.last() {
            let (id, col) = (v.id, v.column);
            let (moved, rest): (Vec<_>, Vec<_>) = self
                .views
                .drain(..)
                .partition(|v| v.id == id || (col.is_some() && v.column == col));
            self.views = rest;
            dest.extend(moved);
        }
        self.nav.hidden.insert(
            self.nav.workspace,
            (std::mem::replace(&mut self.views, dest), self.cam),
        );
        let direction = if n > self.nav.workspace { 1. } else { -1. };
        for v in &mut self.views {
            v.animation.enter((0., direction * 46.).into());
        }
        self.nav.workspace = n;
        self.cam = cam;
        self.stop();
        self.arrange();
        if self.views.is_empty() {
            self.seat.get_keyboard().unwrap().set_focus(
                self,
                self.exclusive_layer(),
                SERIAL.next_serial(),
            );
        } else {
            self.focus(self.views.len() - 1);
            if transfer {
                self.reveal(false);
            }
        }
    }

    pub fn navigate(&mut self, cmd: &str) -> bool {
        let moving = cmd.starts_with("move-");
        let dir = cmd.strip_prefix("move-").unwrap_or(cmd);
        if let Some(s) = dir.strip_prefix("workspace-") {
            let n = match s {
                "prev" => self.nav.workspace.saturating_sub(1).max(1),
                "next" => (self.nav.workspace + 1).min(9),
                _ => match s.parse::<u8>() {
                    Ok(n @ 1..=9) => n,
                    _ => return false,
                },
            };
            self.workspace(n, moving);
            return true;
        }
        let Some(v) = self.views.last() else {
            return false;
        };
        let id = v.id;
        let col = v.column;
        if cmd == "toggle-floating" {
            return self.action(if col.is_some() { "float" } else { "tile" });
        }
        if cmd == "other-layer" {
            if let Some(i) = self
                .views
                .iter()
                .rposition(|v| v.column.is_some() != col.is_some())
            {
                self.focus(i);
                self.reveal(false);
            }
            return true;
        }
        let Some(c) = col else { return false };
        let cols: Vec<_> = self
            .nav
            .columns
            .iter()
            .copied()
            .filter(|&c| self.views.iter().any(|v| v.column == Some(c)))
            .collect();
        let rows: Vec<_> = self
            .nav
            .rows
            .iter()
            .copied()
            .filter(|&id| self.views.iter().any(|v| v.column == col && v.id == id))
            .collect();
        match dir {
            "maximize" | "preset" | "narrower" | "wider" => {
                let w = self.nav.widths.entry(c).or_insert(self.config.column_width);
                *w = match dir {
                    "maximize" if *w >= 0.999 => self.config.column_width,
                    "maximize" => 1.,
                    "preset" if *w < 0.49 => 0.5,
                    "preset" if *w < 0.66 => 2. / 3.,
                    "preset" => 1. / 3.,
                    _ => (*w + if dir == "wider" { 0.1 } else { -0.1 }).clamp(0.1, 1.),
                };
            }
            "shorter" | "taller" | "reset-height" => {
                if dir == "reset-height" {
                    self.nav.heights.remove(&id);
                } else if rows.len() > 1 {
                    let rest: f64 = rows
                        .iter()
                        .filter(|&&r| r != id)
                        .map(|r| self.nav.heights.get(r).copied().unwrap_or(1.))
                        .sum();
                    let h = self.nav.heights.entry(id).or_insert(1.);
                    let fraction = (*h / (*h + rest) + if dir == "taller" { 0.1 } else { -0.1 })
                        .clamp(0.1, 0.9);
                    *h = rest * fraction / (1. - fraction);
                }
            }
            "left" | "right" | "first" | "last" | "up" | "down" | "stack-left" | "stack-right" => {
                let vertical = matches!(dir, "up" | "down");
                let (list, key) = if vertical { (&rows, id) } else { (&cols, c) };
                let i = list.iter().position(|&n| n == key).unwrap();
                let j = match dir {
                    "first" => 0,
                    "last" => list.len() - 1,
                    "left" | "up" | "stack-left" => i.saturating_sub(1),
                    _ => (i + 1).min(list.len() - 1),
                };
                let target = list[j];
                if dir.starts_with("stack-") && rows.len() > 1 {
                    self.action("ungroup");
                    let peer = self
                        .views
                        .iter()
                        .find(|v| v.id != id && rows.contains(&v.id))
                        .unwrap()
                        .column
                        .unwrap();
                    self.nav.columns.retain(|&n| n != id);
                    let at = self.nav.columns.iter().position(|&n| n == peer).unwrap();
                    self.nav
                        .columns
                        .insert(at + usize::from(dir == "stack-right"), id);
                } else if i == j {
                    return true;
                } else if dir.starts_with("stack-") {
                    self.views.last_mut().unwrap().column = Some(target);
                } else if moving {
                    if !vertical
                        && let (Some(&a), Some(&b)) =
                            (self.nav.centers.get(&key), self.nav.centers.get(&target))
                    {
                        self.nav.centers.insert(key, b);
                        self.nav.centers.insert(target, a);
                    }
                    let order = if vertical {
                        &mut self.nav.rows
                    } else {
                        &mut self.nav.columns
                    };
                    let a = order.iter().position(|&n| n == key).unwrap();
                    let b = order.iter().position(|&n| n == target).unwrap();
                    order.remove(a);
                    order.insert(b, key);
                } else if let Some(index) = self.views.iter().rposition(|v| {
                    if vertical {
                        v.id == target
                    } else {
                        v.column == Some(target)
                    }
                }) {
                    self.focus(index);
                }
            }
            _ => return false,
        }
        self.arrange();
        self.reveal(false);
        true
    }
}
