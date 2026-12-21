use super::*;

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn release_version_is_bounded_and_does_not_change_the_archive() {
    use std::io::Cursor;
    let pack = empty();
    let mut exe = b"executable".to_vec();
    let start = exe.len();
    append_game(&mut exe, "2.3.4-beta", &pack).unwrap();
    assert_eq!(
        game_version(Cursor::new(&exe)).unwrap().as_deref(),
        Some("2.3.4-beta")
    );
    let end = exe.len() - 16;
    assert_eq!(&exe[end - pack.len()..end], &pack);
    for n in 0..exe.len() {
        assert!(game_version(Cursor::new(&exe[..n])).unwrap().is_none());
    }
    exe[start] = 0xff;
    assert!(game_version(Cursor::new(&exe)).is_err());
    exe[end - pack.len() - 10..end - pack.len() - 8].fill(255);
    assert!(game_version(Cursor::new(&exe)).is_err());
}

fn make(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut index = Vec::new();
    let mut data = Vec::new();
    put_name(&mut index, "media").unwrap();
    for (path, bytes) in entries {
        index.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        index.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        index.extend_from_slice(&crc(bytes).to_le_bytes());
        put_name(&mut index, path).unwrap();
        data.extend_from_slice(bytes);
    }
    assemble(entries.len(), index, data)
}

#[test]
fn empty_and_utf8_aliases() {
    assert_eq!(Archive::parse(&empty()).unwrap().names().count(), 0);
    let bytes = make(&[("地图/关卡.json", b"[]"), ("empty", b"")]);
    let a = Archive::parse(&bytes).unwrap();
    assert_eq!(a.read("empty").unwrap(), b"");
    for path in [
        "地图/关卡.json",
        "./assets/地图/关卡.json",
        "media\\地图\\关卡.json",
        "vpak:/地图/foo/../关卡.json",
    ] {
        assert_eq!(a.read(path).unwrap(), b"[]");
    }
    for path in [
        "../empty",
        "assets/../empty",
        "/empty",
        "C:/empty",
        "vpak:/../empty",
    ] {
        assert!(a.read(path).is_err());
    }
}

#[test]
fn unsafe_names_are_rejected_even_with_valid_index_checksum() {
    for path in [
        "../file", "\\root", "a//b", "C:/x", "/a", "x/./y", "nul\0x", "",
    ] {
        assert!(Archive::parse(&make(&[(path, b"x")])).is_err());
    }
    assert!(Archive::parse(&make(&[("a", b"x"), ("a", b"y")])).is_err());
}

#[test]
fn truncated_overflow_and_checksum_errors() {
    let mut bytes = make(&[("a", b"one"), ("b", b"two")]);
    for end in 0..bytes.len() {
        assert!(Archive::parse(&bytes[..end]).is_err());
    }
    *bytes.last_mut().unwrap() ^= 1;
    let a = Archive::parse(&bytes).unwrap();
    assert_eq!(a.read("a").unwrap(), b"one");
    assert!(a.read("b").is_err());
    bytes[24] ^= 1;
    assert!(Archive::parse(&bytes).is_err());
    bytes[12..16].fill(255);
    assert!(Archive::parse(&bytes).is_err());
}

#[test]
fn expanded_size_is_bounded_and_corrupt_streams_fail() {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&[0; 8192]).unwrap();
    let bytes = encoder.finish().unwrap();
    let mut entry = Entry {
        offset: 0,
        length: 1024,
        stored: bytes.len(),
        crc: crc(&[0; 8192]),
    };
    assert!(entry.decode(&bytes).is_err());
    entry.length = 8192;
    assert_eq!(entry.decode(&bytes).unwrap().len(), 8192);
    assert!(entry.decode(&bytes[..bytes.len() - 1]).is_err());
}

#[cfg(unix)]
#[test]
fn symlink_cannot_smuggle_external_files() {
    let root = std::env::temp_dir().join(format!("velo-vpak-link-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), &link).unwrap();
    let result = pack(&root);
    fs::remove_file(&link).unwrap();
    fs::remove_dir(&root).unwrap();
    assert!(result.unwrap_err().contains("links"));
}
