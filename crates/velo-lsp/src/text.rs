//! LSP 按行和 UTF-16 单元计数。编译器只持有 UTF-8 字节区间。
use tower_lsp::lsp_types::{Position, Range, TextDocumentContentChangeEvent};
use velo_ast::Span;

#[derive(Debug)]
pub struct Lines(Vec<usize>);

impl Lines {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' || b == b'\r' && text.as_bytes().get(i + 1) != Some(&b'\n') {
                starts.push(i + 1);
            }
        }
        Self(starts)
    }

    pub fn position(&self, text: &str, byte: usize) -> Position {
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        let line = self.0.partition_point(|&start| start <= byte) - 1;
        let prefix = text[self.0[line]..byte].trim_end_matches('\r');
        Position::new(line as u32, prefix.encode_utf16().count() as u32)
    }

    pub fn range(&self, text: &str, span: Span) -> Range {
        Range::new(
            self.position(text, span.start),
            self.position(text, span.end),
        )
    }

    pub fn byte(&self, text: &str, pos: Position) -> Option<usize> {
        let line = pos.line as usize;
        let start = *self.0.get(line)?;
        let end = self.0.get(line + 1).copied().unwrap_or(text.len());
        let body = text[start..end].trim_end_matches(['\r', '\n']);
        let mut remaining = pos.character as usize;
        for (at, c) in body.char_indices() {
            if remaining == 0 {
                return Some(start + at);
            }
            // 不允许把一个非 BMP 字符从中间切开。
            remaining = remaining.checked_sub(c.len_utf16())?;
        }
        Some(start + body.len())
    }
}

/// 一个 didChange 中的每个范围都以应用完前一项后的内容为准。
/// 仅返回完整成功的新版本，非法范围不会破坏现有文档。
pub fn apply(text: &str, edits: Vec<TextDocumentContentChangeEvent>) -> Option<String> {
    let mut next = text.to_owned();
    for edit in edits {
        if let Some(range) = edit.range {
            let lines = Lines::new(&next);
            let start = lines.byte(&next, range.start)?;
            let end = lines.byte(&next, range.end)?;
            if start > end {
                return None;
            }
            next.replace_range(start..end, &edit.text);
        } else {
            next = edit.text;
        }
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(line: u32, left: u32, right: u32, text: &str) -> TextDocumentContentChangeEvent {
        TextDocumentContentChangeEvent {
            range: Some(Range::new(
                Position::new(line, left),
                Position::new(line, right),
            )),
            range_length: None,
            text: text.into(),
        }
    }

    #[test]
    fn crlf_utf16_and_chained_edits() {
        let text = "a\r\n中💡x\r\n";
        let lines = Lines::new(text);
        let lamp = text.find('💡').unwrap();
        assert_eq!(
            lines.range(text, lamp..lamp + 4),
            Range::new(Position::new(1, 1), Position::new(1, 3))
        );
        assert_eq!(lines.byte(text, Position::new(1, 2)), None);
        assert_eq!(lines.byte(text, Position::new(1, 90)), Some(text.len() - 2));
        assert_eq!(lines.position(text, text.len()), Position::new(2, 0));
        assert_eq!(
            apply(text, vec![edit(1, 1, 3, "y\n"), edit(2, 0, 1, "z")]).unwrap(),
            "a\r\n中y\nz\r\n"
        );
    }

    #[test]
    fn invalid_batch_is_atomic_and_full_replacement_resets_coordinates() {
        assert!(apply("ok", vec![edit(0, 0, 1, "x"), edit(1, 0, 1, "y")]).is_none());
        assert!(apply("ok", vec![edit(0, 2, 0, "y")]).is_none());
        let mut full = edit(0, 0, 0, "a\nb");
        full.range = None;
        assert_eq!(
            apply("old", vec![full, edit(1, 0, 1, "c")]).unwrap(),
            "a\nc"
        );
    }
}
