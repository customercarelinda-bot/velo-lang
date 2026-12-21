use super::*;
use std::{fs, path::PathBuf};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "velo-img-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for entry in fs::read_dir(&self.0).unwrap().flatten() {
            let _ = fs::remove_file(entry.path());
        }
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn refuses_bad_geometry_before_allocating_or_mutating() {
    assert!(Image::new(0, 1, 0).is_err());
    assert!(Image::new(u32::MAX, 2, 0).is_err());
    assert!(Image::new(MAX_SIDE, MAX_SIDE, 0).is_err());
    let mut img = Image::new(4, 2, 0x12345678).unwrap();
    assert!(img.crop(1, 0, 4, 2).is_err());
    assert!(img.get_pixel(4, 0).is_err());
    assert!(img.set_pixel(0, 2, 0).is_err());
    assert!(img.resize(4, 5, "??").is_err());
    assert!(img.split_grid(3, 2).is_err());
    assert!(img.split_grid(0, 0).is_err());
    assert!(img.split_grid(u32::MAX, u32::MAX).is_err());
    assert!(img.pixelate(0).is_err());
    assert!(img.blur(f32::NAN).is_err());
    assert!(img.rotate(f64::INFINITY).is_err());
    assert!(img.contrast(-101.).is_err());
    assert!(Image::pack_spritesheet(&[], 0).is_err());
    assert!(Image::pack_spritesheet(std::slice::from_ref(&img), MAX_SIDE).is_err());
    assert!(Image::save_ico(&img, "", &[16, 0]).is_err());
    assert_eq!(img.get_pixel(0, 0).unwrap(), 0x12345678);
    assert_eq!(img.pixels.dimensions(), (4, 2));
}

#[test]
fn rgba_and_transparency_survive_color_operations() {
    assert_eq!(hex("#f80").unwrap(), 0xff8800ff);
    assert_eq!(hex("abcd").unwrap(), 0xaabbccdd);
    assert_eq!(hex("10203040").unwrap(), 0x10203040);
    assert!(hex("文").is_err());
    assert!(hex("#gggggg").is_err());
    let mut img = Image::new(3, 1, 0x12345678).unwrap();
    let snapshot = img.clone();
    img.invert();
    assert_eq!(img.get_pixel(0, 0).unwrap(), 0xedcba978);
    img.brightness(8);
    assert_eq!(img.get_pixel(0, 0).unwrap(), 0xf5d3b178);
    img.contrast(-100.).unwrap();
    assert_eq!(img.get_pixel(0, 0).unwrap(), 0x80808078);
    assert_eq!(snapshot.get_pixel(0, 0).unwrap(), 0x12345678);
    img.set_pixel(0, 0, 0xff0000ff).unwrap();
    img.set_pixel(1, 0, 0x00fe00ff).unwrap();
    img.remove_color("#00ff00", 1).unwrap();
    img.pixelate(2).unwrap();
    assert_eq!(img.get_pixel(0, 0).unwrap(), 0xff000080);
    assert_eq!(img.get_pixel(1, 0).unwrap(), 0xff000080);
    assert_eq!(img.get_pixel(2, 0).unwrap(), 0x80808078);
}

#[test]
fn filtered_sprites_do_not_leak_key_color() {
    let mut img = Image::new(2, 1, 0x00ff00ff).unwrap();
    img.set_pixel(0, 0, 0xff0000ff).unwrap();
    img.remove_color("#00ff00", 0).unwrap();
    img.resize(3, 1, "bilinear").unwrap();
    let center = img.get_pixel(1, 0).unwrap();
    assert_eq!(center >> 8, 0xff0000);
    assert!((127..=128).contains(&(center & 255)));
}

#[test]
fn packed_frames_are_disjoint_exact_and_indexed_by_input_order() {
    let images = [(9, 11), (6, 20), (12, 5), (3, 14), (1, 1), (19, 6)]
        .into_iter()
        .enumerate()
        .map(|(n, (w, h))| Image::new(w, h, 0x120000ff + n as u32 * 256).unwrap())
        .collect::<Vec<_>>();
    let atlas = Image::pack_spritesheet(&images, 2).unwrap();
    let metadata: serde_json::Value = serde_json::from_str(atlas.frames_json()).unwrap();
    let frames = metadata["frames"].as_array().unwrap();
    assert_eq!(frames.len(), images.len());
    let mut occupied = std::collections::HashSet::new();
    for (n, (frame, source)) in frames.iter().zip(images).enumerate() {
        assert_eq!(frame["index"], n);
        let coord = |key: &str| frame[key].as_u64().unwrap() as u32;
        let (x, y, w, h) = (coord("x"), coord("y"), coord("w"), coord("h"));
        assert_eq!((w, h), source.pixels.dimensions());
        assert!(x >= 2 && y >= 2 && x + w + 2 <= atlas.width() && y + h + 2 <= atlas.height());
        for i in x..x + w + 2 {
            for j in y..y + h + 2 {
                assert!(occupied.insert((i, j)));
                let expected = if i < x + w && j < y + h {
                    source.get_pixel(i - x, j - y).unwrap()
                } else {
                    0
                };
                assert_eq!(atlas.get_pixel(i, j).unwrap(), expected);
            }
        }
    }
}

#[test]
fn font_and_self_contained_svg_render_without_system_resources() {
    let tmp = Scratch::new();
    let path = tmp.file("图.svg");
    fs::write(&path,r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000" opacity="0.5"/></svg>"##).unwrap();
    let mut img = Image::from_svg(&path, 120, 40).unwrap();
    let c = img.get_pixel(0, 0).unwrap();
    assert_eq!(c >> 8, 0xff0000);
    assert!((127..=128).contains(&(c & 255)));
    img.draw_text("Velo 你好", 0, 0, 20, 0xffffffff, "")
        .unwrap();
    assert!(img.pixels.pixels().any(|p| p[1] > 0));
    assert!(
        img.pixels
            .enumerate_pixels()
            .any(|(x, _, p)| x > 50 && p[1] > 0)
    );
    fs::write(&path, "malformed").unwrap();
    assert!(Image::from_svg(&path, 100, 100).is_err());
    assert!(Image::open(&path).is_err());
}
