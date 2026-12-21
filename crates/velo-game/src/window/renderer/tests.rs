use super::*;
use glam::{Vec2, vec2};
mod d3;
#[cfg(not(target_arch = "wasm32"))]
mod soak;

// A whole row satisfies COPY_BYTES_PER_ROW_ALIGNMENT with no padding.
const W: u32 = 256;
const H: u32 = 200;
const SWAP: &str = "
    fn effect(uv: vec2f, color: vec4f, time: f32, amount: f32) -> vec4f {
        return mix(color, color.grba, amount);
    }";

#[test]
fn validate_all_wgsl_modes_even_without_a_device() {
    for id in 0..=CUSTOM {
        let wgsl = source(id, if id == CUSTOM { SWAP } else { IDENTITY });
        let module = naga::front::wgsl::parse_str(&wgsl)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&wgsl)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&wgsl)));
    }
    let mut g = Graphics::default();
    assert!(g.shader("fn effect() {}").is_err());
    assert_eq!(g.shader(SWAP).unwrap(), CUSTOM);
    assert_eq!(g.shader(SWAP).unwrap(), CUSTOM);
}

fn readback(d: &Device, q: &Queue, renderer: &mut Renderer, g: &mut Graphics) -> Vec<[u8; 4]> {
    let size = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let color = d.create_texture(&TextureDescriptor {
        label: Some("VeloPlay test screen"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = d.create_buffer(&BufferDescriptor {
        label: Some("VeloPlay readback"),
        size: u64::from(W * H * 4),
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = d.create_command_encoder(&Default::default());
    renderer
        .draw(
            d,
            q,
            &mut encoder,
            &color.create_view(&Default::default()),
            FORMAT,
            [W, H],
            g,
            Color::BLACK,
            0.,
        )
        .unwrap();
    encoder.copy_texture_to_buffer(
        color.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(W * 4),
                rows_per_image: None,
            },
        },
        size,
    );
    q.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(MapMode::Read, move |result| tx.send(result).unwrap());
    d.poll(PollType::Wait).unwrap();
    rx.recv().unwrap().unwrap();
    let pixels = bytemuck::cast_slice(&buffer.slice(..).get_mapped_range()).to_vec();
    buffer.unmap();
    g.finish();
    pixels
}

fn quad(g: &mut Graphics, material: Material, pos: Vec2, size: Vec2, color: u32) {
    g.sprite(material, pos, size, FULL, color, 1., 0., Vec2::ZERO, 1.)
        .unwrap();
}

#[test]
fn offscreen_50000_instances_blends_and_effects() {
    let mut g = Graphics::default();
    g.resize(W, H);
    let white = g.target(1, 1).unwrap();
    g.set_target(white).unwrap();
    g.clear([1.; 4]);
    let texture = g.target(W, H).unwrap();
    g.set_target(texture).unwrap();
    g.clear([0.; 4]);
    let ink = Material {
        texture: white,
        ..Default::default()
    };
    for i in 0..50_000 {
        let xy = vec2((i % W) as f32, (i / W) as f32);
        let tint = if i % 2 == 0 { 0xff0000ff } else { 0x00ff00ff };
        quad(&mut g, ink, xy, Vec2::ONE, tint);
    }
    assert_eq!(g.draw_calls(), 1);
    assert_eq!(g.batches[0].range, 0..50_000);
    g.set_target(0).unwrap();
    let screen = vec2(W as f32, H as f32);
    quad(
        &mut g,
        Material { texture, ..ink },
        Vec2::ZERO,
        screen,
        u32::MAX,
    );
    assert_eq!(g.draw_calls(), 2);

    let instance = wgpu::Instance::default();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    })) else {
        eprintln!("No wgpu adapter. Only CPU batch assertions and Naga validation available.");
        return;
    };
    let info = adapter.get_info();
    eprintln!("VeloPlay readback on {} ({:?})", info.name, info.backend);
    let (d, q) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
        required_limits: Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let mut renderer = Renderer::new(&d, &q);
    let pixels = readback(&d, &q, &mut renderer, &mut g);
    assert_eq!((g.last_draws, g.last_instances), (2, 50_001));
    for (i, &pixel) in pixels.iter().enumerate() {
        let expected = match i {
            50_000.. => [0, 0, 0, 255],
            i if i % 2 == 0 => [255, 0, 0, 255],
            _ => [0, 255, 0, 255],
        };
        assert_eq!(pixel, expected, "offscreen composite pixel {i}");
    }
    check_filtering(&d, &q, &mut renderer, &mut g, ink);

    // Half-transparent red sampled from a premultiplied offscreen target onto
    // opaque blue. Linear 0.5 encodes to approximately 188 on an sRGB target.
    g.set_target(texture).unwrap();
    g.clear([1., 0., 0., 0.5]);
    g.set_target(0).unwrap();
    g.clear([0., 0., 1., 1.]);
    for blend in 0..=2 {
        quad(
            &mut g,
            Material {
                texture,
                blend,
                ..ink
            },
            vec2(blend as f32, 0.),
            Vec2::ONE,
            u32::MAX,
        );
    }
    let custom = g.shader(SWAP).unwrap();
    quad(
        &mut g,
        Material {
            shader: custom,
            ..ink
        },
        vec2(3., 0.),
        Vec2::ONE,
        0xff0000ff,
    );
    let pixels = readback(&d, &q, &mut renderer, &mut g);
    let expected = [
        [188, 0, 188, 255],
        [188, 0, 255, 255],
        [0, 0, 188, 255],
        [0, 255, 0, 255],
    ];
    for (pixel, want) in pixels.iter().zip(expected) {
        assert!(
            pixel.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2),
            "{pixel:?} != {want:?}"
        );
    }

    // The left half is bright red, the right half is black. Test the same
    // frame for all full-screen modes, including the custom channel swap.
    for mode in 1..=custom {
        quad(&mut g, ink, Vec2::ZERO, vec2(128., H as f32), 0xff0000ff);
        g.post(mode, 1.).unwrap();
        let frame = readback(&d, &q, &mut renderer, &mut g);
        let at = |x: usize, y: usize| frame[y * W as usize + x];
        let [r, green, b, a] = at(16, 6);
        assert_eq!(a, 255);
        match mode {
            1 => {
                assert!(at(128, 6)[0] > 0, "bloom crosses bright edge");
                assert_eq!(at(144, 6)[0], 0, "bloom has finite reach");
            }
            2 => assert!(r.abs_diff(at(16, 7)[0]) > 20, "alternating CRT lines"),
            3 => assert!(r == green && green == b && (124..=130).contains(&r)),
            4 => assert_eq!(at(16, 6), [255; 4]),
            5 => {
                assert!(at(126, 6)[0] < 10);
                assert!(at(129, 21)[0] > 245);
            }
            CUSTOM => assert_eq!(at(16, 6), [0, 255, 0, 255]),
            _ => unreachable!(),
        }
    }

    // Read every edge of a centered 16:9 game on the 256x200 test surface.
    g.resize(1280, 720);
    g.clear([1., 0., 0., 1.]);
    let frame = readback(&d, &q, &mut renderer, &mut g);
    for (y, row) in frame.chunks(W as usize).enumerate() {
        let red = if (28..172).contains(&y) { 255 } else { 0 };
        assert!(row.iter().all(|p| *p == [red, 0, 0, 255]), "letterbox row {y}");
    }
}

