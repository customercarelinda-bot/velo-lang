//! 只有拥有完整布局控制权的对象才可以改写。以直接调用的实参/形参、
//! 返回值和 φ 构造可能共享同一布局的连通分量。若分量中有一个未知来源、
//! 非定址访问、公开 ABI 或地址发布，则整个分量保持原布局。
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Storage {
    header: u32,
    payload: u32,
}

fn allocation(op: &Op, constants: &HashMap<Value, i64>) -> Option<Storage> {
    match op {
        Op::Stack { size, .. } => Some(Storage {
            header: 0,
            payload: *size,
        }),
        Op::Runtime(n, args, Ret::I64) if n == "velo_record_new" => {
            let [size, _, count] = args.as_slice() else {
                return None;
            };
            let payload = u32::try_from(*constants.get(size)?).ok()?;
            // 前 16 字节属于运行时。引用表和带 __drop__ 的记录不能重排。
            (constants.get(count) == Some(&0) && payload < i32::MAX as u32 - 16).then_some(
                Storage {
                    header: 16,
                    payload,
                },
            )
        }
        _ => None,
    }
}

#[derive(Default)]
struct Aliases {
    origins: HashMap<Id, Storage>,
    links: HashMap<Id, Vec<Id>>,
    fixed: HashSet<Id>,
    arc: HashSet<Id>,
    accesses: HashMap<Id, Vec<(i32, u32)>>,
}

impl Aliases {
    fn connect(&mut self, a: Id, b: Id) {
        self.links.entry(a).or_default().push(b);
        self.links.entry(b).or_default().push(a);
    }

    fn collect(p: &Program) -> Self {
        let names = symbols(p);
        let funcs: Vec<_> = p.functions.values().collect();
        let mut a = Self::default();
        let mut external: HashSet<_> = p
            .functions
            .iter()
            .filter(|(id, f)| id.as_str() == "main" || f.hints.exported)
            .map(|(id, _)| names[id])
            .collect();
        for (f, func) in funcs.iter().enumerate() {
            let id = |v| Id(f, v);
            let constants: HashMap<_, _> = func
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter_map(|i| {
                    if let Op::Const(n) = i.op {
                        Some((i.id, n))
                    } else {
                        None
                    }
                })
                .collect();
            for b in &func.blocks {
                for inst in &b.insts {
                    let op = &inst.op;
                    let dst = id(inst.id);
                    if let Some(storage) = allocation(op, &constants) {
                        a.origins.insert(dst, storage);
                    } else if !matches!(op, Op::Call(..)) {
                        // 调用结果有显式返回边。其它指令结果如 Load 或外部调用
                        // 没有可靠布局，不能与受控分配合并。
                        a.fixed.insert(dst);
                    }
                    match op {
                        Op::Call(target, args) => {
                            let callee = names[target];
                            for (&x, &p) in args.iter().zip(&funcs[callee].blocks[0].params) {
                                a.connect(id(x), Id(callee, p));
                            }
                            a.connect(Id(callee, RESULT), dst);
                        }
                        Op::FuncAddr(n) => {
                            external.insert(names[n]);
                        }
                        Op::Retain(x) | Op::Release(x) => {
                            a.arc.insert(id(*x));
                        }
                        Op::Load(x, at, w) | Op::Store(x, at, _, w) => {
                            let bytes = match w {
                                Width::I64 => 8,
                                Width::U32 => 4,
                                Width::U8 => 1,
                            };
                            a.accesses.entry(id(*x)).or_default().push((*at, bytes));
                            if let Op::Store(_, _, v, _) = op {
                                // 把地址写入内存后，Load 可以产生未记录的别名。
                                a.fixed.insert(id(*v));
                            }
                        }
                        _ => a.fixed.extend(op.operands().map(id)),
                    }
                }
                match b.term {
                    Term::Return(x) => a.connect(id(x), id(RESULT)),
                    Term::Switch { index, .. } => {
                        a.fixed.insert(id(index));
                    }
                    // 空指针检查不观察字段位置或对象大小。
                    _ => {}
                }
                b.term.edges(|to, args| {
                    for (&x, &p) in args.iter().zip(&func.blocks[to].params) {
                        a.connect(id(x), id(p));
                    }
                });
            }
        }
        for f in external {
            a.fixed
                .extend(funcs[f].blocks[0].params.iter().map(|&v| Id(f, v)));
            a.fixed.insert(Id(f, RESULT));
        }
        a
    }

    fn members(&self, first: Id, seen: &mut HashSet<Id>) -> Vec<Id> {
        let mut group = vec![first];
        let mut pos = 0;
        while pos < group.len() {
            let member = group[pos];
            pos += 1;
            if let Some(adj) = self.links.get(&member) {
                group.extend(adj.iter().copied().filter(|key| seen.insert(*key)));
            }
        }
        group
    }

    fn layout(&self, members: &[Id], storage: Storage) -> Option<BTreeMap<i32, u32>> {
        let mut spans = BTreeMap::new();
        for key in members {
            if self.fixed.contains(key)
                || self.origins.get(key).is_some_and(|s| *s != storage)
                || storage.header == 0 && self.arc.contains(key)
            {
                return None;
            }
            for &(at, width) in self.accesses.get(key).into_iter().flatten() {
                let offset = u32::try_from(at).ok()?;
                if offset < storage.header
                    || offset % width != 0
                    || offset + width > storage.header + storage.payload
                    || spans.insert(at, width).is_some_and(|w| w != width)
                {
                    return None;
                }
            }
        }
        // 不允许联合体式的别名访问，例如 U8 载入观察 I64 存储中的一个字节。
        let mut end = storage.header;
        for (&at, &width) in &spans {
            if (at as u32) < end {
                return None;
            }
            end = at as u32 + width;
        }
        Some(spans)
    }
}

