//! Target selection is resolved before the loader prunes any cfg branch.
//! IR stays portable. The object cache is partitioned by ABI and CPU.
mod sysroot;
use crate::Command;
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};
pub use sysroot::Manage;
use velo_codegen::{NativeTarget as Native, TargetCpu};
use velo_wasm::{Mode, ValType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Native(Native),
    Wasi,
    Preview2,
    Browser,
}

impl FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "wasm32-wasi" | "wasm32-wasip1" | "wasm32-wasi-preview1" => Self::Wasi,
            "wasm32-wasip2" | "wasm32-wasi-preview2" => Self::Preview2,
            "wasm32-browser" | "wasm32-unknown-unknown" | "wasm32-standalone" => Self::Browser,
            _ => {
                Self::Native(s.parse().map_err(|_| {
                    format!("未知目标 {s} / Unknown target {s}. See velo target list")
                })?)
            }
        })
    }
}

pub fn selected(cmd: &Command) -> Result<Option<Target>, String> {
    match cmd {
        Command::Bundle(options) if options.is_web() => Ok(Some(Target::Browser)),
        Command::Build {
            target: Some(t), ..
        } => Ok(Some(*t)),
        Command::Build {
            emit_web_glue: true,
            ..
        } => Ok(Some(Target::Wasi)),
        Command::Build {
            emit_object: true, ..
        } => Ok(Some(Target::host()?)),
        _ => Ok(None),
    }
}

impl Target {
    pub fn host() -> Result<Self, String> {
        Native::ALL
            .into_iter()
            .find(|t| t.is_host())
            .map(Self::Native)
            .ok_or_else(|| "unsupported host, specify --target explicitly".into())
    }
    fn name(self) -> &'static str {
        match self {
            Self::Native(n) => n.name(),
            Self::Wasi => "wasm32-wasi",
            Self::Preview2 => "wasm32-wasip2",
            Self::Browser => "wasm32-browser",
        }
    }
    pub fn configure(self, cfg: &mut velo_ast::CfgOptions) {
        let (os, arch) = match self {
            Self::Native(Native::WindowsX86_64) => ("windows", "x86_64"),
            Self::Native(Native::LinuxX86_64) => ("linux", "x86_64"),
            Self::Native(Native::MacosArm64) => ("macos", "aarch64"),
            Self::Wasi | Self::Preview2 => ("wasi", "wasm32"),
            Self::Browser => ("unknown", "wasm32"),
        };
        cfg.os = os.into();
        cfg.arch = arch.into();
    }
    pub fn validate_options(self, command: &Command, cpu: TargetCpu) -> Result<(), String> {
        let Command::Build {
            pgo_gen,
            pgo_use,
            emit_object,
            emit_web_glue,
            emit_asm,
            emit_clif,
            ..
        } = command
        else {
            return Ok(());
        };
        if *pgo_gen || pgo_use.is_some() {
            return Err("PGO 当前仅支持默认本机构建 / Remove --target for PGO".into());
        }
        if cpu == TargetCpu::Native && !matches!(self,Self::Native(t) if t.is_host()) {
            return Err(
                "跨平台构建不能使用本机 CPU 特性 / Use -C target-cpu=generic when cross-compiling"
                    .into(),
            );
        }
        if matches!(self, Self::Native(_)) {
            if *emit_web_glue {
                return Err("--emit-web-glue requires a Wasm target".into());
            }
        } else if *emit_object || *emit_clif || *emit_asm {
            return Err("Wasm 直接由 SSA 生成 / Wasm supports --emit-ir, not --emit-object, --emit-clif or --emit-asm".into());
        }
        Ok(())
    }
    fn object_only(self, path: &Path, command: &Command, main: bool) -> bool {
        let Self::Native(t) = self else { return false };
        !main
            || matches!(
                command,
                Command::Build {
                    emit_object: true,
                    ..
                }
            )
            || path
                .extension()
                .is_some_and(|ext| ext == t.object_extension())
            || (!t.is_host() && t != Native::LinuxX86_64 && env::var_os(t.linker_env()).is_none())
    }
    pub fn output(
        self,
        path: &Path,
        explicit: bool,
        command: &Command,
        main: bool,
    ) -> Result<PathBuf, String> {
        if explicit
            && path.extension().and_then(|v| v.to_str()).is_some_and(|s| {
                [
                    "vl", "vlh", "toml", "pch", "lock", "js", "html", "clif", "ir", "s",
                ]
                .iter()
                .any(|x| s.eq_ignore_ascii_case(x))
            })
        {
            return Err("输出路径会覆盖源码或附属文件 / Unsafe output extension".into());
        }
        let mut dest = path.to_owned();
        if !explicit && cfg!(windows) {
            dest.set_extension("");
        }
        match self {
            Self::Native(t) if self.object_only(&dest, command, main) => {
                if !explicit || dest.extension().is_none() {
                    dest.set_extension(t.object_extension());
                }
                if dest.extension().is_some_and(|ext| ext == "exe") {
                    return Err(format!(
                        "{} is object-only here; set {} to a target linker or use --emit-object",
                        t.name(),
                        t.linker_env()
                    ));
                }
            }
            Self::Native(Native::WindowsX86_64) if dest.extension().is_none() => {
                dest.set_extension("exe");
            }
            Self::Native(_) => {}
            _ if !explicit || dest.extension().is_none() => {
                dest.set_extension("wasm");
            }
            _ => {}
        }
        Ok(dest)
    }
}

