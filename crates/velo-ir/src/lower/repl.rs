//! 只降低本轮输入。历史绑定用于静态检查，执行时直接读取上一轮的值。
use super::*;

pub struct ReplSlot {
    ty: Ty,
    word: i64,
}

impl ReplSlot {
    /// 非空的托管槽持有一份 ARC 引用，由会话在替换或退出时释放。
    pub fn handle(&self) -> Option<*mut u8> {
        (managed(&self.ty) && self.word != 0).then_some(self.word as *mut u8)
    }
}

pub(super) struct Frame<'a> {
    start: usize,
    previous: &'a [ReplSlot],
    next: &'a mut Vec<ReplSlot>,
}

/// main 中 start 之前的语句只提供名称和推导约束。生成的 IR 只供 JIT 单次执行。
/// 运行结束前必须保留 previous 的所有引用，且不得移动或修改 next 的底层缓冲。
pub fn lower_repl(
    a: &Analysis,
    start: usize,
    previous: &[ReplSlot],
    next: &mut Vec<ReplSlot>,
) -> Result<Program> {
    if !next.is_empty() {
        return Err(error(&(0..0), "expected empty REPL output"));
    }
    let p = lower(
        a,
        "main",
        Some(Frame {
            start,
            previous,
            next,
        }),
    )?;
    // main 写入本轮独有的输出地址，禁止通过函数值或递归从其他轮次进入它。
    for op in p
        .functions
        .values()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
    {
        if matches!(&op.op, Op::Call(n, _) | Op::FuncAddr(n) if n == "main") {
            return Err(error(&a.instances["main"].span, "cannot call REPL entry"));
        }
    }
    Ok(p)
}

impl Builder<'_, '_> {
    pub(super) fn interactive(&mut self, frame: Frame<'_>) -> Result<()> {
        let body = &self.inst.body;
        let index = body
            .statements
            .partition_point(|s| s.span.start < frame.start);
        let (history, input) = body.statements.split_at(index);
        let mut previous = frame.previous.iter();
        // 一条解包语句可同时写旧变量和引入新名字。只恢复语义表中按声明
        // 位置记录的槽，旧变量、丢弃项和推导式内部绑定都不占额外槽。
        let mut restore = |name: &Name| -> Result<()> {
            let Some(local) = self.inst.locals.iter().find(|l| l.name.span == name.span) else {
                return Ok(());
            };
            let slot = previous
                .next()
                .ok_or_else(|| error(&name.span, "missing REPL slot"))?;
            let ty = local.ty.clone();
            if ty != slot.ty {
                return Err(error(&name.span, "REPL binding type changed"));
            }
            let value = self.num(slot.word);
            self.retain(value, &ty);
            self.bind(name.span.start, value, ty, local.mutable);
            Ok(())
        };
        for stmt in history {
            match &stmt.kind {
                S::Binding { name, .. }
                | S::Assign {
                    target:
                        Expr {
                            kind: E::Name(name),
                            ..
                        },
                    ..
                } => restore(name)?,
                S::Multi { targets, .. } => {
                    for target in targets {
                        if let E::Name(name) = &target.kind {
                            restore(name)?;
                        }
                    }
                }
                _ => {}
            }
        }
        if previous.next().is_some() {
            return Err(error(&body.span, "missing REPL binding"));
        }
        for stmt in input {
            if let S::Expr(e) = &stmt.kind {
                let (value, ty) = self.display(e)?;
                if let Some(kind) = expr::display_kind(&ty) {
                    let kind = self.num(kind);
                    self.rt("velo_print_word", vec![value, kind], Ret::I32);
                } else if ty != Ty::Unit {
                    let text = format!("<{ty}>\n");
                    let n = self.num(text.len() as i64);
                    let p = self.emit(Op::Data(text.into_bytes()));
                    self.rt("velo_write", vec![p, n], Ret::Void);
                }
                self.clear(0);
            } else {
                self.statements(&Block {
                    statements: vec![stmt.clone()],
                    span: stmt.span.clone(),
                })?;
            }
            if !self.live {
                return Err(error(&stmt.span, "cannot return from REPL"));
            }
        }
        // defer 可能修改绑定。先执行它们，再把所有权转交给新槽。
        while let Some(block) = self.env[0].defers.pop() {
            self.scoped(&block)?;
        }
        let vars = std::mem::take(&mut self.env[0].vars);
        if vars
            .iter()
            .any(|v| stack_value(self.module.analysis, &v.ty))
        {
            return Err(error(
                &body.span,
                "栈值不能跨 REPL 轮次存活，请改用函数局部变量 / Use a function-local stack value",
            ));
        }
        frame.next.extend(vars.iter().map(|var| ReplSlot {
            ty: var.ty.clone(),
            word: 0,
        }));
        for (slot, var) in frame.next.iter_mut().zip(vars) {
            let address = &raw mut slot.word;
            let p = self.num(address as i64);
            self.store(p, 0, var.val);
        }
        Ok(())
    }
}
