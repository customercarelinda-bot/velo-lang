//! 常量按目标的 64 位语义求值。整数溢出、除零保留到原执行点触发陷阱。
//! 不对浮点数套用实数恒等式，确保 NaN 和负零遵循 IEEE 754。
use super::*;
use Bin::*;

pub(crate) fn eval(op: Bin, a: i64, b: i64) -> Option<i64> {
    let (u, v) = (a as u64, b as u64);
    let (x, y) = (f64::from_bits(u), f64::from_bits(v));
    // 算术 NaN 的位模式与目标相关，不在宿主机上替目标挑选其载荷。
    let float = |r: f64| (!r.is_nan()).then_some(r.to_bits() as i64);
    Some(match op {
        Add => a.checked_add(b)?,
        Sub => a.checked_sub(b)?,
        Mul => a.checked_mul(b)?,
        Div => a.checked_div(b)?,
        Rem => a.checked_rem(b)?,
        UAdd => u.checked_add(v)? as i64,
        USub => u.checked_sub(v)? as i64,
        UMul => u.checked_mul(v)? as i64,
        UDiv => u.checked_div(v)? as i64,
        URem => u.checked_rem(v)? as i64,
        Eq => i64::from(a == b),
        Ne => i64::from(a != b),
        Lt => i64::from(a < b),
        Le => i64::from(a <= b),
        Gt => i64::from(a > b),
        Ge => i64::from(a >= b),
        Ult => i64::from(u < v),
        Ule => i64::from(u <= v),
        Ugt => i64::from(u > v),
        Uge => i64::from(u >= v),
        And => a & b,
        Or => a | b,
        FAdd => float(x + y)?,
        FSub => float(x - y)?,
        FMul => float(x * y)?,
        FDiv => float(x / y)?,
        FEq => i64::from(x == y),
        FNe => i64::from(x != y),
        FLt => i64::from(x < y),
        FLe => i64::from(x <= y),
        FGt => i64::from(x > y),
        FGe => i64::from(x >= y),
    })
}

enum Replacement {
    Constant(i64),
    Alias(Value),
}

fn reduce(op: Bin, a: Value, b: Value, known: &HashMap<Value, i64>) -> Option<Replacement> {
    use Replacement::*;
    let (x, y) = (known.get(&a).copied(), known.get(&b).copied());
    Some(match (op, x, y) {
        (_, Some(x), Some(y)) => Constant(eval(op, x, y)?),
        (Add | UAdd | Sub | USub | Or, _, Some(0))
        | (Mul | UMul | Div | UDiv, _, Some(1))
        | (And, _, Some(-1)) => Alias(a),
        (Add | UAdd | Or, Some(0), _) | (Mul | UMul, Some(1), _) | (And, Some(-1), _) => Alias(b),
        (Mul | UMul | And, Some(0), _)
        | (Mul | UMul | And, _, Some(0))
        | (Rem | URem, _, Some(1)) => Constant(0),
        (Or, Some(-1), _) | (Or, _, Some(-1)) => Constant(-1),
        (Sub | USub | Ne | Lt | Gt | Ult | Ugt, _, _) if a == b => Constant(0),
        (Eq | Le | Ge | Ule | Uge, _, _) if a == b => Constant(1),
        (And | Or, _, _) if a == b => Alias(a),
        _ => return None,
    })
}

fn branch(term: &mut Term, known: &HashMap<Value, i64>) -> bool {
    *term = match term {
        Term::Branch(cond, a, yes, b, no) => {
            if *a == *b && yes == no {
                Term::Jump(*a, std::mem::take(yes))
            } else if let Some(&c) = known.get(cond) {
                if c != 0 {
                    Term::Jump(*a, std::mem::take(yes))
                } else {
                    Term::Jump(*b, std::mem::take(no))
                }
            } else {
                return false;
            }
        }
        Term::Switch {
            index,
            targets,
            default,
        } => {
            if targets.iter().all(|t| t == default) {
                Term::Jump(*default, vec![])
            } else if let Some(&key) = known.get(index) {
                let dest = usize::try_from(key)
                    .ok()
                    .and_then(|i| targets.get(i))
                    .copied()
                    .unwrap_or(*default);
                Term::Jump(dest, vec![])
            } else {
                return false;
            }
        }
        _ => return false,
    };
    true
}

