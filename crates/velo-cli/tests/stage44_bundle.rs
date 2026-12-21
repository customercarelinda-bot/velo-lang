//! Exercise the published presets through the CLI, with private project and
//! output directories. No browser, network or external archiver is required.
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    process::{Command, Output},
    time::Duration,
};
use velo_game::vpak;

const CLI: &str = env!("CARGO_BIN_EXE_velo");
const GAME: &str = r#"@game(title: "Preset probe", width: 320, height: 180)
fn update(dt: f32):
    std.game.request_close()

fn draw(g: Canvas):
    g.clear(0.1, 0.2, 0.3)
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("assets")).unwrap();
    fs::write(root.join("assets/level.txt"), "星港").unwrap();
    fs::write(root.join("main.vl"), GAME).unwrap();
    fs::write(
        root.join("velo.toml"),
        "[package]\nname = \"Pilot\"\nversion = \"1.2.3\"\nentry = \"main.vl\"\n",
    )
    .unwrap();
    dir
}

fn bundle(root: &Path, args: &[&str]) -> Output {
    Command::new(CLI)
        .current_dir(root)
        .args(["--color", "never", "bundle"])
        .args(args)
        .output()
        .unwrap()
}

fn reject(root: &Path, args: &[&str], expected: &str) {
    let result = bundle(root, args);
    let detail = String::from_utf8_lossy(&result.stderr);
    assert!(
        matches!(result.status.code(), Some(1 | 2)),
        "{args:?}: {result:?}"
    );
    assert!(
        detail.contains(expected),
        "{args:?} expected {expected:?}: {detail}"
    );
}

#[test]
fn desktop_default_is_standalone_and_refuses_unrelated_files() {
    let dir = project();
    let root = dir.path();
    let preset = ["--preset", "desktop"];
    let output = bundle(root, &preset);
    assert!(output.status.success(), "{output:?}");
    let install = root.join("dist/desktop");
    let game = install.join(format!("Pilot{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(fs::read_dir(&install).unwrap().count(), 1);
    assert_eq!(
        vpak::game_version(File::open(&game).unwrap())
            .unwrap()
            .as_deref(),
        Some("1.2.3")
    );

    // A bad auto-discovered icon must not replace the previous binary.
    #[cfg(windows)]
    {
        fs::write(root.join("app.ico"), b"not an icon").unwrap();
        reject(root, &preset, "ICO");
        assert_eq!(fs::read_dir(&install).unwrap().count(), 1);
    }
    let unrelated = install.join("private.save");
    fs::write(&unrelated, b"player progress").unwrap();
    reject(root, &preset, "unrelated files");
    assert_eq!(fs::read(unrelated).unwrap(), b"player progress");
    let clean = tempfile::tempdir().unwrap();
    let standalone = clean.path().join(game.file_name().unwrap());
    fs::copy(&game, &standalone).unwrap();
    dir.close().unwrap();
    let launched = velo_fuzz::run(
        Command::new(&standalone)
            .env("VELOPLAY_HEADLESS", "1")
            .env("VELOPLAY_AUDIO", "silent")
            .env_remove("VELOPLAY_RECORD")
            .env_remove("VELOPLAY_REPLAY"),
        clean.path(),
        Duration::from_secs(30),
    )
    .unwrap();
    assert_eq!(launched.code, Some(0), "{launched:?}");
    assert!(!clean.path().join("crash_report.log").exists());
}

#[test]
fn invalid_options_and_failed_lowering_leave_previous_zip_untouched() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("main.vl"), "fn main():\n    print(1)\n").unwrap();
    fs::create_dir(root.join("dist")).unwrap();
    fs::create_dir(root.join("blocked.zip")).unwrap();
    let old = root.join("dist/Pilot.zip");
    fs::write(&old, b"previous build").unwrap();
    reject(root, &["--preset", "mobile"], "itch-web");
    for preset in ["desktop", "itch-web"] {
        reject(root, &["--preset", preset, "--web"], "cannot be used with");
    }
    reject(
        root,
        &["--preset", "itch-web", "--icon", "app.ico"],
        "does not accept --icon",
    );
    for path in ["release.exe", "blocked.zip"] {
        reject(root, &["--preset", "itch-web", "-o", path], ".zip output");
    }
    reject(
        root,
        &["--preset", "itch-web", "-o", "assets/upload.zip"],
        "outside assets",
    );
    reject(
        root,
        &["--preset", "desktop", "-o", "assets/new/export"],
        "outside assets",
    );
    assert!(!root.join("assets/new").exists());
    reject(root, &["--preset", "itch-web"], "one frame loop");
    assert_eq!(fs::read(old).unwrap(), b"previous build");
    assert_eq!(fs::read_dir(root.join("dist")).unwrap().count(), 1);
    assert!(!root.join("assets/upload.zip").exists());
}

#[test]
fn itch_web_emits_root_files_or_diagnoses_missing_engine() {
    let dir = project();
    let root = dir.path();
    let output = bundle(root, &["--preset", "itch-web"]);
    let archive = root.join("dist/Pilot.zip");
    // Fresh source checkouts need a separate wasm-bindgen build. Never turn a
    // compilation error into a pass on a machine with the runtime installed.
    let installed = Path::new(CLI).ancestors().skip(1).take(3).any(|base| {
        let web = base.join("web-runtime");
        web.join("velo_play.js").is_file() && web.join("velo_play_bg.wasm").is_file()
    });
    if !installed {
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("build-game-web.ps1"),
            "{output:?}"
        );
        assert!(!archive.exists());
        return;
    }
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_dir(root.join("dist")).unwrap().count(), 1);
    let mut zip = zip::ZipArchive::new(File::open(archive).unwrap()).unwrap();
    assert_eq!(zip.len(), 5);
    let mut read = |name| {
        let mut body = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut body).unwrap();
        assert!(!body.is_empty(), "{name}");
        body
    };
    let index = String::from_utf8(read("index.html")).unwrap();
    for name in [
        "velo_play.js",
        "velo_play_bg.wasm",
        "assets.vpak",
        "game.wasm",
    ] {
        assert!(index.contains(name), "{name}");
        let bytes = read(name);
        match name {
            "game.wasm" => velo_wasm::validate(&bytes, false).unwrap(),
            "velo_play_bg.wasm" => assert!(bytes.starts_with(b"\0asm")),
            "assets.vpak" => assert_eq!(
                vpak::Archive::parse(&bytes)
                    .unwrap()
                    .read("level.txt")
                    .unwrap(),
                "星港".as_bytes()
            ),
            _ => {}
        }
    }
}
