//! All diagnostics are opt-in. Capture the SSA input before in-place optimization,
//! and obtain the other three views from the exact AOT compilation being linked.
use crate::SourceMap;
use std::fmt::Write;
use velo_ir::{OptLevel, Program};

#[derive(Default)]
pub struct Listings {
    pub(crate) symbols: Vec<(cranelift_module::FuncId, crate::debug::Function)>,
    ir: Option<[String; 2]>,
    pub(crate) clif: Option<String>,
    pub(crate) assembly: Option<String>,
}

impl Listings {
    pub fn new(emit_clif: bool, emit_asm: bool) -> Self {
        Self {
            symbols: Vec::new(),
            ir: None,
            clif: emit_clif.then(String::new),
            assembly: emit_asm.then(String::new),
        }
    }

    /// Record the optimizer input, enabling both .before.ir and .after.ir.
    pub fn capture_ir(&mut self, program: &Program, level: OptLevel, frames: &SourceMap) {
        self.ir = Some([ssa(program, level, frames, "before"), String::new()]);
    }

    pub fn start(&mut self, program: &Program, level: OptLevel, frames: &SourceMap) {
        self.symbols.clear();
        if let Some([_, after]) = &mut self.ir {
            *after = ssa(program, level, frames, "after");
        }
        for s in [&mut self.clif, &mut self.assembly].into_iter().flatten() {
            s.clear();
        }
    }

    /// The same set of names is used for validation, staged publication and CLI output.
    pub fn files(&self) -> impl Iterator<Item = (&'static str, &'static str, &str)> {
        [
            ("SSA before", "before.ir", self.ir.as_ref().map(|s| &s[0])),
            ("SSA after", "after.ir", self.ir.as_ref().map(|s| &s[1])),
            ("CLIF", "clif", self.clif.as_ref()),
            ("Assembly", "s", self.assembly.as_ref()),
        ]
        .into_iter()
        .filter_map(|(label, ext, data)| data.map(|s| (label, ext, s.as_str())))
    }

    pub(crate) fn track_values(&self) -> bool {
        self.clif.is_some() || self.assembly.is_some()
    }

    pub(crate) fn function(&mut self, name: &str, frame: Option<&velo_rt::Frame>) {
        if let Some(clif) = &mut self.clif {
            header(clif, ";", name, frame);
        }
        if let Some(assembly) = &mut self.assembly {
            header(assembly, "#", name, frame);
        }
    }
}

fn header(out: &mut String, prefix: &str, name: &str, frame: Option<&velo_rt::Frame>) {
    writeln!(out, "{prefix} Velo function {name}").unwrap();
    if let Some(src) = frame {
        writeln!(
            out,
            "{prefix} source {}:{}:{}",
            src.file.replace(['\r', '\n'], " "),
            src.line,
            src.column
        )
        .unwrap();
    }
}

fn ssa(program: &Program, level: OptLevel, frames: &SourceMap, stage: &str) -> String {
    let mut out = format!("# Velo SSA {stage} optimization (-{level:?})\n\n");
    for (name, f) in &program.functions {
        header(&mut out, "#", name, frames.get(name));
        let cold = if f.hints.cold { " cold" } else { "" };
        writeln!(out, "fn {name}{cold} {{\n{f}}}\n").unwrap();
    }
    out
}
