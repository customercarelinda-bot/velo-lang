//! Offline sysroots. A target name is always parsed into a closed enum before
//! constructing paths. An imported archive must match the requested ABI.
use super::*;
use sha2::{Digest, Sha256};

#[derive(clap::Subcommand)]
pub enum Manage {
    /// 列出可用目标、本机目标和已安装的 sysroot
    List,
    /// 安装随编译器提供的目标运行时，或导入指定平台的静态库
    Add {
        #[arg(value_name = "TRIPLE")]
        target: Target,
        /// 导入已编译的 velo-rt 静态库
        #[arg(long, value_name = "ARCHIVE")]
        from: Option<PathBuf>,
    },
}

fn root() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("VELO_SYSROOT").filter(|p| !p.is_empty()) {
        return Ok(dir.into());
    }
    let home = env::var_os("VELO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".velo")));
    Ok(home
        .ok_or("set VELO_SYSROOT to a writable target directory")?
        .join("sysroot"))
}

fn path(target: Target) -> Result<PathBuf, String> {
    let name = match target {
        Target::Native(t) => t.archive_name(),
        Target::Wasi | Target::Preview2 => "wasi-command-adapter.wasm",
        Target::Browser => "wasm.vl",
    };
    Ok(root()?.join(target.name()).join("lib").join(name))
}

fn checksum(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn digest_file(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".sha256");
    name.into()
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}
fn installed(target: Target) -> Result<Option<(PathBuf, Vec<u8>)>, String> {
    let p = path(target)?;
    let sum = digest_file(&p);
    if !p.exists() && !sum.exists() {
        return Ok(None);
    }
    let bytes = read(&p)?;
    if read(&sum)? != checksum(&bytes).as_bytes() {
        return Err(format!(
            "invalid sysroot checksum for {}. Run velo target add {}",
            p.display(),
            target.name()
        ));
    }
    Ok(Some((p, bytes)))
}
fn validate(target: Target, bytes: &[u8]) -> Result<(), String> {
    match target {
        Target::Native(n) => velo_codegen::validate_target_archive(n, bytes),
        Target::Browser => {
            if bytes == stdlib() {
                Ok(())
            } else {
                Err("incompatible std.wasm".into())
            }
        }
        _ => velo_wasm::validate(bytes, false),
    }
}
fn stdlib() -> &'static [u8] {
    include_bytes!("../../../../stdlib/wasm.vl")
}

pub(super) fn archive(n: Native) -> Result<Option<PathBuf>, String> {
    let t = Target::Native(n);
    if let Some((path, data)) = installed(t)? {
        validate(t, &data)?;
        Ok(Some(path))
    } else {
        Ok(None)
    }
}

pub(super) fn adapter(t: Target) -> Result<Vec<u8>, String> {
    for target in [t, Target::Wasi] {
        if let Some((_, data)) = installed(target)? {
            validate(target, &data)?;
            return Ok(data);
        }
    }
    Ok(velo_wasm::command_adapter().to_vec())
}

impl Manage {
    pub fn execute(&self) -> Result<(), String> {
        match self {
            Self::List => {
                println!("Sysroot  {}", root()?.display());
                for target in Native::ALL.map(Target::Native).into_iter().chain([
                    Target::Wasi,
                    Target::Preview2,
                    Target::Browser,
                ]) {
                    let description = match target {
                        Target::Native(t) => t.triple(),
                        Target::Wasi => "WASI Preview 1 (wasm32-wasip1)",
                        Target::Preview2 => "WASI Preview 2 component",
                        Target::Browser => "standalone (wasm32-unknown-unknown)",
                    };
                    let host = if matches!(target,Target::Native(t) if t.is_host()) {
                        " host"
                    } else {
                        ""
                    };
                    let state = match installed(target) {
                        Ok(Some((_, data))) if validate(target, &data).is_ok() => "installed",
                        Ok(None) => "available",
                        _ => "invalid",
                    };
                    println!("{:<18} {description:<38} {state}{host}", target.name());
                }
                Ok(())
            }
            Self::Add { target, from } => {
                let target = *target;
                let (bytes, kind) = match (target, from) {
                    (Target::Native(_), Some(path)) => (read(path)?, "imported"),
                    (_, Some(_)) => {
                        return Err("--from requires a native velo-rt archive target".into());
                    }
                    (Target::Native(n), None) if n.is_host() && n != Native::LinuxX86_64 => {
                        (read(&velo_codegen::runtime_library()?)?, "host")
                    }
                    (Target::Native(n), None) => {
                        (velo_codegen::compact_runtime_archive(n)?, "compact")
                    }
                    (Target::Browser, None) => (stdlib().to_vec(), "embedded"),
                    _ => (velo_wasm::command_adapter().to_vec(), "wasi"),
                };
                validate(target, &bytes)?;
                let lib = path(target)?;
                publish(&lib, &bytes)?;
                publish(&digest_file(&lib), checksum(&bytes).as_bytes())?;
                if !matches!(target, Target::Native(_)) {
                    publish(&lib.parent().unwrap().join("stdlib/wasm.vl"), stdlib())?;
                }
                println!("Installed {} ({kind})  {}", target.name(), lib.display());
                Ok(())
            }
        }
    }
}
