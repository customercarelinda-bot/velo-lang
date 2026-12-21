//! Native-only scalar return slots for immediately propagated integer parses.
use super::*;

/// A constant-width UTF-8 slice used solely as a borrowed map key can
/// live in a reusable string slot. Disallow phi arguments (especially
/// loop-carried keys), stores, returns and calls into unknown code.
pub fn short_keys(f: &mut Function) {
    let all = || f.blocks.iter().flat_map(|bb| &bb.insts);
    if f.hints.noarc || !all().any(|i| matches!(&i.op, Op::Runtime(n,..) if n=="velo_str_slice")) {
        return;
    }
    let constants: HashMap<_, _> = all()
        .filter_map(|i| match i.op {
            Op::Const(c) => Some((i.id, c)),
            _ => None,
        })
        .collect();
    let mut keys = HashSet::new();
    let mut maps = HashSet::new();
    for i in all() {
        if let Op::Runtime(n, args, Ret::I64) = &i.op {
            match (n.as_str(), args.as_slice()) {
                ("velo_dict_new" | "velo_dict_with_capacity", [text, ..])
                    if constants.get(text) == Some(&1) =>
                {
                    maps.insert(i.id);
                }
                ("velo_str_slice", [_, a, b]) if matches!((constants.get(a),constants.get(b)),(Some(&x),Some(&y)) if x>=0 && y>=x && y-x<=24) =>
                {
                    keys.insert(i.id);
                }
                _ => {}
            }
        }
    }
    let mut borrowed = HashSet::new();
    for bb in &f.blocks {
        bb.term.edges(|_, args| {
            for v in args {
                keys.remove(v);
            }
        });
        if let Some(v) = bb.term.selector() {
            if !matches!(bb.term,Term::Branch(_,_,_,no,_) if matches!(f.blocks[no].term,Term::Unreachable))
            {
                keys.remove(&v);
            }
        }
        for i in &bb.insts {
            for (pos, v) in i.op.operands().enumerate() {
                if !keys.contains(&v) {
                    continue;
                }
                match &i.op {
                    Op::Release(_) | Op::Retain(_) => {}
                    Op::Runtime(n, a, _)
                        if pos == 1
                            && matches!(n.as_str(), "velo_dict_get" | "velo_dict_insert")
                            && maps.contains(&a[0]) =>
                    {
                        borrowed.insert(v);
                    }
                    _ => {
                        keys.remove(&v);
                    }
                }
            }
        }
    }
    keys.retain(|v| borrowed.contains(v));
    if keys.is_empty() || keys.len() > 64 || f.next_value.checked_add(keys.len() as u32).is_none() {
        return;
    }
    for bb in &mut f.blocks {
        let mut out = Vec::with_capacity(bb.insts.len());
        for mut inst in std::mem::take(&mut bb.insts) {
            match &mut inst.op {
                Op::Runtime(n, a, _) if keys.contains(&inst.id) => {
                    let slot = emit(
                        &mut out,
                        &mut f.next_value,
                        Op::Stack { size: 32, align: 8 },
                    );
                    *n = "velo_str_inline_slice".into();
                    a.push(slot);
                }
                Op::Retain(v) | Op::Release(v) if keys.contains(v) => inst.op = Op::Const(0),
                _ => {}
            }
            out.push(inst);
        }
        bb.insts = out;
    }
}

