use super::{into_text, text};
use crate::{ErrorKind, RtError};
use std::io::{self, BufRead, BufReader, Read, Write};

pub(super) const CAPACITY: usize = 128 * 1024;

const SPACE: u8 = 10;
const MINUS: u8 = 11;
const PLUS: u8 = 12;
const DECIMAL: [u8; 256] = {
    let mut table = [u8::MAX; 256];
    let mut i = 0;
    while i < 10 {
        table[b'0' as usize + i] = i as u8;
        i += 1;
    }
    table[b' ' as usize] = SPACE;
    i = 9;
    while i <= 13 {
        table[i] = SPACE;
        i += 1;
    }
    table[b'-' as usize] = MINUS;
    table[b'+' as usize] = PLUS;
    table
};

// Each lane's high bit identifies a non-digit. Only the first such lane
// matters: a borrow or carry cannot propagate out of a valid ASCII digit.
#[inline(always)]
fn digit_prefix(word: u64) -> u32 {
    let invalid =
        word.wrapping_sub(0x3030_3030_3030_3030) | word.wrapping_add(0x4646_4646_4646_4646);
    (invalid & 0x8080_8080_8080_8080).trailing_zeros() / 8
}

// Read little-endian independent of host endianness. After left padding,
// combine digit pairs AB, CD, EF, GH in parallel. The high half contains
// AB * 1_000_000 + CD * 10_000 + EF * 100 + GH.
#[inline(always)]
fn decode(word: u64, digits: u32) -> u32 {
    debug_assert!((1..=8).contains(&digits));
    let lanes = (word << (64 - 8 * digits)) & 0x0f0f_0f0f_0f0f_0f0f;
    let pairs = lanes.wrapping_mul(10).wrapping_add(lanes >> 8);
    let even = pairs & 0x0000_00ff_0000_00ff;
    let odd = (pairs >> 16) & 0x0000_00ff_0000_00ff;
    let a = even.wrapping_mul((1_000_000 << 32) | 100);
    let b = odd.wrapping_mul((10_000 << 32) | 1);
    (a.wrapping_add(b) >> 32) as u32
}

// Do not consume bytes until a complete, delimited integer has been
// validated. The checked streaming path handles signs split by a refill,
// longer magnitudes, missing delimiters at EOF and malformed tokens.
#[inline(always)]
fn decimal<const SIGNED: bool>(input: &[u8]) -> Option<(i64, usize)> {
    // Delimiters are kept by the scanner. In the usual one-separator
    // case this lets the CPU fetch all eight lanes at a fixed offset.
    let head = input.first_chunk::<9>()?;
    if !whitespace(head[0]) {
        return None;
    }
    let class = DECIMAL[head[1] as usize];
    let negative = SIGNED && class == MINUS;
    let sign = negative || class == PLUS;
    let mut word = u64::from_le_bytes(head[1..].try_into().unwrap());
    if sign {
        word = (word & !0xff) | 0x30;
    }
    let n = digit_prefix(word);
    if n <= u32::from(sign) {
        return None;
    }
    let mut end = 1 + n as usize;
    let mut value = i64::from(decode(word, n));
    if n == 8 {
        // Most 32-bit numbers need at most two more digits.
        while end < 17 {
            let digit = DECIMAL[*input.get(end)? as usize];
            if digit > 9 {
                break;
            }
            value = value * 10 + i64::from(digit);
            end += 1;
        }
    }
    if !whitespace(*input.get(end)?) {
        return None;
    }
    Some((if negative { -value } else { value }, end))
}

/// 整数按块直接累积。只有跨缓冲区的字符串或浮点词元需要拼接。
pub struct VeloScanner<R> {
    reader: BufReader<R>,
    carry: Vec<u8>,
    // Token readers leave the delimiter unread for std.io.read_line().
    // Prelude line input alone may advance past that pending line ending.
    after_token: bool,
}

impl VeloScanner<io::Stdin> {
    pub fn stdin() -> Self {
        Self::new(io::stdin())
    }
}

impl<R: Read> VeloScanner<R> {
    pub fn new(reader: R) -> Self {
        Self::with_capacity(CAPACITY, reader)
    }

    pub fn with_capacity(capacity: usize, reader: R) -> Self {
        Self {
            reader: BufReader::with_capacity(capacity.max(1), reader),
            carry: Vec::new(),
            after_token: false,
        }
    }

