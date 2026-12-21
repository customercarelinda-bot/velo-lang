//! Regenerate the original pixel art and pickup chime of the bundle sample.
//! cargo run -p velo-cli --no-default-features --example game_art
use image::{Rgba, RgbaImage};
use std::{io::Write, path::PathBuf};

fn color(c: u32) -> Rgba<u8> {
    Rgba((c << 8 | 255).to_be_bytes())
}
fn mix(a: u32, b: u32, t: f32) -> Rgba<u8> {
    let a = color(a);
    let b = color(b);
    Rgba(std::array::from_fn(|i| {
        (a[i] as f32 * (1. - t) + b[i] as f32 * t) as u8
    }))
}
fn main() -> std::io::Result<()> {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/games/07_star_ferry/assets");
    std::fs::create_dir_all(&root)?;
    let mut seed = 774u32;
    let mut roll = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % n
    };
    let mut sky = RgbaImage::from_fn(320, 180, |x, y| {
        let d = ((x as f32 - 233.).powi(2) + (y as f32 - 79.).powi(2)).sqrt();
        if d < 44. && (y < 80 || (y - 80) % 7 > (y - 80) / 12) {
            return mix(0xfff9b8, 0xff875d, (y as f32 - 34.) / 90.);
        }
        let stops = [
            (0, 0x111837),
            (34, 0x363065),
            (63, 0x7e5188),
            (91, 0xed7787),
            (114, 0xffb275),
            (179, 0x7a6385),
        ];
        for pair in stops.windows(2) {
            let [(y1, c1), (y2, c2)] = [pair[0], pair[1]];
            if y <= y2 {
                return mix(c1, c2, (y - y1) as f32 / (y2 - y1) as f32);
            }
        }
        unreachable!()
    });
    for _ in 0..155 {
        let (x, y) = (1 + roll(318), 1 + roll(68));
        if x.abs_diff(233) < 44 && y > 35 {
            continue;
        }
        if roll(12) == 0 {
            for (a, b) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                sky.put_pixel(a, b, color(0xae93c4))
            }
        }
        sky.put_pixel(x, y, color(if roll(4) == 0 { 0xffefbc } else { 0x9587bb }));
    }
    for _ in 0..22 {
        let (x, y) = (roll(320), 49 + roll(53));
        let c = if y < 68 { 0x965788 } else { 0xffac98 };
        for _ in 0..6 {
            let i = x + roll(39);
            let j = y + roll(5);
            for k in i..(i + roll(27)).min(320) {
                sky.put_pixel(k, j, color(c))
            }
        }
    }
    for (layer, base, lit, shade) in [
        (0, 101, 0xc37189, 0x955887),
        (1, 109, 0x955684, 0x623f76),
        (2, 127, 0x5f3970, 0x312756),
    ] {
        let mut x = 0;
        while x < 320 {
            let width = 26 + roll(64);
            let height = 9 + roll(20);
            for k in 0..width.min(320 - x) {
                let h = height * (width / 2).saturating_sub(k.abs_diff(width / 2)) / (width / 2);
                let y = base - h + roll(3);
                for j in y..180 {
                    let light = k > width / 2 && k - width / 2 > (j - y) / 2 + roll(4);
                    let p = color(if light { lit } else { shade });
                    let old = sky.get_pixel(x + k, j);
                    if layer == 0 || *old != color(lit) {
                        sky.put_pixel(x + k, j, p)
                    }
                }
            }
            x += width - 9;
        }
    }
    for x in 0u32..320 {
        for y in 126..180 {
            let t = (y - 126) as f32 / 54.;
            sky.put_pixel(x, y, mix(0xdf769a, 0x281f57, t.sqrt()));
        }
    }
    for _ in 0..235 {
        let (x, y) = (roll(320), 128 + roll(51));
        for k in x..(x + roll(27)).min(320) {
            sky.put_pixel(k, y, color(if y > 150 { 0x382961 } else { 0x844a80 }))
        }
    }
    // Narrow, broken reflections directly below the sun.
    for y in 126..180 {
        let width = 5 + (180 - y) / 3;
        for _ in 0..3 {
            let start = 233 + roll(width * 2) - width;
            let len = 1 + roll(width);
            for x in start..start + len {
                sky.put_pixel(x, y, mix(0xffd78d, 0xff8190, (y - 126) as f32 / 54.))
            }
        }
    }
    for (start, end) in [(0, 134), (244, 320)] {
        for x in start..end {
            let top = if x < 134 {
                112 + x / 2
            } else {
                125 + (319 - x) * 3 / 4
            };
            for y in top + roll(4)..180 {
                sky.put_pixel(x, y, color(0x191939))
            }
        }
    }
    for (x, y) in [(12, 96), (31, 82), (54, 115), (310, 103)] {
        for i in x..x + 5 {
            for j in y..155 {
                sky.put_pixel(i, j, color(0x191939))
            }
        }
        for j in y - 7..y {
            sky.put_pixel(x + 2, j, color(0x191939))
        }
        for j in y + 4..y + 19 {
            if j % 3 == 0 {
                sky.put_pixel(x + 3, j, color(0xf99b67))
            }
        }
        sky.put_pixel(x + 2, y - 7, color(0xffce8a))
    }
    sky.save(root.join("twilight.png")).unwrap();
    let rows = [
        "      ####",
        "      #oog##       ####",
        "      ##ooog##   ##wwwc##",
        "       #woooog###wcccbnnn##",
        "   ######wwwwwwwwwnnnnnnnnw###",
        "  #cccbnnnwwwwwwwwwwwwwwwwwwww##",
        "  #bbbnnnnnoooooooooooorrrrrrrr#",
        "   ######bbbbbbbbbbbbbbbbbbbb##",
        "        #####ggggggg#########",
        "         #ooooooog##",
        "       ##ooooog###",
        "      #wwwgg###",
        "      ######",
    ];
    let mut craft = RgbaImage::new(34, 13);
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let c = match ch {
                b'#' => 0x161632,
                b'o' => 0xff7539,
                b'g' => 0xffc454,
                b'r' => 0xd23644,
                b'w' => 0xfff3d8,
                b'n' => 0x273361,
                b'c' => 0x82fff8,
                b'b' => 0x426498,
                _ => continue,
            };
            craft.put_pixel(x as u32, y as u32, color(c));
        }
    }
    craft.save(root.join("skiff.png")).unwrap();
    let mut f = std::fs::File::create(root.join("pulse.wav"))?;
    let n = 13230u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + 2 * n).to_le_bytes())?;
    f.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
    for v in [44100u32, 88200] {
        f.write_all(&v.to_le_bytes())?
    }
    f.write_all(b"\x02\0\x10\0data")?;
    f.write_all(&(2 * n).to_le_bytes())?;
    for i in 0..n {
        let mut value = 0.;
        for (start, freq) in [(0., 659.25), (0.055, 987.77), (0.11, 1318.51)] {
            let t = i as f32 / 44100. - start;
            if t >= 0. {
                value +=
                    (t * freq * std::f32::consts::TAU).sin() * (t * 500.).min(1.) * (-21. * t).exp()
            }
        }
        f.write_all(&((value * 12500.) as i16).to_le_bytes())?
    }
    Ok(())
}
