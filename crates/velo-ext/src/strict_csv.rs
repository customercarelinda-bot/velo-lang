//! Shared by std.csv and std.game.i18n on both desktop and Wasm.
use std::io::{self, Read};

// The csv crate recovers from malformed quoting, including EOF in a
// quoted field. Reject these cases before an incomplete row can be used.
#[derive(Clone, Copy)]
enum Field {
    Start,
    Plain,
    Quoted,
    AfterQuote,
}

struct CheckQuotes<R> {
    input: R,
    field: Field,
    offset: u64,
}

impl<R: Read> Read for CheckQuotes<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use Field::*;
        let n = self.input.read(buf)?;
        let invalid = |offset, why| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("CSV byte {offset}: {why}"),
            )
        };
        if n == 0 && !buf.is_empty() && matches!(self.field, Quoted) {
            return Err(invalid(self.offset, "unterminated quoted field"));
        }
        for &byte in &buf[..n] {
            self.field = match (self.field, byte) {
                (Quoted, b'"') => AfterQuote,
                (Quoted, _) | (Start | AfterQuote, b'"') => Quoted,
                (_, b',' | b'\r' | b'\n') => Start,
                (AfterQuote, _) => {
                    return Err(invalid(self.offset, "expected delimiter after quote"));
                }
                (Plain, b'"') => return Err(invalid(self.offset, "quote in unquoted field")),
                _ => Plain,
            };
            self.offset += 1;
        }
        Ok(n)
    }
}

pub fn reader(mut input: impl Read) -> Result<csv::Reader<impl Read>, String> {
    // BOM detection must work even when Read returns one byte at a time.
    let mut prefix = Vec::with_capacity(3);
    input
        .by_ref()
        .take(3)
        .read_to_end(&mut prefix)
        .map_err(|e| e.to_string())?;
    let bom = prefix.starts_with(b"\xef\xbb\xbf");
    if bom {
        prefix.clear();
    }
    Ok(csv::Reader::from_reader(CheckQuotes {
        input: io::Cursor::new(prefix).chain(input),
        field: Field::Start,
        offset: if bom { 3 } else { 0 },
    }))
}
