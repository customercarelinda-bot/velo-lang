//! 缓存仅保存单个文件的相对位置 AST。包含图、宏环境、cfg 与实现匹配每次重算。
use crate::project::{Frontend, label};
use bincode::Options;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::UNIX_EPOCH,
};
use velo_ast::{Module, map_spans};
use velo_parser::ParseResult;

// 词法、文法或序列化布局发生不兼容变化时提升格式版本。
// v9 extends attributes and expressions for derives, SoA and short-circuit chains.
const MAGIC: &[u8] = concat!("VELO-PCH\x00v9\x00", env!("CARGO_PKG_VERSION"), "\x00").as_bytes();
const MAX_BYTES: u64 = 128 * 1024 * 1024;

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_varint_encoding()
        .with_limit(MAX_BYTES)
        .reject_trailing_bytes()
}

fn key(file: &Path, source: &str) -> Option<Vec<u8>> {
    let stamp = fs::metadata(file)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    let mut key = MAGIC.to_vec();
    key.extend(stamp.as_nanos().to_le_bytes());
    key.extend(Sha256::digest(source.as_bytes()));
    Some(key)
}

fn read(path: &Path, key: &[u8], source: &str, base: usize) -> Option<Module> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let body = bytes.strip_prefix(key)?;
    let (checksum, payload) = body.split_at_checked(32)?;
    if &Sha256::digest(payload)[..] != checksum {
        return None;
    }
    let mut module: Module = codec().deserialize(payload).ok()?;
    if module.span != (0..source.len()) {
        return None;
    }
    let mut valid = true;
    map_spans(&mut module, |s| {
        if source.get(s.clone()).is_none() {
            valid = false;
        } else {
            *s = base + s.start..base + s.end;
        }
    });
    valid.then_some(module)
}

fn write(path: &Path, key: &[u8], module: &Module) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::other("cache path is not a regular file"));
    }
    let payload = codec().serialize(module).map_err(io::Error::other)?;
    if (payload.len() + key.len() + 32) as u64 > MAX_BYTES {
        return Err(io::Error::other("precompiled header exceeds size limit"));
    }
    // 并行测试进程各用独占临时文件，读者始终只会看到完整快照。
    let tmp = path.with_extension(format!("pch.{}.tmp", std::process::id()));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        output.write_all(key)?;
        output.write_all(&Sha256::digest(&payload))?;
        output.write_all(&payload)?;
        output.flush()?;
        drop(output);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn parse(file: &Path, source: &str, base: usize, opts: &Frontend) -> (ParseResult, bool) {
    let path = file.with_extension("vlh.pch");
    let stamp = if opts.no_pch { None } else { key(file, source) };
    if let Some(module) = stamp
        .as_ref()
        .and_then(|stamp| read(&path, stamp, source, base))
    {
        if opts.pch_stats {
            eprintln!("PCH hit  {}", label(&path));
        }
        return (
            ParseResult {
                module,
                diagnostics: vec![],
            },
            true,
        );
    }
    if opts.pch_stats {
        eprintln!(
            "PCH {}  {}",
            if stamp.is_some() { "miss" } else { "skip" },
            label(&path)
        );
    }
    let mut parsed = velo_parser::parse_header_at(source, 0);
    if parsed.diagnostics.is_empty() {
        if let Some(stamp) = stamp {
            if let Err(err) = write(&path, &stamp, &parsed.module) {
                if opts.pch_stats {
                    eprintln!("PCH skip  {}  {err}", label(&path));
                }
            }
        }
    }
    if base != 0 {
        map_spans(&mut parsed.module, |s| *s = base + s.start..base + s.end);
        for d in &mut parsed.diagnostics {
            d.span = base + d.span.start..base + d.span.end;
        }
    }
    (parsed, false)
}
