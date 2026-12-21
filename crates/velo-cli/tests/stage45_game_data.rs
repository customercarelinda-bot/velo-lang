//! Same source for a standalone VPAK and for scripts/test-game-web.mjs --game-data.
//! Build the reusable web runtime with scripts/build-game-web.ps1 before export.
use std::{fs, path::Path, process::Command, time::Duration};

const CLI: &str = env!("CARGO_BIN_EXE_velo");

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game_data");
    fs::create_dir(root.path().join("assets")).unwrap();
    for name in ["velo.toml", "main.vl", "assets/waves.csv", "assets/bad.csv"] {
        fs::copy(fixture.join(name), root.path().join(name)).unwrap();
    }
    root
}

#[test]
fn headless_package_loads_csv_from_vpak_and_recovers_saves_across_launches() {
    let source = project();
    let clean = tempfile::tempdir().unwrap();
    let game = clean
        .path()
        .join(format!("GameData{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new(CLI)
        .current_dir(source.path())
        .args(["bundle", "-o"])
        .arg(&game)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    source.close().unwrap();
    let saves = clean.path().join("saves");
    for count in 1..=3 {
        if count == 3 {
            fs::write(saves.join("slot-profile.sav"), b"torn").unwrap();
        }
        let launched = velo_fuzz::run(
            Command::new(&game)
                .env("VELO_GAME_DATA_HEADLESS", "1")
                .env("VELO_GAME_DATA_COUNT", count.to_string())
                .env("VELO_SAVE_DIR", &saves)
                .env("VELOPLAY_HEADLESS", "1")
                .env("VELOPLAY_AUDIO", "silent")
                .env_remove("VELOPLAY_RECORD")
                .env_remove("VELOPLAY_REPLAY"),
            clean.path(),
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(launched.code, Some(0), "{launched:?}");
        let save = fs::read(saves.join("slot-profile.sav")).unwrap();
        assert!(save.starts_with(b"VLS1"));
        assert_eq!(save, fs::read(saves.join("slot-profile.sav.bak")).unwrap());
    }
}

#[test]
fn browser_package_links_the_game_data_abi() {
    let source = project();
    let output = Command::new(CLI)
        .current_dir(source.path())
        .args(["bundle", "--web", "-o", "site"])
        .output()
        .unwrap();
    if !output.status.success() {
        // Only the runtime install may be absent in a clean Rust checkout.
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("build-game-web.ps1"),
            "{output:?}"
        );
        return;
    }
    let site = source.path().join("site");
    let guest = fs::read(site.join("game.wasm")).unwrap();
    let host = fs::read_to_string(site.join("velo_play.js")).unwrap();
    velo_wasm::validate(&guest, false).unwrap();
    velo_wasm::validate_game_imports(&guest, &host).unwrap();
    for symbol in [
        "velo_std_csv_try_read",
        "velo_std_table_int_at",
        "velo_std_ai_fsm_send",
        "velo_game_grid_flow",
        "velo_game_release_host",
        "velo_std_save_write",
        "velo_game_net_encode",
        "velo_game_net_decode",
        "velo_result",
        "velo_owned_words",
    ] {
        assert!(
            guest
                .windows(symbol.len())
                .any(|bytes| bytes == symbol.as_bytes()),
            "missing {symbol}"
        );
    }
}
