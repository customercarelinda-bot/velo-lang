//! Cache keys must change even for local compiler builds that share a release version.
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path};

fn include(path: &Path, digest: &mut Sha256) {
    println!("cargo:rerun-if-changed={}", path.display());
    if path.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for file in entries {
            // Inputs are src/ and stdlib/. In particular, codegen/src/target
            // contains the cross-linker and is part of the compiler schema.
            if file.is_symlink() {
                continue;
            }
            if file.is_dir()
                || file
                    .extension()
                    .is_some_and(|ext| ext == "rs" || ext == "vl")
            {
                include(&file, digest);
            }
        }
    } else {
        digest.update(path.to_string_lossy().as_bytes());
        digest.update([0]);
        digest.update(Sha256::digest(fs::read(path).unwrap()));
    }
}

fn main() {
    let mut hash = Sha256::new();
    hash.update(env::var("TARGET").unwrap());
    for package in [
        "db", "lexer", "ast", "parser", "sema", "ir", "opt", "codegen", "rt", "cli", "wasm", "gpu",
        "pkg", "game", "ext",
    ] {
        let dir = Path::new("..").join(format!("velo-{package}"));
        include(&dir.join("src"), &mut hash);
        include(&dir.join("Cargo.toml"), &mut hash);
    }
    for file in [
        "build.rs",
        "../../Cargo.toml",
        "../../Cargo.lock",
        "../../stdlib",
    ] {
        include(Path::new(file), &mut hash);
    }
    println!("cargo:rustc-env=VELO_DB_SCHEMA={:x}", hash.finalize());
}
