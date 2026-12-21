//! A frame is an ordered stream. Do not sort transparent quads by material:
//! a texture change or an offscreen pass is a painter's-order barrier.
use crate::{
    Vec2,
    font::{Fonts, PAGE_SIZE},
    motion::{Animator, Camera2D},
};
use glam::Affine2;
use std::{collections::HashMap, ops::Range, path::PathBuf};

pub const FULL: [f32; 4] = [0., 0., 1., 1.];
pub const CUSTOM: u32 = 6;
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub struct Material {
    pub texture: u32,
    pub linear: bool,
    pub blend: u32,
    pub shader: u32,
}
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Instance {
    pub origin: [f32; 2],
    pub dx: [f32; 2],
    pub dy: [f32; 2],
    pub uv: [f32; 4],
    pub tint: [f32; 4],
    pub fx: [f32; 4],
}
#[derive(Debug)]
pub(crate) struct Batch {
    pub material: Material,
    pub range: Range<u32>,
}
#[derive(Debug)]
pub(crate) struct Pass {
    pub target: u32,
    // A native render pass consumes the clear and upload payloads.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub clear: Option<[f32; 4]>,
    pub batches: Range<usize>,
}
pub(crate) struct Image {
    pub size: [u32; 2],
    pub target: bool,
    retired: bool,
}
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) struct Upload {
    pub id: u32,
    pub xy: [u32; 2],
    pub size: [u32; 2],
    pub bytes: Vec<u8>,
}
#[derive(Default)]
pub struct Graphics {
    pub d3: crate::d3::Scene,
    pub(crate) particle_atlas: Option<u32>,
    pub fonts: Fonts,
    pub cameras: Vec<Camera2D>,
    pub animations: Vec<Animator>,
    paths: HashMap<PathBuf, u32>,
    pages: Vec<u32>,
    pub(crate) images: HashMap<u32, Image>,
    pub(crate) images_dirty: bool,
    next_image: u32,
    retired: Vec<u32>,
    pub(crate) updates: Vec<Upload>,
    pub(crate) instances: Vec<Instance>,
    pub(crate) batches: Vec<Batch>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) shaders: Vec<String>,
    pub(crate) post: (u32, f32),
    pub last_draws: usize,
    pub last_instances: usize,
    pub elapsed: f32,
    pub(crate) screen: Vec2,
    target: u32,
    matrix: Affine2,
}

pub fn rgba(c: u32, opacity: f32) -> [f32; 4] {
    static LINEAR: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lut = LINEAR.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [r, g, b, a] = c.to_be_bytes();
    [
        lut[r as usize],
        lut[g as usize],
        lut[b as usize],
        a as f32 / 255. * opacity.clamp(0., 1.),
    ]
}

