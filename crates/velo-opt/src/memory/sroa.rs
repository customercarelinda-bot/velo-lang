//! 按原始字节偏移拆开不重叠的字段，再按裁剪 SSA 的规则提升到块参数。
use super::*;

type Field = (Value, i32);

#[derive(Default)]
struct Scalar {
    writes: BTreeSet<BlockId>,
    // 仅记录在该块第一次写入之前的读。这些读产生向前驱传播的活跃性。
    reads: BTreeSet<BlockId>,
    merges: BTreeSet<BlockId>,
}

struct Slot {
    block: BlockId,
    size: u32,
    fields: BTreeMap<i32, (Width, Scalar)>,
}

impl Slot {
    fn access(&mut self, b: BlockId, at: i32, width: Width, store: bool) -> bool {
        let n = bytes(width);
        if at < 0 || at as u32 % n != 0 || at as u32 + n > self.size {
            return false;
        }
        let (prior, field) = self
            .fields
            .entry(at)
            .or_insert_with(|| (width, Scalar::default()));
        if *prior != width {
            return false;
        }
        if store {
            field.writes.insert(b);
        } else if !field.writes.contains(&b) {
            field.reads.insert(b);
        }
        true
    }

    fn plan(&mut self, f: &Function, cfg: &Cfg, dom: &Dominators) -> bool {
        let mut end = 0;
        for (&at, (width, field)) in &mut self.fields {
            if at < end {
                return false;
            }
            end = at + bytes(*width) as i32;
            let mut live = field.reads.clone();
            let mut work: Vec<_> = live.iter().copied().collect();
            while let Some(b) = work.pop() {
                // 未经初始化的栈内存没有可替换的 SSA 值。循环内的分配每轮重新开始。
                if b == self.block {
                    return false;
                }
                for &pred in &cfg.preds[b] {
                    if !field.writes.contains(&pred) && live.insert(pred) {
                        work.push(pred);
                    }
                }
            }
            // 迭代支配边界只在字段活跃的合流点插 φ。跳表当前没有传递参数的槽。
            work.extend(field.writes.iter().copied());
            while let Some(b) = work.pop() {
                for &join in &dom.frontier[b] {
                    if !live.contains(&join) || !field.merges.insert(join) {
                        continue;
                    }
                    if cfg.preds[join]
                        .iter()
                        .any(|&p| matches!(f.blocks[p].term, Term::Switch { .. }))
                    {
                        return false;
                    }
                    work.push(join);
                }
            }
        }
        true
    }
}

