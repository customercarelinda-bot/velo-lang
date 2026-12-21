//! Put non-escaping scanner tokens into lexical slots. Long tokens still
//! own a heap payload, so every control-flow path must run their destructor.
use super::*;

/// Reaching a block with two different lifetime states is ambiguous.
/// Reject a token passed to another function, stored, kept in a phi, or
/// whose destruction cannot be balanced across loop backedges.
fn local(f: &Function, token: Value) -> bool {
    let mut entry = vec![None; f.blocks.len()];
    let mut work = vec![(0, false)];
    while let Some((index, mut live)) = work.pop() {
        if let Some(old) = entry[index] {
            if live != old {
                return false;
            }
            continue;
        }
        entry[index] = Some(live);
        let bb = &f.blocks[index];
        for i in &bb.insts {
            if i.id == token {
                if live {
                    return false;
                }
                live = true;
            }
            for (pos, id) in i.op.operands().enumerate() {
                if id != token {
                    continue;
                }
                if !live || pos != 0 {
                    return false;
                }
                match &i.op {
                    Op::Release(_) => live = false,
                    Op::Runtime(n, ..)
                        if matches!(
                            n.as_str(),
                            "velo_str_len"
                                | "velo_str_slice"
                                | "velo_str_inline_slice"
                                | "velo_str_try_parse_i64"
                        ) => {}
                    _ => return false,
                }
            }
        }
        if bb.term.selector() == Some(token) || live && matches!(bb.term, Term::Return(_)) {
            return false;
        }
        let mut passed = false;
        bb.term.edges(|to, args| {
            passed |= args.contains(&token);
            work.push((to, live));
        });
        if passed {
            return false;
        }
    }
    true
}

pub fn token_slots(f: &mut Function) {
    if f.hints.noarc {
        return;
    }
    let mut tokens = BTreeMap::new();
    let mut next = f.next_value;
    for i in f
        .blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter(|i| {
            matches!(&i.op,
        Op::Runtime(n,a,Ret::I64) if n=="velo_std_input_token"&&a.is_empty())
        })
        .take(16)
    {
        if local(f, i.id) {
            tokens.insert(i.id, next);
            let Some(fresh) = next.checked_add(1) else {
                return;
            };
            next = fresh;
        }
    }
    if tokens.is_empty() {
        return;
    }
    f.next_value = next;
    for bb in &mut f.blocks {
        let mut out = Vec::with_capacity(bb.insts.len());
        for mut i in std::mem::take(&mut bb.insts) {
            match &i.op {
                Op::Runtime(..) if tokens.contains_key(&i.id) => {
                    let slot = i.id;
                    i.op = Op::Stack { size: 32, align: 8 };
                    out.push(i);
                    out.push(Inst {
                        id: tokens[&slot],
                        op: Op::Runtime("velo_input_token_into".into(), vec![slot], Ret::I64),
                    });
                    continue;
                }
                Op::Runtime(n, a, _)
                    if n == "velo_str_len" && a.len() == 1 && tokens.contains_key(&a[0]) =>
                {
                    let len = tokens[&a[0]];
                    i.op = Op::Binary(Bin::Or, len, len);
                }
                Op::Release(id) if tokens.contains_key(id) => {
                    i.op = Op::Runtime("velo_token_drop".into(), vec![*id], Ret::Void);
                }
                _ => {}
            }
            out.push(i);
        }
        bb.insts = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{block, function};
    use Op::*;
    use Term::*;

    #[test]
    fn input_slot_checks_both_sides_of_branch_and_lifetime() {
        for (other, valid) in [
            (Release(0), true),
            (Const(0), false),
            (Retain(0), false),
            (Call("unknown".into(), vec![0]), false),
        ] {
            let mut f = function(vec![
                block(
                    &[],
                    [
                        (0, Runtime("velo_std_input_token".into(), vec![], Ret::I64)),
                        (1, Runtime("velo_str_len".into(), vec![0], Ret::I64)),
                    ],
                    Branch(1, 1, vec![], 2, vec![]),
                ),
                block(&[], [(2, Release(0))], Return(1)),
                block(&[], [(3, other)], Return(1)),
            ]);
            token_slots(&mut f);
            assert_eq!(matches!(f.blocks[0].insts[0].op, Stack { .. }), valid);
            if valid {
                assert_eq!(
                    f.blocks
                        .iter()
                        .flat_map(|b| &b.insts)
                        .filter(|i| matches!(&i.op,Runtime(n,..) if n=="velo_token_drop"))
                        .count(),
                    2
                );
            }
        }
    }
}