impl Graphics {
    pub fn resize(&mut self, w: u32, h: u32) {
        self.screen = Vec2::new(w.max(1) as f32, h.max(1) as f32);
        self.camera(Affine2::IDENTITY);
    }
    pub fn viewport(&self) -> Vec2 {
        if self.target == 0 {
            self.screen.max(Vec2::ONE)
        } else {
            self.texture_size(self.target).unwrap()
        }
    }
    pub fn camera(&mut self, view: Affine2) {
        let clip = Affine2::from_scale_angle_translation(
            Vec2::new(2., -2.) / self.viewport(),
            0.,
            Vec2::new(-1., 1.),
        );
        self.matrix = clip * view;
    }
    pub fn reset_camera(&mut self) {
        self.camera(Affine2::IDENTITY);
    }
    /// Axis-aligned world bounds of all four clip-space corners. Using just
    /// the diagonal drops visible tiles when the camera rotates.
    pub fn visible_bounds(&self) -> (Vec2, Vec2) {
        let inverse = self.matrix.inverse();
        let extent = inverse.matrix2.x_axis.abs() + inverse.matrix2.y_axis.abs();
        (inverse.translation - extent, inverse.translation + extent)
    }
    /// HUD positions are physical pixels. Restore the world camera even if
    /// an individual widget fails to draw.
    pub fn hud<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let world = self.matrix;
        self.reset_camera();
        let result = f(self);
        self.matrix = world;
        result
    }
    pub fn set_target(&mut self, id: u32) -> Result<(), String> {
        if id != 0 && !self.image(id)?.target {
            return Err("expected a RenderTarget".into());
        }
        self.target = id;
        self.reset_camera();
        Ok(())
    }
    fn image(&self, id: u32) -> Result<&Image, String> {
        self.images
            .get(&id)
            .filter(|image| !image.retired)
            .ok_or_else(|| "unknown texture handle".into())
    }
    pub fn texture_size(&self, id: u32) -> Result<Vec2, String> {
        let [w, h] = self.image(id)?.size;
        Ok(Vec2::new(w as f32, h as f32))
    }
    pub(crate) fn allocate(&mut self, size: [u32; 2], target: bool) -> Result<u32, String> {
        // A stale texture view must never refer to another scene's pixels.
        let id = self
            .next_image
            .checked_add(1)
            .ok_or("texture handle overflow")?;
        self.next_image = id;
        self.images.insert(
            id,
            Image {
                size,
                target,
                retired: false,
            },
        );
        self.images_dirty = true;
        Ok(id)
    }
    /// Unload a file texture or render target, invalidating all its views.
    /// Queued sprites keep their backing image until the frame is finished.
    pub fn release_texture(&mut self, id: u32) -> Result<(), String> {
        let image = self
            .images
            .get_mut(&id)
            .filter(|image| !image.retired)
            .ok_or("unknown texture handle")?;
        if Some(id) == self.particle_atlas || self.pages.contains(&id) {
            return Err("cannot unload an internal texture atlas".into());
        }
        if id == self.target {
            return Err("unbind the active render target before unloading it".into());
        }
        self.paths.retain(|_, stored| *stored != id);
        if self.batches.iter().any(|b| b.material.texture == id)
            || self.passes.iter().any(|p| p.target == id)
        {
            image.retired = true;
            self.retired.push(id);
        } else {
            self.images.remove(&id);
            self.updates.retain(|upload| upload.id != id);
            self.images_dirty = true;
        }
        Ok(())
    }
    pub fn target(&mut self, w: u32, h: u32) -> Result<u32, String> {
        if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return Err("RenderTarget size must be 1..8192".into());
        }
        self.allocate([w, h], true)
    }
    pub fn texture(&mut self, path: &str) -> Result<u32, String> {
        let file =
            crate::vpak::canonicalize(path).map_err(|e| format!("Texture.load({path}): {e}"))?;
        if let Some(&id) = self.paths.get(&file) {
            return Ok(id);
        }
        let pixels = Self::read_image(&file)?;
        let size = [pixels.width(), pixels.height()];
        let id = self.allocate(size, false)?;
        self.paths.insert(file, id);
        self.updates.push(Upload {
            id,
            xy: [0, 0],
            size,
            bytes: pixels.into_raw(),
        });
        Ok(id)
    }
    fn read_image(file: &std::path::Path) -> Result<image::RgbaImage, String> {
        let input = crate::vpak::open(file).map_err(|e| e.to_string())?;
        let mut reader = image::ImageReader::new(std::io::BufReader::new(input))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        Ok(reader
            .decode()
            .map_err(|e| format!("Texture.load({}): {e}", file.display()))?
            .into_rgba8())
    }
    /// Reload an existing handle. Invalid edits never replace the last valid pixels.
    pub fn refresh_texture(&mut self, file: &std::path::Path) -> Result<bool, String> {
        let Some(&id) = self.paths.get(file) else {
            return Ok(false);
        };
        let pixels = Self::read_image(file)?;
        let size = [pixels.width(), pixels.height()];
        self.images
            .get_mut(&id)
            .ok_or("unknown texture handle")?
            .size = size;
        self.images_dirty = true;
        self.updates.retain(|upload| upload.id != id);
        self.updates.push(Upload {
            id,
            xy: [0, 0],
            size,
            bytes: pixels.into_raw(),
        });
        Ok(true)
    }
    pub fn clear(&mut self, mut color: [f32; 4]) {
        for i in 0..3 {
            color[i] *= color[3];
        }
        self.start_pass(Some(color))
    }
    fn start_pass(&mut self, clear: Option<[f32; 4]>) {
        let start = self.batches.len();
        self.passes.push(Pass {
            target: self.target,
            clear,
            batches: start..start,
        });
    }
    pub fn check_shader(&self, shader: u32) -> Result<(), String> {
        if shader >= CUSTOM + self.shaders.len() as u32 {
            return Err("unknown shader".into());
        }
        Ok(())
    }
    pub fn post(&mut self, id: u32, amount: f32) -> Result<(), String> {
        self.check_shader(id)?;
        self.post = (id, amount);
        Ok(())
    }
    fn push(&mut self, m: Material, instance: Instance) {
        if self.passes.last().is_none_or(|p| p.target != self.target) {
            self.start_pass(None)
        }
        let pass = self.passes.last_mut().unwrap();
        let index = self.instances.len() as u32;
        self.instances.push(instance);
        if !pass.batches.is_empty() && self.batches.last().unwrap().material == m {
            self.batches.last_mut().unwrap().range.end += 1;
        } else {
            self.batches.push(Batch {
                material: m,
                range: index..index + 1,
            });
            pass.batches.end += 1;
        }
    }
    pub fn triangles(
        &mut self,
        vertices: &[Vec2],
        color: u32,
        opacity: f32,
        blend: u32,
    ) -> Result<(), String> {
        if blend > 2 {
            return Err("invalid blend".into());
        }
        let tint = rgba(color, opacity);
        for t in vertices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|v| self.matrix.transform_point2(v));
            self.push(
                Material {
                    blend,
                    ..Default::default()
                },
                Instance {
                    origin: a.into(),
                    dx: (b - a).into(),
                    dy: (c - a).into(),
                    uv: FULL,
                    tint,
                    fx: [0., 0., 1., 0.],
                },
            );
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn sprite(
        &mut self,
        m: Material,
        pos: Vec2,
        size: Vec2,
        uv: [f32; 4],
        tint: u32,
        opacity: f32,
        rotation: f32,
        anchor: Vec2,
        amount: f32,
    ) -> Result<(), String> {
        if m.texture == self.target {
            return Err("cannot sample the active render target".into());
        }
        let premul = self.image(m.texture)?.target;
        if m.blend > 2 {
            return Err("invalid blend".into());
        }
        self.check_shader(m.shader)?;
        let (sin, cos) = rotation.sin_cos();
        let dx = self.matrix.transform_vector2(Vec2::new(cos, sin) * size.x);
        let dy = self.matrix.transform_vector2(Vec2::new(-sin, cos) * size.y);
        let origin = self.matrix.transform_point2(pos) - dx * anchor.x - dy * anchor.y;
        self.push(
            m,
            Instance {
                origin: origin.into(),
                dx: dx.into(),
                dy: dy.into(),
                uv,
                tint: rgba(tint, opacity),
                fx: [amount, self.elapsed, 0., premul as u8 as f32],
            },
        );
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        id: u32,
        text: &str,
        pos: Vec2,
        size: f32,
        color: u32,
        wrap: f32,
        align: u32,
        outline: f32,
        edge: u32,
        shadow: Vec2,
        shade: u32,
    ) -> Result<(), String> {
        let glyphs = self.fonts.layout(id, text, size, wrap, align)?;
        for u in self.fonts.drain_updates().collect::<Vec<_>>() {
            while self.pages.len() <= u.page as usize {
                let id = self.allocate([PAGE_SIZE; 2], false)?;
                self.pages.push(id);
            }
            self.updates.push(Upload {
                id: self.pages[u.page as usize],
                xy: [u.x, u.y],
                size: [u.width, u.height],
                bytes: u.rgba,
            });
        }
        let mut layer = |offset: Vec2, col: u32| -> Result<(), String> {
            for glyph in &glyphs {
                let material = Material {
                    texture: self.pages[glyph.page as usize],
                    linear: true,
                    ..Default::default()
                };
                self.sprite(
                    material,
                    pos + glyph.pos + offset,
                    glyph.size,
                    glyph.uv,
                    col,
                    1.,
                    0.,
                    Vec2::ZERO,
                    0.,
                )?;
            }
            Ok(())
        };
        if shadow != Vec2::ZERO {
            layer(shadow, shade)?;
        }
        if outline > 0. {
            for i in 0..12 {
                layer(
                    Vec2::from_angle(i as f32 * std::f32::consts::TAU / 12.) * outline,
                    edge,
                )?;
            }
        }
        layer(Vec2::ZERO, color)
    }
    pub fn draw_calls(&self) -> usize {
        self.batches.len() + usize::from(self.post.0 != 0)
    }
    pub fn instances(&self) -> usize {
        self.instances.len()
    }
    pub fn finish(&mut self) {
        self.d3.finish();
        self.last_draws = self.draw_calls();
        self.last_instances = self.instances.len();
        self.instances.clear();
        self.batches.clear();
        self.passes.clear();
        if !self.retired.is_empty() {
            for id in self.retired.drain(..) {
                self.images.remove(&id);
            }
            self.updates.retain(|u| self.images.contains_key(&u.id));
            self.images_dirty = true;
        }
        self.post = (0, 0.);
        self.target = 0;
        self.reset_camera();
    }
}
