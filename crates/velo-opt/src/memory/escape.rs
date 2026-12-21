//! 逃逸分析与栈分配。只改写无析构、无引用载荷且所有引用都可追踪的分配。
//! 动态容量或长度、可能逃逸的调用与无法证明安全的访问继续走运行时 ABI。
use super::*;

// 限制内联后的累计栈增长和重复初始化的展开规模。
const MAX_WORDS: usize = 64;
const MAX_FRAME: u64 = 32 * 1024;
type Site = (BlockId, usize);

#[derive(Default)]
struct Vector {
    fill: Option<(Value, usize)>,
    pushes: Vec<(Site, Value)>,
    lengths: HashSet<Value>,
    accesses: Vec<(Site, Option<Value>)>,
}

impl Vector {
    fn len(&self) -> usize {
        self.fill.map_or(self.pushes.len(), |(_, n)| n)
    }

    fn observe(&mut self, site: Site, i: &Inst) -> bool {
        let Op::Runtime(name, args, ret) = &i.op else {
            return false;
        };
        match (name.as_str(), args.as_slice(), ret) {
            ("velo_words_push", [_, _], Ret::I32)
                if self.fill.is_none() && self.pushes.len() < MAX_WORDS =>
            {
                self.pushes.push((site, i.id));
            }
            ("velo_words_len", [_], Ret::I64) => {
                self.accesses.push((site, None));
                self.lengths.insert(i.id);
            }
            ("velo_words_get", [_, ix], Ret::I64) | ("velo_words_set", [_, ix, _], Ret::I32) => {
                self.accesses.push((site, Some(*ix)));
            }
            _ => return false,
        }
        true
    }

    fn safe(
        &self,
        allocation: BlockId,
        f: &Function,
        cfg: &Cfg,
        dom: &Dominators,
        values: &Facts,
    ) -> bool {
        // 字面量或单块追加的长度已知。追加块只能紧接分配，且只执行一次。
        if let Some(&((b, last), _)) = self.pushes.last() {
            if b != allocation
                && !(cfg.preds[b] == [allocation]
                    && matches!(f.blocks[allocation].term,Term::Branch(_,yes,_,_,_) if yes==b))
            {
                return false;
            }
            if self.pushes.iter().any(|&((site, _), _)| site != b)
                || self
                    .accesses
                    .iter()
                    .any(|&((site, pos), _)| !dom.dominates(b, site) || site == b && pos < last)
            {
                return false;
            }
        }
        self.accesses.iter().all(|&((b, _), ix)| {
            let Some(ix) = ix else { return true };
            if let Some(&i) = values.constants.get(&ix) {
                return i >= 0 && (i as usize) < self.len();
            }
            // 只有已走过 i < len 无符号判断的真边，才能把运行时 get/set 改写成裸内存访问。
            values.guards.get(&ix).is_some_and(|guards| {
                guards.iter().any(|&(limit, yes)| {
                    (self.lengths.contains(&limit)
                        || values.constants.get(&limit) == Some(&(self.len() as i64)))
                        && dom.dominates(yes, b)
                })
            })
        })
    }
}

enum Payload {
    Record(u32, BTreeMap<i32, Width>),
    Words(Vector),
}

impl Payload {
    fn size(&self) -> u32 {
        match self {
            Self::Record(size, _) => *size,
            Self::Words(v) => v.len().max(1) as u32 * 8,
        }
    }

    fn observe(&mut self, site: Site, i: &Inst) -> bool {
        match self {
            Self::Words(v) => v.observe(site, i),
            Self::Record(size, fields) => {
                let (Op::Load(_, at, width) | Op::Store(_, at, _, width)) = i.op else {
                    return false;
                };
                if at < 16 || at as u32 + bytes(width) > *size {
                    return false;
                }
                fields.insert(at, width).is_none_or(|old| old == width)
            }
        }
    }

