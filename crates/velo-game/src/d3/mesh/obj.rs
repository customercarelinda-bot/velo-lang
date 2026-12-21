use super::{Mesh, Part, Vertex, asset::Assets};
use glam::{Mat4, Vec2, Vec3};
use std::{cell::RefCell, path::Path};

fn linear(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn load(mut source: &[u8], assets: &mut Assets<'_>) -> Result<Mesh, String> {
    let options = tobj::LoadOptions {
        single_index: true,
        triangulate: true,
        ignore_points: true,
        ignore_lines: true,
    };
    // The tobj callback is Fn and may be invoked for multiple mtllib lines.
    // Propagate the specific sidecar error even if another file succeeded.
    let loader = RefCell::new(&mut *assets);
    let error = RefCell::new(None);
    let material_library = |name: &Path| {
        let mut assets = loader.borrow_mut();
        let file = assets.relative(assets.dir, name)?;
        let dir = file.parent().ok_or("invalid material library")?;
        let data = assets.read(&file)?;
        let (mut materials, names) =
            tobj::load_mtl_buf(&mut data.as_slice()).map_err(|e| e.to_string())?;
        for material in &mut materials {
            if let Some(name) = &mut material.diffuse_texture {
                // map_Kd is relative to the MTL file, even if it was referenced by
                // an OBJ in a different directory. Keep canonical paths for reads.
                let path = assets.relative(dir, Path::new(name))?;
                *name = path.to_str().ok_or("non-UTF-8 texture path")?.to_owned();
            }
        }
        Ok::<_, String>((materials, names))
    };
    let (objects, materials) = tobj::load_obj_buf(&mut source, &options, |path| {
        material_library(path).map_err(|e| {
            error.replace(Some(e));
            tobj::LoadError::OpenFileFailed
        })
    })
    .map_err(|e| e.to_string())?;
    if let Some(e) = error.into_inner() {
        return Err(e);
    }
    let materials = materials.map_err(|e| e.to_string())?;
    let mut parts = Vec::new();
    for model in objects {
        let m = model.mesh;
        if m.indices.is_empty() {
            continue;
        }
        let n = m.positions.len() / 3;
        let flat = m.normals.len() != n * 3;
        assets.reserve(n, m.indices.len(), flat)?;
        if !m.texcoords.is_empty() && m.texcoords.len() != n * 2 {
            return Err("OBJ has incomplete UV coordinates".into());
        }
        let mut color = [1.; 4];
        let mut texture = None;
        if let Some(id) = m.material_id {
            let mat = materials.get(id).ok_or("invalid OBJ material index")?;
            let [r, g, b] = mat.diffuse.unwrap_or([1.; 3]).map(linear);
            color = [r, g, b, mat.dissolve.unwrap_or(1.).clamp(0., 1.)];
            if let Some(path) = mat.diffuse_texture.as_deref() {
                let bytes = assets.read(Path::new(path))?;
                texture = Some(assets.texture(&bytes)?);
            }
        }
        let vertices = (0..n)
            .map(|i| {
                let position = Vec3::from_slice(&m.positions[3 * i..]);
                let normal = if flat {
                    Vec3::ZERO
                } else {
                    Vec3::from_slice(&m.normals[3 * i..])
                };
                let uv = if m.texcoords.is_empty() {
                    Vec2::ZERO
                } else {
                    Vec2::new(m.texcoords[2 * i], 1. - m.texcoords[2 * i + 1])
                };
                Vertex::new(position, normal, uv)
            })
            .collect();
        parts.push(
            Part {
                vertices,
                indices: m.indices,
                color,
                texture,
            }
            .bake(Mat4::IDENTITY, flat)?,
        );
    }
    Ok(Mesh { parts })
}
