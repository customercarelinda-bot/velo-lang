use super::{RtError, invalid, text};
use crate::{VeloScanner, VeloVec, VeloWriter, Words};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn utf8(path: impl AsRef<Path>) -> Result<String, RtError> {
    path.as_ref()
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("path is not valid UTF-8"))
}

pub(super) fn read_bytes(path: &str) -> Result<Words, RtError> {
    let bytes = crate::read_file(path)?.into_vec();
    let mut data = VeloVec::try_with_capacity(bytes.len())?;
    for b in bytes {
        data.try_push(i64::from(b))?;
    }
    Ok(Words {
        data: data.into(),
        refs: false,
    })
}

pub(super) fn write_bytes(path: &str, data: &[i64]) -> Result<(), RtError> {
    // 打开目标路径之前检查所有字节，非法输入不能截断已有文件。
    let bytes = data
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            u8::try_from(value).map_err(|_| invalid(format!("invalid byte at index {index}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    crate::write_file(path, &bytes)
}

pub(super) fn read_lines(path: &str) -> Result<Vec<String>, RtError> {
    let mut scanner = VeloScanner::new(velo_game::vpak::open(path)?);
    let mut lines = Vec::new();
    while let Some(line) = scanner.read_line()? {
        lines.push(line);
    }
    Ok(lines)
}

pub(super) fn write_lines(path: &str, lines: &[i64]) -> Result<(), RtError> {
    let mut writer = VeloWriter::new(File::create(path)?);
    for &line in lines {
        writer.write_bytes(text(line)?.as_bytes())?;
        writer.write_bytes(b"\n")?;
    }
    writer.flush()?;
    Ok(())
}

pub(super) fn directory(path: &str, recursive: bool) -> Result<Vec<String>, RtError> {
    if let Some(entries) = velo_game::vpak::directory(path, recursive)? {
        return Ok(entries);
    }
    let mut pending = vec![PathBuf::from(path)];
    let mut entries = Vec::new();
    while let Some(base) = pending.pop() {
        for file in fs::read_dir(base)? {
            let item = file?;
            let child = item.path();
            entries.push(utf8(&child)?);
            if recursive && item.file_type()?.is_dir() {
                pending.push(child);
            }
        }
    }
    entries.sort_unstable();
    Ok(entries)
}

pub(super) fn temporary() -> Result<String, RtError> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let now = crate::clock_unix_ns()?;
    for _ in 0..64 {
        let serial = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("velo-{pid}-{now}-{serial}"));
        let name = utf8(&path)?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.recursive(false).create(path) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(invalid("cannot create a unique temporary directory"))
}