    fn initialize(&self, root: Value, out: &mut Vec<Inst>, next: &mut Value) {
        match self {
            Self::Record(_, fields) => {
                // velo_record_new 的可观察初值是零。SROA 会再删去被构造器覆盖的初值。
                let zero = emit(out, next, Op::Const(0));
                for (&offset, &width) in fields {
                    emit(out, next, Op::Store(root, offset, zero, width));
                }
            }
            Self::Words(v) => {
                if let Some((value, count)) = v.fill {
                    for i in 0..count {
                        emit(out, next, Op::Store(root, 8 * i as i32, value, Width::I64));
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct Facts {
    constants: HashMap<Value, i64>,
    guards: HashMap<Value, Vec<(Value, BlockId)>>,
    stack: u64,
}

impl Facts {
    fn collect(f: &Function, cfg: &Cfg) -> Self {
        let mut facts = Self::default();
        let mut comparisons = HashMap::new();
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            match i.op {
                Op::Stack { size, align } => facts.stack += size as u64 + align.max(16) as u64 - 1,
                Op::Const(c) => {
                    facts.constants.insert(i.id, c);
                }
                Op::Binary(Bin::Ult, ix, len) => {
                    comparisons.insert(i.id, (ix, len));
                }
                _ => {}
            }
        }
        for block in &f.blocks {
            if let Term::Branch(test, yes, _, no, _) = block.term {
                if yes != no && cfg.preds[yes].len() == 1 {
                    if let Some(&(ix, len)) = comparisons.get(&test) {
                        facts.guards.entry(ix).or_default().push((len, yes));
                    }
                }
            }
        }
        facts
    }

    fn allocation(&self, op: &Op) -> Option<Payload> {
        let Op::Runtime(name, args, Ret::I64) = op else {
            return None;
        };
        let small = |id: &Value| usize::try_from(*self.constants.get(id)?).ok();
        match (name.as_str(), args.as_slice()) {
            ("velo_record_new", [size, _, refs])
                if small(refs)? == 0 && small(size)? <= MAX_WORDS * 8 =>
            {
                Some(Payload::Record(small(size)? as u32 + 16, BTreeMap::new()))
            }
            ("velo_words_filled", [value, count]) if small(count)? <= MAX_WORDS => {
                Some(Payload::Words(Vector {
                    fill: Some((*value, small(count)?)),
                    ..Default::default()
                }))
            }
            ("velo_words_new", [refs]) if small(refs)? == 0 => {
                Some(Payload::Words(Vector::default()))
            }
            ("velo_words_with_capacity", [refs, n])
                if small(refs)? == 0 && small(n)? <= MAX_WORDS =>
            {
                Some(Payload::Words(Vector::default()))
            }
            _ => None,
        }
    }
}

type Objects = BTreeMap<Value, (BlockId, Payload)>;

/// A loop region must rewind on every back edge, including continue.
/// Require a unique body entry and no side exits except aborts. A break
/// or early return needs edge splitting, so retain ARC in those loops.
fn iteration_scopes(
    f: &Function,
    cfg: &Cfg,
    dom: &Dominators,
    info: &crate::analysis::LoopInfo,
) -> HashMap<BlockId, (BlockId, Vec<BlockId>)> {
    let mut scopes = HashMap::new();
    for lp in &info.loops {
        let h = lp.header;
        let Term::Branch(_, body, _, exit, _) = f.blocks[h].term else {
            continue;
        };
        if !lp.blocks.contains(&body)
            || lp.blocks.contains(&exit)
            || cfg.preds[body] != [h]
            || body == h
            || lp
                .latches
                .iter()
                .any(|&b| !matches!(f.blocks[b].term,Term::Jump(to,_) if to==h))
            || lp.blocks.iter().any(|&b| {
                b != h
                    && (!dom.dominates(body, b)
                        || cfg.succs[b].iter().any(|s| {
                            !lp.blocks.contains(s)
                                && !matches!(f.blocks[*s].term, Term::Unreachable)
                        }))
            })
        {
            continue;
        }
        scopes.insert(h, (body, lp.latches.iter().copied().collect()));
    }
    scopes
}

/// After inlining and stack promotion, give non-escaping numeric buffers
/// a common lexical region before vectorization creates raw views.
pub fn local_buffers(f: &mut Function) {
    let ops = || f.blocks.iter().flat_map(|b| &b.insts);
    if f.hints.noarc
        || !ops().any(|i| {
            matches!(&i.op, Op::Runtime(n,..)
        if matches!(n.as_str(), "velo_words_new"|"velo_words_with_capacity"|"velo_words_filled"))
        })
        || ops().any(|i| matches!(&i.op, Op::Runtime(n,..) if n.starts_with("velo_region_")))
    {
        return;
    }
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    let loops = crate::analysis::LoopInfo::new(&cfg, &dom);
    let scopes = iteration_scopes(f, &cfg, &dom, &loops);
    let mut iteration = HashMap::new();
    let facts = Facts::collect(f, &cfg);
    let mut objects = Objects::new();
    for &b in &cfg.rpo {
        let scope = loops.loops.iter().find(|lp| lp.blocks.contains(&b));
        if scope.is_some_and(|lp| lp.header == b || !scopes.contains_key(&lp.header)) {
            continue;
        }
        for i in &f.blocks[b].insts {
            let Op::Runtime(name, args, Ret::I64) = &i.op else {
                continue;
            };
            if name == "velo_words_filled"
                || (matches!(name.as_str(), "velo_words_new" | "velo_words_with_capacity")
                    && args.first().and_then(|id| facts.constants.get(id)) == Some(&0))
            {
                objects.insert(i.id, (b, Payload::Words(Vector::default())));
                if let Some(lp) = scope {
                    iteration.insert(i.id, lp);
                }
            }
        }
    }
    if objects.is_empty() {
        return;
    }
    let roots = aliases(f, &dom, &mut objects);
    // Reject calls, stores of the handle, mixed phis, address comparisons,
    // foreign pointers and returns. A release is then just a lifetime end.
    for (b, bb) in f.blocks.iter().enumerate() {
        let outside = |root: &Value| {
            iteration
                .get(root)
                .is_some_and(|lp| b == lp.header || !lp.blocks.contains(&b))
        };
        for p in &bb.params {
            if let Some(root) = roots.get(p).filter(|r| outside(r)) {
                objects.remove(root);
            }
        }
        for inst in &bb.insts {
            for (slot, v) in inst.op.operands().enumerate() {
                let Some(&root) = roots.get(&v) else { continue };
                let valid = !outside(&root)
                    && slot == 0
                    && match &inst.op {
                        Op::Retain(_) | Op::Release(_) => true,
                        Op::Runtime(n, ..) => matches!(
                            n.as_str(),
                            "velo_words_len"
                                | "velo_words_get"
                                | "velo_words_set"
                                | "velo_words_push"
                                | "velo_words_pop"
                        ),
                        _ => false,
                    };
                if !valid {
                    objects.remove(&root);
                }
            }
        }
        if let Some(&root) = bb.term.selector().and_then(|v| roots.get(&v)) {
            let checked = matches!(bb.term,Term::Branch(p,_,_,no,_) if p==root
                && matches!(f.blocks[no].term,Term::Unreachable));
            if !checked || objects.get(&root).is_some_and(|x| x.0 != b) {
                objects.remove(&root);
            }
        }
    }
    if objects.is_empty()
        || f.next_value
            .checked_add((f.blocks.len() as u32).saturating_mul(2).saturating_add(1))
            .is_none()
    {
        return;
    }
    let used: BTreeSet<_> = objects
        .keys()
        .map(|v| iteration.get(v).map(|lp| lp.header))
        .collect();
    for scope in used {
        let (entry, exits) = match scope {
            Some(h) => scopes[&h].clone(),
            None => (
                0,
                f.blocks
                    .iter()
                    .enumerate()
                    .filter_map(|(b, bb)| matches!(bb.term, Term::Return(_)).then_some(b))
                    .collect(),
            ),
        };
        let mark = f.next_value;
        f.next_value += 1;
        f.blocks[entry].insts.insert(
            0,
            Inst {
                id: mark,
                op: Op::Runtime("velo_region_enter".into(), vec![], Ret::I64),
            },
        );
        for exit in exits {
            emit(
                &mut f.blocks[exit].insts,
                &mut f.next_value,
                Op::Runtime("velo_region_exit".into(), vec![mark], Ret::I32),
            );
        }
    }
    for block in &mut f.blocks {
        for i in &mut block.insts {
            match &mut i.op {
                Op::Runtime(n, ..) if objects.contains_key(&i.id) => n.insert_str(5, "region_"),
                Op::Retain(v) | Op::Release(v)
                    if roots.get(v).is_some_and(|r| objects.contains_key(r)) =>
                {
                    i.op = Op::Const(0)
                }
                _ => {}
            }
        }
    }
}

/// 可变局部经过循环时往往表示为携带同一地址的 φ。沿所有实参到形参的边追踪来源，
/// 合流到不同对象、外部输入或前一轮分配时，整条别名链都不得提升。
fn aliases(f: &Function, dom: &Dominators, objects: &mut Objects) -> HashMap<Value, Value> {
    let mut users = HashMap::<Value, Vec<Value>>::new();
    for b in &f.blocks {
        b.term.edges(|target, args| {
            for (&arg, &param) in args.iter().zip(&f.blocks[target].params) {
                users.entry(arg).or_default().push(param);
            }
        });
    }
    let mut roots: HashMap<_, _> = objects.keys().map(|&id| (id, id)).collect();
    let mut work: Vec<_> = objects.keys().copied().collect();
    while let Some(v) = work.pop() {
        for &param in users.get(&v).into_iter().flatten() {
            if !roots.contains_key(&param) {
                roots.insert(param, roots[&v]);
                work.push(param);
            }
        }
    }
    for (arg, params) in users {
        for param in params {
            if roots.get(&arg) != roots.get(&param) {
                for v in [arg, param] {
                    if let Some(root) = roots.get(&v) {
                        objects.remove(root);
                    }
                }
            }
        }
    }
    for (b, block) in f.blocks.iter().enumerate() {
        for p in &block.params {
            if let Some(root) = roots.get(p) {
                if objects
                    .get(root)
                    .is_some_and(|&(owner, _)| owner == b || !dom.dominates(owner, b))
                {
                    objects.remove(root);
                }
            }
        }
    }
    roots
}

fn check_uses(f: &Function, roots: &HashMap<Value, Value>, objects: &mut Objects) {
    for (b, block) in f.blocks.iter().enumerate() {
        for (pos, i) in block.insts.iter().enumerate() {
            for (slot, v) in i.op.operands().enumerate() {
                let Some(&root) = roots.get(&v) else { continue };
                let Some((_, payload)) = objects.get_mut(&root) else {
                    continue;
                };
                if slot != 0
                    || !(matches!(i.op, Op::Retain(_) | Op::Release(_))
                        || payload.observe((b, pos), i))
                {
                    objects.remove(&root);
                }
            }
        }
        if let Some(&root) = block.term.selector().and_then(|v| roots.get(&v)) {
            // 只接受构造器后由 lowering 发出的空地址检查，用户可观察的地址使用均为逃逸。
            let guard = matches!(block.term,Term::Branch(v,_,_,no,_) if v==root &&
                matches!(f.blocks[no].term,Term::Unreachable) &&
                f.blocks[no].insts.iter().any(|i|matches!(&i.op,Op::Runtime(name,..) if name=="velo_panic")));
            if !guard || objects.get(&root).is_some_and(|&(owner, _)| owner != b) {
                objects.remove(&root);
            }
        }
    }
}

fn word_access(
    i: &Inst,
    v: &Vector,
    root: Value,
    args: &[Value],
    facts: &Facts,
    out: &mut Vec<Inst>,
    next: &mut Value,
) -> Op {
    if args.len() == 1 {
        return Op::Const(v.len() as i64);
    }
    if let Some(n) = v.pushes.iter().position(|&(_, id)| id == i.id) {
        return Op::Store(root, n as i32 * 8, args[1], Width::I64);
    }
    let (base, offset) = if let Some(&idx) = facts.constants.get(&args[1]) {
        (root, idx as i32 * 8)
    } else {
        let stride = emit(out, next, Op::Const(8));
        let delta = emit(out, next, Op::Binary(Bin::Mul, args[1], stride));
        (emit(out, next, Op::Binary(Bin::Add, root, delta)), 0)
    };
    if args.len() == 2 {
        Op::Load(base, offset, Width::I64)
    } else {
        Op::Store(base, offset, args[2], Width::I64)
    }
}

pub fn escape(f: &mut Function) {
    let has_allocations = f.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        let Op::Runtime(name, ..) = &i.op else {
            return false;
        };
        matches!(
            name.as_str(),
            "velo_record_new" | "velo_words_new" | "velo_words_filled" | "velo_words_with_capacity"
        )
    });
    if !has_allocations {
        return;
    }
    crate::cfg::prune(f);
    let cfg = Cfg::new(f);
    let mut facts = Facts::collect(f, &cfg);
    let mut objects = Objects::new();
    for (b, block) in f.blocks.iter().enumerate() {
        for i in &block.insts {
            if let Some(payload) = facts.allocation(&i.op) {
                objects.insert(i.id, (b, payload));
            }
        }
    }
    if objects.is_empty() {
        return;
    }
    let dom = Dominators::new(&cfg);
    let mut roots = aliases(f, &dom, &mut objects);
    check_uses(f, &roots, &mut objects);
    let mut extra = 0usize;
    objects.retain(|_, (b, payload)| {
        let cost = payload.size() as u64 + 15;
        if facts.stack + cost > MAX_FRAME {
            return false;
        }
        extra += match payload {
            Payload::Record(_, fields) => fields.len() + 1,
            Payload::Words(v) => {
                if !v.safe(*b, f, &cfg, &dom, &facts) {
                    return false;
                }
                v.len() + 3 * v.accesses.len()
            }
        };
        facts.stack += cost;
        true
    });
    if objects.is_empty() || extra > Value::MAX.saturating_sub(f.next_value) as usize {
        return;
    }
    roots.retain(|_, root| objects.contains_key(root));
    for block in &mut f.blocks {
        let old = std::mem::take(&mut block.insts);
        block.insts.reserve(old.len());
        for mut inst in old {
            inst.op.rename(&roots);
            if let Some((_, payload)) = objects.get(&inst.id) {
                let root = inst.id;
                inst.op = Op::Stack {
                    size: payload.size(),
                    align: 8,
                };
                block.insts.push(inst);
                payload.initialize(root, &mut block.insts, &mut f.next_value);
                continue;
            }
            match &inst.op {
                Op::Retain(p) | Op::Release(p) if objects.contains_key(p) => inst.op = Op::Const(0),
                Op::Runtime(_, args, _) => {
                    if let Some((_, Payload::Words(v))) =
                        args.first().and_then(|id| objects.get(id))
                    {
                        inst.op = word_access(
                            &inst,
                            v,
                            args[0],
                            args,
                            &facts,
                            &mut block.insts,
                            &mut f.next_value,
                        );
                    }
                }
                _ => {}
            }
            block.insts.push(inst);
        }
        block.term.rename(&roots);
        if let Term::Branch(v, yes, args, _, _) = &mut block.term {
            if objects.contains_key(v) {
                block.term = Term::Jump(*yes, std::mem::take(args));
            }
        }
    }
    crate::cfg::prune(f);
    crate::cfg::dce(f);
}
