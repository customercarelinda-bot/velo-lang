use super::*;
use fontdue::{
    Font, FontSettings,
    layout::{CoordinateSystem, Layout, TextStyle},
};
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{
        ico::{IcoEncoder, IcoFrame},
        jpeg::JpegEncoder,
    },
};
use resvg::{tiny_skia, usvg};
use std::{
    fs::{self, File},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::OnceLock,
};

const DEFAULT_FONT: &[u8] =
    include_bytes!("../../../velo-game/assets/fonts/SmileySans-Oblique.ttf");

fn read_asset(path: &str) -> Result<Vec<u8>> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() > LIMIT as usize {
        return Err(format!("{path}: font or SVG exceeds 32 MiB"));
    }
    Ok(bytes)
}

fn parse_font(bytes: &[u8]) -> Result<Font> {
    Font::from_bytes(
        bytes,
        FontSettings {
            load_substitutions: false,
            ..Default::default()
        },
    )
    .map_err(str::to_owned)
}

impl Image {
    /// Decode one frame. Apply dimension and buffer limits before decoding pixels.
    pub fn open(path: &str) -> Result<Self> {
        let mut reader = ImageReader::open(path)
            .and_then(ImageReader::with_guessed_format)
            .map_err(|e| format!("{path}: {e}"))?;
        if reader.format() == Some(ImageFormat::Png) {
            // The one-frame decoder can stop after the pixel data, before
            // checking the final IEND CRC. IEND is always empty and last.
            const IEND: &[u8; 12] = b"\0\0\0\0IEND\xae\x42\x60\x82";
            let mut file = reader.into_inner();
            let mut end = [0; IEND.len()];
            file.seek(SeekFrom::End(-(IEND.len() as i64)))
                .and_then(|_| file.read_exact(&mut end))
                .map_err(|e| format!("{path}: incomplete PNG IEND: {e}"))?;
            if &end != IEND {
                return Err(format!("{path}: missing or invalid PNG IEND"));
            }
            file.rewind().map_err(|e| format!("{path}: {e}"))?;
            reader = ImageReader::with_format(file, ImageFormat::Png);
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(512 * 1024 * 1024);
        reader.limits(limits);
        let decoder = reader.into_decoder().map_err(|e| format!("{path}: {e}"))?;
        let (w, h) = decoder.dimensions();
        dimensions(w, h)?;
        if decoder.total_bytes() > 512 * 1024 * 1024 {
            return Err("decoded buffer exceeds 512 MiB".into());
        }
        let img = DynamicImage::from_decoder(decoder).map_err(|e| format!("{path}: {e}"))?;
        Ok(Self::from_rgba(img.into_rgba8()))
    }

    pub fn save(&self, path: &str) -> Result<()> {
        let format = ImageFormat::from_path(path).map_err(|e| format!("{path}: {e}"))?;
        match format {
            ImageFormat::Jpeg => {
                let mut out =
                    BufWriter::new(File::create(path).map_err(|e| format!("{path}: {e}"))?);
                JpegEncoder::new_with_quality(&mut out, 92)
                    .encode_image(&*self.pixels)
                    .map_err(|e| format!("{path}: {e}"))?;
                out.flush().map_err(|e| format!("{path}: {e}"))?;
            }
            ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Bmp => {
                self.pixels
                    .save_with_format(path, format)
                    .map_err(|e| format!("{path}: {e}"))?;
            }
            _ => return Err(format!("{path}: expected PNG, JPG, GIF, WebP or BMP")),
        }
        if let Some(json) = &self.frames {
            let sidecar = Path::new(path).with_extension("json");
            fs::write(&sidecar, json.as_bytes())
                .map_err(|e| format!("{}: {e}", sidecar.display()))?;
        }
        Ok(())
    }

    pub fn save_ico(&self, path: &str, sizes: &[i64]) -> Result<()> {
        if sizes.is_empty() || sizes.len() > 256 {
            return Err("expected 1..=256 icon sizes".into());
        }
        let mut seen = [false; 257];
        let mut frames = Vec::with_capacity(sizes.len());
        for &n in sizes {
            if !(1..=256).contains(&n) || seen[n as usize] {
                return Err(format!("expected unique ICO sizes in 1..=256, got {n}"));
            }
            seen[n as usize] = true;
            let size = n as u32;
            let frame = sample(&self.pixels, |source| {
                imageops::resize(source, size, size, FilterType::Lanczos3)
            });
            frames.push(
                IcoFrame::as_png(frame.as_raw(), size, size, ExtendedColorType::Rgba8)
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut out = BufWriter::new(File::create(path).map_err(|e| format!("{path}: {e}"))?);
        IcoEncoder::new(&mut out)
            .encode_images(&frames)
            .map_err(|e| format!("{path}: {e}"))?;
        out.flush().map_err(|e| format!("{path}: {e}"))
    }

    /// Render self-contained SVG. Untrusted documents cannot read local files
    /// through xlink:href. Disable recursive nested SVGs and compressed SVGZ.
    pub fn from_svg(path: &str, w: u32, h: u32) -> Result<Self> {
        dimensions(w, h)?;
        let bytes = read_asset(path)?;
        let source = std::str::from_utf8(&bytes).map_err(|e| format!("{path}: {e}"))?;
        let mut options = usvg::Options::default();
        let fontdb = options.fontdb_mut();
        fontdb.load_font_data(DEFAULT_FONT.to_vec());
        let family = fontdb
            .faces()
            .next()
            .and_then(|face| face.families.first())
            .map(|(name, _)| name.clone());
        if let Some(name) = family {
            options.font_family = name;
        }
        let decode = usvg::ImageHrefResolver::default_data_resolver();
        options.image_href_resolver = usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(move |mime, data, opts| {
                if !matches!(
                    mime,
                    "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
                ) {
                    return None;
                }
                let (width, height) = ImageReader::new(std::io::Cursor::new(data.as_slice()))
                    .with_guessed_format()
                    .ok()?
                    .into_dimensions()
                    .ok()?;
                dimensions(width, height).ok()?;
                decode(mime, data, opts)
            }),
        };
        let tree = usvg::Tree::from_str(source, &options).map_err(|e| format!("{path}: {e}"))?;
        let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("invalid SVG canvas")?;
        let transform = tiny_skia::Transform::from_scale(
            w as f32 / tree.size().width(),
            h as f32 / tree.size().height(),
        );
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        // tiny-skia stores premultiplied channels. Reverse only on the way out.
        let pixels = RgbaImage::from_raw(w, h, pixmap.take()).ok_or("invalid SVG buffer")?;
        Ok(Self::from_rgba(straight_alpha(pixels)))
    }

    pub fn draw_text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        size: u32,
        color: u32,
        path: &str,
    ) -> Result<()> {
        if !(1..=512).contains(&size) {
            return Err("font size must be in 1..=512 px".into());
        }
        static DEFAULT: OnceLock<Result<Font>> = OnceLock::new();
        let custom;
        let font = if path.is_empty() {
            DEFAULT
                .get_or_init(|| parse_font(DEFAULT_FONT))
                .as_ref()
                .map_err(Clone::clone)?
        } else {
            custom = parse_font(&read_asset(path)?)?;
            &custom
        };
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.append(&[font], &TextStyle::new(text, size as f32, 0));
        let pixels = self.edit();
        for glyph in layout.glyphs() {
            let x0 = x as i64 + glyph.x as i32 as i64;
            let y0 = y as i64 + glyph.y as i32 as i64;
            if x0 >= pixels.width() as i64
                || y0 >= pixels.height() as i64
                || x0 + glyph.width as i64 <= 0
                || y0 + glyph.height as i64 <= 0
            {
                continue;
            }
            let (m, bitmap) = font.rasterize_config(glyph.key);
            for (i, a) in bitmap.into_iter().enumerate() {
                if a == 0 {
                    continue;
                }
                let x = x0 + (i % m.width) as i64;
                let y = y0 + (i / m.width) as i64;
                if x < 0 || y < 0 {
                    continue;
                }
                if let Some(p) = pixels.get_pixel_mut_checked(x as u32, y as u32) {
                    let mut ink = rgba(color);
                    ink[3] = ((ink[3] as u16 * a as u16 + 127) / 255) as u8;
                    p.blend(&ink);
                }
            }
        }
        Ok(())
    }
}
