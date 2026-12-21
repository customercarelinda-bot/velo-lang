//! std.io / std.fmt / std.fs / std.os / std.cli / std.time 的系统边界。
//! ABI 只传递借用的字槽。输入句柄共享时，加锁保护整个 token 的读取。
mod files;

use super::*;
use crate::{ScannerHandle, WriterHandle};
use std::fmt::Display;
use std::fs::File;
use std::io::{Cursor, Write};
use std::sync::{Mutex, MutexGuard, OnceLock};

type WordResult = Result<i64, RtError>;

// 捕获可恢复的系统错误，把失败编码成 Velo 的 Err(String)。
pub(super) fn fallible<T, E: Display>(
    result: Result<T, E>,
    refs: bool,
    encode: impl FnOnce(T) -> WordResult,
) -> WordResult {
    match result {
        Ok(value) => ok(encode(value)?, refs),
        Err(error) => err(error.to_string()),
    }
}

pub(super) fn unit<E: Display>(result: Result<(), E>) -> WordResult {
    fallible(result, false, |()| Ok(0))
}

fn option_text(value: Option<String>) -> WordResult {
    match value {
        Some(s) => some(string(s)?, true),
        None => none(),
    }
}

fn stdin() -> &'static Mutex<ScannerHandle> {
    // 不能重复创建 BufReader，否则一个扫描器预读的字节对另一个扫描器不可见。
    static INPUT: OnceLock<Mutex<ScannerHandle>> = OnceLock::new();
    INPUT.get_or_init(|| Mutex::new(ScannerHandle::new(Box::new(std::io::stdin()))))
}

enum Reader {
    Standard,
    Private(Mutex<ScannerHandle>),
}

fn standard_input() -> Result<MutexGuard<'static, ScannerHandle>, RtError> {
    stdin()
        .lock()
        .map_err(|_| invalid("input buffer is poisoned"))
}

fn scanner<'a>(handle: i64) -> Result<MutexGuard<'a, ScannerHandle>, RtError> {
    let reader = match get::<Reader>(handle)? {
        Reader::Standard => stdin(),
        Reader::Private(input) => input,
    };
    reader
        .lock()
        .map_err(|_| invalid("input buffer is poisoned"))
}

fn from_text(source: i64) -> WordResult {
    let data = Cursor::new(text(source)?.as_bytes().to_owned());
    owned(Reader::Private(Mutex::new(ScannerHandle::new(Box::new(
        data,
    )))))
}

fn from_file(path: i64) -> WordResult {
    fallible(velo_game::vpak::open(text(path)?), true, |f| {
        owned(Reader::Private(Mutex::new(ScannerHandle::new(Box::new(f)))))
    })
}

fn required<T>(value: Option<T>) -> Result<T, RtError> {
    value.ok_or_else(|| invalid("unexpected end of input"))
}

pub(crate) fn next_token_value() -> Result<VeloStr, RtError> {
    required(standard_input()?.token_with(VeloStr::try_from_str)?)
}

fn line_ints(line: &str) -> Result<Words, RtError> {
    let mut data = VeloVec::new();
    for (index, word) in line.split_whitespace().enumerate() {
        let value = word.parse::<i64>().map_err(|e| {
            invalid(format!(
                "input_ints: invalid integer at position {}: {e}",
                index + 1
            ))
        })?;
        data.try_push(value)?;
    }
    Ok(Words {
        data: data.into(),
        refs: false,
    })
}

// 一个调用只加一次锁，直接写入 Velo 向量，避免按元素跨越 ABI。
fn scan_ints(handle: i64, count: i64) -> Result<Words, RtError> {
    let n = usize::try_from(count).map_err(|_| invalid("negative token count"))?;
    let mut data = VeloVec::try_with_capacity(n)?;
    // Like scan_pack, zero denotes the prelude's shared stdin cursor.
    let mut reader = if handle == 0 {
        standard_input()?
    } else {
        scanner(handle)?
    };
    reader.read_batch(n, |value| data.try_push(value))?;
    Ok(Words {
        data: data.into(),
        refs: false,
    })
}

