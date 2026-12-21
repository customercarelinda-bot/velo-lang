use std::path::Path;

use crate::{project, targets};

pub(super) fn emit(
    analysis: &velo_sema::Analysis,
    base: &Path,
    wgsl: bool,
    spirv: bool,
    only_shaders: bool,
    profile: Option<&Path>,
) -> Result<(), String> {
    if analysis.kernels.is_empty() {
        return Err("未找到内核 / Add an @kernel function before requesting shader output".into());
    }
    let mut outputs = Vec::new();
    let profile = profile
        .map(Path::canonicalize)
        .transpose()
        .map_err(|e| e.to_string())?;
    for (id, k) in &analysis.kernels {
        for (enabled, label, ext) in [(wgsl, "WGSL", "wgsl"), (spirv, "SPIR-V", "spv")] {
            if !enabled {
                continue;
            }
            let path = if analysis.kernels.len() == 1 {
                base.with_extension(ext)
            } else {
                // Identifier components only. Keep module qualification to distinguish imports.
                if id.contains(['/', '\\', ':']) {
                    return Err(format!("Invalid kernel identifier {id}"));
                }
                base.with_extension(format!("{id}.{ext}"))
            };
            if (!only_shaders && path == base)
                || profile
                    .as_ref()
                    .is_some_and(|p| path.canonicalize().is_ok_and(|s| &s == p))
            {
                return Err("着色器文件与构建路径冲突 / Choose a different output path for the executable or profile".into());
            }
            outputs.push((label, path, &k.shader));
        }
    }
    for (label, path, shader) in outputs {
        if label == "WGSL" {
            targets::publish(&path, shader.wgsl.as_bytes())?;
        } else {
            let bytes: Vec<_> = shader.spirv.iter().flat_map(|w| w.to_le_bytes()).collect();
            targets::publish(&path, &bytes)?;
        }
        println!("{label} {}", project::label(&path));
    }
    Ok(())
}
