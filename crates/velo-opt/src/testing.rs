//! 测试中的 64 位返回值不经过操作系统退出码。插桩只发生在克隆后的测试程序中。
use super::*;

pub(crate) fn block(
    params: &[Value],
    ops: impl IntoIterator<Item = (Value, Op)>,
    term: Term,
) -> BasicBlock {
    BasicBlock {
        cold: false,
        params: params.to_vec(),
        insts: ops.into_iter().map(|(id, op)| Inst { id, op }).collect(),
        term,
    }
}

pub(crate) fn function(blocks: Vec<BasicBlock>) -> Function {
    let next_value = blocks
        .iter()
        .flat_map(|b| b.params.iter().copied().chain(b.insts.iter().map(|i| i.id)))
        .max()
        .map_or(0, |v| v + 1);
    Function {
        module: String::new(),
        blocks,
        next_value,
        inline: false,
        hints: Default::default(),
    }
}
pub(crate) fn main(blocks: Vec<BasicBlock>) -> Program {
    Program {
        functions: [("main".to_string(), function(blocks))].into(),
    }
}

/// 逐块比较完整的 SSA 快照，并用同一后端验证变换前后的原生执行结果。
pub(crate) fn check_pass(
    pass: fn(&mut Function),
    before: Vec<BasicBlock>,
    expected: Vec<BasicBlock>,
    result: i64,
) {
    let mut p = main(before);
    assert_eq!(run(&p), result, "before transformation");
    let f = p.functions.get_mut("main").unwrap();
    pass(f);
    assert_eq!(f.blocks, expected, "unexpected SSA snapshot");
    assert_eq!(run(&p), result, "after transformation");
}

pub(crate) fn run(program: &Program) -> i64 {
    verify(program).unwrap();
    let mut result = 0i64;
    let mut p = program.clone();
    let entry = p.functions.get_mut("main").unwrap();
    for b in &mut entry.blocks {
        if let Term::Return(v) = b.term {
            let ptr = entry.next_value;
            entry.next_value += 2;
            b.insts.push(Inst {
                id: ptr,
                op: Op::Const((&raw mut result) as i64),
            });
            b.insts.push(Inst {
                id: ptr + 1,
                op: Op::Store(ptr, 0, v, Width::I64),
            });
        }
    }
    verify(&p).unwrap();
    // SAFETY: 单元测试只传入可信的无参程序，结果槽在同步执行期间存活。
    unsafe { velo_codegen::run_jit(&p) }.unwrap();
    result
}
