//! 将 Cranelift 已生成的目标文件与同一构建配置下的 velo-rt 静态库链接。
//! rustc 只接收固定的启动入口，用户的 Velo 源码从不转译为 Rust。
use crate::Listings;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(all(target_arch = "x86_64", target_os = "windows", target_env = "msvc"))]
mod studio;

const DRIVER: &[u8] = include_bytes!("../tests/fixtures/aot_driver.rs");
const STATICLIB: &str = if cfg!(target_env = "msvc") {
    "velo_rt.lib"
} else {
    "libvelo_rt.a"
};
pub const OBJECT: &str = if cfg!(target_env = "msvc") {
    "obj"
} else {
    "o"
};

// Cargo 可能将依赖放在 deps 或 build/<package>/<hash>/out。
// 只选当前可执行程序所在 profile 的运行时，禁止混用旧 release 和新 debug。
fn runtime_in(profile: &Path) -> Option<PathBuf> {
    let (prefix, suffix) = if cfg!(target_env = "msvc") {
        ("velo_rt-", ".lib")
    } else {
        ("libvelo_rt-", ".a")
    };
    let mut directories = vec![profile.join("deps")];
    if let Ok(entries) = fs::read_dir(profile.join("build/velo-rt")) {
        directories.extend(entries.flatten().map(|entry| entry.path().join("out")));
    }
    let mut candidates = Vec::new();
    for dir in directories {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(hash) = name
                .to_str()
                .and_then(|n| n.strip_prefix(prefix))
                .and_then(|n| n.strip_suffix(suffix))
            else {
                continue;
            };
            if !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                candidates.push(entry.path());
            }
        }
    }
    // Cargo build 生成的未加哈希副本可能在 cargo test 重新编译依赖后过期。
    candidates
        .into_iter()
        .filter_map(|p| {
            let meta = p.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().ok()?, p))
        })
        .max()
        .map(|(_, path)| path)
        .or_else(|| {
            let archive = profile.join(STATICLIB);
            archive.is_file().then_some(archive)
        })
}

pub fn runtime_library() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("VELO_RT_LIB") {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(format!(
                "VELO_RT_LIB does not name a file: {}",
                path.display()
            ));
        }
        return std::path::absolute(path).map_err(|e| e.to_string());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("cannot locate compiler directory")?;
    // 支持直接运行、Cargo 集成测试和示例。不搜索工作目录或无关的祖先目录。
    let profile = if dir.ends_with("deps") || dir.ends_with("examples") {
        dir.parent()
    } else if dir.ends_with("out") {
        dir.ancestors()
            .nth(3)
            .filter(|path| path.ends_with("build"))
            .and_then(Path::parent)
    } else {
        None
    };
    runtime_in(dir).or_else(|| profile.and_then(runtime_in)).ok_or_else(|| {
        format!(
            "cannot locate {STATICLIB} in {}. Build velo-rt for this profile or set VELO_RT_LIB to the static archive.",
            profile.unwrap_or(dir).display()
        )
    })
}

fn link_arg(path: &Path) -> OsString {
    let mut arg = OsString::from("link-arg=");
    arg.push(path);
    arg
}

