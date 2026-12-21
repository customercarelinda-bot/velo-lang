//! ZIP archives use portable relative UTF-8 paths and stream DEFLATE data.
//! Refuse to follow links or overwrite files in an extraction destination.
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

// read_bytes expands each byte to an Int at the Velo boundary. Use the
// streaming extraction path for larger files.
const MAX_IN_MEMORY: u64 = 64 * 1024 * 1024;
const MAX_EXTRACT: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

fn check_name(name: &str) -> io::Result<()> {
    for part in name.strip_suffix('/').unwrap_or(name).split('/') {
        // Also reject Windows aliases, reserved devices, and NTFS streams
        // when writing archives on Unix.
        let device = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let serial = device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"));
        if part.is_empty()
            || part.ends_with(['.', ' '])
            || part.contains(['\\', ':', '"', '<', '>', '|', '?', '*'])
            || part.chars().any(char::is_control)
            || matches!(
                device.as_str(),
                "AUX" | "CON" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || serial.is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
        {
            return Err(io::Error::other(format!("unsafe ZIP path: {name:?}")));
        }
    }
    Ok(())
}

fn linked(meta: &Metadata) -> bool {
    // On Windows also reject junctions, which may look like directories.
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn directory(path: &Path, create: bool) -> io::Result<()> {
    if create {
        match fs::create_dir(path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            r => r?,
        }
    }
    let meta = fs::symlink_metadata(path)?;
    if linked(&meta) || !meta.is_dir() {
        return Err(io::Error::other(format!(
            "expected ordinary directory: {}",
            path.display()
        )));
    }
    Ok(())
}

pub fn compress(dir: &Path, out: &Path) -> io::Result<()> {
    directory(dir, false)?;
    let base = dir.canonicalize()?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&base) {
        return Err(io::Error::other(
            "ZIP output must be outside the source directory",
        ));
    }

    // Only replace a previous archive once every source and the central
    // directory have been successfully written and flushed.
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let tmp = parent.join(format!(
        ".velo-zip-{}-{}.tmp",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let file = File::create_new(&tmp)?;
    let result = (|| {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(flate2::Compression::default().level().into()));
        let mut pending = vec![(base, String::new())];
        while let Some((path, prefix)) = pending.pop() {
            let mut children = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
            children.sort_by_key(|e| e.file_name());
            for child in children {
                let path = child.path();
                let meta = fs::symlink_metadata(&path)?;
                if linked(&meta) || !(meta.is_file() || meta.is_dir()) {
                    return Err(io::Error::other(format!(
                        "unsupported ZIP source: {}",
                        path.display()
                    )));
                }
                let filename = child
                    .file_name()
                    .into_string()
                    .map_err(|_| io::Error::other("non-UTF8 filename"))?;
                let name = format!("{prefix}{filename}");
                check_name(&name)?;
                if meta.is_dir() {
                    let name = format!("{name}/");
                    zip.add_directory(&name, SimpleFileOptions::default())?;
                    pending.push((path, name));
                } else {
                    zip.start_file(name, options.large_file(meta.len() >= u32::MAX as u64))?;
                    io::copy(&mut File::open(path)?, &mut zip)?;
                }
            }
        }
        zip.finish()?.flush()?;
        fs::rename(&tmp, out)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn open(path: &Path) -> io::Result<ZipArchive<BufReader<File>>> {
    let zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    if zip.len() > MAX_ENTRIES {
        return Err(io::Error::other("too many ZIP entries"));
    }
    Ok(zip)
}

// Do not trust the central directory's uncompressed sizes. Reading to EOF
// on the success path also invokes zip's CRC32 check.
fn copy_entry(input: impl Read, size: u64, mut out: impl Write) -> io::Result<()> {
    if io::copy(&mut input.take(size + 1), &mut out)? != size {
        return Err(io::Error::other("invalid ZIP entry size"));
    }
    out.flush()
}

pub fn extract(path: &Path, dest: &Path) -> io::Result<()> {
    let mut zip = open(path)?;
    let mut remaining = MAX_EXTRACT;
    // Reject malformed names and links before writing even the first file.
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        check_name(entry.name())?;
        if entry.is_symlink() || entry.enclosed_name().is_none() {
            return Err(io::Error::other("unsafe ZIP entry"));
        }
        remaining = remaining
            .checked_sub(entry.size())
            .ok_or_else(|| io::Error::other("ZIP exceeds 4 GiB extraction limit"))?;
    }
    fs::create_dir_all(dest)?;
    directory(dest, false)?;
    let root = dest.canonicalize()?;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let mut path = root.clone();
        let mut components = entry.name().trim_end_matches('/').split('/').peekable();
        while let Some(part) = components.next() {
            path.push(part);
            if components.peek().is_some() || entry.is_dir() {
                directory(&path, true)?;
            }
        }
        if !entry.is_dir() {
            let file = File::create_new(&path)?;
            let size = entry.size();
            if let Err(e) = copy_entry(entry, size, BufWriter::new(file)) {
                let _ = fs::remove_file(path);
                return Err(e);
            }
        }
    }
    Ok(())
}

pub fn read_bytes(path: &Path, name: &str) -> io::Result<Vec<u8>> {
    check_name(name)?;
    let mut zip = open(path)?;
    let entry = zip.by_name(name)?;
    if !entry.is_file() || entry.size() > MAX_IN_MEMORY {
        return Err(io::Error::other(
            "expected regular ZIP file of at most 64 MiB",
        ));
    }
    let mut bytes = Vec::new();
    let size = entry.size();
    copy_entry(entry, size, &mut bytes)?;
    Ok(bytes)
}

pub fn read_entry(path: &Path, name: &str) -> io::Result<String> {
    String::from_utf8(read_bytes(path, name)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let tmp =
                std::env::temp_dir().join(format!("velo-test-zip-{}-{id}", std::process::id()));
            fs::create_dir(&tmp).unwrap();
            Self(tmp)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn compressed_entries_and_existing_data_are_preserved() -> io::Result<()> {
        let tmp = Scratch::new();
        let src = tmp.0.join("source");
        let dest = tmp.0.join("dest");
        let zip = tmp.0.join("out.zip");
        fs::create_dir_all(src.join("empty"))?;
        let text = "Velo 你好!\n".repeat(1000);
        fs::write(src.join("一.txt"), &text)?;
        assert!(compress(&src, &src.join("bad.zip")).is_err());
        compress(&src, &zip)?;
        assert!(fs::metadata(&zip)?.len() < text.len() as u64);
        assert_eq!(read_entry(&zip, "一.txt")?, text);
        extract(&zip, &dest)?;
        assert!(dest.join("empty").is_dir());
        let file = dest.join("一.txt");
        assert_eq!(fs::read_to_string(&file)?, text);
        fs::write(&file, "keep")?;
        assert!(extract(&zip, &dest).is_err());
        assert_eq!(fs::read_to_string(&file)?, "keep");
        Ok(())
    }

    #[test]
    fn unsafe_entries_rejected_before_writing_files() -> io::Result<()> {
        let tmp = Scratch::new();
        let path = tmp.0.join("paths.zip");
        let dest = tmp.0.join("out");
        for name in [
            "/a", "a/../b", "../test", "a\\..\\b", "C:/tmp", "aux.txt", "a/.. ", "a:b",
        ] {
            assert!(check_name(name).is_err(), "{name}");
        }
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.start_file("first", SimpleFileOptions::default())?;
        zip.start_file("../outside.txt", SimpleFileOptions::default())?;
        zip.finish()?;
        assert!(extract(&path, &dest).is_err());
        assert!(!dest.join("first").exists());
        assert!(!tmp.0.join("outside.txt").exists());
        Ok(())
    }

    #[test]
    fn archive_links_and_invalid_lengths_are_rejected() -> io::Result<()> {
        let tmp = Scratch::new();
        let path = tmp.0.join("link.zip");
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.add_symlink("link", "../outside", SimpleFileOptions::default())?;
        zip.finish()?;
        assert!(extract(&path, &tmp.0.join("out")).is_err());
        assert!(read_bytes(&path, "link").is_err());
        assert!(copy_entry(&b"two"[..], 2, io::sink()).is_err());
        assert!(copy_entry(&b"two"[..], 4, io::sink()).is_err());
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn existing_symlink_inside_destination_is_not_followed() -> io::Result<()> {
        let tmp = Scratch::new();
        let path = tmp.0.join("links.zip");
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.start_file("link/file", SimpleFileOptions::default())?;
        zip.finish()?;
        let dest = tmp.0.join("out");
        fs::create_dir(&dest)?;
        std::os::unix::fs::symlink(&tmp.0, dest.join("link"))?;
        assert!(extract(&path, &dest).is_err());
        assert!(!tmp.0.join("file").exists());
        Ok(())
    }
}
