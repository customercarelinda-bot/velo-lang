use super::*;

/// 只识别 lower::check_index 发出的下标失败路径，避免误删分配、UTF-8、
/// 算术错误以及用户主动调用的 panic。位置不依赖块编号或比较指令的相邻性。
fn index_failure(block: &BasicBlock, v: &Values<'_>) -> bool {
    let Some((last, prefix)) = block.insts.split_last() else {
        return false;
    };
    let Op::Runtime(name, args, Ret::Void) = &last.op else {
        return false;
    };
    let [msg, n] = args.as_slice() else {
        return false;
    };
    name == "velo_panic"
        && matches!(block.term, Term::Unreachable)
        && prefix
            .iter()
            .all(|i| matches!(i.op, Op::Data(_) | Op::Const(_)))
        && matches!(v.op(*msg),Some(Op::Data(d)) if d==INDEX_BOUNDS_MESSAGE.as_bytes())
        && v.constant(*n) == Some(INDEX_BOUNDS_MESSAGE.len() as i64)
}

struct Proof<'a> {
    f: &'a Function,
    cfg: &'a Cfg,
    dom: &'a Dominators,
    values: Values<'a>,
}
impl Proof<'_> {
    fn scalar(&self, object: Value) -> bool {
        matches!(self.values.op(object), Some(Op::Runtime(name, args, Ret::I64))
            if matches!(name.as_str(),"velo_words_filled"|"velo_region_words_filled") || (matches!(name.as_str(), "velo_words_new" | "velo_words_with_capacity" | "velo_region_words_new" | "velo_region_words_with_capacity")
                && args.first().and_then(|&v| self.values.constant(v)) == Some(0)))
    }
    /// 两个独立的 len 读取不能只按接收者合并。沿所有前驱回溯到第一次读取，
    /// 包括经过下标的回边。未知调用、写入和可能执行用户析构的释放均是屏障。
    fn stable(&self, source: Value, read: Value, object: Value) -> bool {
        let v = &self.values;
        let (from, to) = (v.defs[&source], v.defs[&read]);
        if !self.dom.dominates(from, to) {
            return false;
        }
        if from == to {
            // 若两个读取都已被其它 Pass 外提，块内先后顺序同样要满足支配关系。
            let first = self.f.blocks[from]
                .insts
                .iter()
                .find(|i| i.id == source || i.id == read);
            if !first.is_some_and(|i| i.id == source) {
                return false;
            }
        }
        let mut seen = HashSet::new();
        let mut work = vec![to];
        while let Some(b) = work.pop() {
            if !seen.insert(b) {
                continue;
            }
            let mut found = false;
            for i in self.f.blocks[b].insts.iter().rev() {
                if i.id == source {
                    found = true;
                    break;
                }
                match &i.op {
                    Op::Const(_)
                    | Op::Data(_)
                    | Op::Binary(..)
                    | Op::Stack { .. }
                    | Op::Load(..)
                    | Op::FuncAddr(_)
                    | Op::Retain(_) => {}
                    // 下次仍须能读同一向量，清理它的临时借用不会成为最后一次释放。
                    Op::Release(p) if v.root(*p) == object => {}
                    Op::Runtime(name, ..)
                        if matches!(
                            name.as_str(),
                            "velo_words_len"
                                | "velo_words_get"
                                | "velo_words_data"
                                | "velo_words_filled"
                                | "velo_words_with_capacity"
                                | "velo_words_new"
                        ) => {}
                    // A scalar store cannot resize its vector. A store of
                    // a reference may run an arbitrary user destructor.
                    Op::Runtime(name, args, _)
                        if name == "velo_words_set"
                            && args.first().is_some_and(|&x| self.scalar(x)) => {}
                    _ => return false,
                }
            }
            if !found {
                work.extend(self.cfg.preds[b].iter().filter(|&&p| self.dom.reachable(p)));
            }
        }
        true
    }

    fn same_length(&self, upper: Value, len: Value) -> bool {
        let v = &self.values;
        let (upper, len) = (v.root(upper), v.root(len));
        if upper == len {
            return true;
        }
        // [value] * n has length max(0, n). For signed i < n with a
        // nonnegative induction variable, a negative n never enters.
        if let Some(Op::Runtime(n, a, _)) = v.op(len) {
            if n == "velo_words_len" && a.len() == 1 {
                let owner = v.root(a[0]);
                if matches!(v.op(owner), Some(Op::Runtime(name, xs, _))
                    if name == "velo_words_filled" && xs.len() == 2 && v.root(xs[1]) == upper)
                {
                    return self.stable(owner, len, owner);
                }
            }
        }
        match (v.op(upper), v.op(len)) {
            (Some(Op::Runtime(n, a, Ret::I64)), Some(Op::Runtime(m, b, Ret::I64)))
                if n == "velo_words_len"
                    && n == m
                    && a.len() == 1
                    && b.len() == 1
                    && v.root(a[0]) == v.root(b[0]) =>
            {
                self.stable(upper, len, v.root(a[0]))
            }
            (Some(Op::Load(a, 32, Width::I64)), Some(Op::Load(b, 32, Width::I64)))
                if v.root(*a) == v.root(*b) =>
            {
                self.stable(upper, len, v.root(*a))
            }
            _ => false,
        }
    }

    // Split only checked additions/subtractions. The arithmetic itself
    // stays in SSA so this proof never suppresses an overflow trap.
    fn shifted(&self, mut x: Value) -> (Value, i128) {
        let v = &self.values;
        let mut offset = 0;
        // Unrolled bodies often contain several successive i + 1.
        for _ in 0..16 {
            match v.op(x) {
                Some(&Op::Binary(Bin::Add, a, b)) if v.constant(b).is_some() => {
                    x = a;
                    offset += i128::from(v.constant(b).unwrap());
                }
                Some(&Op::Binary(Bin::Add, a, b)) if v.constant(a).is_some() => {
                    x = b;
                    offset += i128::from(v.constant(a).unwrap());
                }
                Some(&Op::Binary(Bin::Sub, a, b)) if v.constant(b).is_some() => {
                    x = a;
                    offset -= i128::from(v.constant(b).unwrap());
                }
                _ => break,
            }
        }
        (v.root(x), offset)
    }

    fn proves(&self, lp: &NaturalLoop, site: BlockId, index: Value, len: Value) -> bool {
        let v = &self.values;
        let Term::Branch(test, yes, _, no, _) = self.f.blocks[lp.header].term else {
            return false;
        };
        if yes == no || self.cfg.preds[yes] != [lp.header] || !self.dom.dominates(yes, site) {
            return false;
        }
        let Some(&Op::Binary(op, i, upper)) = v.op(test) else {
            return false;
        };
        if op == Bin::Ult {
            // n in a repeated initializer may be negative. Never use the
            // signed empty-loop argument for an unsigned comparison.
            return v.root(i) == v.root(index)
                && (v.root(upper) == v.root(len)
                    || (matches!(v.op(upper), Some(Op::Runtime(name,..)) if name == "velo_words_len")
                        && self.same_length(upper, len)));
        }
        if !matches!(op, Bin::Lt | Bin::Le) {
            return false;
        }
        let (base, shift) = self.shifted(index);
        let (control, bias) = self.shifted(i);
        if base != control {
            return false;
        }
        let Some(pos) = self.f.blocks[lp.header]
            .params
            .iter()
            .position(|&p| p == control)
        else {
            return false;
        };
        let Some(iv) = induction(self.f, self.cfg, v, lp, pos) else {
            return false;
        };
        if iv.first < 0 || iv.step < 0 || i128::from(iv.first) + shift < 0 {
            return false;
        }
        let extra = shift - bias + i128::from(op == Bin::Le);
        if let (Some(limit), Some(size)) = (v.constant(upper), v.constant(len)) {
            return size >= 0 && i128::from(limit) + extra <= i128::from(size);
        }
        if extra <= 0 && self.same_length(upper, len) {
            return true;
        }
        let (bound, delta) = self.shifted(upper);
        delta + extra <= 0 && self.same_length(bound, len)
    }
}

