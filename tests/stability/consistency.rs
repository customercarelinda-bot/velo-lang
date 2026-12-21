//! Build both stages from this checkout. The self backend emits Windows x64 PE.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::{fs, path::Path, process::Command, time::Duration};
use velo_fuzz::{differential::Suite, programs, run};

#[test]
fn five_executors_match_the_integer_oracle() -> velo_fuzz::Result<()> {
    let cases = programs::generate(43, 160);
    assert_eq!(cases.iter().filter(|case| case.exit == 0).count(), 120);
    let dir = tempfile::tempdir()?;
    let work = dir.path().canonicalize()?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compiler/velo_self");
    fs::copy(source.join("velo.toml"), work.join("velo.toml"))?;
    for subdir in ["src", "src/backend", "include", "include/backend"] {
        let dst = work.join(subdir);
        fs::create_dir(&dst)?;
        for entry in fs::read_dir(source.join(subdir))? {
            let file = entry?;
            if matches!(
                file.path().extension().and_then(|s| s.to_str()),
                Some("vl" | "vlh")
            ) {
                fs::copy(file.path(), dst.join(file.file_name()))?;
            }
        }
    }
    let velo = Path::new(env!("CARGO_BIN_EXE_velo"));
    let first = work.join("stage1.exe");
    let second = work.join("stage2.exe");
    for (compiler, binary) in [(velo, &first), (first.as_path(), &second)] {
        let r = run(
            Command::new(compiler)
                .args(["build", ".", "--no-pch", "-O3", "-o"])
                .arg(binary),
            &work,
            Duration::from_secs(180),
        )?;
        assert_eq!(r.code, Some(0), "bootstrap {compiler:?}: {r:?}");
    }
    let suite = Suite {
        velo,
        bootstrap: &second,
        timeout: Duration::from_secs(60),
        wasm_worker: None,
    };
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    if let Err(e) = suite.compare(&cases, &work.join("results"), jobs) {
        return Err(format!("{e}, artifacts: {}", dir.keep().display()).into());
    }
    Ok(())
}
