//! Velo SSA 中端。输入是已经单态化的完整程序，输出仍是同一套块参数 SSA。
mod advanced;
pub mod analysis;
mod cfg;
mod fold;
pub mod gvn;
mod incremental;
pub use incremental::optimize_incremental;
mod inline;
pub mod loops;
mod lto;
pub mod memory;
pub mod pgo;
pub mod sccp;
mod vector;
mod verify;
use std::collections::{HashMap, HashSet};
pub use velo_ir::OptLevel;
use velo_ir::*;
pub use verify::{verify, verify_library};

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

/// 默认保留安全检查。Debug 构建和本 crate 的单元测试始终逐 Pass 验证。
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Options {
    /// The target supplies the native thread-local region ABI.
    pub native_regions: bool,
    pub unchecked_bounds: bool,
    pub verify_each: bool,
    /// 仅关闭自动向量化，便于与同等级、同 ISA 的标量内核作对照。
    pub no_vectorize: bool,
    /// 整个包（包括头文件实例和标准库）作为一个闭合链接单元。
    pub lto: bool,
}

/// 命名的 Pass 也是独立测试和按需运行单项转换的入口。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Pass {
    Prune,
    GlobalConstants,
    GlobalDce,
    Tco,
    Vectorize,
    Slp,
    SimdLicm,
    Unroll(OptLevel),
    Escape,
    LocalBuffers,
    Sroa,
    Arc,
    Inline(OptLevel),
    Bounds { unchecked: bool },
    Licm,
    StrengthReduce,
    Sccp,
    Simplify,
    Gvn,
    Dce,
}

impl Pass {
    fn transform(
        self,
        program: &mut Program,
        lto: bool,
        feedback: Option<&pgo::Feedback>,
    ) -> Result<(), String> {
        match self {
            Self::Inline(level) => inline::run(program, level, lto, feedback, None)?,
            Self::GlobalConstants => lto::propagate(program),
            Self::GlobalDce => lto::eliminate(program),
            _ => {
                for (name, f) in &mut program.functions {
                    self.local(name, f);
                }
            }
        }
        Ok(())
    }
    fn local(self, name: &str, f: &mut Function) {
        match self {
            Self::Prune => cfg::prune(f),
            Self::Tco => advanced::tco(name, f),
            Self::Vectorize => vector::vectorize(f),
            Self::Slp => vector::slp(f),
            Self::SimdLicm => advanced::simd_licm(f),
            Self::Unroll(level) => advanced::unroll(f, level),
            Self::Escape => memory::escape(f),
            Self::LocalBuffers => {
                memory::scalar_parse(f);
                memory::short_keys(f);
                memory::token_slots(f);
                memory::aggregate(f);
                memory::local_buffers(f);
            }
            Self::Sroa => memory::sroa(f),
            Self::Arc => memory::arc(f),
            Self::Inline(_) | Self::GlobalConstants | Self::GlobalDce => unreachable!(),
            Self::Bounds { unchecked } => loops::bounds(f, unchecked),
            Self::Licm => loops::licm(f),
            Self::StrengthReduce => loops::strength_reduce(f),
            Self::Sccp => sccp::run(f),
            Self::Simplify => {
                if fold::simplify(f) {
                    cfg::prune(f);
                }
            }
            Self::Gvn => gvn::run(f),
            Self::Dce => cfg::dce(f),
        }
    }
    pub fn run(self, program: &mut Program) -> Result<(), String> {
        verify(program)?;
        // Match the pipeline's precondition when called in isolation. Unreachable
        // users can retain eliminated definitions or form cyclic alias chains.
        if matches!(self, Self::Inline(_) | Self::Simplify) {
            for f in program.functions.values_mut() {
                cfg::prune(f);
            }
        }
        self.transform(program, false, None)?;
        self.check(program)
    }
    fn check(self, p: &Program) -> Result<(), String> {
        verify(p).map_err(|e| format!("SSA 验证失败 / invalid SSA after {self:?}: {e}"))
    }
}

