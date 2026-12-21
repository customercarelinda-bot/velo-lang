//! Velo Studio's one foreground execution slot. Child IO is never handled
//! by the WebView thread. String arguments go directly to Command (no shell).
mod process;

use process::{Input, run};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    time::{Duration, SystemTime},
};
use tauri::{AppHandle, Emitter, State};

#[derive(Default, Serialize)]
pub struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
    elapsed: f64,
    peak: u64,
    compile: f64,
    size: u64,
    artifact: String,
    html: String,
    timed_out: bool,
}

#[derive(Clone, Serialize)]
struct ConsoleData<'a> {
    text: &'a str,
    stderr: bool,
}

#[derive(Default, Clone)]
pub struct Runner(Arc<Mutex<Session>>);

#[derive(Default)]
struct Session {
    active: Option<Active>,
    built: Option<Build>,
}

struct Active {
    cancelled: Arc<AtomicBool>,
    sender: Option<SyncSender<String>>,
}

struct Task {
    runner: Runner,
    cancelled: Arc<AtomicBool>,
    input: Input,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.runner.lock().active = None;
    }
}

impl Runner {
    fn lock(&self) -> std::sync::MutexGuard<'_, Session> {
        self.0.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn begin(&self, input: Option<String>, can_read: bool) -> Result<Task, String> {
        let mut guard = self.lock();
        if guard.active.is_some() {
            return Err("已有程序正在运行，请先停止。".into());
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        // Queue input even while the compiler is still linking an executable.
        let (sender, input) = match (input, can_read) {
            (_, false) => (None, Input::Closed),
            (Some(text), true) => (None, Input::Batch(text)),
            (None, true) => {
                let (tx, rx) = mpsc::sync_channel(32);
                (Some(tx), Input::Live(rx))
            }
        };
        guard.active = Some(Active {
            cancelled: cancelled.clone(),
            sender,
        });
        Ok(Task {
            runner: self.clone(),
            cancelled,
            input,
        })
    }

    pub fn shutdown(&self) {
        if let Some(task) = &mut self.lock().active {
            task.cancelled.store(true, Ordering::Release);
            task.sender = None;
        }
    }

    fn write(&self, text: String, eof: bool) -> Result<(), String> {
        if text.len() > 1024 * 1024 {
            return Err("每次输入请控制在 1 MiB 以内。".into());
        }
        let mut guard = self.lock();
        let active = guard.active.as_mut().ok_or("没有运行中的程序。")?;
        let writer = active.sender.as_ref().ok_or("此任务的标准输入未打开。")?;
        if !text.is_empty() {
            writer.try_send(text).map_err(|error| match error {
                mpsc::TrySendError::Full(_) => "输入缓冲区已满，请稍后再试。",
                mpsc::TrySendError::Disconnected(_) => "标准输入已关闭。",
            })?;
        }
        if eof {
            active.sender = None;
        }
        Ok(())
    }
}

#[tauri::command]
pub fn stdin_write(state: State<'_, Runner>, text: String, eof: bool) -> Result<(), String> {
    state.write(text, eof)
}

#[tauri::command]
pub fn stop(state: State<'_, Runner>) -> Result<(), String> {
    state.shutdown();
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Build,
    Run,
    Hot,
    Both,
    Sample,
    Profile,
    Bundle,
    BundleWeb,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Jit,
    Fast,
    Debug,
    Wasm,
}

struct Target {
    source: PathBuf,
    cwd: PathBuf,
    output: PathBuf,
}

impl Target {
    fn new(path: &Path, mode: Mode, profile: bool) -> Result<Self, String> {
        if !path.is_absolute() || !path.exists() {
            return Err(format!("请先保存文件。找不到 {}", path.display()));
        }
        let project = path.is_dir();
        let manifest = path.file_name().is_some_and(|s| s == "velo.toml");
        let root = if project {
            path
        } else {
            path.parent().ok_or("请指定 Velo 源文件。")?
        };
        let (source, stem) = if project || manifest {
            if !root.join("velo.toml").is_file() {
                return Err("工程缺少 velo.toml。".into());
            }
            (root, "main")
        } else {
            if !path.is_file()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vl"))
            {
                return Err("请选择 .vl 源文件或 Velo 工程。".into());
            }
            (
                path,
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("文件名不是有效的 Unicode。")?,
            )
        };
        let cwd = crate::assets::project_dir(root);
        let (folder, ext) = match mode {
            _ if profile => ("profiles", "html"),
            Mode::Wasm => ("wasm", "wasm"),
            Mode::Debug => ("debug", "exe"),
            Mode::Fast => ("fast", "exe"),
            Mode::Jit => ("jit", "exe"),
        };
        let output = root
            .join("target")
            .join("velo-studio")
            .join(folder)
            .join(format!("{stem}.{ext}"));
        Ok(Self {
            source: source.to_owned(),
            cwd: cwd.to_owned(),
            output,
        })
    }

