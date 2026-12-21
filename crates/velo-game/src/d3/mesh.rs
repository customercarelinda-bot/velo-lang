//! CPU-side geometry for a right-handed world. Triangles wind CCW when
//! viewed from the outside, positions are in model units and UV (0,0) is top left.
mod asset;
mod obj;
mod primitives;
mod scene;
#[cfg(test)]
mod tests;

use glam::{Vec2, Vec3};
use std::path::Path;

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}
impl Vertex {
    fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
        }
    }
}

#[derive(Debug)]
pub struct Part {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Linear RGBA tint. Stored texels are sRGB with straight alpha.
    pub color: [f32; 4],
    pub texture: Option<image::RgbaImage>,
}

#[derive(Debug)]
pub struct Mesh {
    pub parts: Vec<Part>,
}

impl Mesh {
    /// Bake the default scene's node transforms into static triangles.
    pub fn load(path: &Path) -> Result<Self, String> {
        let file =
            crate::vpak::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut assets = asset::Assets::new(file.parent().ok_or("missing model directory")?);
        let data = assets.read(&file)?;
        let result = match file
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("obj") => obj::load(&data, &mut assets),
            Some("gltf" | "glb") => scene::load(&data, &mut assets),
            _ => Err("expected .glb, .gltf or .obj".to_owned()),
        };
        result
            .and_then(|mesh| {
                if mesh.parts.is_empty() {
                    Err("no triangle geometry in model".to_owned())
                } else {
                    Ok(mesh)
                }
            })
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}