// 保留被用作间接调用地址的载入，避免把无类型地址传给需要已知函数签名的验证器。
fn indirect_targets(f: &Function) -> HashSet<Value> {
    let mut work = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i.op {
            Op::Indirect(v, _) => Some(v),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut targets = HashSet::new();
    if !work.is_empty() {
        let incoming = crate::cfg::incoming(f);
        while let Some(id) = work.pop() {
            if targets.insert(id) {
                if let Some(args) = incoming.get(&id) {
                    work.extend(args);
                }
            }
        }
    }
    targets
}

fn candidates(f: &Function) -> BTreeMap<Value, Slot> {
    let mut slots = BTreeMap::new();
    let mut refs = HashSet::new();
    for (b, block) in f.blocks.iter().enumerate() {
        for i in &block.insts {
            match i.op {
                Op::Stack { size, .. } => {
                    slots.insert(
                        i.id,
                        Slot {
                            block: b,
                            size,
                            fields: BTreeMap::new(),
                        },
                    );
                }
                Op::Retain(v) | Op::Release(v) => {
                    refs.insert(v);
                }
                _ => {}
            }
        }
    }
    if slots.is_empty() {
        return slots;
    }
    let indirect = indirect_targets(f);
    for (b, block) in f.blocks.iter().enumerate() {
        for i in &block.insts {
            match i.op {
                Op::Load(base, at, w) | Op::Store(base, at, _, w) => {
                    let store = matches!(i.op, Op::Store(..));
                    if let Op::Store(_, _, src, _) = i.op {
                        // 地址一旦发布就可能被别名观察。保存拥有的引用也必须保留 ARC 写屏障。
                        slots.remove(&src);
                        if refs.contains(&src) {
                            slots.remove(&base);
                        }
                    }
                    if indirect.contains(&i.id)
                        || slots
                            .get_mut(&base)
                            .is_some_and(|s| !s.access(b, at, w, store))
                    {
                        slots.remove(&base);
                    }
                }
                _ => {
                    for x in i.op.operands() {
                        slots.remove(&x);
                    }
                }
            }
        }
        if let Some(x) = block.term.selector() {
            slots.remove(&x);
        }
        block.term.edges(|_, xs| {
            for x in xs {
                slots.remove(x);
            }
        });
    }
    slots
}

/// 逆后序保证支配者先于被支配块访问。沿直接支配者查找最近一次定义，
/// 合流块的 φ 在重写任何边之前就已获得编号，因此也能处理循环回边。
fn current(
    mut b: BlockId,
    field: Field,
    dom: &Dominators,
    defs: &HashMap<(BlockId, Field), Value>,
) -> Value {
    loop {
        if let Some(&v) = defs.get(&(b, field)) {
            return v;
        }
        b = dom.idom[b].expect("live field has a reaching definition");
    }
}

pub fn sroa(f: &mut Function) {
    if !f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::Stack { .. }))
    {
        return;
    }
    crate::cfg::prune(f);
    let mut slots = candidates(f);
    if slots.is_empty() {
        return;
    }
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    slots.retain(|_, s| s.plan(f, &cfg, &dom));
    if slots.is_empty() {
        return;
    }
    let mut merges = vec![Vec::new(); f.blocks.len()];
    let mut extra = 0usize;
    for (&root, slot) in &slots {
        for (&at, (_, field)) in &slot.fields {
            for &b in &field.merges {
                merges[b].push((root, at));
                extra += 1;
            }
        }
    }
    extra += f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i.op, Op::Store(p,_,_,Width::U8|Width::U32) if slots.contains_key(&p)))
        .count()
        * 2;
    if extra > Value::MAX.saturating_sub(f.next_value) as usize {
        return;
    }
    let mut aliases = HashMap::new();
    let mut defs = HashMap::new();
    for (b, fields) in merges.iter().enumerate() {
        for &field in fields {
            let v = f.next_value;
            f.next_value += 1;
            f.blocks[b].params.push(v);
            defs.insert((b, field), v);
        }
    }
    for &b in &cfg.rpo {
        let block = &mut f.blocks[b];
        let old = std::mem::take(&mut block.insts);
        block.insts.reserve(old.len());
        for mut inst in old {
            inst.op.rename(&aliases);
            match inst.op {
                Op::Stack { .. } if slots.contains_key(&inst.id) => continue,
                Op::Store(p, at, x, w) if slots.contains_key(&p) => {
                    let value = if w == Width::I64 {
                        x
                    } else {
                        // 窄存储截断，随后读取时进行零扩展。
                        let mask = if w == Width::U8 {
                            u8::MAX as i64
                        } else {
                            u32::MAX as i64
                        };
                        let mask = emit(&mut block.insts, &mut f.next_value, Op::Const(mask));
                        emit(
                            &mut block.insts,
                            &mut f.next_value,
                            Op::Binary(Bin::And, x, mask),
                        )
                    };
                    defs.insert((b, (p, at)), value);
                    inst.op = Op::Const(0);
                }
                Op::Load(p, at, _) if slots.contains_key(&p) => {
                    aliases.insert(inst.id, current(b, (p, at), &dom, &defs));
                    continue;
                }
                _ => {}
            }
            block.insts.push(inst);
        }
        block.term.rename(&aliases);
        block.term.args_mut(|target, args| {
            for &field in &merges[target] {
                args.push(current(b, field, &dom, &defs));
            }
        });
    }
}