    fn prepare(&self) -> Result<(), String> {
        let folder = self.output.parent().unwrap();
        fs::create_dir_all(folder)
            .map_err(|e| format!("无法创建 {}，请确认目录可写。{e}", folder.display()))
    }

    /// Bundle the manifest's configured entry even when editing a submodule.
    /// For standalone scripts the script name and directory define the package.
    fn bundle(&self, command: &mut Command, web: bool) -> Result<PathBuf, String> {
        let project = self.cwd.join("velo.toml").is_file();
        let entry = if project { &self.cwd } else { &self.source };
        let dist = self.cwd.join("dist");
        let name = if project {
            entry.file_name()
        } else {
            entry.file_stem()
        };
        let name = name.and_then(|n| n.to_str()).unwrap_or("game");
        let output = if web {
            dist.join(format!("{name}.zip"))
        } else {
            dist.join("desktop")
        };
        command
            .arg("bundle")
            .arg(entry)
            .arg("--preset")
            .arg(if web { "itch-web" } else { "desktop" });
        if !web {
            let icon = self.cwd.join("app.ico");
            if icon.is_file() {
                command.arg("--icon").arg(icon);
            }
        }
        let assets = self.cwd.join("assets");
        if assets.is_dir() {
            command.arg("--assets").arg(assets);
        }
        command.arg("-o").arg(&output);
        fs::create_dir_all(&dist).map_err(|e| format!("无法创建 {}，{e}", dist.display()))?;
        Ok(output)
    }

    fn artifact(&self, out: &mut Outcome) -> Result<(), String> {
        out.size = self
            .output
            .metadata()
            .map_err(|e| format!("无法读取产物 {}，{e}", self.output.display()))?
            .len();
        out.artifact = self.output.to_string_lossy().into_owned();
        Ok(())
    }
}

fn bundle_artifact(output: &Path, web: bool, result: &mut Outcome) -> Result<(), String> {
    let file = if web {
        let mut zip = zip::ZipArchive::new(fs::File::open(output).map_err(|e| e.to_string())?)
            .map_err(|e| format!("网页压缩包损坏，{e}"))?;
        for name in [
            "index.html",
            "game.wasm",
            "assets.vpak",
            "velo_play.js",
            "velo_play_bg.wasm",
        ] {
            if !zip.by_name(name).is_ok_and(|f| f.is_file() && f.size() > 0) {
                return Err(format!("网页压缩包缺少有效的 {name}"));
            }
        }
        output.to_owned()
    } else {
        // The CLI takes the executable name from velo.toml, even after the
        // project directory is renamed. The desktop preset owns this folder.
        let mut entries = fs::read_dir(output).map_err(|e| e.to_string())?;
        let file = entries
            .next()
            .transpose()
            .map_err(|e| e.to_string())?
            .ok_or("未找到桌面产物")?
            .path();
        if entries.next().is_some()
            || !file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err("桌面输出目录应仅包含一个 .exe 文件".into());
        }
        file
    };
    result.size = file
        .symlink_metadata()
        .ok()
        .filter(|m| m.is_file() && m.len() > 0)
        .ok_or_else(|| format!("未找到有效的游戏产物 {}", file.display()))?
        .len();
    result.artifact = file.to_string_lossy().into_owned();
    Ok(())
}

// Never trust an existing .exe merely because it has the expected name.
// Reuse the last successful build of this Studio session for F10 and judging.
#[derive(PartialEq, Eq)]
struct Build {
    source: PathBuf,
    output: PathBuf,
    source_stamp: (SystemTime, u64),
    output_stamp: (SystemTime, u64),
}

impl Build {
    fn inspect(target: &Target) -> Option<Self> {
        fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
            let meta = path.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len()))
        }
        let source_stamp = if target.source.is_dir() {
            stamp(&target.source.join("velo.toml"))?
        } else {
            stamp(&target.source)?
        };
        Some(Self {
            source: target.source.clone(),
            output: target.output.clone(),
            source_stamp,
            output_stamp: stamp(&target.output)?,
        })
    }
}