    /// 跳过前导 ASCII 空白。词元后的分隔符留给下次调用，使行读取不越过换行。
    /// 无效词元也按整个词元消耗，调用者可以继续读取。
    fn token<T>(
        &mut self,
        parse: impl FnOnce(&[u8]) -> Result<T, RtError>,
    ) -> Result<Option<T>, RtError> {
        self.carry.clear();
        self.after_token = true;
        loop {
            let chunk = match self.reader.fill_buf() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if chunk.is_empty() {
                return if self.carry.is_empty() {
                    Ok(None)
                } else {
                    parse(&self.carry).map(Some)
                };
            }

            let mut start = 0;
            if self.carry.is_empty() {
                while start < chunk.len() && whitespace(chunk[start]) {
                    start += 1;
                }
            }
            let mut end = start;
            while end < chunk.len() && !whitespace(chunk[end]) {
                end += 1;
            }
            if end < chunk.len() {
                let value = if self.carry.is_empty() {
                    parse(&chunk[start..end])
                } else {
                    self.carry.extend_from_slice(&chunk[start..end]);
                    parse(&self.carry)
                };
                self.reader.consume(end);
                return value.map(Some);
            }
            self.carry.extend_from_slice(&chunk[start..end]);
            self.reader.consume(end);
        }
    }

    #[inline]
    pub fn read_i64(&mut self) -> Result<Option<i64>, RtError> {
        if let Some((n, end)) = decimal::<true>(self.reader.buffer()) {
            self.after_token = true;
            self.reader.consume(end);
            return Ok(Some(n));
        }
        self.read_i64_slow()
    }

    #[inline(never)]
    fn read_i64_slow(&mut self) -> Result<Option<i64>, RtError> {
        let Some((negative, magnitude)) = self.integer(true)? else {
            return Ok(None);
        };
        if negative && magnitude == 1u64 << 63 {
            return Ok(Some(i64::MIN));
        }
        let value = i64::try_from(magnitude).map_err(|_| overflow())?;
        Ok(Some(if negative { -value } else { value }))
    }

    pub fn read_u64(&mut self) -> Result<Option<u64>, RtError> {
        if let Some((n, end)) = decimal::<false>(self.reader.buffer()) {
            self.after_token = true;
            self.reader.consume(end);
            return Ok(Some(n as u64));
        }
        Ok(self.integer(false)?.map(|(_, value)| value))
    }

    /// Commit one cursor advance per contiguous run. Leave the delimiter
    /// following the last requested integer for subsequent line operations.
    pub(crate) fn read_batch(
        &mut self,
        mut count: usize,
        mut emit: impl FnMut(i64) -> Result<(), RtError>,
    ) -> Result<(), RtError> {
        if count == 0 {
            return Ok(());
        }
        self.after_token = true;
        loop {
            let chunk = self.reader.buffer();
            let mut cursor = 0;
            while let Some((n, used)) = decimal::<true>(&chunk[cursor..]) {
                cursor += used;
                if let Err(e) = emit(n) {
                    self.reader.consume(cursor);
                    return Err(e);
                }
                count -= 1;
                if count == 0 {
                    self.reader.consume(cursor);
                    return Ok(());
                }
            }
            self.reader.consume(cursor);
            let n = self
                .read_i64_slow()?
                .ok_or_else(|| RtError::new(ErrorKind::Invalid, "unexpected end of input"))?;
            emit(n)?;
            count -= 1;
            if count == 0 {
                return Ok(());
            }
        }
    }