/// For numeric repeated initializers that cannot resize or escape, the
/// allocation-success block can borrow the data and length for all uses.
/// This proves header stability, not index safety. A dynamic index still
/// needs a check or a separate range proof.
pub fn fixed_word_buffers(
    f: &Function,
    cfg: &Cfg,
    dom: &Dominators,
) -> std::collections::BTreeMap<BlockId, Value> {
    let mut owners = HashMap::new();
    for &b in &cfg.rpo {
        let block = &f.blocks[b];
        let Term::Branch(owner, yes, _, no, _) = block.term else {
            continue;
        };
        if yes != no
            && cfg.preds[yes] == [b]
            && matches!(f.blocks[no].term, Term::Unreachable)
            && block.insts.iter().any(|i| {
                i.id == owner
                    && matches!(&i.op,
                Op::Runtime(n,args,Ret::I64) if args.len()==2 &&
                matches!(n.as_str(),"velo_words_filled"|"velo_region_words_filled"))
            })
        {
            owners.insert(owner, yes);
        }
    }
    if owners.is_empty() {
        return Default::default();
    }
    for (b, block) in f.blocks.iter().enumerate() {
        block.term.edges(|_, args| {
            for arg in args {
                owners.remove(arg);
            }
        });
        if let Some(v) = block.term.selector() {
            if !matches!(block.term,Term::Branch(_,yes,..) if owners.get(&v)==Some(&yes)) {
                owners.remove(&v);
            }
        }
        for i in &block.insts {
            for (pos, v) in i.op.operands().enumerate() {
                let Some(&begin) = owners.get(&v) else {
                    continue;
                };
                if pos != 0
                    || !dom.dominates(begin, b)
                    || !match &i.op {
                        Op::Release(_) | Op::Retain(_) => true,
                        Op::Runtime(n, ..) => matches!(
                            n.as_str(),
                            "velo_words_get"
                                | "velo_words_set"
                                | "velo_unique_words_set"
                                | "velo_words_len"
                                | "velo_words_data"
                        ),
                        _ => false,
                    }
                {
                    owners.remove(&v);
                }
            }
        }
    }
    owners.into_iter().map(|(owner, b)| (b, owner)).collect()
}

