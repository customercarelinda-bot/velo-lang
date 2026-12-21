//! Stage 0 checks each translation unit before requesting optimized SSA.
use crate::project::{Frontend, Input, read_source};
use std::{fs, path::Path};
use velo_ast::Language;
use velo_db::Checked;
use velo_ir::{OptLevel, Program};

#[path = "probes.rs"]
mod probes;

pub(crate) fn decode_source(
    name: &str,
    bytes: Vec<u8>,
    _: Language,
    _: bool,
) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|err| format!("{name}: {err}"))
}

#[derive(clap::Parser)]
struct Options {
    #[command(flatten)]
    frontend: Frontend,
}

// Standard library names affect intrinsic resolution. Keep offsets relative to
// the file under test by placing it first, then add the transitive std imports.
fn library(input: &Input, path: &Path) -> Result<Checked, String> {
    let source = read_source(path, Language::English, false)?;
    let parsed = input.parse(path, &source, 0);
    if let Some(error) = parsed.diagnostics.first() {
        return Err(error.message.to_string());
    }
    let stem = path
        .file_stem()
        .and_then(|p| p.to_str())
        .ok_or("invalid file name")?;
    let mut modules = vec![(0, format!("std.{stem}"))];
    let mut module = parsed.module;
    module.apply_cfg(&input.cfg);
    let expected = probes::instantiate(&source, &mut module)?;
    let errors = velo_sema::stdlib::extend(&mut module, &mut modules, Default::default());
    if let Some(error) = errors.first() {
        return Err(error.message.to_string());
    }
    let checked = input.db.check_package(path, &module, &modules);
    if let Some(error) = checked.diagnostics.first() {
        return Err(format!("{:?}: {}", error.span, error.message));
    }
    for at in expected {
        if !checked
            .instances
            .values()
            .any(|f| f.span.contains(&at) && !f.args.is_empty())
        {
            return Err(format!("no concrete generic instance at byte {at}"));
        }
    }
    Ok(checked)
}

// Reproduce the documented local-publish prerequisite without modifying the
// checked-in sample, its lock or a registry created by a developer. Both
// compilers must see the same manifest, lock and installed sources.
pub fn with_dependencies<T>(
    path: &Path,
    run: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    if !path.ends_with("stage24/packages/consumer/src/main.vl") {
        return run(path);
    }
    let root = path.ancestors().nth(3).ok_or("missing registry example")?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let scratch = target.join(format!("velo-registry-{}", std::process::id()));
    let fail = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&target).map_err(fail)?;
    fs::create_dir(&scratch).map_err(fail)?;
    let result = (|| {
        let consumer = scratch.join("consumer");
        fs::create_dir_all(consumer.join("src")).map_err(fail)?;
        for file in ["velo.toml", "src/main.vl"] {
            fs::copy(root.join("consumer").join(file), consumer.join(file)).map_err(fail)?;
        }
        let registry = scratch.join("target/registry");
        velo_pkg::publish(
            &root.join("plus-one"),
            registry.to_str().ok_or("invalid registry path")?,
        )?;
        velo_pkg::resolve(&consumer, false, false)?;
        run(&consumer.join("src/main.vl"))
    })();
    fs::remove_dir_all(scratch).map_err(fail)?;
    result
}

pub fn check(path: &Path) -> Result<(Checked, Program), String> {
    use clap::Parser;
    let frontend = Options::try_parse_from(["stage0", "--no-pch"])
        .map_err(|e| e.to_string())?
        .frontend;
    let level = OptLevel::O2;
    let input = Input::open(path, &frontend, level)?;
    let mut checked = if path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|p| p == "stdlib")
    {
        library(&input, path)?
    } else {
        input.analyze(path, Language::English, false)?.1
    };
    // Library units and helpers without a main must participate too. Treat
    // concrete user-defined instances as extra lowering roots only for this run.
    let end = std::fs::metadata(path).map_err(|e| e.to_string())?.len() as usize;
    let exports = checked.exports.clone();
    for (name, function) in &checked.analysis.instances {
        if function.span.start < end
            && function.external.is_none()
            && !function.is_async
            && !function.is_generator
            && name != "main"
        {
            checked
                .analysis
                .exports
                .entry(name.clone())
                .or_insert_with(|| name.clone());
        }
    }
    if checked.exports.is_empty() && !checked.instances.contains_key("main") {
        return Ok((checked, Program::default()));
    }
    let mut program = input
        .db
        .lower_ir(&checked, "main")
        .map_err(|e| format!("{:?}: {}", e.span, e.message))?;
    for name in checked.exports.keys() {
        if let Some(function) = program.functions.get_mut(name) {
            function.hints.exported = true;
        }
    }
    input.db.optimize_ir(
        &checked,
        &mut program,
        level,
        frontend.optimizations(),
        None,
    )?;
    checked.analysis.exports = exports;
    Ok((checked, program))
}
