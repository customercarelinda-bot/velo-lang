//! Hover 展示与后端一致的布局、逃逸分类和可复现的内联预览。
use super::*;
use std::fmt::Write;
use velo_ast::{Attributes, InlinePolicy};
use velo_ir::{Op, OptLevel};
use velo_opt::Pass;
use velo_sema::Placement;

/// 只比较 Inline 这一步，避免把常量折叠、死代码消除或尾递归改写误认成内联。
/// 直接调用的 SSA id 在本函数内唯一，内联新复制的指令会另取 id。
fn preview(s: &Snapshot) -> Option<BTreeMap<usize, (usize, usize)>> {
    let mut program = velo_ir::lower_program(&s.analysis).ok()?;
    for pass in velo_opt::pipeline(OptLevel::O3, Default::default()) {
        if !matches!(pass, Pass::Inline(_)) {
            pass.run(&mut program).ok()?;
            continue;
        }
        let mut calls = BTreeMap::new();
        let mut counts = BTreeMap::<usize, (usize, usize)>::new();
        for (caller, function) in &program.functions {
            for inst in function.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Call(target, _) = &inst.op {
                    if let Some(callee) = s.analysis.instances.get(target) {
                        let start = s.source_span(&callee.span).start;
                        calls.insert((caller.clone(), inst.id), start);
                        counts.entry(start).or_default().1 += 1;
                    }
                }
            }
        }
        pass.run(&mut program).ok()?;
        for (caller, function) in program.functions {
            for inst in function.blocks.iter().flat_map(|b| &b.insts) {
                if matches!(inst.op, Op::Call(..)) {
                    calls.remove(&(caller.clone(), inst.id));
                }
            }
        }
        for start in calls.values() {
            counts.get_mut(start)?.0 += 1;
        }
        return Some(counts);
    }
    None
}

fn function(s: &Snapshot, name: usize) -> Option<(usize, &Attributes)> {
    for item in items(s, s.at(name)) {
        match &item.kind {
            ItemKind::Function(f) if f.signature.name.span.start == name => {
                return Some((f.signature.span.start, &item.attrs));
            }
            ItemKind::Impl { methods, .. } => {
                if let Some(m) = methods
                    .iter()
                    .find(|m| m.function.signature.name.span.start == name)
                {
                    return Some((m.function.signature.span.start, &m.attrs));
                }
            }
            _ => {}
        }
    }
    None
}

fn layout(s: &Snapshot, ty: &Ty, out: &mut String) -> bool {
    if let Some(info) = velo_ir::record_layout(&s.analysis, ty) {
        let _ = write!(
            out,
            "\n\n`sizeof({ty}) = {}` · `alignof({ty}) = {}` 字节",
            info.size, info.align
        );
    }
    let stack = velo_ir::stack_value(&s.analysis, ty);
    if stack {
        out.push_str("\n\n栈上值类型（Stack ABI）");
    }
    stack
}

pub(super) fn append(q: &Query<'_>, d: &Decl, out: &mut String) {
    let s = q.s;
    if d.selection.is_empty() {
        return;
    }
    let valid = s.analysis.diagnostics.is_empty() && s.syntax.is_empty();
    match d.kind {
        SymbolKind::FUNCTION | SymbolKind::METHOD => {
            let pair = s.links.get(&d.selection.start);
            let name = pair.map_or(d.selection.start, |(_, imp)| imp.start);
            let Some((start, attrs)) = function(s, name) else {
                return;
            };
            // 链接时声明上的策略会传播给实现。优先读取语义分析器合并后的标记。
            let header = pair
                .and_then(|(decl, _)| function(s, decl.start))
                .map(|(_, attrs)| attrs);
            let mut hints = attrs.hints;
            let mut inline = attrs.inline;
            if let Some(inst) = s
                .analysis
                .instances
                .values()
                .find(|i| s.source_span(&i.span).start == start)
            {
                hints = inst.hints;
                inline = inst.inline;
            } else if let Some(header) = header {
                hints.cold |= header.hints.cold;
                hints.noarc |= header.hints.noarc;
                if header.inline {
                    hints.inline = header.hints.inline;
                    inline = true;
                }
            }
            let mut markers = Vec::new();
            if attrs.comptime || header.is_some_and(|a| a.comptime) {
                markers.push("`comptime`");
            }
            match hints.inline {
                InlinePolicy::Always => markers.push("`@inline(always)`"),
                InlinePolicy::Never => markers.push("`@inline(never)`"),
                InlinePolicy::Auto if inline => markers.push("`@inline`"),
                _ => {}
            }
            if hints.cold {
                markers.push("`@cold`");
            }
            if hints.noarc {
                markers.push("`@noarc`");
            }
            if !markers.is_empty() {
                let _ = write!(out, "\n\n声明标记 {}", markers.join(" · "));
            }
            if valid {
                let results = s
                    .inline_preview
                    .get_or_init(|| preview(s).unwrap_or_default());
                if let Some((inlined, total)) = results.get(&start) {
                    let _ = write!(out, "\n\n`-O3` 预览，直接调用已内联 {inlined}/{total} 处");
                }
            }
        }
        SymbolKind::STRUCT | SymbolKind::CLASS if valid => {
            let id = join(&s.at(d.selection.start).name, &d.name);
            // 同一类型可能有多种尺寸。构造表达式优先使用本次调用的具体实例。
            if let Some(inst) = q.scope.instance {
                if let Some((_, ty)) = inst.expressions.iter().find(|&(&key, ty)| {
                    let (lo, hi) = s.source_bounds(key);
                    lo == q.word.start
                        && hi > q.word.end
                        && matches!(ty, Ty::Named(n, _) if *n == id)
                }) {
                    layout(s, ty, out);
                    return;
                }
            }
            let types = s
                .analysis
                .layouts
                .values()
                .filter(|l| matches!(&l.ty, Ty::Named(n, _) if *n == id));
            for record in types.take(6) {
                layout(s, &record.ty, out);
            }
        }
        SymbolKind::VARIABLE if valid => {
            let Some(inst) = q.scope.instance else { return };
            let Some(local) = inst
                .locals
                .iter()
                .find(|l| s.source_span(&l.name.span) == d.selection)
            else {
                return;
            };
            if let Some(mode) = inst.borrows.get(&local.name.span.start) {
                out.push_str(match mode {
                    velo_ast::Borrow::Value => "\n\n区域分配，随所属区域退出回收",
                    velo_ast::Borrow::Ref => "\n\n只读借用",
                    velo_ast::Borrow::RefMut => "\n\n独占可变借用",
                });
                return;
            }
            if !layout(s, &local.ty, out) {
                match local.placement {
                    Placement::Stack => out.push_str("\n\n未逃逸，栈分配候选"),
                    Placement::Escapes => out.push_str("\n\n逃逸分析标记为已逃逸"),
                    Placement::Value => {}
                }
            }
        }
        _ => {}
    }
}
