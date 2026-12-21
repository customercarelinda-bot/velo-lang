//! cargo run -p velo-cli --example export_icons [-- --normalize-sources]

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::png::PngEncoder;
use image::imageops::{FilterType, resize};
use image::{ExtendedColorType::Rgba8, ImageEncoder, Rgba, Rgba32FImage, RgbaImage};
use std::{env, error::Error, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIZES: [u32; 5] = [16, 32, 64, 128, 256];

// 以文件图标为原型手工简化。左右竖边落在 16 像素网格上，避免细描边。
const FILE_ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
  <title>Velo</title>
  <path fill="#007BFF" d="M32 1 60 17V47L32 63 4 47V17Z"/>
  <path fill="#050B40" d="M32 5 56 19V45L32 59 8 45V19Z"/>
  <path fill="#0052FF" d="M17 33 25 47.6 32 44V38Z"/>
  <path fill="#00EFF5" d="M8 19C17 18 22 22 26 30L21.5 29.5Q28 38.5 32 41L30 42.5C25 42 19.5 38 17 34Q11.5 24 8 19Z"/>
  <path fill="#FFCA05" d="M25 47.6C35 42 37 16 56 19 48 27 34 51 32 59Z"/>
</svg>
"##;

// 生成图中的近透明噪点不参与边界计算，保留其余抗锯齿过渡。
const ALPHA_FLOOR: u8 = 8;

/// 以可见轮廓确定边界，等比居中到方形画布。
fn square(src: &RgbaImage) -> Result<Rgba32FImage> {
    let (mut left, mut top) = src.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, px) in src.enumerate_pixels() {
        if px[3] >= ALPHA_FLOOR {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right == 0 {
        return Err("图标没有可见像素".into());
    }
    let (w, h) = (right - left, bottom - top);
    let side = w.max(h);
    let edge = side + 2 * side.div_ceil(64);
    let mut canvas = Rgba32FImage::new(edge, edge);

    // 在线性 RGB 中预乘透明度，避免透明边缘的隐藏颜色渗入小图。
    let linear: [f32; 256] = std::array::from_fn(|v| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    for y in 0..h {
        for x in 0..w {
            let px = src.get_pixel(left + x, top + y);
            let a = match px[3] {
                0..ALPHA_FLOOR => continue,
                248..=255 => 1.0,
                value => f32::from(value) / 255.0,
            };
            let rgb = |i: usize| linear[px[i] as usize] * a;
            canvas.put_pixel(
                (edge - w) / 2 + x,
                (edge - h) / 2 + y,
                Rgba([rgb(0), rgb(1), rgb(2), a]),
            );
        }
    }
    Ok(canvas)
}

fn render(src: &Rgba32FImage, size: u32) -> RgbaImage {
    // 对小图按像素覆盖面积取均值，避免高对比边界处的 Lanczos 振铃。
    let small = if size <= 32 && src.width() >= 4 * size {
        let edge = |i| (i * src.width() + size / 2) / size;
        Rgba32FImage::from_fn(size, size, |x, y| {
            let mut sum = [0.0; 4];
            let mut count = 0;
            for sy in edge(y)..edge(y + 1) {
                for sx in edge(x)..edge(x + 1) {
                    for (channel, value) in sum.iter_mut().zip(src[(sx, sy)].0) {
                        *channel += value;
                    }
                    count += 1;
                }
            }
            Rgba(sum.map(|v| v / count as f32))
        })
    } else {
        resize(src, size, size, FilterType::Lanczos3)
    };
    RgbaImage::from_fn(size, size, |x, y| {
        let [r, g, b, a] = small[(x, y)].0;
        let alpha = (a * 255.0).round() as u8;
        if alpha < ALPHA_FLOOR {
            return Rgba([0; 4]);
        }
        let srgb = |v: f32| {
            let c = (v / a).clamp(0.0, 1.0);
            let encoded = if c <= 0.0031308 {
                12.92 * c
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (encoded * 255.0).round() as u8
        };
        Rgba([srgb(r), srgb(g), srgb(b), alpha])
    })
}

/// ICO 中嵌入与独立 PNG 完全相同的五帧。
fn encode(src: &Rgba32FImage) -> Result<(Vec<Vec<u8>>, Vec<u8>)> {
    let mut pngs = Vec::new();
    for size in SIZES {
        let mut png = Vec::new();
        let img = render(src, size);
        PngEncoder::new(&mut png).write_image(&img, size, size, Rgba8)?;
        pngs.push(png);
    }
    let mut frames = Vec::new();
    for (size, png) in SIZES.into_iter().zip(&pngs) {
        frames.push(IcoFrame::with_encoded(png.as_slice(), size, size, Rgba8)?);
    }
    let mut ico = Vec::new();
    IcoEncoder::new(&mut ico).encode_images(&frames)?;
    Ok((pngs, ico))
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let normalize = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--normalize-sources"), None) => true,
        _ => return Err("用法：export_icons [--normalize-sources]".into()),
    };
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    fs::create_dir_all(icons.join("png"))?;
    for (stem, file) in [
        ("velo-logo", "velo-logo-master.png"),
        ("velo-file-icon", "velo-file-icon.png"),
    ] {
        let path = icons.join(file);
        let mut src = image::open(&path)
            .map_err(|err| format!("{file} 读取失败，{err}"))?
            .into_rgba8();
        if normalize && src.dimensions() != (1024, 1024) {
            src = render(&square(&src)?, 1024);
            src.save(&path)?;
        }
        let (pngs, ico) = encode(&square(&src)?)?;
        for (size, png) in SIZES.into_iter().zip(pngs) {
            fs::write(icons.join(format!("png/{stem}-{size}.png")), png)?;
        }
        fs::write(icons.join(format!("{stem}.ico")), ico)?;
    }
    fs::write(icons.join("velo-icon.svg"), FILE_ICON_SVG)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_embeds_each_png_at_its_declared_size() -> Result<()> {
        let src = RgbaImage::from_pixel(32, 32, Rgba([10, 40, 240, 255]));
        let (pngs, ico) = encode(&square(&src)?)?;
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 5, 0]);
        for (i, size) in SIZES.into_iter().enumerate() {
            let entry = &ico[6 + i * 16..];
            // ICO 宽高使用单字节，0 代表 256。
            assert_eq!(&entry[..2], &[size as u8; 2]);
            let len = u32::from_le_bytes(entry[8..12].try_into()?) as usize;
            let start = u32::from_le_bytes(entry[12..16].try_into()?) as usize;
            assert_eq!(&ico[start..start + len], &pngs[i]);
            let decoded = image::load_from_memory(&pngs[i])?.into_rgba8();
            assert_eq!(decoded.dimensions(), (size, size));
        }
        Ok(())
    }

    #[test]
    fn rejects_invisible_source() {
        assert!(square(&RgbaImage::new(32, 32)).is_err());
    }

    #[test]
    fn trims_padding_without_stretching_or_color_bleed() {
        let mut src = RgbaImage::from_pixel(120, 96, Rgba([0, 0, 255, 0]));
        src.put_pixel(0, 0, Rgba([0, 255, 0, 7]));
        for y in 8..40 {
            for x in 48..112 {
                src.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let result = render(&square(&src).unwrap(), 16);
        assert_eq!(result.dimensions(), (16, 16));
        for y in 0..16 {
            assert_eq!(result[(8, y)][3] > 127, (4..12).contains(&y));
        }
        assert!((0..16).all(|x| result[(x, 8)][3] > 127));
        assert!(
            result
                .pixels()
                .filter(|px| px[3] > 0)
                .all(|px| px[0] == 255 && px[2] == 0)
        );
    }
}
