//! 在正常程序出口写出画像。热路径只在目标文件的可写数据段做原子加法。
use crate::{invalid_pointer, status};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

fn snapshot(path: &Path, key: &[u8], counters: &[AtomicU64]) -> io::Result<()> {
    // 同目录独占临时文件。写盘出错不能截断上一次完整的画像。
    let tmp = path.with_extension(format!("profdata.{}.tmp", std::process::id()));
    let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        let mut out = BufWriter::new(file);
        let mut hash = Sha256::new();
        let mut append = |bytes: &[u8]| -> io::Result<()> {
            hash.update(bytes);
            out.write_all(bytes)
        };
        append(b"VELOPGO1")?;
        append(key)?;
        append(&(counters.len() as u64).to_le_bytes())?;
        for counter in counters {
            append(&counter.load(Ordering::Relaxed).to_le_bytes())?;
        }
        out.write_all(&hash.finalize())?;
        out.flush()?;
        drop(out);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// # Safety
/// data 以 8 字节对齐，起始 32 字节是不可变的程序摘要，后跟 n 个已初始化、
/// 在整个调用期间存活的 64 位原子计数器。计数区只允许原子读写。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_profile_write(data: *const u8, n: usize) -> i32 {
    status(|| {
        if data.is_null()
            || !data.cast::<AtomicU64>().is_aligned()
            || n == 0
            || n > (i32::MAX as usize - 32) / 8
        {
            return Err(invalid_pointer());
        }
        let key = unsafe { std::slice::from_raw_parts(data, 32) };
        let counters = unsafe { std::slice::from_raw_parts(data.add(32).cast::<AtomicU64>(), n) };
        snapshot(Path::new("velo.profdata"), key, counters)
            .map_err(|err| io::Error::new(err.kind(), format!("velo.profdata: {err}")))?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_commits_one_complete_snapshot() {
        let path = std::env::temp_dir().join(format!("velo-unit-{}.profdata", std::process::id()));
        let counts = [AtomicU64::new(1), AtomicU64::new(7)];
        snapshot(&path, &[44; 32], &counts).unwrap();
        counts[0].store(9, Ordering::Relaxed);
        snapshot(&path, &[44; 32], &counts).unwrap();
        let saved = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(&saved[..8], b"VELOPGO1");
        assert_eq!(&saved[48..56], &9u64.to_le_bytes());
        assert_eq!(saved[64..], Sha256::digest(&saved[..64])[..]);
    }
}