    /// 符号和数字可分处不同的块。即使溢出也读完词元，保留末尾分隔符供 read_line。
    fn integer(&mut self, signed: bool) -> Result<Option<(bool, u64)>, RtError> {
        self.after_token = true;
        let (mut started, mut negative, mut digits) = (false, false, false);
        let mut magnitude = 0u64;
        let mut error = None;
        loop {
            let chunk = match self.reader.fill_buf() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if chunk.is_empty() {
                break;
            }
            let mut i = 0;
            if !started {
                while i < chunk.len() && whitespace(chunk[i]) {
                    i += 1;
                }
                if i < chunk.len() {
                    started = true;
                    negative = signed && chunk[i] == b'-';
                    if negative || chunk[i] == b'+' {
                        i += 1;
                    }
                }
            }
            while i < chunk.len() && !whitespace(chunk[i]) {
                let digit = DECIMAL[chunk[i] as usize];
                i += 1;
                if error.is_some() {
                    continue;
                }
                if digit > 9 {
                    error = Some(RtError::new(ErrorKind::Invalid, "invalid decimal digit"));
                } else if let Some(n) = magnitude
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(u64::from(digit)))
                {
                    magnitude = n;
                    digits = true;
                } else {
                    error = Some(overflow());
                }
            }
            let complete = i < chunk.len();
            self.reader.consume(i);
            if complete {
                break;
            }
        }
        if let Some(e) = error {
            return Err(e);
        }
        if !started {
            return Ok(None);
        }
        if !digits {
            return Err(RtError::new(ErrorKind::Invalid, "expected decimal digits"));
        }
        Ok(Some((negative, magnitude)))
    }

    pub fn read_f64(&mut self) -> Result<Option<f64>, RtError> {
        self.token(|token| {
            text(token)?
                .parse()
                .map_err(|_| RtError::new(ErrorKind::Invalid, "invalid floating-point token"))
        })
    }

    pub(crate) fn token_with<T>(
        &mut self,
        parse: impl FnOnce(&str) -> Result<T, RtError>,
    ) -> Result<Option<T>, RtError> {
        self.token(|token| parse(text(token)?))
    }

    pub fn read_token(&mut self) -> Result<Option<String>, RtError> {
        self.token_with(|s| Ok(s.to_owned()))
    }

    /// 去掉末尾的 LF 或 CRLF，保留空行和独立的 CR。空文件或耗尽后返回 None。
    pub fn read_line(&mut self) -> Result<Option<String>, RtError> {
        self.after_token = false;
        let mut line = Vec::new();
        if self.reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        into_text(line).map(Some)
    }

    /// Keep blank lines and indentation, but don't mistake a pending line
    /// ending after a token for a new line of input.
    pub(crate) fn input_line_with<T>(
        &mut self,
        parse: impl FnOnce(&str) -> Result<T, RtError>,
    ) -> Result<Option<T>, RtError> {
        let mut after_token = std::mem::take(&mut self.after_token);
        loop {
            let chunk = match self.reader.fill_buf() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if chunk.is_empty() {
                return Ok(None);
            }
            if let Some(end) = chunk.iter().position(|&b| b == b'\n') {
                let line = &chunk[..end];
                let line = text(line.strip_suffix(b"\r").unwrap_or(line));
                if after_token && line.as_ref().is_ok_and(|s| s.trim().is_empty()) {
                    self.reader.consume(end + 1);
                    after_token = false;
                    continue;
                }
                // Validate and convert in place. A malformed line must still
                // be consumed so the next read starts at the next line.
                let result = line.and_then(parse);
                self.reader.consume(end + 1);
                return result.map(Some);
            }
            // A partial line (including the last unterminated one) needs an
            // owned buffer across refills. Keep the same CR/LF semantics.
            let Some(line) = self.read_line()? else {
                return Ok(None);
            };
            if !after_token || !line.trim().is_empty() {
                return parse(&line).map(Some);
            }
            after_token = false;
        }
    }

    #[cfg(test)]
    pub(crate) fn input_line(&mut self) -> Result<Option<String>, RtError> {
        self.input_line_with(|s| Ok(s.to_owned()))
    }
}

fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t'..=b'\r')
}

fn overflow() -> RtError {
    RtError::new(ErrorKind::Overflow, "integer token out of range")
}

/// 合并小块写入。需要观察 I/O 错误时应显式 flush。
pub struct VeloWriter<W: Write> {
    sink: Option<W>,
    pending: Vec<u8>,
    limit: usize,
    in_write: bool,
}

impl VeloWriter<io::Stdout> {
    pub fn stdout() -> Self {
        Self::new(io::stdout())
    }
}

impl<W: Write> Write for VeloWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit.saturating_sub(self.pending.len()) {
            self.drain()?;
            if buf.len() >= self.limit {
                return self.sink.as_mut().unwrap().write(buf);
            }
        }
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.drain()?;
        self.sink.as_mut().unwrap().flush()
    }
}