/// # Safety
/// input 借用有效读句柄，0 表示预导入的标准输入。rest 为调用方独占的 count - 1 个 i64 槽。
unsafe fn scan_pack(input: i64, rest: i64, count: i64) -> WordResult {
    let out = rest as *mut i64;
    if !(2..=32768).contains(&count) || out.is_null() || !out.is_aligned() {
        return Err(invalid("invalid scanner output slots"));
    }
    let mut reader = if input == 0 {
        standard_input()?
    } else {
        scanner(input)?
    };
    let first = required(reader.read_i64()?)?;
    let mut i = 0;
    reader.read_batch(count as usize - 1, |n| {
        // SAFETY: velo_scanner_pack 的调用约定要求 count - 1 个独占的 i64 槽。
        unsafe { out.add(i).write(n) };
        i += 1;
        Ok(())
    })?;
    Ok(first)
}

enum Output {
    Stream(WriterHandle),
    Memory(Vec<u8>),
}

fn writer<'a>(handle: i64) -> Result<MutexGuard<'a, Output>, RtError> {
    get::<Mutex<Output>>(handle)?
        .lock()
        .map_err(|_| invalid("output buffer is poisoned"))
}

fn stream(out: impl Write + Send + 'static) -> WordResult {
    owned(Mutex::new(Output::Stream(WriterHandle::new(Box::new(out)))))
}

fn pad(input: &str, width: i64, left: bool) -> Result<String, RtError> {
    if !(0..=1_048_576).contains(&width) {
        return Err(invalid("padding width must be in 0..=1048576"));
    }
    let width = width as usize;
    Ok(if left {
        format!("{input:>width$}")
    } else {
        format!("{input:<width$}")
    })
}

fn render<'a>(
    pattern: &str,
    mut args: impl Iterator<Item = &'a str>,
) -> Result<String, &'static str> {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => match chars.next() {
                Some('{') => out.push('{'),
                Some('}') => out.push_str(args.next().ok_or("missing format argument")?),
                _ => return Err("expected {} or {{"),
            },
            '}' if chars.next() == Some('}') => out.push('}'),
            '}' => return Err("unmatched closing brace"),
            c => out.push(c),
        }
    }
    if args.next().is_some() {
        return Err("unused format argument");
    }
    Ok(out)
}

fn option_prefix(token: &str) -> i64 {
    match token.as_bytes() {
        [b'-', b'-', a, ..] if *a != b'=' => 2,
        [b'-', a, ..] if !matches!(*a, b'-' | b'=' | b'.' | b'0'..=b'9') => 1,
        _ => 0,
    }
}

