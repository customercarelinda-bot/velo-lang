//! The silent sink renders real PCM blocks on its own clock. Both CLI modes run
//! from a directory without a Velo installation, speaker or existing media.
use std::{fs, path::Path, process::Command};

#[test]
fn game_entry_and_interactive_demo_lower_to_audio_calls() {
    for (path, symbols) in [
        (
            "tests/fixtures/game_synth.vl",
            &["audio_set_volume", "melody", "synth"][..],
        ),
        (
            "../../examples/games/03_audio_synth.vl",
            &["audio_peak", "voice_position", "preset", "synth", "melody"][..],
        ),
    ] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        let out = Command::new(env!("CARGO_BIN_EXE_velo"))
            .args(["check", "--ir", "-O3"])
            .arg(file)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let ir = String::from_utf8(out.stdout).unwrap();
        for symbol in symbols {
            assert!(
                ir.contains(&format!("\"velo_game_{symbol}\"")),
                "{path}: {symbol}"
            );
        }
    }
}

fn write_tone(path: &Path, rate: u32, channels: u16, frequency: f32) {
    // 125 ms, 16-bit PCM. Neither source rate equals the silent sink rate.
    let frames = rate / 8;
    let block = 2 * channels;
    let bytes = frames * u32::from(block);
    let mut out = b"RIFF".to_vec();
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(block)).to_le_bytes());
    out.extend(block.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for i in 0..frames {
        let phase = std::f32::consts::TAU * frequency * i as f32 / rate as f32;
        out.extend(((phase.sin() * 16000.) as i16).to_le_bytes());
        if channels == 2 {
            out.extend(((phase.cos() * 8000.) as i16).to_le_bytes());
        }
    }
    fs::write(path, out).unwrap();
}

fn run(command: &mut Command, dir: &Path) -> String {
    let out = command
        .current_dir(dir)
        .env("VELOPLAY_AUDIO", "silent")
        .output()
        .unwrap();
    assert!(out.status.success(), "{command:?} failed: {out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn file_playback_and_mixer_controls_in_jit_and_aot() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(root).unwrap();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!("VeloPlay audio {} {nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    write_tone(&dir.join("hit.wav"), 16_000, 1, 400.);
    write_tone(&dir.join("music.wav"), 24_000, 2, 720.);
    fs::write(dir.join("main.vl"), include_str!("fixtures/game_audio.vl")).unwrap();

    let cli = || Command::new(env!("CARGO_BIN_EXE_velo"));
    let expected = "sound ok\nmusic ok\n";
    assert_eq!(run(cli().args(["run", "main.vl"]), &dir), expected);
    let exe = dir.join(format!("mixer{}", std::env::consts::EXE_SUFFIX));
    run(
        cli().args(["build", "main.vl", "-O3", "-o"]).arg(&exe),
        &dir,
    );
    assert_eq!(run(&mut Command::new(&exe), &dir), expected);
    fs::remove_dir_all(dir).unwrap();
}
