//! Small PDF writer with a standard Latin font and an embedded CJK fallback.
//! Validation is deferred to save so the Velo builder can be chained.
mod font;

use font::Encoding;
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, dictionary};
use std::{io, path::Path};

fn load(path: &Path) -> io::Result<Document> {
    let doc = Document::load(path).map_err(io::Error::other)?;
    if doc.is_encrypted() {
        return Err(io::Error::other("encrypted PDF requires a password"));
    }
    Ok(doc)
}

pub fn page_count(path: &Path) -> io::Result<usize> {
    Ok(load(path)?.get_pages().len())
}

pub fn extract_text(path: &Path) -> io::Result<String> {
    let doc = load(path)?;
    let pages: Vec<_> = doc.get_pages().into_keys().collect();
    doc.extract_text(&pages).map_err(io::Error::other)
}

#[derive(Default)]
pub struct PdfDoc {
    pages: Vec<Page>,
    error: Option<&'static str>,
}

struct Page {
    width: i64,
    height: i64,
    lines: Vec<Line>,
}

struct Line {
    text: String,
    x: i64,
    y: i64,
    size: i64,
}

impl PdfDoc {
    pub fn add_page(&mut self, width: i64, height: i64) -> &mut Self {
        if !(1..=14400).contains(&width) || !(1..=14400).contains(&height) {
            self.error
                .get_or_insert("page dimensions must be 1..14400 points");
        } else {
            self.pages.push(Page {
                width,
                height,
                lines: Vec::new(),
            });
        }
        self
    }

    pub fn draw_text(&mut self, text: &str, x: i64, y: i64, size: i64) -> &mut Self {
        let Some(page) = self.pages.last_mut() else {
            self.error.get_or_insert("call add_page before draw_text");
            return self;
        };
        if !(1..=14400).contains(&size) || i32::try_from(x).is_err() || i32::try_from(y).is_err() {
            self.error
                .get_or_insert("invalid PDF font size or coordinates");
            return self;
        }
        for (i, line) in text.lines().enumerate() {
            page.lines.push(Line {
                text: line.replace('\t', "    "),
                x,
                y: y - i as i64 * (size * 6 / 5),
                size,
            });
        }
        self
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.build()?.save(path).map(|_| ())
    }

    fn build(&self) -> io::Result<Document> {
        if let Some(message) = self.error {
            return Err(io::Error::other(message));
        }
        if self.pages.is_empty() {
            return Err(io::Error::other("a PDF needs at least one page"));
        }
        let mut doc = Document::with_version("1.7");
        let chars = self
            .pages
            .iter()
            .flat_map(|p| &p.lines)
            .flat_map(|line| line.text.chars());
        let (font, encoding) = Encoding::register(&mut doc, chars)?;
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let root = doc.new_object_id();
        let mut pages = Vec::with_capacity(self.pages.len());
        for p in &self.pages {
            let mut operations = Vec::new();
            for line in &p.lines {
                operations.extend([
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), line.size.into()]),
                    Operation::new("Td", vec![line.x.into(), line.y.into()]),
                    Operation::new("Tj", vec![encoding.encode(&line.text)]),
                    Operation::new("ET", vec![]),
                ]);
            }
            let bytes = Content { operations }.encode().map_err(io::Error::other)?;
            let stream = doc.add_object(Stream::new(dictionary! {}, bytes));
            let page = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => root, "Resources" => resources,
                "MediaBox" => vec![0.into(), 0.into(), p.width.into(), p.height.into()],
                "Contents" => stream,
            });
            pages.push(Object::Reference(page));
        }
        let tree =
            dictionary! { "Type" => "Pages", "Count" => pages.len() as i64, "Kids" => pages };
        doc.objects.insert(root, tree.into());
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
        doc.trailer.set("Root", catalog);
        doc.compress();
        Ok(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_and_unicode_text_round_trip() -> io::Result<()> {
        let mut bytes = Vec::new();
        PdfDoc::default()
            .add_page(595, 842)
            .draw_text("Velo (5.0) \\ 游戏\n开发", 20, 800, 16)
            .add_page(400, 300)
            .draw_text("Level 2", 10, 100, 14)
            .build()?
            .save_to(&mut bytes)?;
        let loaded = Document::load_mem(&bytes).map_err(io::Error::other)?;
        assert_eq!(loaded.get_pages().len(), 2);
        assert_eq!(
            loaded.extract_text(&[1, 2]).unwrap(),
            "Velo (5.0) \\ 游戏\n开发\nLevel 2\n"
        );
        Ok(())
    }

    #[test]
    fn ascii_needs_no_embedded_font() -> io::Result<()> {
        let mut bytes = Vec::new();
        PdfDoc::default()
            .add_page(100, 100)
            .draw_text("Velo (test) \\ 42", 0, 70, 12)
            .build()?
            .save_to(&mut bytes)?;
        assert!(bytes.starts_with(b"%PDF"));
        assert!(bytes.len() < 4096);
        let loaded = Document::load_mem(&bytes).map_err(io::Error::other)?;
        assert_eq!(loaded.extract_text(&[1]).unwrap(), "Velo (test) \\ 42\n");
        Ok(())
    }

    #[test]
    fn invalid_chains_are_recoverable_errors() {
        assert!(PdfDoc::default().build().is_err());
        assert!(
            PdfDoc::default()
                .draw_text("oops", 0, 0, 12)
                .add_page(40, 40)
                .build()
                .is_err()
        );
        assert!(PdfDoc::default().add_page(-1, 40).build().is_err());
        assert!(
            PdfDoc::default()
                .add_page(40, 40)
                .draw_text("size", 0, 0, 0)
                .build()
                .is_err()
        );
    }
}