/// Reprove accesses on the final SSA graph, including cloned unroll lanes.
/// Only these sites may bypass the runtime's independent range check. A
/// successful slice check says nothing about a resized backing vector.
pub fn proven_word_accesses(f: &Function) -> HashSet<Value> {
    let mut result = HashSet::new();
    if !f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Op::Runtime(n,..) if n=="velo_words_get" || n=="velo_words_set"))
    {
        return result;
    }
    let (cfg, dom, loops) = analyze(f);
    let proof = Proof {
        f,
        cfg: &cfg,
        dom: &dom,
        values: Values::new(f),
    };
    let v = &proof.values;
    let mut sources = HashMap::<Value, Vec<(Value, Value)>>::new();
    for block in &f.blocks {
        for i in &block.insts {
            if let Op::Runtime(name, args, Ret::I64) = &i.op {
                match (name.as_str(), args.as_slice()) {
                    ("velo_words_len", [base]) => {
                        sources.entry(v.root(*base)).or_default().push((i.id, i.id))
                    }
                    ("velo_words_filled" | "velo_region_words_filled", [_, n]) => {
                        sources.entry(i.id).or_default().push((i.id, *n))
                    }
                    _ => {}
                }
            }
        }
    }
    for &site in &cfg.rpo {
        for inst in &f.blocks[site].insts {
            let Op::Runtime(name, args, ret) = &inst.op else {
                continue;
            };
            let [base, index, ..] = args.as_slice() else {
                continue;
            };
            let owner = v.root(*base);
            match (name.as_str(), args.len(), ret) {
                ("velo_words_get", 2, Ret::I64) => {}
                ("velo_words_set", 3, Ret::I32) if proof.scalar(owner) => {}
                _ => continue,
            }
            let Some(lengths) = sources.get(&owner) else {
                continue;
            };
            let safe = lengths.iter().any(|&(source, len)| {
                let loop_bound = loops.loops.iter().any(|lp| {
                    if !lp.blocks.contains(&site) {
                        return false;
                    }
                    if source != len
                        && matches!(f.blocks[lp.header].term,Term::Branch(t,..)
                        if matches!(v.op(t),Some(Op::Binary(Bin::Ult,..))))
                    {
                        return false;
                    }
                    proof.proves(lp, site, *index, len)
                });
                // Also accept an explicit dominating, unsigned index guard.
                let guard = source == len
                    && f.blocks.iter().enumerate().any(|(b, bb)| {
                        matches!(bb.term, Term::Branch(t,yes,_,no,_) if yes != no &&
                        cfg.preds[yes]==[b] && dom.dominates(yes,site) &&
                        matches!(v.op(t),Some(Op::Binary(Bin::Ult,ix,n))
                            if v.root(*ix)==v.root(*index) && v.root(*n)==len))
                    });
                (loop_bound || guard) && proof.stable(source, inst.id, owner)
            });
            if safe {
                result.insert(inst.id);
            }
        }
    }
    result
}

pub fn bounds(f: &mut Function, unchecked: bool) {
    let (graph, dom, info) = analyze(f);
    if !unchecked && info.loops.is_empty() {
        return;
    }
    let proof = Proof {
        f,
        cfg: &graph,
        dom: &dom,
        values: Values::new(f),
    };
    let mut guards = Vec::new();
    let mut lengths = HashSet::new();
    for &b in &graph.rpo {
        let Term::Branch(test, yes, _, no, _) = f.blocks[b].term else {
            continue;
        };
        if yes == no || !index_failure(&f.blocks[no], &proof.values) {
            continue;
        }
        let Some(&Op::Binary(Bin::Ult, index, len)) = proof.values.op(test) else {
            continue;
        };
        if unchecked
            || info
                .loops
                .iter()
                .any(|lp| lp.blocks.contains(&b) && proof.proves(lp, b, index, len))
        {
            guards.push(b);
            lengths.insert(len);
        }
    }
    if guards.is_empty() {
        return;
    }
    for b in guards {
        let Term::Branch(_, dest, args, _, _) = &mut f.blocks[b].term else {
            unreachable!()
        };
        f.blocks[b].term = Term::Jump(*dest, std::mem::take(args));
    }
    cfg::prune(f);
    cfg::dce(f);
    // 常规 DCE 保守保留 runtime 调用。仅去掉确认为消失的 guard 专用的无副作用长度读取。
    for block in &f.blocks {
        for i in &block.insts {
            for x in i.op.operands() {
                lengths.remove(&x);
            }
        }
        if let Some(x) = block.term.selector() {
            lengths.remove(&x);
        }
        block.term.edges(|_, args| {
            for x in args {
                lengths.remove(x);
            }
        });
    }
    for block in &mut f.blocks {
        block.insts.retain(|i| {
            !(lengths.contains(&i.id)
                && matches!(&i.op,Op::Runtime(name,..) if name=="velo_words_len"))
        });
    }
}
