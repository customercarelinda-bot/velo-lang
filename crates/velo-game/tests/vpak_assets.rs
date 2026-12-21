//! Exercise both web-style mounting and native executable self-discovery.
//! This binary runs in isolation so it can mount an immutable archive once.
#![cfg(not(target_arch = "wasm32"))]

use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    process::Command,
};
use velo_game::{audio::decode, canvas::Graphics, tilemap::TileMap, vpak};

fn fixtures(root: &Path) {
    fs::create_dir(root).unwrap();
    fs::create_dir(root.join("art")).unwrap();
    let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 235, 197, 255]));
    image.save(root.join("art/星.png")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/SmileySans-Oblique.ttf"),
        root.join("type.ttf"),
    )
    .unwrap();
    fs::write(root.join("art/mesh.obj"),
        "mtllib paint.mtl\nusemtl star\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 1\nvt 1 1\nvt 0 0\nf 1/1 2/2 3/3\n").unwrap();
    fs::write(root.join("art/paint.mtl"), "newmtl star\nmap_Kd 星.png\n").unwrap();
    fs::write(root.join("level.json"), "[[1,2],[0,1]]").unwrap();
    let mut wave = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wave.extend(8_000_u32.to_le_bytes());
    wave.extend(16_000_u32.to_le_bytes());
    wave.extend(b"\x02\0\x10\0data\x08\0\0\0\0\0\x00\x40\xff\x7f\0\0");
    fs::write(root.join("ping.wav"), wave).unwrap();
    fs::write(root.join("music.ogg"), vec![42; 1024 * 1024]).unwrap();
}

fn verify() {
    assert!(vpak::is_file("media/art/星.png"));
    assert!(vpak::is_dir("assets/art"));
    assert_eq!(
        vpak::directory("assets/art", false).unwrap().unwrap().len(),
        3
    );
    assert!(vpak::read("assets/../../level.json").is_err());
    assert!(vpak::read_limited("assets/level.json", 2).is_err());
    let mut g = Graphics::default();
    let texture = g.texture("assets/art/星.png").unwrap();
    assert_eq!(texture, g.texture("art/星.png").unwrap());
    assert_eq!(g.texture_size(texture).unwrap().x, 8.);
    let font = g.fonts.load("assets/type.ttf").unwrap();
    assert!(g.fonts.measure(font, "星", 14., 0.).unwrap().x > 0.);
    g.d3.load("assets/art/mesh.obj").unwrap();
    let map = TileMap::load("assets/level.json", 16.).unwrap();
    assert_eq!(map.layer(0).unwrap().tile(1, 0).unwrap(), 2);
    let clip = decode::load("assets/ping.wav").unwrap();
    assert_eq!(clip.frames.len(), 4);
    assert_eq!(decode::Music::open("ping.wav").unwrap().rate(), 8000);
    // Raw large entries can be sought, but reads must stop exactly at EOF.
    let mut track = vpak::open("music.ogg").unwrap();
    track.seek(SeekFrom::End(-3)).unwrap();
    let mut tail = Vec::new();
    track.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, [42; 3]);
    assert!(track.seek(SeekFrom::Start(0)).is_ok());
    assert!(track.seek(SeekFrom::Current(-1)).is_err());
}

#[test]
fn assets_without_source_files() {
    if std::env::var_os("VELO_VPAK_CHILD").is_some() {
        verify();
        println!("embedded archive verified");
        return;
    }
    let work = std::env::temp_dir().join(format!("velo-vpak-{}", std::process::id()));
    fs::create_dir(&work).unwrap();
    let assets = work.join("media");
    fixtures(&assets);
    let bytes = vpak::pack(&assets).unwrap();
    assert_eq!(vpak::pack(&assets).unwrap(), bytes);
    assert!(bytes.len() < 2_629_764 + 1024 * 1024);
    fs::remove_dir_all(&assets).unwrap();
    let exe = work.join(format!("game{}", std::env::consts::EXE_SUFFIX));
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    {
        let mut output = fs::OpenOptions::new().append(true).open(&exe).unwrap();
        output.write_all(&bytes).unwrap();
        output
            .write_all(&(bytes.len() as u64).to_le_bytes())
            .unwrap();
        output.write_all(vpak::FOOTER).unwrap();
    }
    let result = Command::new(&exe)
        .arg("--nocapture")
        .env("VELO_VPAK_CHILD", "1")
        .current_dir(&work)
        .output()
        .unwrap();
    fs::remove_file(&exe).unwrap();
    fs::remove_dir(&work).unwrap();
    assert!(
        result.status.success()
            && String::from_utf8_lossy(&result.stdout).contains("embedded archive verified"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    vpak::mount(bytes).unwrap();
    verify();
    assert!(vpak::mount(vpak::empty()).is_err());
}
