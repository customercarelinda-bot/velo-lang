use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

fn check_geometry(mesh: &Mesh) {
    for part in &mesh.parts {
        assert_eq!(part.indices.len() % 3, 0);
        assert!(!part.indices.is_empty());
        for tri in part.indices.chunks_exact(3) {
            let corners = [tri[0], tri[1], tri[2]].map(|i| part.vertices[i as usize]);
            let [a, b, c] = corners.map(|v| Vec3::from(v.position));
            let winding = (b - a)
                .cross(c - a)
                .try_normalize()
                .expect("degenerate face");
            for v in corners {
                let n = Vec3::from(v.normal);
                assert!((n.length() - 1.).abs() < 1e-5);
                assert!(winding.dot(n) > 0.95, "{v:?} winding {winding}");
                assert!(v.uv.iter().all(|x| (0.0..=1.0).contains(x)));
            }
        }
    }
}

#[test]
fn primitives_have_unit_bounds_outward_winding_and_consistent_uvs() {
    for (mesh, faces, extent) in [
        (Mesh::cube(), 12, Vec3::ONE),
        (Mesh::sphere(), 960, Vec3::ONE),
        (Mesh::plane(), 2, Vec3::new(1., 0., 1.)),
        (Mesh::cylinder(), 128, Vec3::ONE),
    ] {
        check_geometry(&mesh);
        let p = &mesh.parts[0];
        assert_eq!(p.indices.len(), faces * 3);
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for v in &p.vertices {
            let x = Vec3::from(v.position);
            let n = Vec3::from(v.normal);
            if extent.y > 0. {
                assert!(x.dot(n) > 0.)
            } else {
                assert_eq!(n, Vec3::Y)
            }
            lo = lo.min(x);
            hi = hi.max(x);
        }
        assert!(lo.distance(-extent * 0.5) < 1e-5 && hi.distance(extent * 0.5) < 1e-5);
    }
}

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "velo-models-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn put(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn png() -> Vec<u8> {
    let image = RgbaImage::from_pixel(1, 1, Rgba([24, 192, 224, 255]));
    let mut buf = Cursor::new(Vec::new());
    image.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

const TRI: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 1\nvt 1 1\nvt 0 0\nf 1/1 2/2 3/3\n";

#[test]
fn obj_mtl_texture_is_relative_to_the_mtl_and_v_points_down() {
    let dir = Folder::new();
    fs::create_dir(dir.0.join("materials")).unwrap();
    dir.put("materials/paint.png", png());
    dir.put(
        "materials/surface.mtl",
        "newmtl cyan\nKd 1.0 0.0 1.0\nmap_Kd paint.png\n",
    );
    let source = dir.put(
        "ship.OBJ",
        format!("mtllib materials/surface.mtl\nusemtl cyan\n{TRI}"),
    );
    let mesh = Mesh::load(&source).unwrap();
    check_geometry(&mesh);
    let p = &mesh.parts[0];
    assert_eq!(
        p.texture.as_ref().unwrap().get_pixel(0, 0).0,
        [24, 192, 224, 255]
    );
    assert_eq!(p.color, [1., 0., 1., 1.]);
    assert_eq!(p.vertices[0].uv, [0., 0.]);
}

fn triangle_scene() -> (Value, Vec<u8>) {
    // Tightly packed triangle, UV stream, then u16 indices and two padding bytes.
    let mut data: Vec<u8> = [
        0_f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect();
    data.extend([0, 0, 1, 0, 2, 0, 0, 0]);
    let scene = json!({
        "asset":{"version":"2.0"},
        "scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"translation":[4,5,6],"children":[1]},{"scale":[-2,1,1],"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2,"material":0}]}],
        "buffers":[{"byteLength":data.len()}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24},{"buffer":0,"byteOffset":60,"byteLength":6}],
        "accessors":[
            {"bufferView":0,"count":3,"componentType":5126,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"count":3,"componentType":5126,"type":"VEC2"},
            {"bufferView":2,"count":3,"componentType":5123,"type":"SCALAR"}
        ],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0.5,1,1],"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0}],
        "images":[{"uri":format!("data:image/png;base64,{}",STANDARD.encode(png()))}]
    });
    (scene, data)
}

