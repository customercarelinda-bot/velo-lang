//! Replace the checked scalar update diamond with a single hash lookup.
//! This requires a fresh, private result slot, identical keys and deltas,
//! no extra work in either arm and identical continuation arguments.
use super::*;
use Op::*;

pub fn aggregate(f: &mut Function) {
    let all = || f.blocks.iter().flat_map(|b| &b.insts);
    if f.hints.noarc || !all().any(|i| matches!(&i.op,Runtime(n,..) if n=="velo_dict_get")) {
        return;
    }
    let zeros: HashSet<_> = all()
        .filter_map(|i| matches!(i.op, Const(0)).then_some(i.id))
        .collect();
    let scalar: HashSet<_> = all()
        .filter_map(|i| match &i.op {
            Runtime(n, a, Ret::I64)
                if matches!(n.as_str(), "velo_dict_new" | "velo_dict_with_capacity")
                    && a.get(1).is_some_and(|v| zeros.contains(v)) =>
            {
                Some(i.id)
            }
            _ => None,
        })
        .collect();
    if scalar.is_empty() {
        return;
    }
    let cfg = Cfg::new(f);
    let mut uses = HashMap::<Value, usize>::new();
    for bb in &f.blocks {
        let mut count = |v| *uses.entry(v).or_default() += 1;
        for i in &bb.insts {
            i.op.operands().for_each(&mut count);
        }
        if let Some(x) = bb.term.selector() {
            count(x);
        }
        bb.term.edges(|_, a| a.iter().copied().for_each(&mut count));
    }
    let once = |x| uses.get(&x) == Some(&1);
    let mut replacements = Vec::new();
    for &b in &cfg.rpo {
        let bb = &f.blocks[b];
        let Term::Branch(test, miss, _, hit, _) = bb.term else {
            continue;
        };
        if hit == miss || cfg.preds[hit] != [b] || cfg.preds[miss] != [b] || !once(test) {
            continue;
        }
        let [.., slot, get] = bb.insts.as_slice() else {
            continue;
        };
        let Runtime(name, args, Ret::I32) = &get.op else {
            continue;
        };
        let &[map, key, out] = args.as_slice() else {
            continue;
        };
        if name != "velo_dict_get"
            || get.id != test
            || !scalar.contains(&map)
            || slot.id != out
            || !matches!(slot.op, Stack { size: 8, align: 8 })
            || uses.get(&out) != Some(&2)
        {
            continue;
        }
        let (yes, no) = (&f.blocks[hit], &f.blocks[miss]);
        if !yes.params.is_empty()
            || !no.params.is_empty()
            || !matches!(yes.term, Term::Jump(..))
            || yes.term != no.term
        {
            continue;
        }
        let [load, add, store] = yes.insts.as_slice() else {
            continue;
        };
        let [insert] = no.insts.as_slice() else {
            continue;
        };
        if !matches!(load.op,Load(x,0,Width::I64) if x==out)
            || !once(load.id)
            || !once(add.id)
            || uses.contains_key(&store.id)
            || uses.contains_key(&insert.id)
        {
            continue;
        }
        let Binary(Bin::Add, x, y) = add.op else {
            continue;
        };
        let delta = if x == load.id {
            y
        } else if y == load.id {
            x
        } else {
            continue;
        };
        let writes = |i: &Inst, v| {
            matches!(&i.op,Runtime(n,a,Ret::I32)
            if n=="velo_dict_insert" && a.as_slice()==[map,key,v])
        };
        if writes(store, add.id) && writes(insert, delta) {
            replacements.push((b, yes.term.clone(), vec![map, key, delta]));
        }
    }
    if !replacements.is_empty() {
        for (b, term, args) in replacements {
            let bb = &mut f.blocks[b];
            bb.insts.last_mut().unwrap().op = Runtime("velo_dict_add_i64".into(), args, Ret::I32);
            bb.term = term;
        }
        crate::cfg::prune(f);
        crate::cfg::dce(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{block, main, run};
    use Term::*;
    fn program(key: Value) -> Program {
        let runtime = |name: &str, a| Runtime(name.into(), a, Ret::I32);
        main(vec![
            block(
                &[],
                [
                    (0, Const(0)),
                    (1, Const(3)),
                    (2, Const(8)),
                    (3, Const(-2)),
                    (4, Runtime("velo_dict_new".into(), vec![0, 0], Ret::I64)),
                    (5, runtime("velo_dict_insert", vec![4, 1, 2])),
                    (6, Stack { size: 8, align: 8 }),
                    (7, runtime("velo_dict_get", vec![4, key, 6])),
                ],
                Branch(7, 1, vec![], 2, vec![]),
            ),
            block(
                &[],
                [(8, runtime("velo_dict_insert", vec![4, key, 3]))],
                Jump(3, vec![]),
            ),
            block(
                &[],
                [
                    (9, Load(6, 0, Width::I64)),
                    (10, Binary(Bin::Add, 9, 3)),
                    (11, runtime("velo_dict_insert", vec![4, key, 10])),
                ],
                Jump(3, vec![]),
            ),
            block(
                &[],
                [
                    (12, Stack { size: 8, align: 8 }),
                    (13, runtime("velo_dict_get", vec![4, key, 12])),
                    (14, Load(12, 0, Width::I64)),
                    (15, Release(4)),
                ],
                Return(14),
            ),
        ])
    }
    #[test]
    fn update_and_insert_agree_with_unfused_code() {
        for (key, expected) in [(1, 6), (2, -2)] {
            let mut p = program(key);
            assert_eq!(run(&p), expected);
            aggregate(p.functions.get_mut("main").unwrap());
            crate::verify(&p).unwrap();
            assert_eq!(p.functions["main"].blocks.len(), 2);
            assert_eq!(run(&p), expected);
        }
    }
    #[test]
    fn different_default_or_insert_key_must_preserve_branch() {
        for args in [vec![4, 1, 2], vec![4, 2, 3]] {
            let mut p = program(1);
            let f = p.functions.get_mut("main").unwrap();
            f.blocks[1].insts[0].op = Runtime("velo_dict_insert".into(), args, Ret::I32);
            aggregate(f);
            assert_eq!(f.blocks.len(), 4);
        }
    }
}
