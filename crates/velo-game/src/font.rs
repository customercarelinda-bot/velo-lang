//! CPU text layout shared by measurement and drawing. Only drawing rasterizes
//! glyphs. Each new cache entry queues one subrectangle for the GPU to upload.
use fontdue::{Font, FontSettings, Metrics};
use glam::Vec2;
use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

pub const DEFAULT_FONT_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");
pub const PAGE_SIZE: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphQuad {
    pub page: u32,
    pub pos: Vec2,
    pub size: Vec2,
    /// Normalized x, y, width and height inside the atlas page.
    pub uv: [f32; 4],
}

pub struct Update {
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Row-major white pixels with straight alpha coverage and a clear gutter.
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct Fonts {
    custom: Vec<Font>,
    paths: HashMap<PathBuf, u32>,
    atlas: Atlas,
}

fn parse(bytes: &[u8]) -> Result<Font, String> {
    let options = FontSettings {
        load_substitutions: false,
        ..Default::default()
    };
    let face = Font::from_bytes(bytes, options).map_err(str::to_owned)?;
    if face.chars().is_empty() {
        return Err("font has no mapped characters".into());
    }
    Ok(face)
}

// Avoid parsing the embedded CJK outlines on every window open or on the
// critical path for a game that never displays text.
fn fallback() -> Result<&'static Font, String> {
    static FONT: OnceLock<Result<Font, String>> = OnceLock::new();
    FONT.get_or_init(|| parse(include_bytes!("../assets/fonts/SmileySans-Oblique.ttf")))
        .as_ref()
        .map_err(Clone::clone)
}

impl Fonts {
    /// The built-in font is ID 0. Other IDs are local to the window.
    pub fn load(&mut self, path: &str) -> Result<u32, String> {
        let error = |e: std::io::Error| format!("Font.load({path}): {e}");
        let file = crate::vpak::canonicalize(path).map_err(error)?;
        if let Some(&id) = self.paths.get(&file) {
            return Ok(id);
        }
        let bytes = crate::vpak::read(&file).map_err(error)?;
        let face = parse(&bytes).map_err(|e| format!("Font.load({path}): {e}"))?;
        self.custom.push(face);
        let id = self.custom.len() as u32;
        self.paths.insert(file, id);
        Ok(id)
    }

    /// Longest line advance and total line height. Empty text has zero extent.
    pub fn measure(&mut self, id: u32, text: &str, size: f32, wrap: f32) -> Result<Vec2, String> {
        let style = Style::new(&self.custom, id, size, wrap)?;
        style.place(text, 0, |_, _| Ok(()))
    }

    /// With a positive wrap width, align each line inside the box starting at
    /// the supplied origin. Otherwise use the origin as the left/center/right anchor.
    pub fn layout(
        &mut self,
        id: u32,
        text: &str,
        size: f32,
        wrap: f32,
        align: u32,
    ) -> Result<Vec<GlyphQuad>, String> {
        let style = Style::new(&self.custom, id, size, wrap)?;
        let mut quads = Vec::new();
        style.place(text, align, |glyph, pos| {
            let slot = self.atlas.ensure(glyph)?;
            quads.push(GlyphQuad { pos, ..slot });
            Ok(())
        })?;
        Ok(quads)
    }

    pub fn drain_updates(&mut self) -> impl Iterator<Item = Update> + '_ {
        self.atlas.updates.drain(..)
    }
}

struct Style<'a> {
    face: &'a Font,
    id: u32,
    size: f32,
    wrap: f32,
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Key {
    face: u32,
    index: u16,
    em: u16,
}

struct Glyph<'a> {
    face: &'a Font,
    key: Key,
    metrics: Metrics,
    ch: char,
}

impl Glyph<'_> {
    fn kerning(&self, prev: Option<&Self>) -> f32 {
        prev.filter(|g| g.key.face == self.key.face)
            .and_then(|g| {
                self.face
                    .horizontal_kern_indexed(g.key.index, self.key.index, self.key.em as f32)
            })
            .unwrap_or(0.0)
    }
}

