//! 稀疏条件常量传播。块第一次可达时扫描指令，此后仅唤醒发生变化的值的使用点。
//! 以 (源块, 后继序号) 标识边，同一分支的两条边可向同一目标传入不同的 φ 实参。
use crate::{cfg, fold};
use std::collections::{HashMap, HashSet, VecDeque};
use velo_ir::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fact {
    #[default]
    Unknown,
    Constant(i64),
    Varying,
}

impl Fact {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, x) | (x, Self::Unknown) => x,
            (a, b) if a == b => a,
            _ => Self::Varying,
        }
    }
}

#[derive(Clone, Copy)]
enum User {
    Expression(BlockId, usize),
    Selector(BlockId),
    Argument(BlockId, usize, Value),
}

enum Event {
    Enter(BlockId),
    Changed(Value),
}

struct Solver {
    facts: HashMap<Value, Fact>,
    reachable: Vec<bool>,
    edges: HashSet<(BlockId, usize)>,
    queue: VecDeque<Event>,
}

impl Solver {
    fn fact(&self, id: Value) -> Fact {
        self.facts.get(&id).copied().unwrap_or_default()
    }

    fn update(&mut self, id: Value, incoming: Fact) {
        let old = self.facts.entry(id).or_default();
        let new = old.join(incoming);
        if *old != new {
            *old = new;
            self.queue.push_back(Event::Changed(id));
        }
    }

    fn instruction(&mut self, inst: &Inst) {
        use Fact::*;
        let result = match inst.op {
            Op::Const(c) => Constant(c),
            Op::Binary(op, a, b) => match (self.fact(a), self.fact(b)) {
                (Constant(x), Constant(y)) => {
                    // 不能在此处触发陷阱，也不能自行选择浮点 NaN 的载荷。
                    fold::eval(op, x, y).map_or(Varying, Constant)
                }
                (Unknown, _) | (_, Unknown) => Unknown,
                _ => Varying,
            },
            // 后端为这些指令产生 0。可以传播结果，但必须保留副作用。
            Op::Store(..) | Op::Retain(_) | Op::Release(_) | Op::Runtime(_, _, Ret::Void) => {
                Constant(0)
            }
            _ => Varying,
        };
        self.update(inst.id, result);
    }

    fn successors(&mut self, f: &Function, src: BlockId) {
        let term = &f.blocks[src].term;
        let selector = match term.selector().map(|id| self.fact(id)) {
            Some(Fact::Unknown) => return,
            Some(Fact::Constant(c)) => Some(c),
            _ => None,
        };
        let mut arm = 0;
        term.edges(|dest, args| {
            let edge = arm;
            arm += 1;
            if selector.is_some_and(|c| selected(term, c) != edge)
                || !self.edges.insert((src, edge))
            {
                return;
            }
            if !std::mem::replace(&mut self.reachable[dest], true) {
                self.queue.push_back(Event::Enter(dest));
            }
            for (&param, &value) in f.blocks[dest].params.iter().zip(args) {
                self.update(param, self.fact(value));
            }
        });
    }

    fn solve(f: &Function) -> Self {
        let mut s = Solver {
            facts: HashMap::new(),
            reachable: vec![false; f.blocks.len()],
            edges: HashSet::new(),
            queue: VecDeque::from([Event::Enter(0)]),
        };
        s.reachable[0] = true;
        for &id in &f.blocks[0].params {
            s.facts.insert(id, Fact::Varying);
        }
        let mut users = HashMap::<Value, Vec<User>>::new();
        while let Some(event) = s.queue.pop_front() {
            match event {
                Event::Enter(b) => {
                    let bb = &f.blocks[b];
                    for (index, inst) in bb.insts.iter().enumerate() {
                        if let Op::Binary(_, x, y) = inst.op {
                            let user = User::Expression(b, index);
                            users.entry(x).or_default().push(user);
                            if x != y {
                                users.entry(y).or_default().push(user);
                            }
                        }
                        s.instruction(inst);
                    }
                    if let Some(id) = bb.term.selector() {
                        users.entry(id).or_default().push(User::Selector(b));
                    }
                    let mut arm = 0;
                    bb.term.edges(|dest, args| {
                        for (&param, &value) in f.blocks[dest].params.iter().zip(args) {
                            users
                                .entry(value)
                                .or_default()
                                .push(User::Argument(b, arm, param));
                        }
                        arm += 1;
                    });
                    s.successors(f, b);
                }
                Event::Changed(value) => {
                    let Some(readers) = users.get(&value) else {
                        continue;
                    };
                    for &user in readers {
                        match user {
                            User::Expression(b, i) => s.instruction(&f.blocks[b].insts[i]),
                            User::Selector(b) => s.successors(f, b),
                            User::Argument(b, arm, param) => {
                                if s.edges.contains(&(b, arm)) {
                                    s.update(param, s.fact(value));
                                }
                            }
                        }
                    }
                }
            }
        }
        s
    }
}

fn selected(term: &Term, c: i64) -> usize {
    match term {
        Term::Branch(..) => usize::from(c == 0),
        Term::Switch { targets, .. } => usize::try_from(c)
            .ok()
            .filter(|&i| i < targets.len())
            .unwrap_or(targets.len()),
        _ => 0,
    }
}

/// 将常量 φ 直接物化为原编号的指令，同时移除其在所有前驱边上的实参。
pub fn run(f: &mut Function) {
    if f.blocks.is_empty() {
        return;
    }
    let solution = Solver::solve(f);
    let mut keep = Vec::with_capacity(f.blocks.len());
    for block in &mut f.blocks {
        for inst in &mut block.insts {
            if matches!(inst.op, Op::Binary(..)) {
                if let Fact::Constant(n) = solution.fact(inst.id) {
                    inst.op = Op::Const(n);
                }
            }
        }
        let mut constants = vec![];
        let mut slots = vec![];
        block.params.retain(|&id| {
            if let Fact::Constant(n) = solution.fact(id) {
                constants.push(Inst {
                    id,
                    op: Op::Const(n),
                });
                slots.push(false);
                false
            } else {
                slots.push(true);
                true
            }
        });
        keep.push(slots);
        if !constants.is_empty() {
            constants.append(&mut block.insts);
            block.insts = constants;
        }
    }
    for bb in &mut f.blocks {
        bb.term.args_mut(|target, args| {
            let mut slots = keep[target].iter();
            args.retain(|_| *slots.next().unwrap());
        });
        let Some(Fact::Constant(n)) = bb.term.selector().map(|id| solution.fact(id)) else {
            continue;
        };
        let edge = selected(&bb.term, n);
        bb.term = match &mut bb.term {
            Term::Branch(_, yes, a, no, b) => {
                if edge == 0 {
                    Term::Jump(*yes, std::mem::take(a))
                } else {
                    Term::Jump(*no, std::mem::take(b))
                }
            }
            Term::Switch {
                targets, default, ..
            } => Term::Jump(targets.get(edge).copied().unwrap_or(*default), vec![]),
            _ => continue,
        };
    }
    cfg::prune(f);
}
