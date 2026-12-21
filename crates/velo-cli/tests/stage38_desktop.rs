//! Headless release smoke test. The compiled Velo program must read the
//! original bytes from its own executable after the project has gone away.
use std::{fs, path::Path, process::Command};
use velo_game::vpak;

#[test]
fn packaged_panic_writes_version_and_frames_beside_the_executable() {
    let work = tempfile::tempdir().unwrap();
    let project = work.path().join("source");
    let install = work.path().join("游戏");
    let launch = work.path().join("launch");
    for dir in [&project, &install, &launch] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(
        project.join("velo.toml"),
        "[package]\nname = \"CrashProbe\"\nversion = \"2.3.4-rc.5\"\nentry = \"main.vl\"\n",
    )
    .unwrap();
    fs::write(project.join("main.vl"), "fn divide(n: Int) -> Int:\n    if n > 0:\n        return divide(n - 1) + n\n    return 1 / n\nfn main():\n    print(divide(3))\n").unwrap();
    let game = install.join(format!("CrashProbe{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(env!("CARGO_BIN_EXE_velo"))
        .current_dir(&project)
        .args(["bundle", ".", "--preset", "desktop", "-o"])
        .arg(&install)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let path = install.join("crash_report.log");
    assert!(!path.exists());
    fs::remove_dir_all(&project).unwrap();
    let state = work.path().join("state");
    let crash = || {
        let output = Command::new(&game)
            .current_dir(&launch)
            .env("VELOPLAY_HEADLESS", "1")
            .env("LOCALAPPDATA", &state)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(101), "{output:?}");
    };
    crash();
    assert!(!launch.join("crash_report.log").exists());
    let report = fs::read_to_string(&path).unwrap();
    for text in [
        "Game version: 2.3.4-rc.5",
        "System: ",
        std::env::consts::OS,
        std::env::consts::ARCH,
        "division by zero",
        "at divide (",
        "main.vl:",
        "at main (",
        "Native stack",
    ] {
        assert!(report.contains(text), "{text:?} missing in {report}");
    }
    // Simulate an unwritable report destination without changing ACLs.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    crash();
    let fallback = state
        .join("VeloPlay")
        .join(game.file_name().unwrap())
        .join("crash_report.log");
    assert!(
        fs::read_to_string(fallback)
            .unwrap()
            .contains("division by zero")
    );
}

const SOURCE: &str = r#"
import std.fs as fs
from std.test import assert, assert_eq

fn main():
    try:
        assert(fs.is_dir("assets/levels"))
        assert(fs.is_file("assets/levels/关卡.txt"))
        assert_eq(fs.walk("assets")?.len(), 3)
        let pixels = fs.read_bytes("assets/pixel.bin")?
        assert_eq(pixels[1], 255)
        let lines = fs.read_lines("levels/关卡.txt")?
        assert_eq(lines.len(), 500)
        let level = fs.read_text("assets/levels/关卡.txt")?
        fs.write_text("received.txt", level)?
    catch message:
        fs.write_text("received.txt", message)
"#;

#[cfg(windows)]
fn check_pe(bytes: &[u8]) {
    use object::Object;
    use object::{LittleEndian as LE, pe, read::pe::PeFile64};
    let exe = object::File::parse(bytes).unwrap();
    for import in exe.imports().unwrap() {
        let name = String::from_utf8_lossy(import.library()).to_ascii_lowercase();
        assert!(
            !name.starts_with("vcruntime") && !name.starts_with("msvcp"),
            "external CRT dependency {name}"
        );
    }
    let file = PeFile64::parse(bytes).unwrap();
    assert_eq!(
        file.nt_headers().optional_header.subsystem.get(LE),
        pe::IMAGE_SUBSYSTEM_WINDOWS_GUI
    );
    let sections = file.section_table();
    let resources = file
        .data_directories()
        .resource_directory(bytes, &sections)
        .unwrap()
        .unwrap();
    let resource = |kind, id| {
        let mut table = resources.root().unwrap();
        for key in [kind, id] {
            table = table
                .entries
                .iter()
                .find(|e| e.name_or_id().id() == Some(key))
                .unwrap()
                .data(resources)
                .unwrap()
                .table()
                .unwrap();
        }
        let item = table.entries[0].data(resources).unwrap().data().unwrap();
        let payload = sections
            .pe_data_at(bytes, item.offset_to_data.get(LE))
            .unwrap();
        &payload[..item.size.get(LE) as usize]
    };
    // Use an icon different from the default. Verify the resource payload
    // itself, not just the presence of .rsrc or an unused overlay copy.
    let ico = include_bytes!("../../../assets/icons/velo-file-icon.ico");
    let group = resource(pe::RT_GROUP_ICON, vpak::ICON_ID);
    assert_eq!(group[..6], ico[..6]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert_eq!(group.len(), 6 + 14 * count);
    for n in 0..count {
        let dir = &ico[6 + n * 16..];
        let record = &group[6 + n * 14..];
        assert_eq!(record[..12], dir[..12]);
        let len = u32::from_le_bytes(dir[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(dir[12..16].try_into().unwrap()) as usize;
        let id = u16::from_le_bytes([record[12], record[13]]);
        assert_eq!(resource(pe::RT_ICON, id), &ico[start..start + len]);
    }
}

#[test]
fn single_file_bundle_runs_without_project_or_working_directory_assets() {
    let work =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("vpak-cli-{}", std::process::id()));
    fs::create_dir(&work).unwrap();
    let project = work.join("source");
    let assets = project.join("media");
    let exe = work
        .join("share")
        .join(format!("My Game{}", std::env::consts::EXE_SUFFIX));
    let launch = work.join("launch");
    let level = "星港 38 / VeloPlay\n".repeat(500);
    fs::create_dir(&launch).unwrap();
    fs::create_dir_all(assets.join("levels")).unwrap();
    fs::write(assets.join("levels/关卡.txt"), &level).unwrap();
    fs::write(assets.join("pixel.bin"), [0, 255, 11]).unwrap();
    fs::write(project.join("demo.vl"), SOURCE).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_velo"));
    command
        .current_dir(&project)
        .args(["bundle", "demo.vl", "--assets", "media"]);
    #[cfg(windows)]
    command
        .arg("--icon")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/velo-file-icon.ico"));
    let built = command.arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{built:?}");
    fs::remove_dir_all(project).unwrap();
    assert_eq!(fs::read_dir(exe.parent().unwrap()).unwrap().count(), 1);
    let bytes = fs::read(&exe).unwrap();
    #[cfg(windows)]
    check_pe(&bytes);
    let end = bytes.len() - 16;
    assert_eq!(&bytes[end + 8..], vpak::FOOTER);
    let len = u64::from_le_bytes(bytes[end..end + 8].try_into().unwrap()) as usize;
    assert!(len < level.len());
    let archive = vpak::Archive::parse(&bytes[end - len..end]).unwrap();
    assert_eq!(archive.read("levels/关卡.txt").unwrap(), level.as_bytes());
    let ran = Command::new(&exe).current_dir(&launch).output().unwrap();
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(
        fs::read_to_string(launch.join("received.txt")).unwrap(),
        level
    );
    assert_eq!(fs::read_dir(launch).unwrap().count(), 1);
    fs::remove_dir_all(work).unwrap();
}
