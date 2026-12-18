use super::*;

// Store offsets in screen pixels so the motion feels the same at every zoom.
#[derive(Default)]
pub struct Animation {
    offset: P,
    remaining: f64,
    pub focus: f32,
}

impl Animation {
    pub fn enter(&mut self, offset: P) {
        self.offset = offset;
        self.remaining = 1.;
    }

    pub fn step(&mut self, dt: f64, focused: bool) -> bool {
        let target = if focused { 1. } else { 0. };
        if self.remaining == 0. && self.focus == target {
            return false;
        }
        self.remaining = (self.remaining - dt / 0.21).max(0.);
        let delta = (dt / 0.14) as f32;
        self.focus += (target - self.focus).clamp(-delta, delta);
        true
    }

    pub fn opacity(&self, inactive: f32) -> f32 {
        let focus = self.focus * self.focus * (3. - 2. * self.focus);
        (1. - self.remaining.powi(3) as f32) * (inactive + (1. - inactive) * focus)
    }
}

impl View {
    pub fn visual_position(&self, zoom: f64) -> P {
        self.pos
            + self
                .animation
                .offset
                .upscale(self.animation.remaining.powi(3) / zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions_settle_and_stop_scheduling_frames() {
        let mut a = Animation::default();
        a.enter((0., 18.).into());
        assert_eq!(a.opacity(0.8), 0.);
        for _ in 0..6 {
            assert!(a.step(1. / 60., true));
        }
        assert!((0.3..1.).contains(&a.opacity(0.8)));
        for _ in 0..10 {
            a.step(1. / 60., true);
        }
        assert!(!a.step(0.01, true));
        assert_eq!(a.opacity(0.8), 1.);
        for _ in 0..10 {
            a.step(1. / 60., false);
        }
        assert_eq!(a.opacity(0.8), 0.8);
        assert!(!a.step(0.01, false));
    }
}