/// Match exactly the two ownership paths emitted by lower::propagate.
/// One tag load, two payload loads and two releases must be *all* uses of
/// the result, including block arguments. The Err path takes its string
/// directly instead of retaining it before destroying the record.
pub fn scalar_parse(f: &mut Function) {
    if f.hints.noarc
        || !f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op,Op::Runtime(n,..) if n=="velo_std_str_parse_int"))
    {
        return;
    }
    let cfg = Cfg::new(f);
    let mut ones = HashSet::new();
    let mut uses = HashMap::<Value, usize>::new();
    let mut count = |v| *uses.entry(v).or_default() += 1;
    for bb in &f.blocks {
        for i in &bb.insts {
            if matches!(i.op, Op::Const(1)) {
                ones.insert(i.id);
            }
            i.op.operands().for_each(&mut count);
        }
        if let Some(v) = bb.term.selector() {
            count(v)
        }
        bb.term
            .edges(|_, args| args.iter().copied().for_each(&mut count));
    }
    for &b in &cfg.rpo {
        let bb = &f.blocks[b];
        let Term::Branch(test, ok, _, err, _) = bb.term else {
            continue;
        };
        if ok == err || cfg.preds[ok] != [b] || cfg.preds[err] != [b] {
            continue;
        }
        let Some(pos) = bb.insts.iter().rposition(|i|
            matches!(&i.op,Op::Runtime(n,args,Ret::I64) if n=="velo_std_str_parse_int" && args.len()==1)) else {continue};
        let result = bb.insts[pos].id;
        if uses.get(&result) != Some(&5) {
            continue;
        }
        let Op::Runtime(_, args, _) = &bb.insts[pos].op else {
            unreachable!()
        };
        let source = args[0];
        let Some(tag) = bb
            .insts
            .iter()
            .position(|i| matches!(i.op,Op::Load(v,16,Width::I64) if v==result))
        else {
            continue;
        };
        let tag_id = bb.insts[tag].id;
        if !bb.insts.iter().any(|i| i.id == test &&
            matches!(i.op,Op::Binary(Bin::Eq,a,c) if (a==tag_id&&ones.contains(&c))||(c==tag_id&&ones.contains(&a)))) {
            continue;
        }
        let payload = |i: &Inst| matches!(i.op,Op::Load(v,24,Width::I64) if v==result);
        let drop_record = |i: &Inst| matches!(i.op,Op::Release(v) if v==result);
        if !matches!(f.blocks[ok].insts.as_slice(),[load,drop,..] if payload(load) && drop_record(drop))
            || !matches!(f.blocks[err].insts.as_slice(),[load,keep,drop,..] if payload(load) &&
                matches!(keep.op,Op::Retain(x) if x==load.id) && drop_record(drop))
        {
            continue;
        }
        if f.next_value.checked_add(3).is_none() {
            return;
        }

        // Fuse only a single-use temporary slice followed immediately by
        // parse+release. The original UTF-8 success branch remains in place.
        let slice = match cfg.preds[b].as_slice() {
            [p] if pos == 0
                && uses.get(&source) == Some(&3)
                && matches!(bb.insts.get(1).map(|i| &i.op),Some(Op::Release(v)) if *v==source)
                && matches!(f.blocks[*p].term,Term::Branch(v,yes,_,no,_) if v==source && yes==b && no!=b &&
                    matches!(f.blocks[no].term,Term::Unreachable)) =>
            {
                f.blocks[*p].insts.last().and_then(|i| match &i.op {
                    Op::Runtime(name, a, Ret::I64)
                        if name == "velo_str_slice" && i.id == source && a.len() == 3 =>
                    {
                        Some((*p, a.clone()))
                    }
                    _ => None,
                })
            }
            _ => None,
        };
        let slot = f.next_value;
        f.next_value += 1;
        let storage = Inst {
            id: slot,
            op: Op::Stack { size: 16, align: 8 },
        };
        f.blocks[b].insts[tag].op = Op::Load(slot, 0, Width::I64);
        for target in [ok, err] {
            let arm = &mut f.blocks[target].insts;
            arm[0].op = Op::Load(slot, 8, Width::I64);
            arm[1].op = Op::Const(0);
        }
        f.blocks[err].insts[2].op = Op::Const(0);
        let helper = "velo_str_try_parse_i64".to_owned();
        if let Some((p, mut a)) = slice {
            a.push(slot);
            let code = &mut f.blocks[p].insts;
            let last = code.len() - 1;
            code[last].op = Op::Runtime(helper, a, Ret::I64);
            code.insert(last, storage);
            f.blocks[b].insts[0].op = Op::Const(0);
            f.blocks[b].insts[1].op = Op::Const(0);
        } else {
            let code = &mut f.blocks[b].insts;
            let zero = f.next_value;
            f.next_value += 2;
            code[pos].op = Op::Runtime(helper, vec![source, zero, zero + 1, slot], Ret::I64);
            code.splice(
                pos..pos,
                [
                    storage,
                    Inst {
                        id: zero,
                        op: Op::Const(0),
                    },
                    Inst {
                        id: zero + 1,
                        op: Op::Runtime("velo_str_len".into(), vec![source], Ret::I64),
                    },
                ],
            );
        }
    }
}