fn check_filtering(
    d: &Device,
    q: &Queue,
    renderer: &mut Renderer,
    g: &mut Graphics,
    ink: Material,
) {
    // Paint a two-texel red/green sheet and magnify it, then isolate the
    // first cell and verify that linear filtering cannot bleed its neighbor.
    let sheet = g.target(2, 1).unwrap();
    g.set_target(sheet).unwrap();
    g.clear([1., 0., 0., 1.]);
    quad(g, ink, Vec2::X, Vec2::ONE, 0x00ff00ff);
    g.set_target(0).unwrap();
    let cell = crate::motion::grid(2, 1, 0, true, false).unwrap();
    for (y, uv) in [FULL, FULL, cell, [1., 0., -1., 1.]]
        .into_iter()
        .enumerate()
    {
        let m = Material {
            texture: sheet,
            linear: y != 0,
            ..ink
        };
        g.sprite(
            m,
            vec2(0., y as f32),
            vec2(W as f32, 1.),
            uv,
            u32::MAX,
            1.,
            0.,
            Vec2::ZERO,
            1.,
        )
        .unwrap();
    }
    let pixels = readback(d, q, renderer, g);
    let mut rows = pixels.chunks_exact(W as usize);
    let nearest = rows.next().unwrap();
    let linear = rows.next().unwrap();
    let cropped = rows.next().unwrap();
    let flipped = rows.next().unwrap();
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    assert_eq!((nearest[127], nearest[128]), (red, green));
    assert!(linear[127][0].abs_diff(188) < 4 && linear[127][1].abs_diff(188) < 4);
    assert!(cropped.iter().all(|&pixel| pixel == red));
    assert_eq!((flipped[0], flipped[W as usize - 1]), (green, red));
}