impl<'a> Style<'a> {
    fn new(custom: &'a [Font], id: u32, size: f32, wrap: f32) -> Result<Self, String> {
        if !(1.0..=512.0).contains(&size) || !wrap.is_finite() || wrap < 0.0 {
            return Err("text requires size in 1..=512 px and finite wrap >= 0".into());
        }
        let face = if id == 0 {
            fallback()?
        } else {
            custom.get(id as usize - 1).ok_or("unknown font handle")?
        };
        // Quantize before lookup so animated font sizes don't allocate an
        // atlas entry for every distinct floating-point value.
        Ok(Self {
            face,
            id,
            size: size.round(),
            wrap,
        })
    }

    fn glyph(&self, ch: char) -> Result<Glyph<'a>, String> {
        let c = if ch == '\t' { ' ' } else { ch };
        let (face, id) = if self.id != 0 && !self.face.has_glyph(c) {
            (fallback()?, 0)
        } else {
            (self.face, self.id)
        };
        let index = face.lookup_glyph_index(c);
        let mut metrics = face.metrics_indexed(index, self.size);
        if ch == '\t' {
            metrics.advance_width *= 4.;
        }
        Ok(Glyph {
            face,
            key: Key {
                face: id,
                index,
                em: self.size as u16,
            },
            metrics,
            ch,
        })
    }

    fn place(
        &self,
        text: &str,
        align: u32,
        mut emit: impl FnMut(&Glyph, Vec2) -> Result<(), String>,
    ) -> Result<Vec2, String> {
        if align > 2 {
            return Err("expected left, center or right text alignment".into());
        }
        if text.is_empty() {
            return Ok(Vec2::ZERO);
        }
        let line = self
            .face
            .horizontal_line_metrics(self.size)
            .ok_or("missing horizontal metrics")?;
        let mut extent = Vec2::ZERO;
        let mut glyphs = Vec::new();
        for paragraph in text.split('\n') {
            glyphs.clear();
            for ch in paragraph.chars().filter(|c| *c == '\t' || !c.is_control()) {
                glyphs.push(self.glyph(ch)?);
            }
            let mut remaining = &glyphs[..];
            loop {
                let (count, width) = fit(remaining, self.wrap);
                let mut x = (self.wrap - width) * (align as f32 * 0.5);
                let mut baseline = line.ascent;
                let mut descent = line.new_line_size - line.ascent;
                // A fallback face can extend beyond a narrow custom font's metrics.
                if self.id != 0 && remaining[..count].iter().any(|g| g.key.face == 0) {
                    if let Some(other) = fallback()?.horizontal_line_metrics(self.size) {
                        baseline = baseline.max(other.ascent);
                        descent = descent.max(other.new_line_size - other.ascent);
                    }
                }
                let mut prev = None;
                for glyph in &remaining[..count] {
                    let m = glyph.metrics;
                    x += glyph.kerning(prev);
                    if m.width > 0 && m.height > 0 {
                        let top = extent.y + baseline - m.ymin as f32 - m.height as f32;
                        emit(glyph, Vec2::new(x + m.xmin as f32, top.round()))?;
                    }
                    x += m.advance_width;
                    prev = Some(glyph);
                }
                extent.x = extent.x.max(width);
                extent.y += (baseline + descent).max(self.size).ceil();
                remaining = &remaining[count..];
                while remaining.first().is_some_and(|g| g.ch.is_whitespace()) {
                    remaining = &remaining[1..];
                }
                if remaining.is_empty() {
                    break;
                }
            }
        }
        Ok(extent)
    }
}

