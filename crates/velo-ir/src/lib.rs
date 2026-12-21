//! 将单态化函数降级为块参数 SSA。原生编译从 [lower_program] 进入，
//! 生成的 [Program] 交由 `velo-opt` 验证和优化。

mod debug;
mod display;
pub use debug::{DebugField, DebugLocal, DebugPoint, DebugType, SourcePoint};
mod incremental;
mod layout;
mod ssa;
pub use debug::instrument_calls;
pub use incremental::{IrCache, IrStage};
pub use layout::{RecordLayout, record_layout, stack_value};
pub use ssa::*;
mod lower;
mod visit;
pub use lower::repl::{ReplSlot, lower_repl};
pub use lower::{lower_debug, lower_entry, lower_incremental, lower_program};
use velo_sema::Builtin;

/// 供早期运行时 ABI 示例使用的线性输出指令。
#[derive(Debug)]
pub enum Instruction {
    Write(Vec<u8>),
}

pub fn lower(body: Vec<Builtin>) -> impl Iterator<Item = Instruction> {
    body.into_iter().map(|call| match call {
        Builtin::Print(mut text) => {
            text.push('\n');
            Instruction::Write(text.into_bytes())
        }
    })
}