// 输出始终在目的目录内临时构建，避免链接失败截断已有的可执行文件。
struct Staging {
    dir: PathBuf,
    reports: Vec<(PathBuf, PathBuf)>,
}
impl Staging {
    fn create(parent: &Path) -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".velo-link-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        dir: path,
                        reports: Vec::new(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
    fn object(&self) -> PathBuf {
        self.dir.join("program").with_extension(OBJECT)
    }
    fn binary(&self) -> PathBuf {
        self.dir
            .join("program")
            .with_extension(env::consts::EXE_EXTENSION)
    }
}
impl Drop for Staging {
    fn drop(&mut self) {
        for (file, _) in &self.reports {
            let _ = fs::remove_file(file);
        }
        for path in [self.object(), self.binary(), self.dir.join("program.pdb")] {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

fn debug_object(bytes: &[u8]) -> bool {
    use object::Object as _;
    object::File::parse(bytes).is_ok_and(|obj| {
        obj.section_by_name(".debug_info").is_some()
            || obj.section_by_name("__debug_info").is_some()
    })
}

fn publish_pdb(stage: &Staging, output: &Path) -> Result<(), String> {
    let dest = output.with_extension("pdb");
    if output
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pdb"))
    {
        return Err("the executable and PDB must have different names".into());
    }
    fs::rename(stage.dir.join("program.pdb"), &dest)
        .map_err(|e| format!("cannot publish {}: {e}", dest.display()))
}

fn driver_link(
    object: &Path,
    archive: &Path,
    output: &Path,
    target: Option<crate::NativeTarget>,
    debug_destination: Option<&Path>,
    portable: bool,
) -> Result<(), String> {
    let mut driver = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    if portable {
        driver.args(["--cfg", "velo_game_bundle"]);
    }
    if let Some(t) = target {
        driver.args(["--cfg", "velo_external_runtime"]);
        if !t.is_host() {
            driver.args(["--target", t.triple()]);
        }
        if let Some(linker) = env::var_os(t.linker_env()) {
            let mut arg = OsString::from("linker=");
            arg.push(linker);
            driver.arg("-C").arg(arg);
        }
    }
    // Game executables must run on Windows machines without the optional
    // Visual C++ redistributable, even when built by a developer CLI.
    if cfg!(target_env = "msvc")
        && (portable || cfg!(target_feature = "crt-static"))
        && target.is_none_or(|t| t.is_host())
    {
        driver.args(["-C", "target-feature=+crt-static"]);
    }
    if let Some(dest) = debug_destination {
        driver.args(["-C", "strip=none"]);
        if target.map_or(cfg!(target_env = "msvc"), |t| {
            t == crate::NativeTarget::WindowsX86_64
        }) {
            let mut staged = OsString::from("link-arg=/PDB:");
            staged.push(output.with_extension("pdb"));
            let mut published = OsString::from("link-arg=/PDBALTPATH:");
            published.push(dest.with_extension("pdb"));
            driver
                .args([
                    "-C",
                    "link-arg=/DEBUG:FULL",
                    "-C",
                    "link-arg=/INCREMENTAL:NO",
                    "-C",
                ])
                .arg(staged)
                .arg("-C")
                .arg(published);
        }
    } else {
        driver.args(["-C", "strip=debuginfo"]);
    }
    let mut process = driver
        .args([
            "--edition=2024",
            "--crate-name",
            "velo_entry",
            "--crate-type",
            "bin",
            "-C",
        ])
        .arg(link_arg(object))
        .arg("-C")
        .arg(link_arg(archive))
        .arg("-o")
        .arg(output)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start rustc for AOT linking: {e}"))?;
    let sent = process.stdin.take().expect("piped stdin").write_all(DRIVER);
    let result = process
        .wait_with_output()
        .map_err(|e| format!("AOT link failed: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "AOT link failed ({}):\n{}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    sent.map_err(|e| format!("cannot pass the entry point to rustc: {e}"))
}

/// Link an already checked cross-target object. Only publish a validated
/// executable. An existing output survives missing SDKs and bad libraries.
pub fn link_target(
    target: crate::NativeTarget,
    bytes: &[u8],
    archive: Option<&Path>,
    output: &Path,
) -> Result<(), String> {
    use crate::NativeTarget;
    crate::validate_target_object(target, bytes, &Default::default())?;
    let output = std::path::absolute(output).map_err(|e| e.to_string())?;
    let parent = output.parent().ok_or("missing output directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut stage = Staging::create(parent)?;
    let debug = debug_object(bytes);
    let exe = stage.dir.join(if target == NativeTarget::WindowsX86_64 {
        "program.exe"
    } else {
        "program"
    });
    let object = stage
        .dir
        .join("program")
        .with_extension(target.object_extension());
    stage.reports.push((exe.clone(), output.clone()));
    stage.reports.push((object.clone(), object.clone()));
    if target == NativeTarget::LinuxX86_64 && env::var_os(target.linker_env()).is_none() {
        let runtime = match archive {
            Some(path) => fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
            None => crate::linux_runtime_archive()?,
        };
        let image = crate::target::elf::link(bytes, &runtime)?;
        fs::write(&exe, image).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
    } else {
        let path = match archive {
            Some(path) => std::path::absolute(path).map_err(|e| e.to_string())?,
            None if target.is_host() => runtime_library()?,
            None => {
                return Err(format!(
                    "missing runtime for {}. Run velo target add {} or emit an object only",
                    target.name(),
                    target.name()
                ));
            }
        };
        let lib = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        crate::validate_target_archive(target, &lib)?;
        fs::write(&object, bytes).map_err(|e| e.to_string())?;
        driver_link(&object,&path,&exe,Some(target),debug.then_some(&output),false).map_err(|e|format!("{} needs the {} Rust target, platform SDK and linker ({}). Use object-only output if unavailable.\n{e}",target.name(),target.triple(),target.linker_env()))?;
    }
    let image = fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    crate::validate_target_binary(target, &image)?;
    if debug && target == NativeTarget::WindowsX86_64 {
        publish_pdb(&stage, &output)?;
    }
    fs::rename(&exe, &output).map_err(|e| format!("cannot publish {}: {e}", output.display()))
}

/// 为本机生成一个目标文件，链接为 output 指定的独立程序，返回其旁边的目标文件路径。
pub fn build_aot(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
) -> Result<PathBuf, String> {
    build_aot_with_frames(program, level, output, &crate::SourceMap::new())
}

/// 与 build_aot 相同，并将 Velo 函数帧嵌入生成的目标文件。
pub fn build_aot_with_frames(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
) -> Result<PathBuf, String> {
    build_aot_with_options(program, level, output, frames, false)
}

/// 构建可执行程序，可选地将 Cranelift 的本机汇编清单一同发布到同名 .s 文件。
pub fn build_aot_with_options(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
    emit_asm: bool,
) -> Result<PathBuf, String> {
    build_aot_for_cpu(
        program,
        level,
        output,
        frames,
        emit_asm,
        crate::TargetCpu::default(),
    )
}

/// 使用显式 CPU 设置生成目标文件、可执行文件与可选的汇编清单。
pub fn build_aot_for_cpu(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
    emit_asm: bool,
    cpu: crate::TargetCpu,
) -> Result<PathBuf, String> {
    build_with_profile(program, level, output, frames, emit_asm, cpu, None)
}

/// 为经过计数插桩的程序额外生成私有计数区和一次写盘调用。
pub fn build_with_profile(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
    emit_asm: bool,
    cpu: crate::TargetCpu,
    training: Option<velo_opt::pgo::Schema>,
) -> Result<PathBuf, String> {
    build_with_listings(
        program,
        level,
        output,
        frames,
        &mut Listings::new(false, emit_asm),
        cpu,
        training,
    )
}

/// Publish all selected diagnostics beside the native program only after linking succeeds.
pub fn build_with_listings(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
    listings: &mut Listings,
    cpu: crate::TargetCpu,
    training: Option<velo_opt::pgo::Schema>,
) -> Result<PathBuf, String> {
    link_with(output, listings, |listings| {
        crate::native::emit_object_for_build(program, level, frames, listings, cpu, training)
    })
}

/// 与普通 AOT 共用发布和链接流程。缓存中的函数对象在内存中合并，
/// 即使有上万个函数也只向系统链接器传递一个目标文件。
#[allow(clippy::too_many_arguments)]
pub fn build_with_cache(
    program: &velo_ir::Program,
    level: velo_ir::OptLevel,
    output: &Path,
    frames: &crate::SourceMap,
    listings: &mut Listings,
    cpu: crate::TargetCpu,
    training: Option<velo_opt::pgo::Schema>,
    cache: &mut dyn crate::ObjectCache,
) -> Result<PathBuf, String> {
    link_with(output, listings, |listings| {
        crate::native::emit_cached_object(program, level, frames, listings, cpu, training, cache)
    })
}

/// Validate destinations before requesting the object, then stage, link and
/// publish it. Only the object query is memoizable.
pub fn link_with(
    output: &Path,
    listings: &mut Listings,
    emit: impl FnOnce(&mut Listings) -> Result<Vec<u8>, String>,
) -> Result<PathBuf, String> {
    link_native(output, listings, emit, false)
}

/// Link a self-contained game from the same cached object as a desktop build.
pub fn link_game(output: &Path, bytes: Vec<u8>) -> Result<(), String> {
    link_native(output, &mut Listings::default(), |_| Ok(bytes), true).map(|_| ())
}

fn link_native(
    output: &Path,
    listings: &mut Listings,
    emit: impl FnOnce(&mut Listings) -> Result<Vec<u8>, String>,
    portable: bool,
) -> Result<PathBuf, String> {
    let object = output.with_extension(OBJECT);
    if output.file_name().is_none()
        || output.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case(OBJECT)
                || ext.eq_ignore_ascii_case("vl")
                || listings
                    .files()
                    .any(|(_, suffix, _)| ext.eq_ignore_ascii_case(suffix))
        })
    {
        return Err(format!("invalid executable name: {}", output.display()));
    }
    for dest in [output.to_owned(), object.clone()].into_iter().chain(
        listings
            .files()
            .map(|(_, ext, _)| output.with_extension(ext)),
    ) {
        if dest.is_dir() {
            return Err(format!("output path is a directory: {}", dest.display()));
        }
    }
    let archive = runtime_library()?;
    let bytes = emit(listings)?;
    let debug = debug_object(&bytes);
    let path = std::path::absolute(output).map_err(|e| e.to_string())?;
    let parent = path.parent().ok_or("missing executable directory")?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut stage = Staging::create(parent)?;
    fs::write(stage.object(), &bytes)
        .map_err(|e| format!("cannot write {}: {e}", object.display()))?;
    for (_, ext, text) in listings.files() {
        let dest = output.with_extension(ext);
        let tmp = stage.dir.join("program").with_extension(ext);
        stage.reports.push((tmp.clone(), dest.clone()));
        fs::write(tmp, text).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
    }
    #[cfg(all(target_arch = "x86_64", target_os = "windows", target_env = "msvc"))]
    let bundled = studio::try_link(&archive, &bytes, &stage.binary())?;
    #[cfg(not(all(target_arch = "x86_64", target_os = "windows", target_env = "msvc")))]
    let bundled = false;
    if !bundled {
        driver_link(
            &stage.object(),
            &archive,
            &stage.binary(),
            None,
            debug.then_some(&path),
            portable,
        )?;
        if debug && cfg!(target_env = "msvc") {
            publish_pdb(&stage, &path)?;
        }
    }
    for (tmp, dest) in &stage.reports {
        fs::rename(tmp, dest).map_err(|e| format!("cannot publish {}: {e}", dest.display()))?;
    }
    fs::rename(stage.object(), &object)
        .map_err(|e| format!("cannot publish {}: {e}", object.display()))?;
    fs::rename(stage.binary(), output)
        .map_err(|e| format!("cannot publish {}: {e}", output.display()))?;
    Ok(object)
}