impl<W: Write> Drop for VeloWriter<W> {
    fn drop(&mut self) {
        // An underlying Write may have panicked after a partial write.
        // Never replay an unknown prefix during unwinding.
        if !self.in_write && self.sink.is_some() {
            let _ = self.drain();
        }
    }
}

impl<W: Write> VeloWriter<W> {
    pub fn new(writer: W) -> Self {
        Self::with_capacity(CAPACITY, writer)
    }

    pub fn with_capacity(capacity: usize, writer: W) -> Self {
        Self {
            sink: Some(writer),
            pending: Vec::with_capacity(capacity.max(21)),
            limit: capacity.max(1),
            in_write: false,
        }
    }

    pub fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        self.write_all(data)
    }

    pub fn write_i64(&mut self, value: i64) -> io::Result<()> {
        self.integer(value.unsigned_abs(), value < 0, false)
    }

    pub fn writeln_i64(&mut self, value: i64) -> io::Result<()> {
        self.integer(value.unsigned_abs(), value < 0, true)
    }

    pub fn write_u64(&mut self, value: u64) -> io::Result<()> {
        self.integer(value, false, false)
    }

    pub fn write_f64(&mut self, value: f64) -> io::Result<()> {
        write!(self, "{value}")
    }

    pub fn flush(&mut self) -> io::Result<()> {
        Write::flush(self)
    }

    pub fn into_inner(mut self) -> io::Result<W> {
        self.flush()?;
        Ok(self.sink.take().unwrap())
    }

    #[cold]
    fn drain(&mut self) -> io::Result<()> {
        let mut written = 0;
        let sink = self.sink.as_mut().unwrap();
        while written < self.pending.len() {
            self.in_write = true;
            let result = sink.write(&self.pending[written..]);
            self.in_write = false;
            let error = match result {
                Ok(0) => io::ErrorKind::WriteZero.into(),
                Ok(n) => {
                    written += n;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => e,
            };
            // A retry must start at the first byte the sink did not accept.
            self.pending.drain(..written);
            return Err(error);
        }
        self.pending.clear();
        Ok(())
    }

    #[inline]
    fn integer(&mut self, value: u64, negative: bool, newline: bool) -> io::Result<()> {
        if self.pending.len() + 21 > self.limit {
            self.drain()?;
        }
        append_integer(&mut self.pending, value, negative, newline);
        if self.limit < 21 && self.pending.len() >= self.limit {
            self.drain()?;
        }
        Ok(())
    }
}

// Append in display order directly into the final block or memory sink.
// The leading group has one to four digits, subsequent groups always four.
#[inline]
pub(crate) fn append_integer(out: &mut Vec<u8>, value: u64, negative: bool, newline: bool) {
    #[inline(always)]
    fn first(out: &mut Vec<u8>, n: usize) {
        if n < 10_000 {
            let skip = usize::from(n < 10) + usize::from(n < 100) + usize::from(n < 1000);
            out.extend_from_slice(&QUADS[n][skip..]);
        } else {
            let hi = n / 10_000;
            let skip = usize::from(hi < 10) + usize::from(hi < 100) + usize::from(hi < 1000);
            out.extend_from_slice(&QUADS[hi][skip..]);
            out.extend_from_slice(&QUADS[n % 10_000]);
        }
    }
    #[inline(always)]
    fn eight(out: &mut Vec<u8>, n: usize) {
        out.extend_from_slice(&QUADS[n / 10_000]);
        out.extend_from_slice(&QUADS[n % 10_000]);
    }
    if negative {
        out.push(b'-');
    }
    const GROUP: u64 = 100_000_000;
    if value < GROUP {
        first(out, value as usize);
    } else {
        let high = value / GROUP;
        if high < GROUP {
            first(out, high as usize);
        } else {
            first(out, (high / GROUP) as usize);
            eight(out, (high % GROUP) as usize);
        }
        eight(out, (value % GROUP) as usize);
    }
    if newline {
        out.push(b'\n');
    }
}

static QUADS: [[u8; 4]; 10_000] = {
    let mut table = [[0; 4]; 10_000];
    let mut i = 0;
    while i < table.len() {
        table[i] = [
            b'0' + (i / 1000) as u8,
            b'0' + (i / 100 % 10) as u8,
            b'0' + (i / 10 % 10) as u8,
            b'0' + (i % 10) as u8,
        ];
        i += 1;
    }
    table
};
