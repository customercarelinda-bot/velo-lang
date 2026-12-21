//! Model sidecars are local files, never HTTP requests. Bound the total input,
//! expanded geometry (including instanced nodes) and decoded pixels separately.
use super::{Part, Vertex};
use glam::{Mat3, Mat4, Vec3};
use image::{ImageReader, Limits, RgbaImage};
use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

const MAX_MESH_BYTES: usize = 256 * 1024 * 1024;
pub(super) struct Assets<'a> {
    pub dir: &'a Path,
    source: usize,
    triangles: usize,
    pixels: usize,
}

impl<'a> Assets<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            source: 128 * 1024 * 1024,
            triangles: MAX_MESH_BYTES,
            pixels: MAX_MESH_BYTES / 4,
        }
    }

    pub fn read(&mut self, path: &Path) -> Result<Vec<u8>, String> {
        let data = crate::vpak::read_limited(path, self.source)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        self.consume(data.len())?;
        Ok(data)
    }

    pub fn consume(&mut self, n: usize) -> Result<(), String> {
        self.source = self
            .source
            .checked_sub(n)
            .ok_or("model exceeds 128 MiB input budget")?;
        Ok(())
    }

    pub fn relative(&self, dir: &Path, relative: &Path) -> Result<PathBuf, String> {
        let name = relative.to_string_lossy();
        if relative.has_root() || name.starts_with('\\') || name.contains([':', '\0']) {
            return Err("model references must be relative paths".into());
        }
        let file =
            crate::vpak::canonicalize(dir.join(relative)).map_err(|e| format!("{name}: {e}"))?;
        if !file.starts_with(self.dir) {
            return Err("model reference outside asset directory".into());
        }
        Ok(file)
    }

    pub fn texture(&mut self, bytes: &[u8]) -> Result<RgbaImage, String> {
        let reader = || {
            ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|e| e.to_string())
        };
        let (w, h) = reader()?.into_dimensions().map_err(|e| e.to_string())?;
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return Err("texture dimensions must be in 1..8192".into());
        }
        self.pixels = self
            .pixels
            .checked_sub(w as usize * h as usize)
            .ok_or("model exceeds texture budget")?;
        let mut decoder = reader()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(w);
        limits.max_image_height = Some(h);
        decoder.limits(limits);
        Ok(decoder
            .decode()
            .map_err(|e| format!("model texture: {e}"))?
            .into_rgba8())
    }

    /// Check sizes before collecting accessors. Untrusted metadata may describe
    /// far more data than the compressed file occupies.
    pub fn reserve(&mut self, vertices: usize, indices: usize, flat: bool) -> Result<(), String> {
        if vertices == 0 || indices == 0 || indices % 3 != 0 {
            return Err("expected nonempty indexed triangles".into());
        }
        let n = if flat {
            vertices.saturating_add(indices)
        } else {
            vertices
        };
        let need = n
            .saturating_mul(size_of::<Vertex>())
            .saturating_add(indices.saturating_mul(size_of::<u32>()));
        self.triangles = self
            .triangles
            .checked_sub(need)
            .ok_or("model exceeds geometry budget")?;
        Ok(())
    }
}

impl Part {
    /// Flatten the node hierarchy for the static renderer. A reflection
    /// reverses winding, while normals require the inverse transpose.
    pub(super) fn bake(mut self, transform: Mat4, flat: bool) -> Result<Self, String> {
        if !transform.is_finite() || self.color.iter().any(|v| !v.is_finite()) {
            return Err("non-finite material or transform".into());
        }
        let linear = Mat3::from_mat4(transform);
        let det = linear.determinant();
        if !det.is_finite() || det == 0.0 {
            return Err("singular node transform".into());
        }
        let normal = linear.inverse().transpose();
        for v in &mut self.vertices {
            let p = transform.transform_point3(Vec3::from(v.position));
            if !p.is_finite() || v.uv.iter().any(|v| !v.is_finite()) {
                return Err("invalid vertex position or UV".into());
            }
            v.position = p.to_array();
            if !flat {
                v.normal = (normal * Vec3::from(v.normal))
                    .try_normalize()
                    .ok_or("invalid vertex normal")?
                    .to_array();
            }
        }
        if self
            .indices
            .iter()
            .any(|&i| i as usize >= self.vertices.len())
        {
            return Err("mesh index outside vertex buffer".into());
        }
        if det < 0. {
            for tri in self.indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
        // Flat normals are the glTF default when NORMAL is omitted. Rebuild
        // corners so a sharp edge doesn't share the previous triangle's normal.
        if flat {
            let mut out = Vec::with_capacity(self.indices.len());
            for tri in self.indices.chunks_exact(3) {
                let corners = [tri[0], tri[1], tri[2]].map(|i| self.vertices[i as usize]);
                let [a, b, c] = corners.map(|v| Vec3::from(v.position));
                if let Some(n) = (b - a).cross(c - a).try_normalize() {
                    out.extend(corners.map(|v| Vertex {
                        normal: n.to_array(),
                        ..v
                    }));
                }
            }
            self.indices.clear();
            self.indices.extend(0..out.len() as u32);
            self.vertices = out;
        }
        if self.indices.is_empty() {
            return Err("model primitive has no non-degenerate faces".into());
        }
        Ok(self)
    }
}
