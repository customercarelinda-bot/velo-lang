//! Keep desktop event loops out of headless CI. These tests still execute
//! the generated native serializers and verify both real examples lower.
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn source(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}
fn velo() -> Command {
    Command::new(env!("CARGO_BIN_EXE_velo"))
}
fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn typed_packets_round_trip_and_reject_bad_input_in_jit_and_native() {
    let src = source("tests/fixtures/game_codec.vl");
    let bin = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "game-codec-{}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ));
    let jit = success(velo().args(["run", "-O0"]).arg(&src).output().unwrap());
    assert_eq!(jit.trim(), "codec ok");
    success(
        velo()
            .args(["build", "-O3"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap(),
    );
    assert_eq!(success(Command::new(bin).output().unwrap()), jit);
}

#[test]
fn cannot_decode_or_send_socket_handles() {
    let src = source("tests/fixtures/game_invalid_message.vl");
    let out = velo()
        .args(["check", "--lang", "en"])
        .arg(src)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("unsupported network field") && error.contains("NetClient"),
        "{error}"
    );
}

#[test]
fn game_entry_and_examples_lower_to_scene_and_network_calls() {
    for (file, symbols) in [
        (
            "tests/fixtures/game_3d.vl",
            &["d3_begin", "d3_control", "d3_draw", "d3_sun"][..],
        ),
        (
            "../../examples/games/05_simple_3d.vl",
            &[
                "d3_point",
                "d3_control",
                "d3_camera",
                "d3_draw",
                "d3_sun",
                "d3_fog",
                "d3_sky",
            ][..],
        ),
        (
            "../../examples/games/06_multiplayer_echo.vl",
            &[
                "net_listen",
                "net_connect",
                "net_send",
                "net_broadcast",
                "net_encode",
                "net_decode",
                "launch_peer",
                "net_ping_ms",
            ][..],
        ),
    ] {
        let ir = success(
            velo()
                .args(["check", "--ir", "-O3"])
                .arg(source(file))
                .output()
                .unwrap(),
        );
        for name in symbols {
            assert!(
                ir.contains(&format!("\"velo_game_{name}\"")),
                "{file}: {name}"
            );
        }
    }
}
