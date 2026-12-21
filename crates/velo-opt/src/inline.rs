//! 自底向上内联。调用图后序先消化子调用，再按展开后的真实大小给父调用计费。
use super::*;
use velo_ast::InlinePolicy;

/// 两次迭代 DFS 求强连通分量。排除直接和相互递归，避免深调用链耗尽宿主栈。
fn order(p: &Program) -> (Vec<String>, HashSet<String>) {
    let names: Vec<_> = p.functions.keys().collect();
    let ids: HashMap<_, _> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    let n = names.len();
    let mut edges = vec![vec![]; n];
    let mut incoming = vec![vec![]; n];
    for (i, f) in p.functions.values().enumerate() {
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Op::Call(name, _) = &inst.op {
                let j = ids[name.as_str()];
                edges[i].push(j);
                incoming[j].push(i);
            }
        }
    }
    let mut post = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    for root in 0..n {
        if seen[root] {
            continue;
        }
        let mut stack = vec![(root, false)];
        while let Some((id, done)) = stack.pop() {
            if done {
                post.push(id);
            } else if !std::mem::replace(&mut seen[id], true) {
                stack.push((id, true));
                stack.extend(edges[id].iter().map(|&j| (j, false)));
            }
        }
    }
    let mut recursive = HashSet::new();
    seen.fill(false);
    for &id in post.iter().rev() {
        if seen[id] {
            continue;
        }
        let mut members = vec![];
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            if std::mem::replace(&mut seen[node], true) {
                continue;
            }
            members.push(node);
            stack.extend(&incoming[node]);
        }
        if members.len() > 1 || edges[id].contains(&id) {
            recursive.extend(members.into_iter().map(|i| names[i].clone()));
        }
    }
    (
        post.into_iter().map(|i| names[i].clone()).collect(),
        recursive,
    )
}

#[derive(Clone, Copy)]
struct Cost {
    units: usize,
    stack: u64,
    always: bool,
}

fn cost(name: &str, f: &Function, limit: usize, whole_program: bool) -> Option<Cost> {
    let always = f.hints.inline == InlinePolicy::Always;
    if f.hints.inline == InlinePolicy::Never || f.hints.cold && !always {
        return None;
    }
    let operator = name.contains(".__") && !name.contains(".__drop__");
    let threshold = if always {
        limit * 128
    } else if f.inline {
        limit * 4
    } else if operator {
        limit * 2
    } else {
        limit
    };
    let mut units = 3 * (f.blocks.len() - 1);
    let mut stack = 0u64;
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        units += match &inst.op {
            Op::Runtime(..)
            | Op::Indirect(..)
            | Op::Foreign(..)
            | Op::Release(_)
            | Op::Retain(_)
                if !always && !operator && !whole_program =>
            {
                return None;
            }
            Op::Runtime(..) | Op::Indirect(..) | Op::Call(..) | Op::Foreign(..) => 8,
            Op::Stack { size, align } => {
                stack += u64::from(*size) + u64::from(*align) - 1;
                1 + (*size as usize / 128)
            }
            Op::Data(bytes) => 1 + bytes.len() / 64,
            Op::Store(..) => 2,
            _ => 1,
        };
        if units > threshold {
            return None;
        }
    }
    if units > threshold || !f.blocks.iter().any(|b| matches!(b.term, Term::Return(_))) {
        return None;
    }
    Some(Cost {
        units: units.max(1),
        stack,
        always,
    })
}

/// 直线内联无需拆分块。原调用的返回值可以绑定到实参或克隆出的局部值。
fn straight(
    f: &mut Function,
    index: usize,
    pos: usize,
    body: &BasicBlock,
    aliases: &mut HashMap<Value, Value>,
) {
    let call = &f.blocks[index].insts[pos];
    let Op::Call(_, args) = &call.op else {
        unreachable!()
    };
    let mut map: HashMap<_, _> = body
        .params
        .iter()
        .copied()
        .zip(args.iter().copied())
        .collect();
    let mut cloned = body.insts.clone();
    for inst in &mut cloned {
        inst.op.rename(&map);
        map.insert(inst.id, f.next_value);
        inst.id = f.next_value;
        f.next_value += 1;
    }
    let Term::Return(v) = body.term else {
        unreachable!()
    };
    aliases.insert(call.id, map[&v]);
    f.blocks[index].insts.splice(pos..=pos, cloned);
}

/// 每个调用点拥有一组新值和新块。所有返回边将结果送到继续块的同一个参数。
fn expand(f: &mut Function, index: usize, pos: usize, callee: &Function, next: Value) {
    let base = f.blocks.len();
    let cont = base + callee.blocks.len();
    let caller = &mut f.blocks[index];
    let tail = caller.insts.split_off(pos + 1);
    let call = caller.insts.pop().unwrap();
    let Op::Call(_, args) = call.op else {
        unreachable!()
    };
    let term = std::mem::replace(&mut caller.term, Term::Jump(base, args));
    let resume = BasicBlock {
        cold: caller.cold,
        params: vec![call.id],
        insts: tail,
        term,
    };
    let mut map = HashMap::new();
    for block in &callee.blocks {
        for value in block
            .params
            .iter()
            .copied()
            .chain(block.insts.iter().map(|i| i.id))
        {
            map.insert(value, f.next_value + value);
        }
    }
    for mut block in callee.blocks.iter().cloned() {
        block.cold |= resume.cold;
        for v in &mut block.params {
            *v = map[v];
        }
        for inst in &mut block.insts {
            inst.id = map[&inst.id];
            inst.op.rename(&map);
        }
        block.term.rename(&map);
        match &mut block.term {
            Term::Return(v) => block.term = Term::Jump(cont, vec![*v]),
            Term::Jump(t, _) => *t += base,
            Term::Branch(_, a, _, b, _) => {
                *a += base;
                *b += base;
            }
            Term::Switch {
                targets, default, ..
            } => {
                for t in targets {
                    *t += base
                }
                *default += base;
            }
            Term::Unreachable => {}
        }
        f.blocks.push(block);
    }
    f.blocks.push(resume);
    f.next_value = next;
}

