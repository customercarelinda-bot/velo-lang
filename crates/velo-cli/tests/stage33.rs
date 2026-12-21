//! Compile the same programs used for display-backed smoke tests on headless CI.
//! The ordinary stdlib suite separately *runs* the Velo facade under JIT and AOT.
use std::{path::Path, process::Command};

fn native_ir(path: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let out = Command::new(env!("CARGO_BIN_EXE_velo"))
        .args(["check", "--ir", "-O3"])
        .arg(file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn optimized_script_retains_event_and_timestep_drivers() {
    let ir = native_ir("tests/fixtures/game_hooks.vl");
    for name in [
        "open_window",
        "close_window",
        "next_frame",
        "poll_event",
        "fixed_step",
        "fixed_dt",
        "time_set_scale",
        "scene_switch",
        "present",
        "clear",
        "request_close",
    ] {
        assert!(
            ir.contains(&format!("\"velo_game_{name}\"")),
            "missing {name}"
        );
    }
}

#[test]
fn explicit_loop_and_minimal_demo_share_the_native_runtime() {
    let explicit = native_ir("tests/fixtures/game_explicit.vl");
    let demo = native_ir("../../examples/games/01_window_input.vl");
    for ir in [&explicit, &demo] {
        for name in [
            "open_window",
            "next_frame",
            "close_window",
            "set_title",
            "clear",
            "present",
        ] {
            assert!(
                ir.contains(&format!("\"velo_game_{name}\"")),
                "missing {name}"
            );
        }
    }
    assert!(explicit.contains("velo_game_world_axis"));
    assert!(demo.contains("velo_game_wasd_axis"));
    assert!(demo.contains("velo_game_stick_axis"));
    assert!(demo.contains("velo_game_input_action_pressed"));
}

#[test]
fn untrusted_sources_cannot_forge_game_handle_arguments() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join(format!("fake-game-{}.vl", std::process::id()));
    std::fs::write(
        &file,
        "@extern(\"velo_game_set_title\")\nfn forged(value: Int)\nfn main():\n    forged(4)\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_velo"))
        .args(["--lang", "en", "check"])
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("restricted to the standard library"),
        "{out:?}"
    );
}
