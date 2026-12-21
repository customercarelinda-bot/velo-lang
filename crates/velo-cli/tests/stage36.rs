//! No desktop required. The real JIT/AOT module programs live in
//! examples/stdlib_tests/game.* and are executed by tests/stdlib.rs.
use std::{path::Path, process::Command};

#[test]
fn both_entry_modes_keep_gameplay_calls_through_optimization() {
    for (file, needed) in [
        (
            "tests/fixtures/game_play.vl",
            &[
                "physics_world",
                "tile_colliders",
                "fx_burst",
                "fx_draw",
                "ui_button",
                "preset",
            ][..],
        ),
        (
            "../../examples/games/04_physics_ui_tilemap.vl",
            &[
                "physics_step",
                "physics_debug",
                "body_add",
                "body_read",
                "tile_colliders",
                "tile_draw",
                "grid_path",
                "fx_trail",
                "fx_draw",
                "fx_tween",
                "ui_joystick",
                "ui_button",
                "ui_panel",
                "ui_health_bar",
                "ui_dialog_box",
                "ui_slider",
                "ui_checkbox",
            ][..],
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_velo"))
            .args(["check", "--ir", "-O3"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(file))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ir = String::from_utf8(out.stdout).unwrap();
        for name in needed {
            assert!(
                ir.contains(&format!("\"velo_game_{name}\"")),
                "{file}: {name}"
            );
        }
    }
}
