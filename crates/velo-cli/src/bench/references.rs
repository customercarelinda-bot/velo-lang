//! The sole optional external tools are used for independent suite programs.
use super::{Case, Variant, compiled};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const CPP: &str = "g++";
const INTERPRETED: &str = "CPython";
const PY: &str = if cfg!(windows) { "python" } else { "python3" };
pub const FLAGS: [&str; 5] = [
    "-O3",
    "-march=native",
    "-ffp-contract=off",
    "-std=c++17",
    "-pthread",
];

pub struct Tools {
    cpp_compiler: PathBuf,
    interpreter: PathBuf,
    pub versions: [String; 2],
}

fn version(tool: &Path, setting: &str) -> Result<String, String> {
    let out = Command::new(tool).arg("--version").output().map_err(|e| {
        format!(
            "无法运行 {} ({e})。请设置 {setting} 指向可执行文件，或省略 --compare-cpp。",
            tool.display()
        )
    })?;
    if !out.status.success() {
        return Err(format!("{} --version: {}", tool.display(), out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned())
}

fn compiler() -> PathBuf {
    if let Some(path) = env::var_os("VELO_BENCH_CXX") {
        return path.into();
    }
    if cfg!(windows)
        && !env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.join(format!("{CPP}.exe")).is_file())
    {
        for key in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(prefix) = env::var_os(key) {
                let path = PathBuf::from(prefix)
                    .join("Dev-Cpp/MinGW64/bin")
                    .join(format!("{CPP}.exe"));
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    CPP.into()
}

impl Tools {
    pub fn detect() -> Result<Self, String> {
        let cpp_compiler = compiler();
        let interpreter = env::var_os("VELO_BENCH_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| PY.into());
        let versions = [
            version(&cpp_compiler, "VELO_BENCH_CXX")?,
            version(&interpreter, "VELO_BENCH_PYTHON")?,
        ];
        Ok(Self {
            cpp_compiler,
            interpreter,
            versions,
        })
    }

    fn with_runtime(&self, command: &mut Command) -> Result<(), String> {
        if cfg!(windows) && self.cpp_compiler.is_absolute() {
            let paths = env::var_os("PATH").unwrap_or_default();
            let joined = env::join_paths(
                self.cpp_compiler
                    .parent()
                    .into_iter()
                    .map(Path::to_owned)
                    .chain(env::split_paths(&paths)),
            )
            .map_err(|e| e.to_string())?;
            command.env("PATH", joined);
        }
        Ok(())
    }

    pub fn prepare(&self, suite: &Path, dir: &Path, case: Case) -> Result<[Variant; 2], String> {
        let stem = suite.join(case.name());
        let cpp = dir.join(format!("reference{}", env::consts::EXE_SUFFIX));
        let mut cmd = Command::new(&self.cpp_compiler);
        self.with_runtime(&mut cmd)?;
        compiled(
            cmd.args(FLAGS)
                .arg(stem.with_extension("cpp"))
                .arg("-o")
                .arg(&cpp),
        )?;
        let mut native = Command::new(cpp);
        self.with_runtime(&mut native)?;

        // Compile in the scratch tree. Never write bytecode into the source directory.
        let source = dir.join("reference.py");
        fs::copy(stem.with_extension("py"), &source)
            .map_err(|e| format!("{}: {e}", stem.display()))?;
        compiled(
            Command::new(&self.interpreter)
                .args(["-I", "-m", "py_compile"])
                .arg(&source),
        )?;
        let cache = dir.join("__pycache__");
        let files = fs::read_dir(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
        let bytecode = files
            .flatten()
            .map(|item| item.path())
            .filter(|p| {
                p.extension().is_some_and(|e| e == "pyc")
                    && p.file_stem()
                        .is_some_and(|s| s.to_string_lossy().starts_with("reference."))
            })
            .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
            .ok_or("缺少对照字节码")?;
        let mut interpreted = Command::new(&self.interpreter);
        interpreted.args(["-I", "-B"]).arg(bytecode);
        Ok([
            Variant::new(CPP, native),
            Variant::new(INTERPRETED, interpreted),
        ])
    }
}
