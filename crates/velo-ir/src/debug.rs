//! Common metadata for native symbol writers and live statement snapshots.
//! A debug local's slot is a word index in a fixed, frame-local shadow area.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcePoint {
    pub path: String,
    pub line: u32,
    pub column: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugPoint {
    /// The statement can suspend while a child frame is running.
    pub may_call: bool,
    pub function: String,
    pub location: SourcePoint,
    pub declaration: SourcePoint,
    pub scopes: Vec<usize>,
    pub locals: Vec<DebugLocal>,
    pub types: BTreeMap<String, DebugType>,
}

/// Compute whether a call can occur between this statement and the next
/// source stop. A loop that only changes scalars needs no display trees on
/// its unobserved iterations. Work backwards from calls to the nearest points.
pub(crate) fn mark_callers(f: &mut crate::Function) {
    use crate::Op;
    use std::collections::BTreeSet;
    let mut preds = vec![vec![]; f.blocks.len()];
    let mut pending = Vec::new();
    let mut points = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for (index, block) in f.blocks.iter().enumerate() {
        block.term.edges(|next, _| preds[next].push(index));
        let mut need = false;
        for i in block.insts.iter().rev() {
            match &i.op {
                Op::Call(..) | Op::Indirect(..) | Op::Release(..) => need = true,
                Op::Runtime(n, args, _) if n == "velo_debug_point" => {
                    if need {
                        points.insert(args[0]);
                    }
                    need = false;
                }
                Op::Runtime(n, ..) if n.starts_with("velo_std_") || n.starts_with("velo_game_") => {
                    need = true
                }
                _ => {}
            }
        }
        if need {
            pending.push(index);
        }
    }
    while let Some(b) = pending.pop() {
        for &parent in &preds[b] {
            if !visited.insert(parent) {
                continue;
            }
            if let Some(metadata) = f.blocks[parent]
                .insts
                .iter()
                .rev()
                .find_map(|i| match &i.op {
                    Op::Runtime(n, args, _) if n == "velo_debug_point" => Some(args[0]),
                    _ => None,
                })
            {
                points.insert(metadata);
            } else {
                pending.push(parent);
            }
        }
    }
    for block in &mut f.blocks {
        let mut lengths = BTreeMap::new();
        for i in &block.insts {
            if let Op::Runtime(name, args, _) = &i.op {
                if name == "velo_debug_point" && points.contains(&args[0]) {
                    lengths.insert(args[0], args[1]);
                }
            }
        }
        let mut sizes = BTreeMap::new();
        for i in &mut block.insts {
            if let (Op::Data(bytes), Some(id)) = (&mut i.op, lengths.get(&i.id)) {
                let mut point = DebugPoint::decode(bytes).expect("freshly emitted debug point");
                point.may_call = true;
                *bytes = serde_json::to_vec(&point).unwrap();
                sizes.insert(*id, bytes.len() as i64);
            }
            if let Some(len) = sizes.get(&i.id) {
                i.op = Op::Const(*len);
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugLocal {
    pub name: String,
    pub ty: String,
    pub slot: u32,
    pub scope: usize,
    pub parameter: bool,
    pub declaration: SourcePoint,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugType {
    pub size: u32,
    pub fields: Vec<DebugField>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugField {
    pub name: String,
    pub ty: String,
    pub offset: u32,
    pub inline: bool,
}

impl DebugPoint {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

/// Insert probes after optimization so that the measured call tree represents
/// the actual machine-code functions. ID order matches Program::functions.
pub fn instrument_calls(program: &mut crate::Program) {
    use crate::{Inst, Op, Ret, Term};
    for (index, f) in program.functions.values_mut().enumerate() {
        let id = f.next_value;
        f.next_value += 2;
        f.blocks[0].insts.splice(
            ..0,
            [
                Inst {
                    id,
                    op: Op::Const(index as i64),
                },
                Inst {
                    id: id + 1,
                    op: Op::Runtime("velo_profiler_enter".into(), vec![id], Ret::Void),
                },
            ],
        );
        for block in &mut f.blocks {
            if matches!(block.term, Term::Return(_)) {
                block.insts.push(Inst {
                    id: f.next_value,
                    op: Op::Runtime("velo_profiler_exit".into(), vec![], Ret::Void),
                });
                f.next_value += 1;
            }
        }
    }
}
