//! Sparse sign facts used by native integer division and shift selection.
use super::*;

/// A checked add/multiply of nonnegative operands either stays nonnegative
/// or traps. Start from unknown inputs and propagate possible negative signs
/// through ALL predecessors, including every backedge. This also proves
/// nested recurrences whose stride is another positive induction variable.
#[derive(Default)]
pub struct IntegerFacts {
    pub positive_divisors: HashSet<Value>,
    pub nonnegative: HashSet<Value>,
    pub valid_shifts: HashSet<Value>,
}

pub fn integer_facts(f: &Function) -> IntegerFacts {
    use Bin::*;
    let all = || f.blocks.iter().flat_map(|bb| &bb.insts);
    let mut facts = IntegerFacts::default();
    if !all().any(|i| {
        matches!(i.op, Op::Binary(Div | Rem | UDiv | URem, ..))
            || matches!(&i.op,Op::Runtime(n,..) if n=="velo_std_shl" || n=="velo_std_shr")
    }) {
        return facts;
    }
    let mut users = HashMap::<Value, Vec<Value>>::new();
    let mut pending = f.blocks[0].params.clone();
    let mut small = HashSet::new();
    for (b, bb) in f.blocks.iter().enumerate() {
        if b != 0 {
            facts.nonnegative.extend(&bb.params);
        }
        bb.term.edges(|to, args| {
            for (&v, &p) in args.iter().zip(&f.blocks[to].params) {
                users.entry(v).or_default().push(p);
            }
        });
        for inst in &bb.insts {
            let id = inst.id;
            match inst.op {
                Op::Const(n) if n >= 0 => {
                    if n > 0 {
                        facts.positive_divisors.insert(id);
                    }
                    if n < 64 {
                        facts.valid_shifts.insert(id);
                    }
                    if (1..=64).contains(&n) {
                        small.insert(id);
                    }
                }
                Op::Binary(Mul, x, y) if x == y => {}
                Op::Binary(Add | Mul | Div | Rem, x, y) => {
                    users.entry(x).or_default().push(id);
                    users.entry(y).or_default().push(id);
                }
                Op::Binary(Eq | Ne | Lt | Le | Gt | Ge | Ult | Ule | Ugt | Uge, ..) => {}
                _ => {
                    pending.push(id);
                    continue;
                }
            }
            facts.nonnegative.insert(id);
        }
    }
    while let Some(value) = pending.pop() {
        if let Some(deps) = users.remove(&value) {
            for dep in deps {
                if facts.nonnegative.remove(&dep) {
                    pending.push(dep);
                }
            }
        }
    }
    for inst in all() {
        match inst.op {
            Op::Binary(URem, _, d) if small.contains(&d) => {
                facts.valid_shifts.insert(inst.id);
            }
            Op::Binary(Rem, x, d) if small.contains(&d) && facts.nonnegative.contains(&x) => {
                facts.valid_shifts.insert(inst.id);
            }
            _ => {}
        }
    }
    facts
}
