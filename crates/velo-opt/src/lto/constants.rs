//! 跨过程 SCCP。只在某一条控制流边成为可执行时连接相应的块参数，
//! 直接调用则把调用点的实参接到入口，把所有可达 return 接回调用点。
//! 每个格点最多从未知上升到常量、再到变化值，递归环也会收敛。
use super::*;
use crate::{cfg, fold, sccp};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Fact {
    #[default]
    Unknown,
    Constant(i64),
    Variable,
}

#[derive(Clone, Copy)]
enum Use {
    Flow(Id),
    Arithmetic(Id, Bin, Id, Id),
    Exit(usize, BlockId),
}

enum Event {
    Enter(usize, BlockId),
    Update(Id),
}

#[derive(Default)]
struct Analysis {
    facts: HashMap<Id, Fact>,
    users: HashMap<Id, Vec<Use>>,
    active: HashSet<(usize, BlockId)>,
    edges: HashSet<(usize, BlockId, usize)>,
    work: VecDeque<Event>,
}

impl Analysis {
    fn fact(&self, id: Id) -> Fact {
        self.facts.get(&id).copied().unwrap_or_default()
    }

    fn enter(&mut self, f: usize, b: BlockId) {
        if self.active.insert((f, b)) {
            self.work.push_back(Event::Enter(f, b));
        }
    }

    fn update(&mut self, id: Id, input: Fact) {
        let old = self.fact(id);
        if input != Fact::Unknown && old != Fact::Variable && old != input {
            self.facts.insert(
                id,
                if old == Fact::Unknown {
                    input
                } else {
                    Fact::Variable
                },
            );
            self.work.push_back(Event::Update(id));
        }
    }

    fn connect(&mut self, src: Id, dst: Id) {
        self.users.entry(src).or_default().push(Use::Flow(dst));
        self.update(dst, self.fact(src));
    }

    fn binary(&mut self, dst: Id, op: Bin, x: Id, y: Id) {
        use Fact::*;
        let result = match (self.fact(x), self.fact(y)) {
            (Constant(a), Constant(b)) => fold::eval(op, a, b).map_or(Variable, Constant),
            (Variable, _) | (_, Variable) => Variable,
            _ => Unknown,
        };
        self.update(dst, result);
    }

    fn exits(&mut self, funcs: &[&Function], f: usize, b: BlockId) {
        let term = &funcs[f].blocks[b].term;
        let taken = match term.selector().map(|v| self.fact(Id(f, v))) {
            Some(Fact::Unknown) => return,
            Some(Fact::Constant(n)) => Some(match term {
                Term::Branch(..) => usize::from(n == 0),
                Term::Switch { targets, .. } => {
                    usize::try_from(n).unwrap_or(usize::MAX).min(targets.len())
                }
                _ => return,
            }),
            _ => None,
        };
        let mut pos = 0;
        term.edges(|to, args| {
            let edge = pos;
            pos += 1;
            if taken.is_some_and(|i| i != edge) || !self.edges.insert((f, b, edge)) {
                return;
            }
            self.enter(f, to);
            for (&value, &param) in args.iter().zip(&funcs[f].blocks[to].params) {
                self.connect(Id(f, value), Id(f, param));
            }
        });
    }

    fn solve(funcs: &[&Function], symbols: &HashMap<String, usize>) -> Self {
        let mut a = Self::default();
        // 间接调用依赖指针的来源信息。沿 φ 追溯所有入口形参和直接调用
        // 结果，不能把动态地址物化为普通整数，即使所有实参的位模式相同。
        for (id, f) in funcs.iter().enumerate() {
            let mut targets: Vec<_> = f
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter_map(|i| match i.op {
                    Op::Indirect(v, _) => Some(v),
                    _ => None,
                })
                .collect();
            if !targets.is_empty() {
                let incoming = cfg::incoming(f);
                while let Some(v) = targets.pop() {
                    if a.facts.insert(Id(id, v), Fact::Variable).is_none() {
                        if let Some(args) = incoming.get(&v) {
                            targets.extend(args);
                        }
                    }
                }
            }
        }
        if let Some(&main) = symbols.get("main") {
            a.enter(main, 0);
        }
        // Exports may be invoked with arbitrary arguments by an external caller.
        for (id, f) in funcs.iter().enumerate().filter(|(_, f)| f.hints.exported) {
            a.enter(id, 0);
            for &param in &f.blocks[0].params {
                a.update(Id(id, param), Fact::Variable);
            }
        }
        while let Some(event) = a.work.pop_front() {
            match event {
                Event::Enter(f, b) => {
                    let block = &funcs[f].blocks[b];
                    for i in &block.insts {
                        let dst = Id(f, i.id);
                        match &i.op {
                            Op::Call(name, args) => {
                                let target = symbols[name];
                                a.enter(target, 0);
                                for (&arg, &param) in
                                    args.iter().zip(&funcs[target].blocks[0].params)
                                {
                                    a.connect(Id(f, arg), Id(target, param));
                                }
                                a.connect(Id(target, RESULT), dst);
                            }
                            // 函数地址可能传给运行时，入口接受的实参不限于可见的直接调用。
                            Op::FuncAddr(name) => {
                                let target = symbols[name];
                                a.enter(target, 0);
                                for &param in &funcs[target].blocks[0].params {
                                    a.update(Id(target, param), Fact::Variable);
                                }
                                a.update(dst, Fact::Variable);
                            }
                            Op::Binary(op, x, y) => {
                                let (x, y) = (Id(f, *x), Id(f, *y));
                                let use_site = Use::Arithmetic(dst, *op, x, y);
                                a.users.entry(x).or_default().push(use_site);
                                if x != y {
                                    a.users.entry(y).or_default().push(use_site);
                                }
                                a.binary(dst, *op, x, y);
                            }
                            Op::Const(n) => a.update(dst, Fact::Constant(*n)),
                            Op::Store(..)
                            | Op::Retain(_)
                            | Op::Release(_)
                            | Op::Runtime(_, _, Ret::Void) => a.update(dst, Fact::Constant(0)),
                            _ => a.update(dst, Fact::Variable),
                        }
                    }
                    if let Term::Return(v) = block.term {
                        a.connect(Id(f, v), Id(f, RESULT));
                    } else {
                        if let Some(v) = block.term.selector() {
                            a.users.entry(Id(f, v)).or_default().push(Use::Exit(f, b));
                        }
                        a.exits(funcs, f, b);
                    }
                }
                Event::Update(src) => {
                    // 新接通的边会就地读取当前事实，遍历过程中无需重复访问新使用点。
                    for i in 0..a.users.get(&src).map_or(0, Vec::len) {
                        match a.users[&src][i] {
                            Use::Flow(dst) => a.update(dst, a.fact(src)),
                            Use::Arithmetic(dst, bin, x, y) => a.binary(dst, bin, x, y),
                            Use::Exit(f, b) => a.exits(funcs, f, b),
                        }
                    }
                }
            }
        }
        a
    }
}

