//! CPU-side straight-alpha RGBA images and VeloPlay sprite preparation.
//! Image clones share their backing store until the first edit.
use image::{
    Pixel, Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use imageproc::{
    drawing::{draw_filled_circle_mut, draw_filled_rect_mut},
    geometric_transformations::{Interpolation, rotate_about_center},
    rect::Rect,
};
use std::sync::Arc;

mod atlas;
mod files;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, String>;
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u32 = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct Image {
    pixels: Arc<RgbaImage>,
    frames: Option<Arc<str>>,
}

fn dimensions(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_PIXELS {
        return Err(format!(
            "invalid image size {w}x{h} (1..={MAX_SIDE} per side, at most {MAX_PIXELS} pixels)"
        ));
    }
    Ok(())
}

fn rgba(color: u32) -> Rgba<u8> {
    Rgba(color.to_be_bytes())
}

fn straight_alpha(mut pixels: RgbaImage) -> RgbaImage {
    for p in pixels.pixels_mut() {
        let a = p[3] as u16;
        if a == 0 {
            p.0[..3].fill(0);
        } else if a < 255 {
            for v in &mut p.0[..3] {
                *v = ((*v as u16 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    pixels
}

// A keyed-out background must not leave colored fringes on filtered sprites.
fn sample(pixels: &RgbaImage, transform: impl FnOnce(&RgbaImage) -> RgbaImage) -> RgbaImage {
    if pixels.pixels().all(|p| p[3] == 255) {
        return transform(pixels);
    }
    let mut premultiplied = pixels.clone();
    for p in premultiplied.pixels_mut() {
        let alpha = p[3] as u16;
        for v in &mut p.0[..3] {
            *v = ((*v as u16 * alpha + 127) / 255) as u8;
        }
    }
    straight_alpha(transform(&premultiplied))
}

pub fn hex(value: &str) -> Result<u32> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid hex color: {value}"));
    }
    let mut channels = [255u8; 4];
    let step = match digits.len() {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return Err("color must be #RGB, #RGBA, #RRGGBB or #RRGGBBAA".into()),
    };
    for (start, c) in (0..digits.len()).step_by(step).zip(&mut channels) {
        let n = u8::from_str_radix(&digits[start..start + step], 16).map_err(|e| e.to_string())?;
        *c = if step == 1 { n * 17 } else { n };
    }
    Ok(u32::from_be_bytes(channels))
}

fn filter(name: &str) -> Result<FilterType> {
    match name.to_ascii_lowercase().as_str() {
        "pixel" | "nearest" => Ok(FilterType::Nearest),
        "triangle" | "linear" | "bilinear" => Ok(FilterType::Triangle),
        "catmullrom" | "bicubic" => Ok(FilterType::CatmullRom),
        "gaussian" => Ok(FilterType::Gaussian),
        "lanczos3" | "lanczos" => Ok(FilterType::Lanczos3),
        _ => Err(format!("unknown image filter: {name}")),
    }
}

impl Image {
    fn from_rgba(pixels: RgbaImage) -> Self {
        Self {
            pixels: Arc::new(pixels),
            frames: None,
        }
    }

    pub fn new(w: u32, h: u32, color: u32) -> Result<Self> {
        dimensions(w, h)?;
        Ok(Self::from_rgba(RgbaImage::from_pixel(w, h, rgba(color))))
    }

    pub fn width(&self) -> u32 {
        self.pixels.width()
    }

    pub fn height(&self) -> u32 {
        self.pixels.height()
    }

    fn edit(&mut self) -> &mut RgbaImage {
        Arc::make_mut(&mut self.pixels)
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> Result<u32> {
        self.pixels
            .get_pixel_checked(x, y)
            .map(|c| u32::from_be_bytes(c.0))
            .ok_or_else(|| format!("pixel ({x}, {y}) is outside image"))
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, color: u32) -> Result<()> {
        let pixel = self
            .edit()
            .get_pixel_mut_checked(x, y)
            .ok_or_else(|| format!("pixel ({x}, {y}) is outside image"))?;
        *pixel = rgba(color);
        Ok(())
    }

    pub fn resize(&mut self, w: u32, h: u32, name: &str) -> Result<()> {
        dimensions(w, h)?;
        let method = filter(name)?;
        if (w, h) != self.pixels.dimensions() {
            // imageops interpolates vertically first. Transpose extreme changes
            // of aspect ratio to keep the intermediate bounded by the larger image.
            let transform = |source: &RgbaImage| {
                if source.width() * h > MAX_PIXELS {
                    let rotated = imageops::rotate90(source);
                    imageops::rotate270(&imageops::resize(&rotated, h, w, method))
                } else {
                    imageops::resize(source, w, h, method)
                }
            };
            let resized = if method == FilterType::Nearest {
                transform(&self.pixels)
            } else {
                sample(&self.pixels, transform)
            };
            *self = Self::from_rgba(resized);
        }
        Ok(())
    }

    pub fn thumbnail(&mut self, w: u32, h: u32) -> Result<()> {
        dimensions(w, h)?;
        let scale = (w as f64 / self.width() as f64)
            .min(h as f64 / self.height() as f64)
            .min(1.0);
        let scaled = |side| ((side as f64 * scale).round() as u32).max(1);
        self.resize(scaled(self.width()), scaled(self.height()), "lanczos")
    }

    pub fn crop(&mut self, x: u32, y: u32, w: u32, h: u32) -> Result<()> {
        dimensions(w, h)?;
        if x > self.width() || y > self.height() || w > self.width() - x || h > self.height() - y {
            return Err("crop rectangle outside image".into());
        }
        *self = Self::from_rgba(imageops::crop_imm(&*self.pixels, x, y, w, h).to_image());
        Ok(())
    }

    /// Positive angles rotate clockwise. Quarter turns swap dimensions,
    /// arbitrary angles keep the original canvas and fill gaps transparently.
    pub fn rotate(&mut self, degrees: f64) -> Result<()> {
        if !degrees.is_finite() {
            return Err("expected a finite rotation angle".into());
        }
        let pixels = match degrees.rem_euclid(360.) {
            0. => return Ok(()),
            90. => imageops::rotate90(&*self.pixels),
            180. => imageops::rotate180(&*self.pixels),
            270. => imageops::rotate270(&*self.pixels),
            angle => sample(&self.pixels, |source| {
                rotate_about_center(
                    source,
                    angle.to_radians() as f32,
                    Interpolation::Bilinear,
                    rgba(0),
                )
            }),
        };
        *self = Self::from_rgba(pixels);
        Ok(())
    }

    pub fn flip_h(&mut self) {
        imageops::flip_horizontal_in_place(self.edit());
        self.frames = None;
    }

    pub fn flip_v(&mut self) {
        imageops::flip_vertical_in_place(self.edit());
        self.frames = None;
    }

    pub fn paste(&mut self, overlay: &Self, x: i32, y: i32) {
        imageops::overlay(self.edit(), &*overlay.pixels, x.into(), y.into());
    }

    pub fn grayscale(&mut self) {
        for p in self.edit().pixels_mut() {
            let gray = p.to_luma()[0];
            p.0[..3].fill(gray);
        }
    }

    pub fn blur(&mut self, sigma: f32) -> Result<()> {
        if !(0.0..=128.0).contains(&sigma) {
            return Err("blur sigma must be in 0..=128".into());
        }
        if sigma >= 0.01 {
            self.pixels = Arc::new(sample(&self.pixels, |source| imageops::blur(source, sigma)));
        }
        Ok(())
    }

    pub fn sharpen(&mut self) {
        let blurred = sample(&self.pixels, |source| imageops::blur(source, 1.));
        for (p, b) in self.edit().pixels_mut().zip(blurred.pixels()) {
            for i in 0..3 {
                p[i] = (2 * p[i] as i16 - b[i] as i16).clamp(0, 255) as u8;
            }
        }
    }

    pub fn brightness(&mut self, delta: i32) {
        imageops::colorops::brighten_in_place(self.edit(), delta.clamp(-255, 255));
    }

    /// Signed percentage, e.g. -100 flattens to middle gray and 0 is neutral.
    pub fn contrast(&mut self, percent: f32) -> Result<()> {
        if !percent.is_finite() || percent < -100.0 {
            return Err("contrast must be finite and at least -100".into());
        }
        let factor = 1.0 + percent / 100.;
        for p in self.edit().pixels_mut() {
            for v in &mut p.0[..3] {
                *v = ((*v as f32 - 127.5) * factor + 127.5).round() as u8;
            }
        }
        Ok(())
    }

    pub fn invert(&mut self) {
        imageops::invert(self.edit());
    }

    /// Exact edge blocks, averaging RGB in premultiplied-alpha space.
    pub fn pixelate(&mut self, block: u32) -> Result<()> {
        if block == 0 {
            return Err("pixel block size must be positive".into());
        }
        let block = block.min(MAX_SIDE);
        let pixels = self.edit();
        let (w, h) = pixels.dimensions();
        for y in (0..h).step_by(block as usize) {
            for x in (0..w).step_by(block as usize) {
                let (bw, bh) = (block.min(w - x), block.min(h - y));
                let mut sums = [0u64; 4];
                for j in y..y + bh {
                    for i in x..x + bw {
                        let c = pixels.get_pixel(i, j);
                        let alpha = c[3] as u64;
                        sums[3] += alpha;
                        for n in 0..3 {
                            sums[n] += c[n] as u64 * alpha;
                        }
                    }
                }
                let mut avg = rgba(0);
                if sums[3] > 0 {
                    for n in 0..3 {
                        avg[n] = ((sums[n] + sums[3] / 2) / sums[3]) as u8;
                    }
                    let count = (bw * bh) as u64;
                    avg[3] = ((sums[3] + count / 2) / count) as u8;
                }
                draw_filled_rect_mut(pixels, Rect::at(x as i32, y as i32).of_size(bw, bh), avg);
            }
        }
        Ok(())
    }

    pub fn remove_color(&mut self, key: &str, tolerance: u8) -> Result<()> {
        let target = rgba(hex(key)?);
        for p in self.edit().pixels_mut() {
            if (0..3).all(|i| p[i].abs_diff(target[i]) <= tolerance) {
                p[3] = 0;
            }
        }
        Ok(())
    }

    pub fn draw_rect(&mut self, x: i32, y: i32, w: u32, h: u32, color: u32) -> Result<()> {
        dimensions(w, h)?;
        if x < self.width() as i32 && y < self.height() as i32 && x > -(w as i32) && y > -(h as i32)
        {
            draw_filled_rect_mut(self.edit(), Rect::at(x, y).of_size(w, h), rgba(color));
        }
        Ok(())
    }

    pub fn draw_circle(&mut self, x: i32, y: i32, radius: u32, color: u32) -> Result<()> {
        if radius > MAX_SIDE {
            return Err("circle radius exceeds 16384 px".into());
        }
        let r = radius as i32;
        if x < self.width() as i32 + r && y < self.height() as i32 + r && x >= -r && y >= -r {
            draw_filled_circle_mut(self.edit(), (x, y), r, rgba(color));
        }
        Ok(())
    }
}
