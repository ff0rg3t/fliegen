use super::*;
use smithay::{
    backend::renderer::{
        element::{
            Element, Id, Kind, RenderElement,
            solid::{SolidColorBuffer, SolidColorRenderElement},
        },
        gles::{
            GlesError, GlesFrame, GlesTexProgram, Uniform, UniformName, UniformType,
            element::PixelShaderElement,
        },
        utils::{CommitCounter, DamageSet},
    },
    utils::{Buffer, Rectangle, Scale},
};
use std::collections::HashMap;
pub type Surface = RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>;
smithay::render_elements! {
 pub Scene<=GlesRenderer>;
 Panel=Surface,
 Window=Styled,
 Shadow=PixelShaderElement,
 Map=SolidColorRenderElement,
}
pub struct Styled {
    pub inner: Surface,
    pub shader: GlesTexProgram,
    pub effect: (f32, f32),
}
impl Element for Styled {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn geometry(&self, s: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(s)
    }
    fn damage_since(&self, s: Scale<f64>, c: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        if self.effect.1 > 0. && c != Some(self.current_commit()) {
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry(s).size)])
        } else {
            self.inner.damage_since(s, c)
        }
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
}
impl RenderElement<GlesRenderer> for Styled {
    fn draw(
        &self,
        f: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        f.override_default_tex_program(
            self.shader.clone(),
            vec![
                Uniform::new("extent", (dst.size.w as f32, dst.size.h as f32)),
                Uniform::new("effect", self.effect),
            ],
        );
        let result = self.inner.draw(f, src, dst, damage, opaque);
        f.clear_tex_program_override();
        result
    }
}
pub struct Effects {
    pub shader: GlesTexProgram,
    shadow: smithay::backend::renderer::gles::GlesPixelProgram,
    cache: HashMap<u64, PixelShaderElement>,
    map: Vec<SolidColorBuffer>,
}
impl Effects {
    pub fn new(r: &mut GlesRenderer) -> Result<Self, GlesError> {
        let shader = r.compile_custom_texture_shader(
            include_str!("window.frag"),
            &[
                UniformName::new("extent", UniformType::_2f),
                UniformName::new("effect", UniformType::_2f),
            ],
        )?;
        let shadow = r.compile_custom_pixel_shader(include_str!("shadow.frag"), &[])?;
        Ok(Self {
            shader,
            shadow,
            cache: HashMap::new(),
            map: vec![],
        })
    }
    pub fn shade(&mut self, v: &View, cam: Camera, elements: &mut Vec<Scene>) {
        let g = v.win.geometry();
        let p = cam
            .screen(v.visual_position(cam.zoom) + g.loc.to_f64())
            .to_i32_round::<i32>();
        let s = g.size.to_f64().upscale(cam.zoom).to_i32_round::<i32>();
        if s.w < 1 || s.h < 1 {
            return;
        }
        let shadow = self.cache.entry(v.id).or_insert_with(|| {
            PixelShaderElement::new(
                self.shadow.clone(),
                Rectangle::default(),
                None,
                0.4667,
                vec![],
                Kind::Unspecified,
            )
        });
        shadow.resize(
            Rectangle::new((p.x - 35, p.y - 30).into(), (s.w + 70, s.h + 70).into()),
            None,
        );
        elements.push(shadow.clone().into());
    }
    pub fn minimap(&mut self, app: &App, elements: &mut Vec<Scene>) {
        self.cache
            .retain(|id, _| app.views.iter().any(|v| v.id == *id));
        if !app.config.minimap || app.size.w < 300 {
            return;
        }
        let Some((mut lo, mut hi)) = app.extents() else {
            return;
        };
        let a = app.cam.pos;
        let b = app.cam.world((app.size.w as f64, app.size.h as f64).into());
        lo.x = lo.x.min(a.x);
        lo.y = lo.y.min(a.y);
        hi.x = hi.x.max(b.x);
        hi.y = hi.y.max(b.y);
        let k = (174. / (hi.x - lo.x)).min(102. / (hi.y - lo.y));
        let x = app.size.w - 216;
        let y = app.size.h - 144;
        let mut i = 0;
        let mut rect = |x: i32, y: i32, w: i32, h: i32, color: [f32; 4]| {
            let size = (w.max(1), h.max(1));
            if self.map.len() <= i {
                self.map.push(SolidColorBuffer::new(size, color));
            }
            let buf = &mut self.map[i];
            buf.update(size, color);
            elements.push(
                SolidColorRenderElement::from_buffer(buf, (x, y), 1., 1., Kind::Unspecified).into(),
            );
            i += 1;
        };
        let project = |p: P| {
            let d = (p - lo).upscale(k);
            (x + 10 + d.x as i32, y + 10 + d.y as i32)
        };
        let (l, t) = project(a);
        let (r, b) = project(b);
        let c = [0.85, 0.86, 0.91, 1.];
        for edge in [
            (l, t, r - l, 2),
            (l, b, r - l, 2),
            (l, t, 2, b - t),
            (r, t, 2, b - t),
        ] {
            rect(edge.0, edge.1, edge.2, edge.3, c)
        }
        for (i, v) in app.views.iter().rev().enumerate() {
            let (x, y) = project(v.pos);
            let s = v.win.geometry().size;
            rect(
                x,
                y,
                (s.w as f64 * k) as i32,
                (s.h as f64 * k) as i32,
                if i == 0 {
                    [0.63, 0.65, 0.72, 1.]
                } else {
                    [0.25, 0.25, 0.28, 1.]
                },
            );
        }
        rect(x, y, 196, 124, [0.052, 0.052, 0.06, 0.92]);
        self.map.truncate(i);
    }
}