/// 仅移除无分支、不会陷阱且无副作用的常量叶函数调用。特别不能因为
/// 返回值恒定而去掉含写入、计数、打印、析构或潜在无限循环的调用。
fn trivial(f: &Function) -> bool {
    f.blocks.len() == 1
        && matches!(f.blocks[0].term, Term::Return(_))
        && f.blocks[0].insts.iter().all(|i| i.op.discardable())
}

pub(super) fn run(p: &mut Program) {
    let names = symbols(p);
    let funcs: Vec<_> = p.functions.values().collect();
    let a = Analysis::solve(&funcs, &names);
    // 即使地址只出现在不可达的块中，也要在整个 Pass 中保持该函数的 ABI，
    // 否则这些尚未被裁掉的代码会携带错误的间接调用签名。
    let exposed: HashSet<_> = funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter_map(|i| {
            if let Op::FuncAddr(n) = &i.op {
                Some(names[n])
            } else {
                None
            }
        })
        .collect();
    let mut remove = HashMap::new();
    for (id, f) in funcs.iter().enumerate() {
        if exposed.contains(&id) {
            continue;
        }
        let params: Vec<_> = f.blocks[0]
            .params
            .iter()
            .map(|&v| a.fact(Id(id, v)))
            .collect();
        if params.iter().any(|v| matches!(v, Fact::Constant(_))) {
            remove.insert(id, params);
        }
    }
    for (id, f) in p.functions.values_mut().enumerate() {
        if let Some(values) = remove.get(&id) {
            let entry = &mut f.blocks[0];
            let mut constants = vec![];
            let mut facts = values.iter();
            entry.params.retain(|&v| {
                if let Fact::Constant(n) = *facts.next().unwrap() {
                    constants.push(Inst {
                        id: v,
                        op: Op::Const(n),
                    });
                    return false;
                }
                true
            });
            constants.append(&mut entry.insts);
            entry.insts = constants;
        }
        let mut used = HashSet::new();
        for block in &f.blocks {
            used.extend(block.insts.iter().flat_map(|i| i.op.operands()));
            used.extend(block.term.selector());
            block.term.edges(|_, args| used.extend(args));
        }
        for block in &mut f.blocks {
            let old = std::mem::take(&mut block.insts);
            block.insts.reserve(old.len());
            for mut i in old {
                match &mut i.op {
                    Op::Call(n, args) => {
                        if let Some(values) = remove.get(&names[n]) {
                            let mut facts = values.iter();
                            args.retain(|_| !matches!(facts.next(), Some(Fact::Constant(_))));
                        }
                        if let Fact::Constant(value) = a.fact(Id(id, i.id)) {
                            if used.contains(&i.id) && f.next_value < Value::MAX {
                                let result = i.id;
                                i.id = f.next_value;
                                f.next_value += 1;
                                block.insts.push(i);
                                i = Inst {
                                    id: result,
                                    op: Op::Const(value),
                                };
                            }
                        }
                    }
                    Op::Binary(..) => {
                        if let Fact::Constant(value) = a.fact(Id(id, i.id)) {
                            i.op = Op::Const(value);
                        }
                    }
                    _ => {}
                }
                block.insts.push(i);
            }
        }
        sccp::run(f);
        cfg::dce(f);
    }

    let leaves: HashMap<_, _> = p
        .functions
        .iter()
        .enumerate()
        .filter_map(|(id, (n, f))| match a.fact(Id(id, RESULT)) {
            Fact::Constant(x) if trivial(f) => Some((n.clone(), x)),
            _ => None,
        })
        .collect();
    for (id, f) in p.functions.values_mut().enumerate() {
        for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Op::Call(n, _) = &i.op {
                if a.fact(Id(id, i.id)) == Fact::Variable {
                    continue;
                }
                if let Some(&c) = leaves.get(n) {
                    i.op = Op::Const(c);
                }
            }
        }
        cfg::dce(f);
    }
}
