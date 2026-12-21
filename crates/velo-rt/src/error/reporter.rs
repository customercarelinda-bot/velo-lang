//! Local desktop crash reporting. The standalone entry runs before the first
//! Velo statement, including games that fail before opening their window.
use std::{
    backtrace::Backtrace,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

struct Game {
    exe: PathBuf,
    version: String,
}

static GAME: OnceLock<Game> = OnceLock::new();
static REPORTED: AtomicBool = AtomicBool::new(false);

/// Also used by the Studio PE template, which can launch unbundled programs.
#[unsafe(no_mangle)]
pub extern "C" fn velo_game_reporter_init() {
    let Ok(exe) = env::current_exe() else { return };
    let Ok(Some(version)) = File::open(&exe).and_then(velo_game::vpak::game_version) else {
        return;
    };
    #[cfg(not(windows))]
    if let Ok(message) = env::var("VELOPLAY_INTERNAL_CRASH_DIALOG") {
        // Never start a second event loop or GPU service on the failed thread.
        // The child takes this branch before installing a hook to prevent recursion.
        if env::var("VELOPLAY_HEADLESS").as_deref() != Ok("1") {
            std::process::exit(i32::from(dialog(&message).is_err()));
        }
    }
    install(Game { exe, version });
}

fn install(game: Game) {
    if GAME.set(game).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic can occur while the runtime already holds the TLS borrow.
        let frames = super::CONTEXT
            .try_with(|context| context.try_borrow().ok().map(|c| c.frames.clone()))
            .ok()
            .flatten()
            .unwrap_or_default();
        let error = super::RtError {
            kind: super::ErrorKind::Panic,
            message: info.to_string(),
            os_code: None,
            frames,
        };
        report(&error);
        previous(info);
    }));
}

pub(super) fn report(error: &super::RtError) {
    let Some(game) = GAME.get() else { return };
    // A Rust panic caught by an ABI guard may be rethrown as a Velo error.
    if REPORTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let log = format!(
        "VeloPlay crash report\nTime (Unix seconds): {time}\nGame: {}\nGame version: {}\nRuntime crate: {}\nSystem: {} {}\nLogical CPUs: {}\nThread: {:?}\n\nVelo stack\n{error}\n\nNative stack\n{}\n",
        game.exe.file_name().unwrap_or_default().to_string_lossy(),
        game.version,
        env!("CARGO_PKG_VERSION"),
        env::consts::OS,
        env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        std::thread::current().name().unwrap_or("unnamed"),
        Backtrace::force_capture()
    );
    let result = save(&game.exe, log.as_bytes());
    let notice = match result {
        Ok(path) => format!(
            "游戏意外停止，请重新启动。\n若问题再次出现，请将以下报告发给游戏开发者。\n\nThe game stopped unexpectedly. Please restart it. If this happens again, share the report with the developer.\n\n{}",
            path.display()
        ),
        Err(e) => format!(
            "游戏意外停止，请重新启动。无法保存崩溃报告。\n\nThe game stopped unexpectedly. Please restart it. The crash report could not be saved.\n\n{e}"
        ),
    };
    let _ = writeln!(io::stderr().lock(), "{notice}");
    if env::var("VELOPLAY_HEADLESS").as_deref() != Ok("1") {
        notify(&game.exe, &notice);
    }
}

fn save(exe: &Path, report: &[u8]) -> io::Result<PathBuf> {
    fn write_at(path: PathBuf, report: &[u8]) -> io::Result<PathBuf> {
        // Publish only a complete log. Never follow an existing log symlink.
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = file.write_all(report).and_then(|()| file.sync_all());
        drop(file);
        result
            .and_then(|()| fs::rename(&tmp, &path))
            .inspect_err(|_| {
                let _ = fs::remove_file(tmp);
            })?;
        Ok(path)
    }
    write_at(exe.with_file_name("crash_report.log"), report).or_else(|err| {
        // Installed games may be read-only. The dialog names the actual file.
        let state = env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("XDG_STATE_HOME"))
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
            .filter(|path| path.is_absolute())
            .ok_or(err)?;
        let dir = state
            .join("VeloPlay")
            .join(exe.file_name().unwrap_or_default());
        fs::create_dir_all(&dir)?;
        write_at(dir.join("crash_report.log"), report)
    })
}

#[cfg(windows)]
fn notify(_: &Path, notice: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            owner: *mut std::ffi::c_void,
            text: *const u16,
            title: *const u16,
            flags: u32,
        ) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let title = wide("VeloPlay · 游戏已停止");
    let text = wide(notice);
    // SAFETY: both UTF-16 strings stay alive through the modal call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10010);
    }
}

#[cfg(not(windows))]
fn notify(exe: &Path, notice: &str) {
    let _ = std::process::Command::new(exe)
        .env("VELOPLAY_INTERNAL_CRASH_DIALOG", notice)
        .env_remove("VELOPLAY_RECORD")
        .env_remove("VELOPLAY_REPLAY")
        .status();
}

#[cfg(not(windows))]
fn dialog(notice: &str) -> Result<(), String> {
    use velo_game::{Vec2, session::Session};
    let mut window = Session::default();
    window.open("VeloPlay · 游戏已停止", 680, 360, 20, true, false)?;
    window.clear = [0.08, 0.10, 0.16];
    while window.next_frame() {
        if window.input.pressed(13) || window.input.pressed(27) {
            break;
        }
        window.graphics.text(
            0,
            notice,
            Vec2::new(24., 24.),
            19.,
            0xffffffff,
            632.,
            0,
            0.,
            0,
            Vec2::ZERO,
            0,
        )?;
        window.present()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hook_writes_once_even_when_the_abi_converts_a_panic() {
        // Do not replace the hook of the parallel test harness.
        const CHILD: &str = "VELO_TEST_REPORTER_DIR";
        if let Some(root) = env::var_os(CHILD) {
            install(Game {
                exe: Path::new(&root).join("Game"),
                version: "1.2.3".into(),
            });
            let _frame = crate::enter_frame("draw", "main.vl", 3, 5);
            let err = crate::protect::<()>(|| panic!("test renderer failure")).unwrap_err();
            report(&crate::RtError::new(err.kind, "converted"));
            return;
        }
        let root = env::temp_dir().join(format!("velo-reporter-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let child = std::process::Command::new(env::current_exe().unwrap())
            .args(["--exact", "error::reporter::tests::native_hook_writes_once_even_when_the_abi_converts_a_panic", "--nocapture"])
            .env(CHILD, &root)
            .env("VELOPLAY_HEADLESS", "1")
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        let path = root.join("crash_report.log");
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
        assert!(text.contains("test renderer failure") && text.contains("at draw (main.vl:3:5)"));
        assert!(!text.contains("Velo Panic (-10): converted"));
    }
}