pub fn pipeline(level: OptLevel, options: Options) -> Vec<Pass> {
    use Pass::*;
    let mut passes = Vec::new();
    let optimize_loops = matches!(level, OptLevel::O2 | OptLevel::O3);
    if level != OptLevel::O0 || options.lto {
        passes.push(Prune);
    }
    if options.lto {
        // GlobalConstants 已运行局部 SCCP，GlobalDce 在字段压缩前清理死指令。
        passes.extend([GlobalConstants, Simplify, GlobalDce]);
    }
    if optimize_loops {
        // 栈提升需要原始的动态下标守卫来证明裸加载合法。先消费证明，
        // 再按显式选项去除守卫，避免压测模式反而将小向量留在堆上。
        passes.push(Escape);
    }
    if options.unchecked_bounds {
        passes.push(Bounds { unchecked: true });
    }
    if options.lto && !optimize_loops {
        passes.extend([Inline(OptLevel::O2), GlobalConstants, Simplify, GlobalDce]);
    }
    if level == OptLevel::O0 {
        return passes;
    }
    if optimize_loops {
        passes.push(Sroa);
    }
    passes.extend([Sccp, Simplify, Arc, Dce]);
    if optimize_loops {
        // 先识别原始分配，再内联以暴露跨调用的标量替换机会。
        passes.extend([Gvn, Simplify, Dce, Tco, Inline(level)]);
        if options.lto {
            passes.extend([GlobalConstants, Simplify, GlobalDce]);
        }
        passes.extend([Escape, Sroa, Sccp, Simplify, Gvn, Arc, Dce]);
        if !options.unchecked_bounds {
            passes.push(Bounds { unchecked: false });
        }
        // Prove non-escape on typed handles before SIMD introduces raw
        // data views. After that point an arbitrary pointer might escape.
        if level == OptLevel::O3 && options.native_regions {
            passes.extend([LocalBuffers, Dce]);
        }
        if level == OptLevel::O3 && !options.no_vectorize {
            passes.push(Vectorize);
        }
        passes.extend([
            Licm,
            StrengthReduce,
            Simplify,
            Gvn,
            Dce,
            SimdLicm,
            Unroll(level),
            Sccp,
            Simplify,
            Gvn,
            Dce,
        ]);
        if level == OptLevel::O3 && !options.no_vectorize {
            passes.push(Slp);
        }
    }
    if level == OptLevel::O3 {
        // 新出现的常量边可能消去外层循环或暴露新的局部对象。
        passes.extend([Sccp, Escape, Sroa, Arc, Gvn, Licm, Simplify, Dce]);
    }
    if options.lto {
        // 内联、静态分派和分支折叠会暴露新的常量、无用函数及未读字段。
        passes.extend([GlobalConstants, Simplify, GlobalDce, Sroa, GlobalDce]);
    }
    passes
}

/// 非法的输入在任何变换前拒绝。发布模式下也验证最终结果。
pub fn optimize_with_options(
    p: &mut Program,
    level: OptLevel,
    options: Options,
) -> Result<(), String> {
    optimize_with_feedback(p, level, options, None)
}

pub fn optimize_with_feedback(
    p: &mut Program,
    level: OptLevel,
    options: Options,
    feedback: Option<&pgo::Feedback>,
) -> Result<(), String> {
    verify(p)?;
    for pass in pipeline(level, options) {
        pass.transform(p, options.lto, feedback)?;
        if cfg!(any(test, debug_assertions)) || options.verify_each {
            pass.check(p)?;
        }
    }
    verify(p)
}

/// 使用给定优化等级的默认安全策略。
pub fn optimize(p: &mut Program, level: OptLevel) -> Result<(), String> {
    optimize_with_options(p, level, Options::default())
}

#[cfg(test)]
mod pipeline_tests;