#[tauri::command]
pub async fn execute(
    app: AppHandle,
    state: State<'_, Runner>,
    action: String,
    mode: String,
    path: String,
    input: Option<String>,
    timeout_ms: Option<u64>,
) -> Result<Outcome, String> {
    let action = match action.as_str() {
        "build" => Action::Build,
        "run" => Action::Run,
        "hot" => Action::Hot,
        "both" => Action::Both,
        "sample" => Action::Sample,
        "profile" => Action::Profile,
        "bundle" => Action::Bundle,
        "bundle-web" => Action::BundleWeb,
        _ => return Err("未知的运行操作。".into()),
    };
    let mode = match mode.as_str() {
        _ if action == Action::Sample => Mode::Fast,
        _ if action == Action::Hot => Mode::Jit,
        "jit" => Mode::Jit,
        "fast" => Mode::Fast,
        "debug" => Mode::Debug,
        "wasm" => Mode::Wasm,
        _ => return Err("未知的编译模式。".into()),
    };
    let input = if action == Action::Sample {
        Some(input.unwrap_or_default())
    } else {
        input
    };
    let limit = match (timeout_ms, action) {
        (Some(ms), _) if ms > 0 => Some(Duration::from_millis(ms)),
        (_, Action::Sample) => Some(Duration::from_secs(2)),
        _ => None,
    };
    let interactive = input.is_none();
    let can_read = action == Action::Profile
        || (matches!(
            action,
            Action::Run | Action::Hot | Action::Both | Action::Sample
        ) && mode != Mode::Wasm);
    let mut task = state.begin(input, can_read)?;
    tauri::async_runtime::spawn_blocking(move || {
        let target = Target::new(Path::new(&path), mode, action == Action::Profile)?;
        let emit = |text: &str, stderr: bool| {
            if interactive && !text.is_empty() {
                let _ = app.emit("console-data", ConsoleData { text, stderr });
            }
        };
        let tool = || {
            let mut cmd = crate::tool(&app, "velo")?;
            cmd.current_dir(&target.cwd).args(["--color", "never"]);
            Ok::<_, String>(cmd)
        };
        let mut compile = 0.0;
        if matches!(action, Action::Bundle | Action::BundleWeb) {
            let mut cmd = tool()?;
            let web = action == Action::BundleWeb;
            let output = target.bundle(&mut cmd, web)?;
            let mut result = run(cmd, &task.cancelled, &mut Input::Closed, None, &emit)?;
            result.compile = result.elapsed;
            result.elapsed = 0.0;
            if result.code == 0 {
                bundle_artifact(&output, web, &mut result)?;
            }
            return Ok(result);
        }
        if action == Action::Profile {
            target.prepare()?;
            let mut cmd = tool()?;
            cmd.arg("profile")
                .arg(&target.source)
                .args(["--mode", "instrument", "-o"])
                .arg(&target.output);
            let mut result = run(cmd, &task.cancelled, &mut task.input, limit, &emit)?;
            if result.code == 0 {
                target.artifact(&mut result)?;
                if result.size > 32 * 1024 * 1024 {
                    return Err(format!(
                        "火焰图超过 32 MiB，请在浏览器打开 {}。",
                        result.artifact
                    ));
                }
                result.html = fs::read_to_string(&target.output).map_err(|e| e.to_string())?;
            }
            return Ok(result);
        }

        let native = matches!(mode, Mode::Fast | Mode::Debug);
        let reuse = native
            && matches!(action, Action::Run | Action::Sample)
            && Build::inspect(&target)
                .is_some_and(|build| task.runner.lock().built.as_ref() == Some(&build));
        if action == Action::Build || mode == Mode::Wasm || (native && !reuse) {
            let mut cmd = tool()?;
            if mode == Mode::Jit {
                cmd.arg("check").arg(&target.source);
            } else {
                target.prepare()?;
                task.runner.lock().built = None;
                cmd.arg("build")
                    .arg(&target.source)
                    .arg("-o")
                    .arg(&target.output);
                match mode {
                    Mode::Fast => {
                        cmd.arg("--fast");
                    }
                    Mode::Debug => {
                        cmd.args(["-O0", "-g"]);
                    }
                    Mode::Wasm => {
                        cmd.args(["--target", "wasm32-wasi", "--emit-web-glue"]);
                    }
                    Mode::Jit => unreachable!(),
                }
            }
            // The sample time limit applies to execution, never to the linker.
            let mut built = run(cmd, &task.cancelled, &mut Input::Closed, None, &emit)?;
            compile = built.elapsed;
            built.compile = compile;
            built.elapsed = 0.0;
            if built.code != 0 {
                return Ok(built);
            }
            if mode != Mode::Jit {
                target.artifact(&mut built)?;
                if native {
                    task.runner.lock().built = Build::inspect(&target);
                }
            }
            if action == Action::Build || mode == Mode::Wasm {
                return Ok(built);
            }
        }

        let cmd = if mode == Mode::Jit {
            // velo run includes translation in its wall time. Avoid a redundant check.
            let mut cmd = tool()?;
            cmd.arg("run");
            if action == Action::Hot {
                cmd.arg("--hot-reload");
            }
            cmd.arg(&target.source);
            cmd
        } else {
            let mut cmd = Command::new(&target.output);
            cmd.current_dir(&target.cwd);
            cmd
        };
        let mut out = run(cmd, &task.cancelled, &mut task.input, limit, &emit)?;
        out.compile = compile;
        if native {
            target.artifact(&mut out)?;
        }
        Ok(out)
    })
    .await
    .map_err(|e| format!("运行任务失败，{e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_bundles_projects_or_scripts_and_checks_complete_outputs() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("studio game {}", std::process::id()));
        fs::create_dir(&root)?;
        let file = root.join("hello world.vl");
        fs::write(&file, "")?;
        let mut command = Command::new("velo");
        let script = Target::new(&file, Mode::Debug, false).unwrap();
        let exe = script.bundle(&mut command, false).unwrap();
        assert_eq!(exe, root.join("dist/desktop"));
        assert_eq!(command.get_args().nth(1).unwrap(), file);
        assert_eq!(command.get_args().nth(2).unwrap(), "--preset");
        assert_eq!(command.get_args().nth(3).unwrap(), "desktop");
        fs::create_dir(&exe)?;
        fs::write(exe.join("renamed.exe"), b"MZ")?;
        let mut outcome = Outcome::default();
        bundle_artifact(&exe, false, &mut outcome).unwrap();
        assert_eq!(Path::new(&outcome.artifact), exe.join("renamed.exe"));
        fs::write(root.join("velo.toml"), "")?;
        fs::write(root.join("app.ico"), "")?;
        fs::create_dir(root.join("assets"))?;
        let project = Target::new(&file, Mode::Jit, false).unwrap();
        let mut native = Command::new("velo");
        project.bundle(&mut native, false).unwrap();
        assert_eq!(native.get_args().nth(1).unwrap(), root);
        assert!(native.get_args().any(|arg| arg == "--icon"));
        let mut export = Command::new("velo");
        let web = project.bundle(&mut export, true).unwrap();
        assert_eq!(export.get_args().nth(2).unwrap(), "--preset");
        assert_eq!(export.get_args().nth(3).unwrap(), "itch-web");
        assert!(export.get_args().any(|arg| arg == "--assets"));
        assert!(!export.get_args().any(|arg| arg == "--icon"));
        assert_eq!(
            web,
            root.join("dist").join(format!(
                "{}.zip",
                root.file_name().unwrap().to_string_lossy()
            ))
        );
        assert!(bundle_artifact(&web, true, &mut outcome).is_err());
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(fs::File::create(&web)?);
        for name in [
            "index.html",
            "game.wasm",
            "assets.vpak",
            "velo_play.js",
            "velo_play_bg.wasm",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(b"a")?;
        }
        zip.finish()?;
        bundle_artifact(&web, true, &mut outcome).unwrap();
        assert_eq!(outcome.size, web.metadata()?.len());
        fs::remove_dir_all(root)
    }

    #[test]
    fn cannot_overlap_or_feed_the_next_task() {
        let runner = Runner::default();
        let first = runner.begin(None, true).unwrap();
        assert!(runner.begin(None, true).is_err());
        runner.write("hello\n".into(), true).unwrap();
        assert!(runner.write("again".into(), false).is_err());
        runner.shutdown();
        assert!(first.cancelled.load(Ordering::Acquire));
        drop(first);
        let second = runner.begin(None, true).unwrap();
        assert!(!second.cancelled.load(Ordering::Acquire));
        let Input::Live(rx) = &second.input else {
            panic!()
        };
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn disallow_non_source_paths_and_keep_mode_outputs_separate() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/fibonacci.vl");
        assert!(Target::new(&path.with_extension("exe"), Mode::Fast, false).is_err());
        let fast = Target::new(&path, Mode::Fast, false).unwrap();
        let debug = Target::new(&path, Mode::Debug, false).unwrap();
        assert_ne!(fast.output, debug.output);
        assert_eq!(fast.output.extension().unwrap(), "exe");
    }
}
