//! Right-handed world, Y up. Assets and camera handles live for one window.
//! A frame owns only the visible instances, active camera and point lights.
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(crate) mod gpu;
pub mod mesh;
#[cfg(test)]
mod tests;
use crate::input::Input;
pub use glam::{Mat4, Quat, Vec3};
use image::RgbaImage;
use mesh::Mesh;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}
impl Camera {
    pub fn new(eye: Vec3, target: Vec3, fov: f32, near: f32, far: f32) -> Result<Self, String> {
        let direction = (target - eye)
            .try_normalize()
            .ok_or("Camera3D needs distinct finite eye and target")?;
        if !(0.01..3.13).contains(&fov) || !far.is_finite() || !(near > 0. && near < far) {
            return Err("invalid Camera3D field of view or clipping planes".into());
        }
        let up = if direction.y.abs() > 0.9999 {
            Vec3::NEG_Z
        } else {
            Vec3::Y
        };
        Ok(Self {
            eye,
            target,
            up,
            fov,
            near,
            far,
        })
    }
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov, aspect, self.near, self.far)
            * Mat4::look_at_rh(self.eye, self.target, self.up)
    }
    /// Drag rotates in physical pixels, only translational speed depends on dt.
    pub fn control(
        &mut self,
        input: &Input,
        dt: f32,
        speed: f32,
        sensitivity: f32,
        orbit: bool,
    ) -> Result<(), String> {
        if ![dt, speed, sensitivity]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.)
        {
            return Err("invalid camera timing, speed or sensitivity".into());
        }
        let d = self.target - self.eye;
        let mut radius = d.length();
        let mut forward = d.normalize();
        if input.is_locked() || input.down(if orbit { 500 } else { 501 }) {
            let delta = input.mouse_delta() * sensitivity;
            if delta.length_squared() > 0. {
                let yaw = forward.x.atan2(-forward.z) + delta.x;
                let pitch = (forward.y.clamp(-1., 1.).asin() - delta.y).clamp(-1.55, 1.55);
                forward = Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    -yaw.cos() * pitch.cos(),
                );
                self.up = Vec3::Y;
            }
        }
        let right = forward.cross(self.up).normalize_or_zero();
        if orbit {
            let wheel = input.mouse_wheel();
            if wheel != 0. {
                radius = (radius * (-0.13 * wheel).exp())
                    .clamp(self.near * 1.5, (self.far * 0.98).max(self.near * 1.5));
            }
            self.eye = self.target - forward * radius;
        } else {
            let axes = input.wasd();
            let lift = f32::from(input.down(69) as u8) - f32::from(input.down(81) as u8);
            let delta = (right * axes.x - forward * axes.y + Vec3::Y * lift).clamp_length_max(1.);
            self.eye += delta * (dt * speed);
            self.target = self.eye + forward * radius;
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub struct Draw {
    pub mesh: usize,
    pub transform: Mat4,
    pub color: [f32; 4],
    pub grid: f32,
}
#[derive(Clone, Copy)]
pub struct Light {
    pub position: Vec3,
    pub color: Vec3,
    pub range: f32,
}
pub struct Scene {
    pub meshes: Vec<Mesh>,
    pub draws: Vec<Draw>,
    pub camera: Option<Camera>,
    pub sun: Vec3,
    pub sun_color: Vec3,
    pub ambient: Vec3,
    pub lights: Vec<Light>,
    pub fog: Vec3,
    pub density: f32,
    pub sky_top: Vec3,
    pub sky_bottom: Vec3,
    pub sky: Option<RgbaImage>,
    pub sky_revision: u64,
    pub shadows: bool,
    cameras: Vec<Camera>,
    assets: BTreeMap<Asset, usize>,
    sky_file: Option<PathBuf>,
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Asset {
    Primitive(i64),
    File(PathBuf),
    Textured(usize, PathBuf),
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            meshes: vec![],
            draws: vec![],
            camera: None,
            cameras: vec![],
            assets: BTreeMap::new(),
            sun: Vec3::new(0.45, -1., 0.38).normalize(),
            sun_color: Vec3::new(1.55, 1.39, 1.16),
            ambient: Vec3::new(0.23, 0.29, 0.41),
            lights: vec![],
            fog: Vec3::new(0.50, 0.69, 0.90),
            density: 0.018,
            sky_top: Vec3::new(0.035, 0.16, 0.44),
            sky_bottom: Vec3::new(0.62, 0.79, 0.94),
            sky: None,
            sky_file: None,
            sky_revision: 0,
            shadows: true,
        }
    }
}
fn pixels(file: &Path) -> Result<RgbaImage, String> {
    let input = crate::vpak::open(file).map_err(|e| e.to_string())?;
    let mut reader = image::ImageReader::new(std::io::BufReader::new(input))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    reader
        .decode()
        .map(|v| v.into_rgba8())
        .map_err(|e| e.to_string())
}
impl Scene {
    pub fn finish(&mut self) {
        self.camera = None;
        self.lights.clear();
        self.draws.clear();
    }
    pub fn add_camera(&mut self, c: Camera) -> usize {
        self.cameras.push(c);
        self.cameras.len() - 1
    }
    pub fn camera_mut(&mut self, id: usize) -> Result<&mut Camera, String> {
        self.cameras
            .get_mut(id)
            .ok_or_else(|| "invalid Camera3D handle".into())
    }
    pub fn begin(&mut self, id: usize) -> Result<(), String> {
        self.camera = Some(*self.camera_mut(id)?);
        Ok(())
    }
    fn cached(
        &mut self,
        key: Asset,
        create: impl FnOnce(&Self) -> Result<Mesh, String>,
    ) -> Result<usize, String> {
        if let Some(&id) = self.assets.get(&key) {
            return Ok(id);
        }
        let id = self.meshes.len();
        self.meshes.push(create(self)?);
        self.assets.insert(key, id);
        Ok(id)
    }
    pub fn primitive(&mut self, kind: i64) -> Result<usize, String> {
        self.cached(Asset::Primitive(kind), |_| {
            Ok(match kind {
                0 => Mesh::cube(),
                1 => Mesh::sphere(),
                2 => Mesh::plane(),
                3 => Mesh::cylinder(),
                _ => return Err("unknown 3D primitive".into()),
            })
        })
    }
    pub fn load(&mut self, file: &str) -> Result<usize, String> {
        let path = crate::vpak::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
        self.cached(Asset::File(path.clone()), |_| Mesh::load(&path))
    }
    pub fn textured(&mut self, id: usize, file: &str) -> Result<usize, String> {
        let path = crate::vpak::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
        self.cached(Asset::Textured(id, path.clone()), |s| {
            let mesh = s.meshes.get(id).ok_or("invalid mesh handle")?;
            if mesh.parts.len() != 1 {
                return Err("texture override requires a single material".into());
            }
            let p = &mesh.parts[0];
            Ok(Mesh {
                parts: vec![mesh::Part {
                    vertices: p.vertices.clone(),
                    indices: p.indices.clone(),
                    color: p.color,
                    texture: Some(pixels(&path)?),
                }],
            })
        })
    }
    pub fn skybox(&mut self, file: &str) -> Result<(), String> {
        let path = if file.is_empty() {
            None
        } else {
            Some(crate::vpak::canonicalize(file).map_err(|e| format!("{file}: {e}"))?)
        };
        if path != self.sky_file {
            self.sky = path.as_deref().map(pixels).transpose()?;
            self.sky_file = path;
            self.sky_revision = self.sky_revision.wrapping_add(1);
        }
        Ok(())
    }
    pub fn draw(
        &mut self,
        id: usize,
        translation: Vec3,
        rotation: Quat,
        scale: Vec3,
        material: ([f32; 4], f32),
    ) -> Result<(), String> {
        let (color, grid) = material;
        if id >= self.meshes.len()
            || !translation.is_finite()
            || !scale.is_finite()
            || scale.abs().min_element() <= 0.
            || !rotation.length_squared().is_finite()
            || rotation.length_squared() < 1e-12
            || !(grid >= 0. && grid.is_finite())
        {
            return Err("invalid mesh, 3D transform or grid spacing".into());
        }
        self.draws.push(Draw {
            mesh: id,
            transform: Mat4::from_scale_rotation_translation(
                scale,
                rotation.normalize(),
                translation,
            ),
            color,
            grid,
        });
        Ok(())
    }
    pub fn point(&mut self, l: Light) -> Result<(), String> {
        if self.lights.len() >= 8
            || !l.position.is_finite()
            || !l.color.is_finite()
            || !l.range.is_finite()
            || l.range <= 0.
        {
            return Err("expected at most eight finite point lights with positive range".into());
        }
        self.lights.push(l);
        Ok(())
    }
}