pub(super) fn simplify(f: &mut Function) -> bool {
    let mut known = HashMap::new();
    let mut aliases = HashMap::new();
    let mut addresses = HashMap::new();
    let mut changed = false;
    // φ 的所有非自环输入都是同一常量时也可传播。未知的回边不能被忽略。
    let sources = cfg::incoming(f);
    for index in cfg::rpo(f) {
        let block = &mut f.blocks[index];
        for param in &block.params {
            let Some(args) = sources.get(param) else {
                continue;
            };
            if let Some(&c) = known.get(&args[0]) {
                if args.iter().all(|a| known.get(a) == Some(&c)) {
                    known.insert(*param, c);
                }
            }
        }
        block.insts.retain_mut(|inst| {
            inst.op.rename(&aliases);
            match &inst.op {
                Op::Const(n) => {
                    known.insert(inst.id, *n);
                }
                Op::Binary(op, a, b) => match reduce(*op, *a, *b, &known) {
                    Some(Replacement::Alias(id)) => {
                        aliases.insert(inst.id, id);
                        return false;
                    }
                    Some(Replacement::Constant(value)) => {
                        inst.op = Op::Const(value);
                        known.insert(inst.id, value);
                    }
                    _ => {}
                },
                Op::FuncAddr(name) => {
                    addresses.insert(inst.id, name.clone());
                }
                Op::Indirect(addr, args) => {
                    if let Some(name) = addresses.get(addr) {
                        inst.op = Op::Call(name.clone(), args.clone());
                    }
                }
                _ => {}
            }
            true
        });
        block.term.rename(&aliases);
        changed |= branch(&mut block.term, &known);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_rules_match_runtime() {
        assert_eq!(eval(Div, -7, 2), Some(-3));
        assert_eq!(eval(Rem, -7, 2), Some(-1));
        assert_eq!(eval(Add, i64::MAX, 1), None);
        assert_eq!(eval(Sub, i64::MIN, 1), None);
        assert_eq!(eval(Mul, i64::MIN, -1), None);
        for op in [Div, Rem] {
            assert_eq!(eval(op, i64::MIN, -1), None);
            assert_eq!(eval(op, 0, 0), None);
        }
    }

    #[test]
    fn unsigned_folding_uses_all_64_bits() {
        assert_eq!(eval(UMul, i64::MAX, 2), Some(-2));
        assert_eq!(eval(Ult, -1, 0), Some(0));
        assert_eq!(eval(Ugt, -1, 1), Some(1));
        assert_eq!(eval(UDiv, -1, 2), Some(i64::MAX));
        assert_eq!(eval(URem, -1, 2), Some(1));
        for (op, x, y) in [
            (UAdd, -1, 1),
            (USub, 0, 1),
            (UMul, -1, 2),
            (UDiv, -1, 0),
            (URem, 3, 0),
        ] {
            assert_eq!(eval(op, x, y), None);
        }
    }

    #[test]
    fn float_folding_keeps_signed_zero_and_nan_comparisons() {
        let bits = |n: f64| n.to_bits() as i64;
        assert_eq!(eval(FMul, bits(-0.), bits(3.)), Some(bits(-0.)));
        assert_eq!(
            eval(FDiv, bits(-1.), bits(0.)),
            Some(bits(f64::NEG_INFINITY))
        );
        assert_eq!(eval(FEq, bits(-0.), bits(0.)), Some(1));
        let nan = bits(f64::NAN);
        assert_eq!(eval(FEq, nan, nan), Some(0));
        assert_eq!(eval(FNe, nan, nan), Some(1));
        for op in [FLt, FLe, FGt, FGe] {
            assert_eq!(eval(op, nan, bits(2.)), Some(0));
        }
        assert!(reduce(FEq, 1, 1, &HashMap::new()).is_none());
        assert!(reduce(FMul, 1, 2, &HashMap::from([(2, bits(0.))])).is_none());
    }
}
