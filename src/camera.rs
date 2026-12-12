use smithay::utils::{Logical, Point};
pub type P = Point<f64, Logical>;
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: P,
    pub zoom: f64,
    pub target: f64,
    pub velocity: P,
    pub anchor: P,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            pos: P::default(),
            zoom: 1.,
            target: 1.,
            velocity: P::default(),
            anchor: P::default(),
        }
    }
}
impl Camera {
    pub fn world(&self, p: P) -> P {
        self.pos + p.downscale(self.zoom)
    }
    pub fn screen(&self, p: P) -> P {
        (p - self.pos).upscale(self.zoom)
    }
    pub fn magnify(&mut self, by: f64, p: P) {
        self.anchor = p;
        self.target = (self.target * by).clamp(0.025, 5.);
        self.velocity = P::default();
    }
    pub fn step(&mut self, dt: f64) -> bool {
        let old = self.world(self.anchor);
        let moving = self.zoom != self.target || self.velocity.x.hypot(self.velocity.y) > 0.1;
        if !moving {
            return false;
        }
        self.zoom += (self.target - self.zoom) * (1. - (-18. * dt).exp());
        if (self.zoom - self.target).abs() < 0.00001 {
            self.zoom = self.target
        }
        let decay = (-8. * dt).exp();
        self.pos =
            old - self.anchor.downscale(self.zoom) + self.velocity.upscale((1. - decay) / 8.);
        self.velocity = self.velocity.upscale(decay);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pivot_is_stationary() {
        let mut cam = Camera {
            pos: (-901., 231.).into(),
            ..Camera::default()
        };
        let p = (761., 98.).into();
        let w = cam.world(p);
        cam.magnify(3., p);
        for _ in 0..180 {
            cam.step(1. / 120.);
            let d = cam.screen(w) - p;
            assert!(d.x.hypot(d.y) < 1e-8);
        }
        assert_eq!(cam.zoom, 3.);
    }
    #[test]
    fn inertia_is_time_based() {
        let mut a = Camera {
            velocity: (-480., 960.).into(),
            ..Camera::default()
        };
        let mut b = a;
        a.step(0.5);
        for _ in 0..60 {
            b.step(1. / 120.);
        }
        assert!((a.pos.y - b.pos.y).abs() < 1e-8);
    }
}