pub(super) fn run(
    p: &mut Program,
    level: OptLevel,
    whole_program: bool,
    feedback: Option<&pgo::Feedback>,
    mut cache: Option<&mut dyn IrCache>,
) -> Result<(), String> {
    let limit = match level {
        OptLevel::O0 | OptLevel::O1 => return Ok(()),
        OptLevel::O2 => 12,
        OptLevel::O3 => 32,
    };
    let limit = if whole_program { limit * 2 } else { limit };
    let (postorder, recursive) = order(p);
    let mut costs = HashMap::<String, Cost>::new();
    // 全程序与单个调用者都有预算。空函数也消耗一个单位，限制大规模重复展开。
    let mut remaining = limit * 2048;
    for name in postorder {
        if remaining == 0 {
            break;
        }
        let mut f = p.functions.remove(&name).unwrap();
        let units: usize = f.blocks.iter().map(|b| b.insts.len() + 1).sum();
        let mut budget = (units * 2 + limit * 4).min(limit * 64);
        let mut forced = limit * 128;
        let mut stack_budget = 64 * 1024u64;
        let mut planned = Vec::new();
        let mut next_value = f.next_value;
        for index in 0..f.blocks.len() {
            // 反向处理原调用点，拆块后前缀的位置仍然有效。
            for pos in (0..f.blocks[index].insts.len()).rev() {
                let Op::Call(target, _) = &f.blocks[index].insts[pos].op else {
                    continue;
                };
                let Some(cost) = costs.get(target) else {
                    continue;
                };
                if f.blocks[index].cold && !cost.always {
                    continue;
                }
                let allowance = if cost.always {
                    &mut forced
                } else {
                    &mut budget
                };
                if cost.units > *allowance || cost.units > remaining || cost.stack > stack_budget {
                    continue;
                }
                let callee = &p.functions[target];
                // An explicit ownership boundary also applies to forced and LTO inlining.
                if f.hints.noarc != callee.hints.noarc {
                    continue;
                }
                // Keep ordinary user-module calls separate so a body-only edit
                // cannot invalidate caller objects. The bundled standard library
                // is versioned with the compiler and has no independent edits.
                if !whole_program
                    && !cost.always
                    && !callee.inline
                    && callee.module != f.module
                    && !callee.module.starts_with("std.")
                {
                    continue;
                }
                let Some(next) = next_value.checked_add(callee.next_value) else {
                    continue;
                };
                planned.push((index, pos, callee, next));
                next_value = if let [block] = callee.blocks.as_slice() {
                    next_value + block.insts.len() as Value
                } else {
                    next
                };
                *allowance -= cost.units;
                remaining -= cost.units;
                stack_budget -= cost.stack;
            }
        }
        if !planned.is_empty() {
            if let Some(cache) = cache.as_deref_mut() {
                // 仅记录实际展开的实现。计划中包含已递归内联的被调函数，
                // 预算与 PGO 即使改变，若选择完全相同，复用仍然安全。
                let key = incremental::fingerprint(&(&name, &f, &planned));
                if let Some(hit) = incremental::load(cache, IrStage::Inline, &name, key) {
                    // A cached callee is costed and may be expanded into its callers
                    // before the end-of-pass verifier runs. Validate it now, against
                    // the original signature (including calls back to itself).
                    let params = f.blocks[0].params.len();
                    p.functions.insert(name.clone(), f);
                    verify::check_function(p, &hit, &mut HashMap::new())
                        .map_err(|e| format!("invalid Inline cache for {name}: {e}"))?;
                    if hit.blocks[0].params.len() != params {
                        return Err(format!(
                            "invalid Inline cache for {name}: changed entry arity"
                        ));
                    }
                    f = hit;
                } else {
                    apply_plan(&mut f, planned);
                    incremental::store(cache, IrStage::Inline, &name, key, &mut f);
                }
            } else {
                apply_plan(&mut f, planned);
            }
        }
        if !recursive.contains(&name) {
            // 画像只放宽热点候选的加权成本。每个调用方及全程序的预算仍有效。
            let hot = feedback.is_some_and(|profile| profile.hot.contains(&name));
            let threshold = if hot { limit * 4 } else { limit };
            if let Some(c) = cost(&name, &f, threshold, whole_program) {
                costs.insert(name.clone(), c);
            }
        }
        p.functions.insert(name, f);
    }
    Ok(())
}

fn apply_plan(f: &mut Function, planned: Vec<(usize, usize, &Function, Value)>) {
    let mut aliases = HashMap::new();
    for (index, pos, callee, next) in planned {
        if let [block] = callee.blocks.as_slice() {
            straight(f, index, pos, block, &mut aliases);
        } else {
            expand(f, index, pos, callee, next);
        }
    }
    if !aliases.is_empty() {
        // 调用点按逆序展开，同一个值可能经过多层 identity。压缩链后统一改写。
        let keys = aliases.keys().copied().collect::<Vec<_>>();
        for key in keys {
            let mut id = aliases[&key];
            while let Some(&next) = aliases.get(&id) {
                id = next;
            }
            aliases.insert(key, id);
        }
        for b in &mut f.blocks {
            for i in &mut b.insts {
                i.op.rename(&aliases);
            }
            b.term.rename(&aliases);
        }
    }
}
