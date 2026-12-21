//! Finalize a temporary native game. PE resource editing MUST precede the
//! overlay, since Windows may rebuild the resource section and trim trailers.
use std::{fs::OpenOptions, path::Path};
use velo_game::vpak;

pub(super) fn finish(
    exe: &Path,
    icon: Option<&Path>,
    pack: &[u8],
    version: &str,
) -> Result<(), String> {
    vpak::Archive::parse(pack)?;
    #[cfg(windows)]
    windows::prepare(exe, icon).map_err(|e| format!("Windows game bundle: {e}"))?;
    #[cfg(not(windows))]
    if icon.is_some() {
        return Err("--icon requires a Windows desktop build".into());
    }
    let append = || -> std::io::Result<()> {
        let mut file = OpenOptions::new().append(true).open(exe)?;
        vpak::append_game(&mut file, version, pack)?;
        file.sync_all()
    };
    append().map_err(|e| format!("{}: {e}", exe.display()))
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        ffi::c_void,
        fs,
        io::{self, Read, Seek, SeekFrom, Write},
        os::windows::ffi::OsStrExt,
    };

    type Handle = *mut c_void;
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const DEFAULT: &[u8] = include_bytes!("../../../../assets/icons/velo-logo.ico");

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn BeginUpdateResourceW(path: *const u16, replace: i32) -> Handle;
        fn UpdateResourceW(
            handle: Handle,
            kind: *const u16,
            id: *const u16,
            language: u16,
            data: *const u8,
            len: u32,
        ) -> i32;
        fn EndUpdateResourceW(handle: Handle, discard: i32) -> i32;
    }

    fn invalid(reason: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, reason)
    }

    struct Icons<'a> {
        group: Vec<u8>,
        frames: Vec<&'a [u8]>,
    }

    fn icons(data: &[u8]) -> io::Result<Icons<'_>> {
        if data.len() < 6 || data[..4] != [0, 0, 1, 0] {
            return Err(invalid("--icon expects a Windows ICO file"));
        }
        let count = u16::from_le_bytes([data[4], data[5]]);
        let end = 6 + count as usize * 16;
        if !(1..=256).contains(&count) || data.len() < end {
            return Err(invalid("invalid ICO directory"));
        }
        let mut group = data[..6].to_vec();
        let mut frames = Vec::new();
        for row in data[6..end].chunks_exact(16) {
            let length = u32::from_le_bytes(row[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(row[12..16].try_into().unwrap()) as usize;
            let frame = data
                .get(offset..offset.saturating_add(length))
                .filter(|_| offset >= end && length >= 32)
                .ok_or_else(|| invalid("invalid ICO frame offset or length"))?;
            let side = |v: u8| if v == 0 { 256 } else { u32::from(v) };
            let size = (side(row[0]), side(row[1]));
            let actual = if frame.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
                (
                    u32::from_be_bytes(frame[16..20].try_into().unwrap()),
                    u32::from_be_bytes(frame[20..24].try_into().unwrap()),
                )
            } else if frame.len() >= 40 && u32::from_le_bytes(frame[..4].try_into().unwrap()) >= 40
            {
                // A DIB's second half is the AND mask.
                (
                    u32::from_le_bytes(frame[4..8].try_into().unwrap()),
                    u32::from_le_bytes(frame[8..12].try_into().unwrap()) / 2,
                )
            } else {
                return Err(invalid("expected PNG or DIB data in ICO"));
            };
            if actual != size {
                return Err(invalid("ICO frame size differs from directory"));
            }
            frames.push(frame);
            // GRPICONDIRENTRY replaces the ICO offset with a WORD resource ID.
            group.extend_from_slice(&row[..12]);
            group.extend_from_slice(&(frames.len() as u16).to_le_bytes());
        }
        Ok(Icons { group, frames })
    }

    fn write_icon(exe: &Path, icons: Icons<'_>) -> io::Result<()> {
        let path: Vec<_> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: path is a live NUL-terminated UTF-16 path. We only update
        // our own new binary and preserve all other linker resources.
        let handle = unsafe { BeginUpdateResourceW(path.as_ptr(), 0) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let update = |kind: u16, id: u16, bytes: &[u8]| {
            // SAFETY: kind and id use Win32's MAKEINTRESOURCE encoding. All
            // buffers remain live through EndUpdateResourceW, and lengths fit
            // u32 because the entire icon is limited to 16 MiB.
            let ok = unsafe {
                UpdateResourceW(
                    handle,
                    kind as usize as *const u16,
                    id as usize as *const u16,
                    0,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        let result = icons
            .frames
            .iter()
            .enumerate()
            .try_for_each(|(i, frame)| update(RT_ICON, i as u16 + 1, frame))
            .and_then(|()| update(RT_GROUP_ICON, vpak::ICON_ID, &icons.group));
        // SAFETY: finalize this valid handle exactly once, discarding all
        // changes on failure.
        let ok = unsafe { EndUpdateResourceW(handle, i32::from(result.is_err())) };
        result?;
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn subsystem(mut file: impl Read + Seek) -> io::Result<u64> {
        let mut dos = [0; 64];
        file.read_exact(&mut dos)?;
        if !dos.starts_with(b"MZ") {
            return Err(invalid("missing DOS signature"));
        }
        let nt = u64::from(u32::from_le_bytes(dos[60..].try_into().unwrap()));
        file.seek(SeekFrom::Start(nt))?;
        let mut head = [0; 24 + 70];
        file.read_exact(&mut head)?;
        if !head.starts_with(b"PE\0\0")
            || u16::from_le_bytes([head[20], head[21]]) < 70
            || !matches!(u16::from_le_bytes([head[24], head[25]]), 0x10b | 0x20b)
            || !matches!(u16::from_le_bytes([head[92], head[93]]), 2 | 3)
        {
            return Err(invalid("expected a Windows GUI or console PE executable"));
        }
        Ok(nt + 24 + 68)
    }

    pub(super) fn prepare(exe: &Path, custom: Option<&Path>) -> io::Result<()> {
        let custom_bytes;
        let bytes = if let Some(path) = custom {
            if fs::metadata(path)?.len() > (16 << 20) {
                return Err(invalid("ICO exceeds 16 MiB"));
            }
            custom_bytes = fs::read(path)?;
            custom_bytes.as_slice()
        } else {
            DEFAULT
        };
        write_icon(exe, icons(bytes)?)?;
        let mut file = OpenOptions::new().read(true).write(true).open(exe)?;
        let offset = subsystem(&mut file)?;
        // The existing CRT entry point is retained. Clear the now stale PE
        // checksum (optional for user-mode programs) and set WINDOWS_GUI = 2.
        file.seek(SeekFrom::Start(offset - 4))?;
        file.write_all(&[0, 0, 0, 0, 2, 0])
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn preserves_all_icon_sizes_and_rejects_bad_offsets() {
            let parsed = icons(DEFAULT).unwrap();
            assert_eq!(parsed.frames.len(), 5);
            for (i, record) in parsed.group[6..].chunks_exact(14).enumerate() {
                assert_eq!(record[0], (16u32 << i) as u8);
                assert_eq!(
                    u16::from_le_bytes(record[12..].try_into().unwrap()),
                    i as u16 + 1
                );
            }
            let mut bad = DEFAULT.to_owned();
            bad[18..22].fill(255);
            assert!(icons(&bad).is_err());
            assert!(icons(&DEFAULT[..85]).is_err());
            assert!(icons(b"not an icon").is_err());
        }

        #[test]
        fn pe_subsystem_is_checked_and_never_assumed_at_a_fixed_offset() {
            let mut file = fs::File::open(std::env::current_exe().unwrap()).unwrap();
            let pos = subsystem(&mut file).unwrap();
            file.seek(SeekFrom::Start(pos)).unwrap();
            let mut n = [0; 2];
            file.read_exact(&mut n).unwrap();
            assert_eq!(u16::from_le_bytes(n), 3);
            assert!(subsystem(io::Cursor::new([0; 256])).is_err());
        }
    }
}
