//! Run the actual window ABI without a display. Wall time, fixed-step count
//! and input must match even though headless replay skips all pacing sleeps.
use std::{fs, process::Command, time::Duration};

const PROGRAM: &str = r#"from std.game import Window, input, time

fn main():
    let window = Window.open("replay", 1280, 720, 60)
    defer:
        window.close()
    var ticks = 0
    var index = 0
    while window.next_frame():
        if index == 3:
            time.scale = 0.5
        while window.fixed_step():
            ticks = ticks + 1
        let mouse = input.mouse_pos()
        println(f"{index} {time.dt()} {time.elapsed()} {ticks} {mouse.x} {mouse.y} {window.width()} {window.height()}")
        window.present()
        index = index + 1
        if index == 8:
            break
"#;

#[test]
fn record_then_replay_all_frames_and_report_truncation() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("main.vl");
    let tape = tmp.path().join("input.vpi");
    fs::write(&src, PROGRAM).unwrap();
    let run = |mode| {
        velo_fuzz::run(
            Command::new(env!("CARGO_BIN_EXE_velo"))
                .args(["run", "main.vl"])
                .env("VELOPLAY_HEADLESS", "1")
                .env_remove("VELOPLAY_RECORD")
                .env_remove("VELOPLAY_REPLAY")
                .env(mode, &tape),
            tmp.path(),
            Duration::from_secs(30),
        )
        .unwrap()
    };
    let record = run("VELOPLAY_RECORD");
    assert_eq!(record.code, Some(0), "{}", record.stderr);
    let text = String::from_utf8_lossy(&record.stdout);
    assert_eq!(text.lines().count(), 8);
    assert!(text.lines().all(|s| s.ends_with(" 1280 720")));
    // Only replay EOF should end the second run.
    fs::write(&src, PROGRAM.replace("index == 8", "index == 9")).unwrap();
    let replay = run("VELOPLAY_REPLAY");
    assert_eq!(replay.code, Some(0), "{}", replay.stderr);
    assert_eq!(record.stdout, replay.stdout);
    let bytes = fs::read(&tape).unwrap();
    for n in [8, bytes.len() - 1] {
        fs::write(&tape, &bytes[..n]).unwrap();
        let bad = run("VELOPLAY_REPLAY");
        assert_ne!(bad.code, Some(0), "{bad:?}");
        assert!(
            bad.stderr.contains("VeloPlay input") || bad.stderr.contains("replay frame"),
            "{}",
            bad.stderr
        );
    }
}
