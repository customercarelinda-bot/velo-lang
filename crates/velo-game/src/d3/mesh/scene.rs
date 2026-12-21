//! Read static glTF 2 scenes. Keep file and data-URI handling under the
//! model loader's resource limits instead of the optional import feature.
use super::{Mesh, Part, Vertex, asset::Assets};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use glam::Mat4;
use gltf::{
    Document,
    accessor::{Accessor, DataType, Dimensions},
    buffer::View,
    mesh::{Mode, Semantic},
};
use std::{borrow::Cow, path::Path};

fn unescape(uri: &str) -> Result<Cow<'_, [u8]>, String> {
    if !uri.contains('%') {
        return Ok(Cow::Borrowed(uri.as_bytes()));
    }
    let mut bytes = uri.bytes();
    let mut out = Vec::with_capacity(uri.len());
    while let Some(ch) = bytes.next() {
        if ch == b'%' {
            let mut digit = || {
                bytes
                    .next()
                    .and_then(|v| (v as char).to_digit(16))
                    .ok_or("invalid glTF URI escape")
            };
            out.push(((digit()? << 4) | digit()?) as u8);
        } else {
            out.push(ch);
        }
    }
    Ok(Cow::Owned(out))
}

fn resource(assets: &mut Assets<'_>, uri: &str) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (kind, body) = data.split_once(',').ok_or("invalid glTF data URI")?;
        let bytes = unescape(body)?;
        let result = if kind.ends_with(";base64") {
            let decoder = if bytes.ends_with(b"=") {
                STANDARD
            } else {
                STANDARD_NO_PAD
            };
            decoder.decode(bytes).map_err(|e| e.to_string())?
        } else {
            bytes.into_owned()
        };
        assets.consume(result.len())?;
        Ok(result)
    } else {
        let bytes = unescape(uri)?;
        let name = std::str::from_utf8(&bytes).map_err(|_| "invalid UTF-8 URI")?;
        let path = assets.relative(assets.dir, Path::new(name))?;
        assets.read(&path)
    }
}

fn checked_document(source: &[u8]) -> Result<(Document, Option<Vec<u8>>), String> {
    if source.starts_with(b"glTF") {
        let len = source.get(8..12).ok_or("truncated GLB header")?;
        if u32::from_le_bytes(len.try_into().unwrap()) as usize != source.len() {
            return Err("invalid GLB container length".into());
        }
    }
    // gltf-json's POSITION validation hook indexes the referenced accessor.
    // Verify its bounds before asking the library to validate the whole document.
    let parsed = gltf::Gltf::from_slice_without_validation(source).map_err(|e| e.to_string())?;
    let root = parsed.document.into_json();
    for mesh in &root.meshes {
        for p in &mesh.primitives {
            if p.attributes
                .values()
                .any(|id| id.value() >= root.accessors.len())
            {
                return Err("invalid glTF attribute accessor".into());
            }
        }
    }
    if root.images.iter().any(|im| match im.buffer_view {
        Some(_) => im.mime_type.is_none(),
        None => im.uri.is_none(),
    }) {
        return Err("missing glTF image source or MIME type".into());
    }
    let doc = Document::from_json(root).map_err(|e| e.to_string())?;
    Ok((doc, parsed.blob))
}

fn slice<'a>(buffers: &'a [Vec<u8>], view: &View<'_>) -> Result<&'a [u8], String> {
    let start = view.offset();
    buffers
        .get(view.buffer().index())
        .and_then(|b| b.get(start..start.saturating_add(view.length())))
        .ok_or_else(|| "glTF view outside binary data".to_owned())
}

fn check_span(view: View<'_>, offset: usize, count: usize, size: usize) -> Result<(), String> {
    let stride = view.stride().unwrap_or(size);
    let last = stride.saturating_mul(count.saturating_sub(1));
    if count == 0
        || stride < size
        || offset.saturating_add(last).saturating_add(size) > view.length()
    {
        return Err("invalid glTF accessor range".into());
    }
    Ok(())
}

fn attribute(
    a: &Accessor<'_>,
    dim: Dimensions,
    types: &[DataType],
    count: usize,
) -> Result<(), String> {
    if a.dimensions() != dim || !types.contains(&a.data_type()) || a.count() != count {
        return Err("unexpected glTF accessor type or vertex count".into());
    }
    if let Some(view) = a.view() {
        check_span(view, a.offset(), count, a.size())?;
    }
    if let Some(sp) = a.sparse() {
        if sp.count() > count {
            return Err("oversized sparse accessor".into());
        }
        let i = sp.indices();
        let v = sp.values();
        check_span(i.view(), i.offset(), sp.count(), i.index_type().size())?;
        check_span(v.view(), v.offset(), sp.count(), a.size())?;
    }
    Ok(())
}

fn triangle_list(indices: Vec<u32>, mode: Mode) -> Vec<u32> {
    if mode == Mode::Triangles {
        return indices;
    }
    let mut out = Vec::with_capacity((indices.len() - 2) * 3);
    for i in 2..indices.len() {
        let a = indices[i - 2];
        let b = indices[i - 1];
        let c = indices[i];
        out.extend(if mode == Mode::TriangleFan {
            [indices[0], b, c]
        } else if i % 2 == 0 {
            [a, b, c]
        } else {
            [b, a, c]
        });
    }
    out
}