std_exports! {
    fn velo_std_glob(pattern) {
        let matches = glob::glob(text(pattern)?).map_err(|e| invalid(e.to_string()))?;
        let mut paths = Vec::new();
        for entry in matches {
            let path = entry.map_err(|e| invalid(e.to_string()))?;
            paths.push(path.into_os_string().into_string().map_err(|_| invalid("glob: non-UTF-8 path"))?);
        }
        paths.sort_unstable();
        strings(paths)
    }
    fn velo_std_input(prompt) {
        crate::write_stdout(text(prompt)?.as_bytes())?;
        owned(required(standard_input()?.input_line_with(VeloStr::try_from_str)?)?)
    }
    fn velo_std_input_int() { required(standard_input()?.read_i64()?) }
    fn velo_std_input_float() { Ok(required(standard_input()?.read_f64()?)?.to_bits() as i64) }
    fn velo_std_input_token() { owned(next_token_value()?) }
    fn velo_std_input_ints() {
        owned(required(standard_input()?.input_line_with(line_ints)?)?)
    }
    fn velo_std_io_write(value) {
        crate::write_stdout(text(value)?.as_bytes())?;
        Ok(0)
    }
    fn velo_std_io_read_line() {
        let line = standard_input()?.read_line();
        fallible(line, true, option_text)
    }
    fn velo_std_scanner_stdin() { owned(Reader::Standard) }
    fn velo_std_scanner_text(source) { from_text(source) }
    fn velo_std_scanner_file(path) { from_file(path) }
    fn velo_std_scanner_int(input) { required(scanner(input)?.read_i64()?) }
    fn velo_scanner_pack(input, rest, count) { unsafe { scan_pack(input, rest, count) } }
    fn velo_std_scanner_ints(input, n) { owned(scan_ints(input, n)?) }
    fn velo_std_scanner_try_ints(input, n) { fallible(scan_ints(input, n), true, owned) }
    fn velo_std_scanner_uint(input) { Ok(required(scanner(input)?.read_u64()?)? as i64) }
    fn velo_std_scanner_float(input) { Ok(required(scanner(input)?.read_f64()?)?.to_bits() as i64) }
    fn velo_std_scanner_token(input) { owned(required(scanner(input)?.token_with(VeloStr::try_from_str)?)?) }
    fn velo_std_scanner_try_int(input) {
        fallible(scanner(input)?.read_i64(), true, |v| match v {
            Some(x) => some(x, false),
            None => none(),
        })
    }
    fn velo_std_scanner_try_token(input) {
        fallible(scanner(input)?.token_with(VeloStr::try_from_str), true, |v| match v {
            Some(word) => some(owned(word)?, true),
            None => none(),
        })
    }
    fn velo_std_scanner_line(input) {
        fallible(scanner(input)?.read_line(), true, option_text)
    }
    fn velo_std_reader_stdin() { owned(Reader::Standard) }
    fn velo_std_reader_text(source) { from_text(source) }
    fn velo_std_reader_file(path) { from_file(path) }
    fn velo_std_reader_line(input) {
        fallible(scanner(input)?.read_line(), true, option_text)
    }
    fn velo_std_writer_stdout() { stream(std::io::stdout()) }
    fn velo_std_fast_writer_stdout() { stream(std::io::stdout()) }
    fn velo_std_fast_writer_memory() { owned(Mutex::new(Output::Memory(Vec::new()))) }
    fn velo_std_fast_writer_file(path) {
        fallible(File::create(text(path)?), true, stream)
    }
    fn velo_std_fast_writer_int(output, value, newline) {
        match &mut *writer(output)? {
            Output::Stream(w) => {
                if newline != 0 { w.writeln_i64(value)?; } else { w.write_i64(value)?; }
            }
            Output::Memory(w) => crate::io::append_integer(w, value.unsigned_abs(), value < 0, newline != 0),
        }
        Ok(0)
    }
    fn velo_std_fast_writer_bytes(output, data) {
        let bytes = text(data)?.as_bytes();
        match &mut *writer(output)? {
            Output::Stream(w) => w.write_bytes(bytes)?,
            Output::Memory(w) => w.write_all(bytes)?,
        }
        Ok(0)
    }
    fn velo_std_fast_writer_flush(output) {
        if let Output::Stream(w) = &mut *writer(output)? { w.flush()?; }
        Ok(0)
    }
    fn velo_std_fast_writer_contents(output) {
        match &*writer(output)? {
            Output::Memory(w) => string(std::str::from_utf8(w).map_err(|_| invalid("invalid UTF-8"))?),
            Output::Stream(_) => Err(invalid("contents() requires FastWriter.memory()")),
        }
    }
    fn velo_std_writer_memory() { owned(Mutex::new(Output::Memory(Vec::new()))) }
    fn velo_std_writer_file(path) {
        fallible(File::create(text(path)?), true, stream)
    }
    fn velo_std_writer_bytes(output, data) {
        let bytes = text(data)?.as_bytes();
        unit(match &mut *writer(output)? {
            Output::Stream(w) => w.write_bytes(bytes),
            Output::Memory(w) => w.write_all(bytes),
        })
    }
    fn velo_std_writer_int(output, value) {
        unit(match &mut *writer(output)? {
            Output::Stream(w) => w.write_i64(value),
            Output::Memory(w) => {
                crate::io::append_integer(w, value.unsigned_abs(), value < 0, false);
                Ok(())
            }
        })
    }
    fn velo_std_writer_flush(output) {
        unit(match &mut *writer(output)? {
            Output::Stream(w) => w.flush(),
            Output::Memory(w) => w.flush(),
        })
    }
    fn velo_std_writer_contents(output) {
        match &*writer(output)? {
            Output::Stream(_) => err("contents() requires BufferedWriter.memory()"),
            Output::Memory(w) => fallible(std::str::from_utf8(w), true, string),
        }
    }
    fn velo_std_fmt_fixed(value, places) {
        if !(0..=1024).contains(&places) {return Err(invalid("precision must be in 0..=1024"));}
        let value = f64::from_bits(value as u64);
        string(format!("{value:.prec$}", prec=places as usize))
    }
    fn velo_std_fmt_hex(value) { string(format!("{value:x}")) }
    fn velo_std_fmt_pad(value, width, left) { string(pad(text(value)?, width, left != 0)?) }
    fn velo_std_fmt_template(pattern, values) {
        let parts = items(values)?.iter().map(|&v| text(v)).collect::<Result<Vec<_>,_>>()?;
        fallible(render(text(pattern)?, parts.into_iter()), true, string)
    }

    fn velo_std_fs_join(base, child) {
        string(files::utf8(std::path::Path::new(text(base)?).join(text(child)?))?)
    }
    fn velo_std_fs_parent(path) {
        string(files::utf8(std::path::Path::new(text(path)?).parent().unwrap_or_else(||std::path::Path::new("")))?)
    }
    fn velo_std_fs_filename(path) {
        string(std::path::Path::new(text(path)?).file_name().and_then(|v| v.to_str()).unwrap_or(""))
    }
    fn velo_std_fs_extension(path) {
        string(std::path::Path::new(text(path)?).extension().and_then(|v| v.to_str()).unwrap_or(""))
    }
    fn velo_std_fs_exists(path) { Ok(velo_game::vpak::exists(text(path)?) as i64) }
    fn velo_std_fs_is_dir(path) { Ok(velo_game::vpak::is_dir(text(path)?) as i64) }
    fn velo_std_fs_is_file(path) { Ok(velo_game::vpak::is_file(text(path)?) as i64) }
    fn velo_std_fs_read_text(path) { fallible(crate::read_text(text(path)?), true, string) }
    fn velo_std_fs_read_bytes(path) {
        fallible(files::read_bytes(text(path)?), true, owned)
    }
    fn velo_std_fs_write_bytes(path, data) {
        unit(files::write_bytes(text(path)?, items(data)?))
    }
    fn velo_std_fs_write_text(path, contents) { unit(crate::write_text(text(path)?, text(contents)?)) }
    fn velo_std_fs_append_text(path, contents) {
        let data = text(contents)?.as_bytes();
        unit(File::options().create(true).append(true).open(text(path)?).and_then(|mut f| f.write_all(data)))
    }
    fn velo_std_fs_read_lines(path) { fallible(files::read_lines(text(path)?), true, strings) }
    fn velo_std_fs_write_lines(path, lines) { unit(files::write_lines(text(path)?, items(lines)?)) }
    fn velo_std_fs_directory(path, recursive) {
        fallible(files::directory(text(path)?, recursive != 0), true, strings)
    }
    fn velo_std_fs_create_dir_all(path) { unit(std::fs::create_dir_all(text(path)?)) }
    fn velo_std_fs_make_temp_dir() { fallible(files::temporary(), true, string) }
    fn velo_std_fs_remove_file(path) { unit(std::fs::remove_file(text(path)?)) }
    fn velo_std_fs_remove_dir(path) { unit(std::fs::remove_dir(text(path)?)) }

    fn velo_std_env_get(name) {
        let key = text(name)?;
        if key.is_empty() || key.contains(['\0', '=']) {
            return err("invalid environment variable name");
        }
        match std::env::var(key) {
            Ok(value) => ok(some(string(value)?, true)?, true),
            Err(std::env::VarError::NotPresent) => ok(none()?, true),
            Err(std::env::VarError::NotUnicode(_)) => err("environment value is not UTF-8"),
        }
    }
    fn velo_std_os_getenv(name) {
        let key = text(name)?;
        if key.contains('\0') {return Err(invalid("environment variable name contains NUL"));}
        match std::env::var(key) {
            Ok(value) => some(string(value)?, true),
            Err(std::env::VarError::NotPresent) => none(),
            Err(std::env::VarError::NotUnicode(_)) => Err(invalid("environment value is not UTF-8")),
        }
    }
    fn velo_std_os_cwd() {
        fallible(std::env::current_dir().map_err(RtError::from).and_then(files::utf8), true, string)
    }
    fn velo_std_os_temp_dir() { string(files::utf8(std::env::temp_dir())?) }
    fn velo_std_os_platform() { string(std::env::consts::OS) }
    fn velo_std_os_arch() { string(std::env::consts::ARCH) }
    fn velo_std_os_pid() { Ok(i64::from(std::process::id())) }
    fn velo_std_os_exit(status) {
        std::io::Write::flush(&mut std::io::stdout()).map_err(|e| invalid(e.to_string()))?;
        let audit = crate::velo_audit_finish();
        std::process::exit(if status == 0 { audit } else { status as i32 })
    }
    fn velo_std_os_separator() { string(std::path::MAIN_SEPARATOR_STR) }

    fn velo_std_cli_args() {
        strings(super::arguments().iter().map(|s| s.to_string_lossy().into_owned()).collect())
    }
    fn velo_std_process_args() {
        let args = super::arguments().iter().map(|s| s.to_str().map(str::to_owned));
        match args.collect::<Option<Vec<_>>>() {
            Some(values) => ok(strings(values)?, true),
            None => err("program argument is not UTF-8"),
        }
    }
    fn velo_std_cli_prefix(token) { Ok(option_prefix(text(token)?)) }
    fn velo_std_cli_equals(token) { Ok(text(token)?.find('=').map_or(-1, |i| i as i64)) }

    fn velo_std_time_timestamp_ns() { Ok(crate::clock_unix_ns()? as i64) }
    fn velo_std_time_monotonic_ns() { Ok(crate::timer_now_ns()? as i64) }
    fn velo_std_time_instant() { owned(crate::timer_now_ns()?) }
    fn velo_std_time_elapsed_ns(start) {
        let ns = crate::timer_now_ns()?.checked_sub(*get::<u64>(start)?).ok_or_else(|| invalid("invalid start time"))?;
        Ok(ns as i64)
    }
    fn velo_std_time_sleep_ms(duration) {
        std::thread::sleep(std::time::Duration::from_millis(duration as u64));
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_ints_accepts_only_signed_integers_and_preserves_empty_lines() {
        let words = line_ints(" -9223372036854775808 \t+23\u{3000}9223372036854775807  ").unwrap();
        assert!(!words.refs);
        assert_eq!(&words.data[..], &[i64::MIN, 23, i64::MAX]);
        assert!(line_ints("  \t").unwrap().data.is_empty());
        for bad in ["3.14", "1 2three", "9223372036854775808", "-"] {
            assert!(line_ints(bad).is_err());
        }
    }

    #[test]
    fn unpack_writes_only_the_expected_slots_and_leaves_the_following_token() {
        let input = string(" ".repeat(128 * 1024 - 1) + "-7 +8 9 10 11").unwrap();
        let scan = from_text(input).unwrap();
        release(input);
        let mut slots = [12345_i64; 5];
        let output = slots[1..4].as_mut_ptr() as i64;
        // SAFETY: the 3 slots above are exclusive and this handle is alive.
        assert_eq!(unsafe { scan_pack(scan, output, 4) }.unwrap(), -7);
        assert_eq!(slots, [12345, 8, 9, 10, 12345]);
        assert_eq!(scanner(scan).unwrap().read_i64().unwrap(), Some(11));
        assert!(unsafe { scan_pack(scan, output, 4) }.is_err());
        release(scan);
    }

    #[test]
    fn batch_reads_across_multiple_buffers_and_preserves_the_following_token() {
        let input = string(" -9223372036854775808".repeat(10_000) + " 42").unwrap();
        let scan = from_text(input).unwrap();
        release(input);
        assert!(scan_ints(scan, -1).is_err());
        let values = scan_ints(scan, 10_000).unwrap();
        assert_eq!(values.data.len(), 10_000);
        assert!(values.data.iter().all(|&n| n == i64::MIN));
        assert_eq!(scanner(scan).unwrap().read_i64().unwrap(), Some(42));
        assert!(scan_ints(scan, 1).is_err());
        release(scan);
    }

    #[test]
    fn template_handles_escaped_braces_and_rejects_arity_mismatches() {
        assert_eq!(
            render("{{{}-{}}}", ["α", "λ"].into_iter()),
            Ok("{α-λ}".to_owned())
        );
        assert!(render("}", [].into_iter()).is_err());
        assert!(render("{}", [].into_iter()).is_err());
        assert!(render("", ["unused"].into_iter()).is_err());
    }

    #[test]
    fn padding_keeps_unicode_scalars_intact() {
        assert_eq!(pad("快", 3, true).unwrap(), "  快");
        assert_eq!(pad("长串", 1, false).unwrap(), "长串");
        assert!(pad("a", -1, true).is_err());
    }

    #[test]
    fn options_do_not_consume_negative_numbers_or_end_marker() {
        for key in ["-1", "-.5", "--", "-", "abc"] {
            assert_eq!(option_prefix(key), 0);
        }
        assert_eq!(option_prefix("-o"), 1);
        assert_eq!(option_prefix("--x=y"), 2);
    }
}