/// Publish only fully written files, also on Windows. Creating the sibling
/// exclusively avoids following a pre-existing staging symlink.
pub(crate) fn publish(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let tmp = dir.join(format!(
        ".velo-{}-{}.tmp",
        std::process::id(),
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        let ready = file.write_all(bytes);
        drop(file);
        ready.and_then(|_| fs::rename(&tmp, path)).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}

pub struct Build<'a> {
    pub db: &'a velo_db::VeloDb,
    pub checked: &'a velo_db::Checked,
    pub program: &'a velo_ir::Program,
    pub frames: &'a velo_codegen::SourceMap,
    pub level: velo_ir::OptLevel,
    pub cpu: TargetCpu,
    pub listings: &'a mut velo_codegen::Listings,
}
impl Build<'_> {
    fn core(&self, mode: Mode) -> Result<Vec<u8>, String> {
        use velo_sema::Ty;
        let val = |t: &Ty| {
            if matches!(t, Ty::Float) {
                ValType::F64
            } else {
                ValType::I64
            }
        };
        let mut types = BTreeMap::new();
        for id in self.checked.exports.keys() {
            let f = self
                .checked
                .instances
                .get(id)
                .ok_or_else(|| format!("unknown export {id}"))?;
            let args = f.params.iter().map(|(_, t)| val(t)).collect();
            let result = (f.result != Ty::Unit).then(|| val(&f.result));
            types.insert(id.clone(), (args, result));
        }
        let name = if mode == Mode::Wasi {
            Target::Wasi
        } else {
            Target::Browser
        }
        .name();
        let data = self
            .db
            .target_unit(self.checked, self.program, name, self.level, || {
                velo_wasm::lower_typed(self.program, mode, &self.checked.exports, &types)
            })?;
        velo_wasm::validate(&data, false)?;
        Ok(data)
    }

    fn wasm(&self, t: Target, path: &Path, glue: bool) -> Result<(), String> {
        let browser = t == Target::Browser;
        let bytes = self.core(if browser { Mode::Browser } else { Mode::Wasi })?;
        let data = if t == Target::Preview2 {
            if !self.program.functions.contains_key("main") {
                return Err("WASI Preview 2 command requires fn main(). Use wasm32-browser for an export library".into());
            }
            let adapter = sysroot::adapter(t)?;
            let component = self.db.target_unit(
                self.checked,
                self.program,
                t.name(),
                (self.level, &adapter),
                || velo_wasm::component(&bytes, &adapter),
            )?;
            velo_wasm::validate(&component, true)?;
            component
        } else {
            bytes
        };
        if glue {
            let js = path.with_extension("js");
            let html = path.with_extension("html");
            let web = if browser {
                data.clone()
            } else {
                self.core(Mode::Browser)?
            };
            let (page, script) = velo_wasm::web_glue(
                &web,
                js.file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("invalid web glue name")?,
            )?;
            publish(&js, script.as_bytes())?;
            publish(&html, page.as_bytes())?;
            println!("Web preview  {}  {}", html.display(), js.display());
        }
        publish(path, &data)
    }

    pub fn emit(self, t: Target, path: &Path, command: &Command) -> Result<(), String> {
        self.listings.start(self.program, self.level, self.frames);
        if let Target::Native(n) = t {
            let listings = self.listings;
            let emit = || {
                velo_codegen::emit_target_object(
                    self.program,
                    self.level,
                    n,
                    &self.checked.exports,
                    self.frames,
                    listings,
                    self.cpu,
                )
            };
            // Machine listings describe the actual codegen run. Recompute them
            // when requested instead of returning an object with empty reports.
            let bytes = if self.cpu == TargetCpu::Native
                || matches!(
                    command,
                    Command::Build { emit_asm: true, .. }
                        | Command::Build {
                            emit_clif: true,
                            ..
                        }
                ) {
                let mut emit = emit;
                emit()?
            } else {
                let frames: Vec<_> = self
                    .frames
                    .iter()
                    .map(|(id, f)| (id, &f.function, &f.file, f.line, f.column))
                    .collect();
                self.db.target_unit(
                    self.checked,
                    self.program,
                    n.triple(),
                    (self.level, frames),
                    emit,
                )?
            };
            velo_codegen::validate_target_object(n, &bytes, &self.checked.exports)?;
            if t.object_only(path, command, self.program.functions.contains_key("main")) {
                publish(path, &bytes)?;
                println!("Object  {}  {}", n.triple(), path.display());
                if !n.is_host()
                    && !matches!(
                        command,
                        Command::Build {
                            emit_object: true,
                            ..
                        }
                    )
                    && n != Native::LinuxX86_64
                {
                    println!("Cross-link with the target SDK and {}", n.linker_env());
                }
            } else {
                let object = path.with_extension(n.object_extension());
                let archive = sysroot::archive(n)?;
                velo_codegen::link_target(n, &bytes, archive.as_deref(), path)?;
                publish(&object, &bytes)?;
                println!("Object  {}  {}", n.triple(), object.display());
            }
            write_listings(listings, path)
        } else {
            self.wasm(
                t,
                path,
                matches!(
                    command,
                    Command::Build {
                        emit_web_glue: true,
                        ..
                    }
                ),
            )?;
            write_listings(self.listings, path)
        }
    }
}

fn write_listings(listings: &velo_codegen::Listings, path: &Path) -> Result<(), String> {
    for (_, ext, content) in listings.files() {
        publish(&path.with_extension(ext), content.as_bytes())?;
    }
    Ok(())
}