fn append(
    parts: &mut Vec<Part>,
    mesh: gltf::Mesh<'_>,
    transform: Mat4,
    buffers: &[Vec<u8>],
    assets: &mut Assets<'_>,
) -> Result<(), String> {
    use DataType::{F32, U8, U16, U32};
    for p in mesh.primitives() {
        let mode = p.mode();
        let pos = p
            .get(&Semantic::Positions)
            .ok_or("missing glTF positions")?;
        let n = pos.count();
        let count = p.indices().map_or(n, |a| a.count());
        let indices_len = match mode {
            Mode::Triangles => count,
            Mode::TriangleFan | Mode::TriangleStrip => count.saturating_sub(2).saturating_mul(3),
            _ => continue,
        };
        let normals = p.get(&Semantic::Normals);
        assets.reserve(n, indices_len, normals.is_none())?;
        attribute(&pos, Dimensions::Vec3, &[F32], n)?;
        if let Some(index) = p.indices() {
            attribute(&index, Dimensions::Scalar, &[U8, U16, U32], count)?;
        }
        if let Some(norm) = &normals {
            attribute(norm, Dimensions::Vec3, &[F32], n)?;
        }
        let material = p.material().pbr_metallic_roughness();
        let info = material.base_color_texture();
        let set = info.as_ref().map_or(0, |t| t.tex_coord());
        let uv = p.get(&Semantic::TexCoords(set));
        if let Some(coords) = &uv {
            attribute(coords, Dimensions::Vec2, &[U8, U16, F32], n)?;
        } else if info.is_some() {
            return Err("material references missing texture coordinates".into());
        }
        let reader = p.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let indices = match reader.read_indices() {
            Some(it) => it.into_u32().collect(),
            None if p.indices().is_none() => (0..n as u32).collect(),
            None => return Err("missing glTF indices".into()),
        };
        let positions = reader.read_positions().ok_or("invalid glTF positions")?;
        let mut vertices: Vec<_> = positions
            .map(|position| Vertex {
                position,
                normal: [0.; 3],
                uv: [0.; 2],
            })
            .collect();
        if normals.is_some() {
            let items = reader.read_normals().ok_or("invalid glTF normals")?;
            for (v, x) in vertices.iter_mut().zip(items) {
                v.normal = x;
            }
        }
        if uv.is_some() {
            let items = reader
                .read_tex_coords(set)
                .ok_or("invalid glTF texture coordinates")?;
            for (v, x) in vertices.iter_mut().zip(items.into_f32()) {
                v.uv = x;
            }
        }
        let texture = if let Some(t) = info {
            Some(match t.texture().source().source() {
                gltf::image::Source::Uri { uri, .. } => {
                    let bytes = resource(assets, uri)?;
                    assets.texture(&bytes)?
                }
                gltf::image::Source::View { view, .. } => assets.texture(slice(buffers, &view)?)?,
            })
        } else {
            None
        };
        let part = Part {
            vertices,
            indices: triangle_list(indices, mode),
            color: material.base_color_factor(),
            texture,
        };
        parts.push(part.bake(transform, normals.is_none())?);
    }
    Ok(())
}

pub(super) fn load(source: &[u8], assets: &mut Assets<'_>) -> Result<Mesh, String> {
    let (doc, mut blob) = checked_document(source)?;
    let mut buffers = vec![];
    for b in doc.buffers() {
        let mut bytes = match b.source() {
            gltf::buffer::Source::Bin => blob.take().ok_or("missing GLB binary chunk")?,
            gltf::buffer::Source::Uri(uri) => resource(assets, uri)?,
        };
        if bytes.len() < b.length() {
            return Err("short glTF buffer".into());
        }
        bytes.truncate(b.length());
        buffers.push(bytes);
    }
    for view in doc.views() {
        slice(&buffers, &view)?;
    }
    let mut parts = vec![];
    let mut stack = Vec::new();
    let mut visited = vec![false; doc.nodes().len()];
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        stack.extend(scene.nodes().map(|node| (node, Mat4::IDENTITY)));
    } else if visited.is_empty() {
        for mesh in doc.meshes() {
            append(&mut parts, mesh, Mat4::IDENTITY, &buffers, assets)?;
        }
    } else {
        let mut child = vec![false; visited.len()];
        for node in doc.nodes() {
            for sub in node.children() {
                child[sub.index()] = true;
            }
        }
        stack.extend(
            doc.nodes()
                .filter(|n| !child[n.index()])
                .map(|n| (n, Mat4::IDENTITY)),
        );
    }
    while let Some((node, parent)) = stack.pop() {
        if std::mem::replace(&mut visited[node.index()], true) {
            return Err("cyclic or shared glTF node".into());
        }
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        if let Some(mesh) = node.mesh() {
            append(&mut parts, mesh, world, &buffers, assets)?;
        }
        stack.extend(node.children().map(|child| (child, world)));
    }
    Ok(Mesh { parts })
}
