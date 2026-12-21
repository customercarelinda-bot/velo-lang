use super::*;
use crate::{VeloStr, memory::owned, take_error, velo_arc_release};
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 只删除测试独占创建的单个文件。并发或重复运行时不会复用已有文件。
struct TempFile(PathBuf);

impl TempFile {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "velo-读写-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::File::create_new(&path) {
                Ok(_) => return Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create test file: {e}"),
            }
        }
    }

    fn path(&self) -> (*const u8, usize) {
        let path = self.0.to_str().unwrap();
        (path.as_ptr(), path.len())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn decimal_groups_round_trip_all_widths_and_batch_splits() {
    assert_eq!(super::buffer::CAPACITY, 128 * 1024);
    let mut input = String::new();
    let mut values = vec![0, i64::MIN, i64::MAX];
    for place in 0..=18 {
        let magnitude = 10_i64.pow(place);
        for n in [magnitude - 1, magnitude, magnitude + 1] {
            values.extend([n, -n]);
        }
    }
    for n in &values {
        input.push_str(&format!("{n:+} "));
    }
    input.push_str("tail\n");
    for capacity in (1..=33).chain([128 * 1024]) {
        let mut reader = VeloScanner::with_capacity(capacity, input.as_bytes());
        let mut got = Vec::new();
        for count in [0, 1, 2, 6, values.len() - 9] {
            reader
                .read_batch(count, |v| {
                    got.push(v);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(got, values);
        assert_eq!(reader.read_line().unwrap().as_deref(), Some(" tail"));
    }
}

#[test]
fn batch_errors_commit_only_the_consumed_prefix() {
    for capacity in [1, 5, 9, 27, 128 * 1024] {
        let mut s = VeloScanner::with_capacity(
            capacity,
            &b"101 -109 12345678x 202 18446744073709551616 303 404 505 tail\n"[..],
        );
        let mut out = Vec::new();
        let err = s
            .read_batch(4, |n| {
                out.push(n);
                Ok(())
            })
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert_eq!(out, [101, -109]);
        assert_eq!(s.read_i64().unwrap(), Some(202));
        assert_eq!(
            s.read_batch(1, |_| unreachable!()).unwrap_err().kind,
            ErrorKind::Overflow
        );
        assert!(
            s.read_batch(3, |v| {
                if v == 404 {
                    return Err(RtError::new(ErrorKind::Io, "stop"));
                }
                Ok(())
            })
            .is_err()
        );
        assert_eq!(s.read_i64().unwrap(), Some(505));
        assert_eq!(s.read_line().unwrap().as_deref(), Some(" tail"));
    }
}

#[test]
fn decimal_lane_validation_rejects_non_digits_before_delimiters() {
    // Exercise all possible byte values, including lane carry and borrow
    // boundaries. Only one whitespace separator is present before each token.
    for slot in 1..=8 {
        for byte in u8::MIN..=u8::MAX {
            if byte.is_ascii_digit() || matches!(byte, b' ' | b'\t'..=b'\r') {
                continue;
            }
            let mut data = *b"1 1234567890 9999999999\n";
            data[2 + slot] = byte;
            let mut reader = VeloScanner::new(&data[..]);
            assert_eq!(reader.read_i64().unwrap(), Some(1));
            assert_eq!(reader.read_u64().unwrap_err().kind, ErrorKind::Invalid);
            assert_eq!(reader.read_u64().unwrap(), Some(9_999_999_999));
        }
    }
}

#[test]
fn block_writer_keeps_only_the_unwritten_suffix_after_an_error() {
    #[derive(Default)]
    struct Sink {
        calls: usize,
        bytes: Vec<u8>,
    }
    impl Write for Sink {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.calls += 1;
            match self.calls {
                1 => Err(io::ErrorKind::Interrupted.into()),
                3 => Err(io::ErrorKind::BrokenPipe.into()),
                _ => {
                    let n = data.len().min(3);
                    self.bytes.extend_from_slice(&data[..n]);
                    Ok(n)
                }
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut w = VeloWriter::new(Sink::default());
    w.writeln_i64(i64::MIN).unwrap();
    w.write_u64(u64::MAX).unwrap();
    assert_eq!(w.flush().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    w.flush().unwrap();
    let bytes = w.into_inner().unwrap().bytes;
    assert_eq!(bytes, format!("{}\n{}", i64::MIN, u64::MAX).as_bytes());
}

#[test]
fn four_digit_table_matches_formatting_across_full_blocks() {
    let mut w = VeloWriter::new(Vec::new());
    let mut expected = Vec::new();
    for n in 0..10_000 {
        let value = 123_000_000_000_000_000_i64 + n * 100_000_000 + n;
        w.writeln_i64(value).unwrap();
        w.writeln_i64(-n).unwrap();
        writeln!(expected, "{value}\n{}", -n).unwrap();
    }
    assert_eq!(w.into_inner().unwrap(), expected);
}

#[test]
fn line_callback_consumes_invalid_utf8_and_bad_values() {
    for capacity in [1, 3, 128 * 1024] {
        let data = &b"12\r\n\xff\nbad\r\n ok \nfinal"[..];
        let mut s = VeloScanner::with_capacity(capacity, data);
        assert_eq!(s.read_i64().unwrap(), Some(12));
        assert_eq!(s.input_line().unwrap_err().kind, ErrorKind::Utf8);
        assert!(
            s.input_line_with::<()>(|_| Err(RtError::new(ErrorKind::Invalid, "bad")))
                .is_err()
        );
        assert_eq!(s.input_line().unwrap().as_deref(), Some(" ok "));
        assert_eq!(s.input_line().unwrap().as_deref(), Some("final"));
        assert_eq!(s.input_line().unwrap(), None);
    }
}

#[test]
fn scanner_handles_every_byte_split_including_inside_utf8() {
    let data = "\t \r\n\u{b}\u{c} +17 -9223372036854775808 18446744073709551615 -3.125e+2 测试🌊 !";
    for capacity in 0..=data.len() + 1 {
        let mut scanner = VeloScanner::with_capacity(capacity, data.as_bytes());
        assert_eq!(scanner.read_i64().unwrap(), Some(17));
        assert_eq!(scanner.read_i64().unwrap(), Some(i64::MIN));
        assert_eq!(scanner.read_u64().unwrap(), Some(u64::MAX));
        assert_eq!(scanner.read_f64().unwrap(), Some(-312.5));
        assert_eq!(scanner.read_token().unwrap().as_deref(), Some("测试🌊"));
        assert_eq!(scanner.read_token().unwrap().as_deref(), Some("!"));
        assert_eq!(scanner.read_u64().unwrap(), None);
        assert_eq!(scanner.read_line().unwrap(), None);
    }
}

#[test]
fn tokens_can_exceed_the_entire_buffer() {
    let word = "🌊".repeat(35_000);
    let input = format!("{word}\t{word}  ");
    let mut scanner = VeloScanner::new(input.as_bytes());
    for _ in 0..2 {
        assert_eq!(scanner.read_token().unwrap().as_ref(), Some(&word));
    }
    assert_eq!(scanner.read_token().unwrap(), None);
}

#[test]
fn line_reader_distinguishes_eof_blank_lines_and_lone_cr() {
    let mut scanner = VeloScanner::with_capacity(1, "12\r\n\n\r\n中\r文\nend\r".as_bytes());
    assert_eq!(scanner.read_i64().unwrap(), Some(12));
    for expected in ["", "", "", "中\r文", "end\r"] {
        assert_eq!(scanner.read_line().unwrap().as_deref(), Some(expected));
    }
    assert_eq!(scanner.read_line().unwrap(), None);
    let mut scanner = VeloScanner::new(&b"  1  x y\n"[..]);
    assert_eq!(scanner.read_i64().unwrap(), Some(1));
    assert_eq!(scanner.read_line().unwrap().as_deref(), Some("  x y"));
}

#[test]
fn prelude_lines_follow_tokens_without_skipping_blank_lines() {
    let data = "\r\n42 \t\r\n  你好\r\n-3.125\n\nx  4 5\r\n42\nend";
    for capacity in 1..=data.len() {
        let mut s = VeloScanner::with_capacity(capacity, data.as_bytes());
        assert_eq!(s.input_line().unwrap().as_deref(), Some(""));
        assert_eq!(s.read_i64().unwrap(), Some(42));
        assert_eq!(s.input_line().unwrap().as_deref(), Some("  你好"));
        assert_eq!(s.read_f64().unwrap(), Some(-3.125));
        assert_eq!(s.input_line().unwrap().as_deref(), Some(""));
        assert_eq!(s.read_token().unwrap().as_deref(), Some("x"));
        assert_eq!(s.input_line().unwrap().as_deref(), Some("  4 5"));
        assert_eq!(s.read_i64().unwrap(), Some(42));
        assert_eq!(s.read_line().unwrap().as_deref(), Some(""));
        assert_eq!(s.input_line().unwrap().as_deref(), Some("end"));
        assert_eq!(s.input_line().unwrap(), None);
    }
}

#[test]
fn invalid_inputs_consume_the_token_without_corrupting_its_successor() {
    let input = &b"+ - -1 +-3 4x 1.2.3 \xff \xff\n+42"[..];
    for capacity in 1..=input.len() {
        let mut s = VeloScanner::with_capacity(capacity, input);
        assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_u64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_u64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_f64().unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(s.read_token().unwrap_err().kind, ErrorKind::Utf8);
        assert_eq!(s.read_line().unwrap_err().kind, ErrorKind::Utf8);
        assert_eq!(s.read_u64().unwrap(), Some(42));
    }
}

#[test]
fn integer_overflow_never_wraps() {
    let mut s = VeloScanner::new(
        "9223372036854775808 -9223372036854775809 18446744073709551616 0".as_bytes(),
    );
    assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Overflow);
    assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Overflow);
    assert_eq!(s.read_u64().unwrap_err().kind, ErrorKind::Overflow);
    assert_eq!(s.read_i64().unwrap(), Some(0));
}

#[test]
fn interrupted_reads_retry_and_other_io_errors_propagate() {
    struct Partial(u8);
    impl Read for Partial {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 | 3 => Err(io::ErrorKind::Interrupted.into()),
                2 => {
                    buf[0] = b'9';
                    Ok(1)
                }
                4 => {
                    buf[0] = b' ';
                    Ok(1)
                }
                _ => Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
    }
    let mut s = VeloScanner::new(Partial(0));
    assert_eq!(s.read_i64().unwrap(), Some(9));
    assert_eq!(s.read_i64().unwrap_err().kind, ErrorKind::Io);
}

#[test]
fn stack_integer_formatting_matches_decimal_reference() {
    let mut writer = VeloWriter::with_capacity(3, Vec::new());
    let mut reference = Vec::new();
    writeln!(writer, "Velo").unwrap();
    writeln!(reference, "Velo").unwrap();
    for n in (-1100..=1100).chain([i64::MIN, i64::MAX, 100_000_000_001]) {
        writer.write_i64(n).unwrap();
        writer.write_bytes(b" ").unwrap();
        writer.write_u64(n as u64).unwrap();
        writer.write_bytes(b" ").unwrap();
        writer.writeln_i64(n).unwrap();
        writeln!(reference, "{n} {} {n}", n as u64).unwrap();
    }
    assert_eq!(writer.into_inner().unwrap(), reference);
}

#[test]
fn writer_propagates_explicit_flush_error() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let mut writer = VeloWriter::new(Broken);
    writer.write_f64(0.125).unwrap();
    assert_eq!(
        writer.flush().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    let handle = owned(WriterHandle::new(Box::new(Broken))).unwrap();
    unsafe {
        assert_eq!(velo_writer_flush(handle), ErrorKind::Io.code());
        assert_eq!(velo_arc_release(handle.cast()), 0);
    }
}

#[test]
fn file_text_and_binary_are_distinct_and_truncate_existing_data() {
    let file = TempFile::new();
    let (p, n) = file.path();
    let invalid = b"abc\xff\0";
    unsafe {
        assert_eq!(velo_file_write(p, n, invalid.as_ptr(), invalid.len()), 0);
        assert!(velo_file_read_text(p, n).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Utf8);
        let data = velo_file_read(p, n);
        assert!(!data.is_null());
        assert_eq!(
            std::slice::from_raw_parts(velo_bytes_data(data), velo_bytes_len(data)),
            invalid
        );
        assert_eq!(velo_arc_release(data.cast()), 0);
        let value = VeloStr::from("文");
        assert_eq!(velo_file_write_text(p, n, &value), 0);
        let result = velo_file_read_text(p, n);
        assert!(!result.is_null());
        assert_eq!((*result).as_str(), "文");
        assert_eq!(velo_arc_release(result.cast()), 0);
        assert_eq!(velo_file_write(p, n, ptr::null(), 0), 0);
    }
    assert_eq!(read_file(&file.0).unwrap().into_vec(), Vec::<u8>::new());
    assert_eq!(read_text(&file.0).unwrap(), "");
}

#[test]
fn file_abi_reports_invalid_paths_without_creating_output() {
    let invalid = b"\xff";
    unsafe {
        assert_eq!(
            velo_file_write(invalid.as_ptr(), 1, ptr::null(), 0),
            ErrorKind::Utf8.code()
        );
        assert!(velo_file_read(ptr::null(), 1).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    }
    let file = TempFile::new();
    // 已有普通文件不可能同时作为父目录。
    let missing = file.0.join("missing").to_str().unwrap().to_owned();
    unsafe {
        assert!(velo_scanner_file(missing.as_ptr(), missing.len()).is_null());
        let error = take_error().unwrap();
        assert_eq!(error.kind, ErrorKind::Io);
        assert!(error.os_code.is_some());
    }
}

#[test]
fn buffered_abi_round_trip_and_eof_keep_output_slots_valid() {
    let file = TempFile::new();
    let (p, n) = file.path();
    unsafe {
        let writer = velo_writer_file(p, n);
        assert!(!writer.is_null());
        let emit = |s: &str| assert_eq!(velo_writer_bytes(writer, s.as_ptr(), s.len()), 0);
        assert_eq!(velo_writer_i64(writer, i64::MIN), 0);
        emit(" ");
        assert_eq!(velo_writer_u64(writer, u64::MAX), 0);
        emit(" ");
        assert_eq!(velo_writer_f64(writer, 1.25), 0);
        emit(" 文 测试\r\nbad 9");
        assert_eq!(velo_writer_flush(writer), 0);
        assert_eq!(velo_arc_release(writer.cast()), 0);

        let reader = velo_scanner_file(p, n);
        assert!(!reader.is_null());
        assert_eq!(
            velo_scanner_i64(reader, ptr::null_mut()),
            ErrorKind::Invalid.code()
        );
        let mut a = MaybeUninit::uninit();
        let mut b = 0;
        let mut c = 0.0;
        assert_eq!(velo_scanner_i64(reader, a.as_mut_ptr()), 0);
        assert_eq!(a.assume_init(), i64::MIN);
        assert_eq!(velo_scanner_u64(reader, &mut b), 0);
        assert_eq!(b, u64::MAX);
        assert_eq!(velo_scanner_f64(reader, &mut c), 0);
        assert_eq!(c, 1.25);
        let mut word = ptr::null_mut();
        assert_eq!(velo_scanner_token(reader, &mut word), 0);
        assert_eq!((*word).as_str(), "文");
        assert_eq!(velo_arc_release(word.cast()), 0);
        assert_eq!(velo_scanner_line(reader, &mut word), 0);
        assert_eq!((*word).as_str(), " 测试");
        assert_eq!(velo_arc_release(word.cast()), 0);
        let mut last = 101;
        assert_eq!(
            velo_scanner_i64(reader, &mut last),
            ErrorKind::Invalid.code()
        );
        assert_eq!(last, 101);
        assert_eq!(velo_scanner_i64(reader, &mut last), 0);
        assert_eq!(last, 9);
        assert_eq!(velo_scanner_i64(reader, &mut last), 1);
        assert_eq!(last, 9);
        assert_eq!(velo_arc_release(reader.cast()), 0);
    }
}

#[test]
fn standard_stream_handles_and_invalid_arguments() {
    let _reader = VeloScanner::stdin();
    let mut writer = VeloWriter::stdout();
    Write::flush(&mut writer).unwrap();
    unsafe {
        let input = velo_scanner_stdin();
        let output = velo_writer_stdout();
        assert!(!input.is_null() && !output.is_null());
        assert_eq!(
            velo_writer_bytes(output, ptr::null(), 1),
            ErrorKind::Invalid.code()
        );
        assert_eq!(velo_writer_bytes(output, ptr::null(), 0), 0);
        assert_eq!(velo_writer_flush(output), 0);
        assert_eq!(velo_arc_release(output.cast()), 0);
        assert_eq!(velo_arc_release(input.cast()), 0);
        assert_eq!(velo_bytes_len(ptr::null()), usize::MAX);
        assert!(velo_bytes_data(ptr::null()).is_null());
        assert!(velo_scanner_line(ptr::null_mut(), ptr::null_mut()) < 0);
        assert!(velo_writer_flush(ptr::null_mut()) < 0);
        take_error();
        velo_write(ptr::null(), 0);
        assert_eq!(take_error(), None);
        velo_write(ptr::null(), 1);
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    }
}

#[test]
fn wall_clock_and_monotonic_counter_use_different_origins() {
    let now = velo_clock_unix_ns();
    assert_ne!(now, u64::MAX);
    let start = velo_timer_now_ns();
    let other = std::thread::spawn(|| velo_timer_now_ns()).join().unwrap();
    assert!(start <= other && other <= velo_timer_now_ns());
    assert!(now > start);
    let ms = velo_timer_elapsed_ms(start);
    assert!(ms <= (velo_timer_now_ns() - start) / 1_000_000);
    assert_eq!(velo_timer_elapsed_ms(u64::MAX), u64::MAX);
    assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    assert_eq!(
        nanos(Duration::from_nanos(u64::MAX)).unwrap_err().kind,
        ErrorKind::Overflow
    );
}

/// 发布构建中测量一百万条整数的内存流，普通测试仅验证较小的数据。
#[test]
fn buffer_throughput() {
    let count = if cfg!(debug_assertions) {
        4096i64
    } else {
        1_000_000
    };
    let mut writer = VeloWriter::new(Vec::with_capacity(count as usize * 10));
    let start = Instant::now();
    for i in 0..count {
        writer.write_i64(i).unwrap();
        writer.write_bytes(b"\n").unwrap();
    }
    let data = writer.into_inner().unwrap();
    let write_time = start.elapsed();
    let mut reader = VeloScanner::new(data.as_slice());
    let start = Instant::now();
    let mut sum = 0;
    while let Some(v) = reader.read_i64().unwrap() {
        sum += v;
    }
    let read_time = start.elapsed();
    assert_eq!(sum, count * (count - 1) / 2);
    let mib = data.len() as f64 / 1_048_576.0;
    eprintln!(
        "{count} integers, {:.2} MiB, write {:.1} MiB/s, read {:.1} MiB/s",
        mib,
        mib / write_time.as_secs_f64(),
        mib / read_time.as_secs_f64()
    );
}