type Field = (usize, i32);
struct Layout {
    storage: Storage,
    spans: BTreeMap<i32, u32>,
    offsets: HashMap<i32, i32>,
}

/// 结构体复制通常会先读源字段，再写目标字段。只被复制到死字段的
/// 载入不能让整条复制链存活。把依赖反向传递，直至所有被观察字段均已标记。
fn live_fields(p: &Program, groups: &HashMap<Id, usize>) -> HashSet<Field> {
    let mut live = HashSet::new();
    let mut copies = HashMap::<Field, Vec<Field>>::new();
    for (f, func) in p.functions.values().enumerate() {
        let loads: HashMap<_, _> = func
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| {
                if let Op::Load(ptr, off, _) = i.op {
                    return Some((i.id, (*groups.get(&Id(f, ptr))?, off)));
                }
                None
            })
            .collect();
        if loads.is_empty() {
            continue;
        }
        for b in &func.blocks {
            for i in &b.insts {
                if let Op::Store(ptr, off, value, _) = i.op {
                    if let (Some(&group), Some(&src)) = (groups.get(&Id(f, ptr)), loads.get(&value))
                    {
                        copies.entry((group, off)).or_default().push(src);
                        continue;
                    }
                }
                live.extend(i.op.operands().filter_map(|v| loads.get(&v).copied()));
            }
            live.extend(b.term.selector().and_then(|v| loads.get(&v).copied()));
            b.term
                .edges(|_, args| live.extend(args.iter().filter_map(|v| loads.get(v).copied())));
        }
    }
    let mut work: Vec<_> = live.iter().copied().collect();
    while let Some(key) = work.pop() {
        if let Some(deps) = copies.get(&key) {
            work.extend(deps.iter().copied().filter(|x| live.insert(*x)));
        }
    }
    live
}

pub(super) fn compact(p: &mut Program) -> bool {
    let aliases = Aliases::collect(p);
    let mut groups = HashMap::new();
    let mut layouts = vec![];
    let mut seen = HashSet::new();
    for (&root, &storage) in &aliases.origins {
        if !seen.insert(root) {
            continue;
        }
        let members = aliases.members(root, &mut seen);
        if let Some(spans) = aliases.layout(&members, storage) {
            let id = layouts.len();
            groups.extend(members.into_iter().map(|key| (key, id)));
            layouts.push(Layout {
                storage,
                spans,
                offsets: HashMap::new(),
            });
        }
    }
    if layouts.is_empty() {
        return false;
    }
    let live = live_fields(p, &groups);
    let mut changed = false;
    for (group, layout) in layouts.iter_mut().enumerate() {
        let mut cursor = layout.storage.header;
        for (&at, &width) in &layout.spans {
            if live.contains(&(group, at)) {
                cursor = cursor.next_multiple_of(width);
                layout.offsets.insert(at, cursor as i32);
                changed |= cursor != at as u32;
                cursor += width;
            } else {
                changed = true;
            }
        }
        let payload = (cursor - layout.storage.header).max(1);
        changed |= payload < layout.storage.payload;
        layout.storage.payload = payload.min(layout.storage.payload);
    }
    if !changed {
        return false;
    }
    // 任何一次分配都可能需要新的尺寸常量，确认编号足够后才开始成组重写。
    if p.functions.values().any(|f| {
        let count = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| matches!(&i.op,Op::Runtime(n,..) if n=="velo_record_new"))
            .count();
        count > (Value::MAX - f.next_value) as usize
    }) {
        return false;
    }
    for (f, func) in p.functions.values_mut().enumerate() {
        let layout = |v| groups.get(&Id(f, v)).map(|&g| &layouts[g]);
        for b in &mut func.blocks {
            let old = std::mem::take(&mut b.insts);
            b.insts.reserve(old.len());
            for mut i in old {
                match &mut i.op {
                    Op::Stack { size, .. } => {
                        if let Some(l) = layout(i.id) {
                            *size = l.storage.payload;
                        }
                    }
                    Op::Runtime(n, args, _) if n == "velo_record_new" => {
                        if let Some(l) = layout(i.id) {
                            let payload = l.storage.payload;
                            if payload != aliases.origins[&Id(f, i.id)].payload {
                                // 尺寸常量可能被另一种布局共享，不能原地覆盖。
                                let id = func.next_value;
                                func.next_value += 1;
                                b.insts.push(Inst {
                                    id,
                                    op: Op::Const(i64::from(payload)),
                                });
                                args[0] = id;
                            }
                        }
                    }
                    Op::Load(ptr, off, _) | Op::Store(ptr, off, ..) => {
                        if let Some(l) = layout(*ptr) {
                            if let Some(&to) = l.offsets.get(off) {
                                *off = to;
                            } else {
                                // Store 的状态值恒为 0。死 Load 只流向同步删除的写入。
                                i.op = Op::Const(0);
                            }
                        }
                    }
                    _ => {}
                }
                b.insts.push(i);
            }
        }
    }
    true
}
