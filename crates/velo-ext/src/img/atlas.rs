//! Deterministic shelf packing. Positions are always returned in input order.
use super::*;
use serde_json::json;

const MAX_SPRITES: usize = 65_536;

impl Image {
    pub fn split_grid(&self, cols: u32, rows: u32) -> Result<Vec<Self>> {
        if cols == 0
            || rows == 0
            || (cols as u64 * rows as u64) > MAX_SPRITES as u64
            || self.width() % cols != 0
            || self.height() % rows != 0
        {
            return Err("expected an exact, non-empty grid of up to 65536 frames".into());
        }
        let (w, h) = (self.width() / cols, self.height() / rows);
        let mut frames = Vec::with_capacity((rows * cols) as usize);
        for row in 0..rows {
            for col in 0..cols {
                let frame = imageops::crop_imm(&*self.pixels, col * w, row * h, w, h);
                frames.push(Self::from_rgba(frame.to_image()));
            }
        }
        Ok(frames)
    }

    pub fn pack_spritesheet(images: &[Self], padding: u32) -> Result<Self> {
        if images.is_empty() || images.len() > MAX_SPRITES || padding > MAX_SIDE / 2 {
            return Err("expected 1..=65536 sprites and padding in 0..=8192".into());
        }
        let mut order: Vec<_> = images.iter().enumerate().collect();
        order.sort_by_key(|(_, i)| std::cmp::Reverse((i.height(), i.width())));
        let mut area = 0u64;
        let mut min_width = 0;
        for img in images {
            min_width = min_width.max(img.width() + 2 * padding);
            area += (img.width() + padding) as u64 * (img.height() + padding) as u64;
        }
        let exceeds = "sprite sheet exceeds image limits";
        if min_width > MAX_SIDE || area > MAX_PIXELS as u64 {
            return Err(exceeds.into());
        }

        // Vary shelf width to avoid wasting a whole row around discontinuities.
        let layout = |limit| {
            let mut coords = vec![(0, 0); images.len()];
            let (mut x, mut y, mut row, mut width) = (padding, padding, 0, 0);
            for &(index, img) in &order {
                if x + img.width() + padding > limit {
                    y += row + padding;
                    x = padding;
                    row = 0;
                }
                if y + img.height() + padding > MAX_SIDE {
                    return None;
                }
                coords[index] = (x, y);
                x += img.width() + padding;
                width = width.max(x);
                row = row.max(img.height());
            }
            let height = y + row + padding;
            (width * height <= MAX_PIXELS).then_some((width, height, coords))
        };
        let square = (area as f64).sqrt().ceil() as u32;
        let (w, h, positions) = [
            min_width,
            square,
            square * 5 / 4,
            square * 3 / 2,
            square * 2,
            MAX_SIDE,
        ]
        .into_iter()
        .filter_map(|limit| layout(limit.clamp(min_width, MAX_SIDE)))
        .min_by_key(|(w, h, _)| (w * h, w.abs_diff(*h)))
        .ok_or(exceeds)?;
        let mut sheet = RgbaImage::new(w, h);
        let mut frames = Vec::with_capacity(images.len());
        for (index, (image, (x, y))) in images.iter().zip(positions).enumerate() {
            imageops::replace(&mut sheet, &*image.pixels, x.into(), y.into());
            frames.push(json!({
                "index":index, "x":x, "y":y, "w":image.width(), "h":image.height()
            }));
        }
        let metadata = json!({"width":w, "height":h, "padding":padding, "frames":frames});
        Ok(Self {
            pixels: Arc::new(sheet),
            frames: Some(metadata.to_string().into()),
        })
    }

    pub fn frames_json(&self) -> &str {
        self.frames.as_deref().unwrap_or(r#"{"frames":[]}"#)
    }
}
