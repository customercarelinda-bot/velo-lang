//! Read the very same renderer used by Display, including the 2D overlay.
use super::*;
use crate::d3::{Camera, Draw, Light, mesh::Mesh};
use glam::{Mat4, Vec3};
use image::{Rgba, RgbaImage};

const CENTER: usize = (H / 2 * W + W / 2) as usize;
const RED: [f32; 4] = [1., 0., 0., 1.];
const GREEN: [f32; 4] = [0., 1., 0., 1.];
fn draw(mesh: usize, transform: Mat4, color: [f32; 4]) -> Draw {
    Draw {
        mesh,
        transform,
        color,
        grid: 0.,
    }
}
fn camera(eye: Vec3) -> Camera {
    Camera::new(eye, Vec3::ZERO, 1., 0.1, 40.).unwrap()
}
#[test]
fn readback_depth_shadows_sky_fog_material_lights_and_hud() {
    let instance = wgpu::Instance::default();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    })) else {
        eprintln!("No wgpu adapter. The 3D WGSL validation test runs independently.");
        return;
    };
    let info = adapter.get_info();
    eprintln!("VeloPlay 3D readback on {} ({:?})", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
        required_limits: Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let mut renderer = Renderer::new(&device, &queue);
    let mut frame = |g: &mut Graphics| readback(&device, &queue, &mut renderer, g);
    let mut g = Graphics::default();
    g.resize(W, H);
    g.d3.sun_color = Vec3::ZERO;
    g.d3.ambient = Vec3::ONE;
    g.d3.density = 0.;
    g.d3.shadows = false;
    g.d3.sky_top = Vec3::Z;
    g.d3.sky_bottom = Vec3::Z;
    let cube = g.d3.primitive(0).unwrap();
    let plane = g.d3.primitive(2).unwrap();
    let camera_front = camera(Vec3::Z * 5.);
    let camera_top = camera(Vec3::Y * 5.);
    g.d3.camera = Some(camera_front);
    let near = draw(cube, Mat4::IDENTITY, RED);
    // The second instance is farther away and larger, sharing one indexed draw.
    g.d3.draws.push(near);
    g.d3.draws.push(draw(
        cube,
        Mat4::from_translation(Vec3::NEG_Z * 2.) * Mat4::from_scale(Vec3::splat(3.)),
        GREEN,
    ));
    let texture = g.target(1, 1).unwrap();
    g.set_target(texture).unwrap();
    g.clear([1.; 4]);
    g.set_target(0).unwrap();
    g.clear([0., 1., 1., 1.]);
    quad(
        &mut g,
        Material {
            texture,
            ..Material::default()
        },
        vec2(126., 98.),
        Vec2::splat(4.),
        0xffffffff,
    );
    let pixels = frame(&mut g);
    assert_eq!(
        pixels[CENTER], [255; 4],
        "the HUD is painted after the 3D pass"
    );
    assert_eq!(
        pixels[CENTER + 10],
        [255, 0, 0, 255],
        "near cube occludes the farther cube"
    );
    assert_eq!(pixels[CENTER + 33], [0, 255, 0, 255]);
    assert_eq!(pixels[0], [0, 0, 255, 255], "sky survives a Canvas clear");
    assert!(g.d3.camera.is_none() && g.d3.draws.is_empty());

    // An upside-down plane exposes only its back face.
    g.d3.camera = Some(camera_top);
    g.d3.draws.push(draw(
        plane,
        Mat4::from_rotation_x(std::f32::consts::PI),
        RED,
    ));
    assert_eq!(frame(&mut g)[CENTER], [0, 0, 255, 255], "backface culling");
    g.d3.camera = Some(camera_top);
    g.d3.draws
        .push(draw(plane, Mat4::from_scale(Vec3::new(-1., 1., 1.)), GREEN));
    assert_eq!(
        frame(&mut g)[CENTER],
        [0, 255, 0, 255],
        "mirrored geometry preserves front faces"
    );

    // A cutout lets the sky show through. The next material is sRGB green.
    for (texel, want) in [
        ([255, 0, 0, 0], [0, 0, 255, 255]),
        ([0, 135, 0, 255], [0, 135, 0, 255]),
    ] {
        let mut model = Mesh::cube();
        model.parts[0].texture = Some(RgbaImage::from_pixel(2, 2, Rgba(texel)));
        let id = g.d3.meshes.len();
        g.d3.meshes.push(model);
        g.d3.camera = Some(camera_front);
        g.d3.draws.push(draw(id, Mat4::IDENTITY, [1.; 4]));
        let center = frame(&mut g)[CENTER];
        assert!(
            center
                .into_iter()
                .zip(want)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{center:?}"
        );
    }
    // An equirectangular map with a pure red panorama at every angle.
    g.d3.sky = Some(RgbaImage::from_pixel(8, 4, Rgba([255, 0, 0, 255])));
    g.d3.sky_revision += 1;
    g.d3.camera = Some(camera_front);
    g.post(3, 1.).unwrap();
    let [r, green, b, _] = frame(&mut g)[CENTER];
    assert!(
        r == green && green == b && (124..=130).contains(&r),
        "post effect sees the panorama"
    );
    g.d3.sky = None;
    g.d3.sky_revision += 1;
    g.d3.ambient = Vec3::ZERO;
    g.d3.camera = Some(camera_front);
    g.d3.draws.push(near);
    let lamp = Light {
        position: Vec3::Z * 2.,
        color: Vec3::X * 0.4,
        range: 4.,
    };
    g.d3.point(lamp).unwrap();
    let px = frame(&mut g)[CENTER];
    assert!(
        px[0] > 100 && px[1] == 0 && px[2] == 0,
        "point light {px:?}"
    );
    g.d3.camera = Some(camera_front);
    g.d3.draws.push(near);
    assert_eq!(
        frame(&mut g)[CENTER],
        [0, 0, 0, 255],
        "frame-local lights must expire"
    );
    g.d3.fog = Vec3::Z;
    g.d3.density = 2.;
    g.d3.camera = Some(camera_front);
    g.d3.draws.push(near);
    assert_eq!(frame(&mut g)[CENTER], [0, 0, 255, 255], "distance fog");

    // An elevated block casts its silhouette onto the floor to the right.
    g.d3.density = 0.;
    g.d3.ambient = Vec3::splat(0.04);
    g.d3.sun = Vec3::new(1., -1., 0.).normalize();
    g.d3.sun_color = Vec3::splat(0.85);
    let floor = draw(plane, Mat4::from_scale(Vec3::splat(10.0)), [1.; 4]);
    let caster = draw(cube, Mat4::from_translation(Vec3::Y * 0.75), RED);
    let mut render_floor = |shadows, grid| {
        g.d3.camera = Some(camera_top);
        g.d3.shadows = shadows;
        g.d3.draws.extend([Draw { grid, ..floor }, caster]);
        frame(&mut g)
    };
    let plain = render_floor(false, 0.);
    let shaded = render_floor(true, 0.);
    let light = plain[CENTER + 36][0];
    let dark = shaded[CENTER + 36][0];
    assert!(
        light > 160 && dark < 100,
        "expected visible shadow, got {light} -> {dark}"
    );
    assert!(
        shaded[CENTER - 36][0].abs_diff(plain[CENTER - 36][0]) < 3,
        "unoccluded floor"
    );
    let grid = render_floor(false, 1.);
    assert!(grid != plain, "ground grid must change pixels");
}
