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

// Interpolate the inverse view transform. A screen-space pivot shared by the
// two endpoint cameras then stays fixed even for very wide canvases.
pub struct Transition {
    from: Camera,
    to: Camera,
    elapsed: f64,
}
impl Transition {
    pub fn new(from: Camera, to: Camera) -> Self {
        Self {
            from,
            to,
            elapsed: 0.,
        }
    }
    pub fn step(&mut self, cam: &mut Camera, dt: f64) -> bool {
        self.elapsed += dt;
        let (decay, sine, cosine) = spring_terms(self.elapsed);
        let remaining = (cosine + decay * sine).clamp(0., 1.);
        if remaining < 0.0001 {
            *cam = self.to;
            return false;
        }
        cam.zoom = (remaining / self.from.zoom + (1. - remaining) / self.to.zoom).recip();
        cam.target = cam.zoom;
        cam.pos = self.to.pos + (self.from.pos - self.to.pos).upscale(remaining);
        true
    }
}
// Exact damped spring with the Iris layout stiffness and damping ratio.
pub fn spring_terms(t: f64) -> (f64, f64, f64) {
    let decay = 0.98 * 300_f64.sqrt();
    let frequency = (300. - decay * decay).sqrt();
    let attenuation = (-decay * t).exp();
    let (sin, cos) = (frequency * t).sin_cos();
    (decay, attenuation * sin / frequency, attenuation * cos)
}
#[cfg(test)]
mod transition_tests {
    use super::*;
    #[test]
    fn overview_preserves_common_pivot_and_finishes() {
        let mut cam = Camera::default();
        let pivot = P::from((640., 400.));
        let goal = Camera {
            zoom: 0.25,
            target: 0.25,
            pos: pivot - pivot.downscale(0.25),
            ..Camera::default()
        };
        let mut t = Transition::new(cam, goal);
        for _ in 0..120 {
            if !t.step(&mut cam, 1. / 120.) {
                break;
            }
            let delta = cam.world(pivot) - pivot;
            assert!(delta.x.hypot(delta.y) < 0.00001);
        }
        assert_eq!(cam.zoom, 0.25);
        assert_eq!(cam.pos, goal.pos);
    }
}