// Prefer breaks between words or CJK characters. A single over-wide glyph
// must still fit on its own line, even if the wrap width is smaller than 1 px.
fn fit(glyphs: &[Glyph], wrap: f32) -> (usize, f32) {
    let mut best = None;
    let mut prev: Option<&Glyph> = None;
    let mut width = 0.;
    for (i, glyph) in glyphs.iter().enumerate() {
        if let Some(left) = prev {
            if !left.ch.is_whitespace()
                && (glyph.ch.is_whitespace() || left.ch >= '\u{2e80}' || glyph.ch >= '\u{2e80}')
            {
                best = Some((i, width));
            }
        }
        let next = width + glyph.kerning(prev) + glyph.metrics.advance_width;
        if wrap > 0. && i != 0 && next > wrap {
            return best.unwrap_or((i, width));
        }
        width = next;
        prev = Some(glyph);
    }
    (glyphs.len(), width)
}

#[derive(Default)]
struct Atlas {
    cache: HashMap<Key, GlyphQuad>,
    updates: Vec<Update>,
    page: u32,
    x: u32,
    y: u32,
    row_height: u32,
}

impl Atlas {
    fn ensure(&mut self, glyph: &Glyph) -> Result<GlyphQuad, String> {
        if let Some(&slot) = self.cache.get(&glyph.key) {
            return Ok(slot);
        }
        let m = glyph.metrics;
        if m.width.max(m.height) > PAGE_SIZE as usize - 2 {
            return Err("glyph too large for atlas page".into());
        }
        let (width, height) = (m.width as u32 + 2, m.height as u32 + 2);
        if self.x + width > PAGE_SIZE {
            self.y += self.row_height;
            self.x = 0;
            self.row_height = 0;
        }
        if self.y + height > PAGE_SIZE {
            self.page += 1;
            self.x = 0;
            self.y = 0;
            self.row_height = 0;
        }
        let (_, coverage) = glyph
            .face
            .rasterize_indexed(glyph.key.index, glyph.key.em as f32);
        let stride = width as usize * 4;
        let mut rgba = vec![255; stride * height as usize];
        for (y, row) in rgba.chunks_exact_mut(stride).enumerate() {
            for (x, alpha) in row[3..].iter_mut().step_by(4).enumerate() {
                *alpha = if x == 0 || y == 0 || x > m.width || y > m.height {
                    0
                } else {
                    coverage[(y - 1) * m.width + x - 1]
                };
            }
        }
        self.updates.push(Update {
            page: self.page,
            x: self.x,
            y: self.y,
            width,
            height,
            rgba,
        });
        let slot = GlyphQuad {
            page: self.page,
            pos: Vec2::ZERO,
            size: Vec2::new(m.width as f32, m.height as f32),
            uv: [self.x + 1, self.y + 1, m.width as u32, m.height as u32]
                .map(|v| v as f32 / PAGE_SIZE as f32),
        };
        self.cache.insert(glyph.key, slot);
        self.x += width;
        self.row_height = self.row_height.max(height);
        Ok(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_text_only_uploads_visible_new_glyphs() {
        let mut fonts = Fonts::default();
        let text = "A 中A文";
        assert!(
            "得意黑游戏精灵中文测试 VeloPlay"
                .chars()
                .all(|c| fallback().unwrap().has_glyph(c))
        );
        let dimensions = fonts.measure(0, text, 28., 0.).unwrap();
        assert!(dimensions.x > dimensions.y && dimensions.y >= 28.);
        assert_eq!(fonts.drain_updates().count(), 0);
        let glyphs = fonts.layout(0, text, 28., 0., 0).unwrap();
        assert_eq!(glyphs.len(), 4);
        assert_eq!(glyphs[0].uv, glyphs[2].uv);
        assert_ne!(glyphs[1].uv, glyphs[3].uv);
        let updates: Vec<_> = fonts.drain_updates().collect();
        assert_eq!(updates.len(), 3);
        for u in updates {
            assert_eq!(u.rgba.len(), (u.width * u.height * 4) as usize);
            assert!(u.rgba.chunks_exact(4).any(|px| px[3] > 0));
            for (i, pixel) in u.rgba.chunks_exact(4).enumerate() {
                let x = i as u32 % u.width;
                let y = i as u32 / u.width;
                if x == 0 || y == 0 || x + 1 == u.width || y + 1 == u.height {
                    assert_eq!(pixel, [255, 255, 255, 0]);
                }
            }
        }
        assert_eq!(fonts.layout(0, text, 28.1, 0., 0).unwrap(), glyphs);
        assert_eq!(fonts.drain_updates().count(), 0);
        fonts.layout(0, text, 36., 0., 0).unwrap();
        assert_eq!(fonts.drain_updates().count(), 3);
    }

    #[test]
    fn alignment_uses_measured_advances_and_wrap_box() {
        let mut fonts = Fonts::default();
        let width = fonts.measure(0, "游戏", 32., 0.).unwrap().x;
        let x = |fonts: &mut Fonts, wrap, align| {
            fonts.layout(0, "游戏", 32., wrap, align).unwrap()[0].pos.x
        };
        let left = x(&mut fonts, 0., 0);
        for wrap in [0., 300.] {
            for align in 0..=2 {
                let expected = left + (wrap - width) * (align as f32 * 0.5);
                assert!((expected - x(&mut fonts, wrap, align)).abs() < 0.001);
            }
        }
    }

    #[test]
    fn explicit_lines_and_word_wrapping_are_consistent() {
        let mut fonts = Fonts::default();
        assert_eq!(fonts.measure(0, "", 24., 0.).unwrap(), Vec2::ZERO);
        let one = fonts.measure(0, "run", 24., 0.).unwrap();
        let two = fonts.measure(0, "run run", 24., one.x + 12.).unwrap();
        assert_eq!(two, Vec2::new(one.x, one.y * 2.));
        let two_words = fonts.layout(0, "run run", 24., one.x + 12., 0).unwrap();
        assert_eq!(
            two_words,
            fonts.layout(0, "run\r\nrun", 24., 0., 0).unwrap()
        );
        assert_eq!(fonts.measure(0, "\n\n", 24., 0.).unwrap().y, 3. * one.y);
        let two_chars = fonts.layout(0, "中文", 24., 0.5, 0).unwrap();
        assert_eq!(two_chars, fonts.layout(0, "中\n文", 24., 0., 0).unwrap());
    }

    #[test]
    fn full_rows_and_pages_preserve_earlier_rectangles() {
        let mut fonts = Fonts::default();
        // Nearly full current shelf. The next glyph needs a fresh page.
        fonts.atlas.x = PAGE_SIZE - 1;
        fonts.atlas.y = PAGE_SIZE - 10;
        fonts.atlas.row_height = 10;
        let slot = fonts.layout(0, "A", 20., 0., 0).unwrap()[0];
        let update = fonts.drain_updates().next().unwrap();
        assert_eq!((slot.page, update.page, update.x, update.y), (1, 1, 0, 0));
        assert_eq!(slot.uv[0], 1. / PAGE_SIZE as f32);
        assert_eq!(slot.uv[2], (update.width - 2) as f32 / PAGE_SIZE as f32);
    }

    #[test]
    fn file_load_is_cached_and_separate_from_the_builtin_face() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/fonts/SmileySans-Oblique.ttf"
        );
        let mut fonts = Fonts::default();
        let id = fonts.load(file).unwrap();
        assert_ne!(id, 0);
        assert_eq!(fonts.load(file).unwrap(), id);
        fonts.layout(id, "V", 20., 0., 0).unwrap();
        fonts.layout(0, "V", 20., 0., 0).unwrap();
        assert_eq!(fonts.drain_updates().count(), 2);
        assert!(DEFAULT_FONT_LICENSE.contains("atelierAnchor"));
    }

    #[test]
    fn malformed_assets_and_parameters_return_errors() {
        assert!(parse(b"bad font").is_err());
        let mut fonts = Fonts::default();
        assert!(fonts.load("missing/path.otf").is_err());
        assert!(fonts.measure(1, "?", 10., 0.).is_err());
        assert!(fonts.layout(0, "?", 20., 10., 3).is_err());
        assert!(fonts.measure(0, "?", 20., -1.).is_err());
        for size in [f32::NAN, 0., f32::INFINITY, -10., 1e9] {
            assert!(fonts.measure(0, "?", size, 0.).is_err());
        }
    }
}