fn check_scene(mesh: Mesh) {
    check_geometry(&mesh);
    let p = &mesh.parts[0];
    assert_eq!(p.color, [1., 0.5, 1., 1.]);
    assert_eq!(
        p.texture.as_ref().unwrap().get_pixel(0, 0).0,
        [24, 192, 224, 255]
    );
    assert_eq!(p.vertices[0].normal, [0., 0., 1.]);
    let v = p.vertices.iter().find(|v| v.uv == [1., 0.]).unwrap();
    assert_eq!(v.position, [2., 5., 6.]);
}
#[test]
fn gltf_supports_embedded_and_percent_escaped_local_assets() {
    let dir = Folder::new();
    let (mut json, data) = triangle_scene();
    json["buffers"][0]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&data)
    ));
    check_scene(Mesh::load(&dir.put("one.gltf", json.to_string())).unwrap());
    dir.put("my data.bin", data);
    dir.put("color.png", png());
    json["buffers"][0]["uri"] = json!("my%20data.bin");
    json["images"][0]["uri"] = json!("color.png");
    check_scene(Mesh::load(&dir.put("two.gltf", json.to_string())).unwrap());
}

fn chunk(data: &mut Vec<u8>, tag: &[u8; 4], mut bytes: Vec<u8>, fill: u8) {
    bytes.resize(bytes.len().next_multiple_of(4), fill);
    data.extend((bytes.len() as u32).to_le_bytes());
    data.extend(tag);
    data.extend(bytes);
}
#[test]
fn glb_embedded_buffer_view_texture_and_reflected_hierarchy() {
    let dir = Folder::new();
    let (mut json, mut data) = triangle_scene();
    let pixels = png();
    json["images"][0] = json!({"mimeType":"image/png","bufferView":3});
    json["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":data.len(),"byteLength":pixels.len()}));
    data.extend(pixels);
    json["buffers"][0]["byteLength"] = json!(data.len());
    let mut file = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
    chunk(&mut file, b"JSON", json.to_string().into_bytes(), b' ');
    chunk(&mut file, b"BIN\0", data, 0);
    let len = file.len() as u32;
    file[8..12].copy_from_slice(&len.to_le_bytes());
    check_scene(Mesh::load(&dir.put("robot.glb", file)).unwrap());
}

#[test]
fn normals_use_inverse_transpose_when_nonuniform_scale_mirrors_a_mesh() {
    let dir = Folder::new();
    let (mut scene, mut bytes) = triangle_scene();
    // Tilt the first edge along z before reflecting and stretching it in x.
    bytes[20..24].copy_from_slice(&1.0f32.to_le_bytes());
    scene["accessors"][0]["max"] = json!([1, 1, 1]);
    let n = Vec3::new(-1., 0., 1.).normalize();
    scene["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":bytes.len(),"byteLength":36}));
    scene["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView":3,"count":3,"componentType":5126,"type":"VEC3"}));
    scene["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(3);
    for _ in 0..3 {
        bytes.extend(n.to_array().into_iter().flat_map(f32::to_le_bytes));
    }
    scene["buffers"][0] = json!({"uri":"mesh.bin","byteLength":bytes.len()});
    dir.put("mesh.bin", bytes);
    let model = Mesh::load(&dir.put("tilted.gltf", scene.to_string())).unwrap();
    check_geometry(&model);
    let normal = Vec3::from(model.parts[0].vertices[0].normal);
    assert!(normal.distance(Vec3::new(0.5, 0., 1.).normalize()) < 1e-6);
}

#[test]
fn invalid_geometry_and_external_resource_escapes_return_errors() {
    let dir = Folder::new();
    let (mut json, data) = triangle_scene();
    let mut corrupt = data.clone();
    corrupt[64] = 13;
    dir.put("data.bin", &corrupt);
    json["buffers"][0]["uri"] = json!("data.bin");
    assert!(Mesh::load(&dir.put("wrong-index.gltf", json.to_string())).is_err());
    dir.put("data.bin", &data);
    json["nodes"][1]["children"] = json!([0]);
    assert!(Mesh::load(&dir.put("cyclic.gltf", json.to_string())).is_err());
    json["nodes"][1].as_object_mut().unwrap().remove("children");
    json["accessors"][0]["count"] = json!(999999999);
    assert!(Mesh::load(&dir.put("wrong-offset.gltf", json.to_string())).is_err());
    json["accessors"][0]["count"] = json!(3);
    fs::create_dir(dir.0.join("inside")).unwrap();
    for uri in [
        "../data.bin",
        "%2E%2E/data.bin",
        "file:///data.bin",
        "https://example.invalid/data.bin",
    ] {
        json["buffers"][0]["uri"] = json!(uri);
        assert!(Mesh::load(&dir.put("inside/blocked.gltf", json.to_string())).is_err());
    }
    let file = dir.put("empty.obj", "# nothing to render");
    assert!(Mesh::load(&file).is_err());
    assert!(Mesh::load(&dir.put("broken.glb", b"glTF\x02\0\0\0\0\0\0\0")).is_err());
    json["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(99);
    assert!(Mesh::load(&dir.put("bad-position.gltf", json.to_string())).is_err());
}
