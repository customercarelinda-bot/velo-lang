//! 槽按降级后的符号名、块号和终结指令的边序号分配。先绑定画像再优化，
//! 因而内联和展开复制的是同一静态位置的计数，跨版本不会按机器地址误匹配。
use crate::{analysis::Cfg, verify};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use velo_ir::*;

#[cfg(test)]
mod tests;

const MAGIC: &[u8; 8] = b"VELOPGO1";
const PREFIX: usize = 8 + 32 + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema {
    pub digest: [u8; 32],
    pub slots: u32,
}

fn edges(term: &Term) -> Option<Counter> {
    match term {
        Term::Jump(..) => Some(Counter::Single),
        Term::Branch(v, ..) => Some(Counter::Branch(*v)),
        Term::Switch { index, targets, .. } => Some(Counter::Switch(*index, targets.len() as u32)),
        _ => None,
    }
}

impl Schema {
    // Debug probes add only straight-line instructions. Profiles identify the
    // same source program independently of file paths and shadow slots, but
    // sharing counts requires identical block and ordered edge numbering.
    fn checked(p: &Program, plain: Option<&Program>) -> Result<Self, String> {
        let debug = Self::new(p)?;
        let Some(plain) = plain else { return Ok(debug) };
        let schema = Self::new(plain)?;
        fn shape(term: &Term) -> Vec<BlockId> {
            let mut targets = Vec::new();
            term.edges(|target, _| targets.push(target));
            targets
        }
        if schema.slots != debug.slots
            || p.functions.len() != plain.functions.len()
            || p.functions.iter().any(|(name, f)| {
                plain.functions.get(name).is_none_or(|other| {
                    f.blocks.len() != other.blocks.len()
                        || f.blocks.iter().zip(&other.blocks).any(|(a, b)| {
                            std::mem::discriminant(&a.term) != std::mem::discriminant(&b.term)
                                || shape(&a.term) != shape(&b.term)
                        })
                })
            })
        {
            return Err("PGO: debug lowering changed control flow".into());
        }
        Ok(schema)
    }

    fn new(program: &Program) -> Result<Self, String> {
        verify(program)?;
        let mut hash = Sha256::new();
        // Program 只含排序后的函数表、顺序向量和精确整数位模式。
        write!(hash, "{program:?}").map_err(|e| e.to_string())?;
        let mut slots = 0u64;
        for f in program.functions.values() {
            let mut extra = 0u64;
            for b in &f.blocks {
                if b.insts.iter().any(|i| matches!(i.op, Op::Count(..))) {
                    return Err("PGO: program already instrumented".into());
                }
                let edge = edges(&b.term);
                extra += 1 + u64::from(edge.is_some());
                slots += 1 + edge.map_or(0, Counter::slots);
            }
            if extra + u64::from(f.next_value) > u64::from(u32::MAX) {
                return Err("PGO: SSA value space exhausted".into());
            }
        }
        if slots > (i32::MAX as u64 - 32) / 8 {
            return Err("PGO: too many counters".into());
        }
        Ok(Self {
            digest: hash.finalize().into(),
            slots: slots as u32,
        })
    }

    fn decode(self, input: impl Read) -> Result<Vec<u64>, String> {
        // 大小由本次编译计划决定，不信任画像文件中的长度字段。
        let expected = PREFIX + self.slots as usize * 8 + 32;
        let mut data = Vec::new();
        input
            .take(expected as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() != expected
            || &data[..8] != MAGIC
            || data[40..48] != u64::from(self.slots).to_le_bytes()
        {
            return Err("PGO 画像长度、版本或程序不匹配 / incompatible profile".into());
        }
        let (body, hash) = data.split_at(expected - 32);
        if Sha256::digest(body)[..] != *hash {
            return Err("PGO 画像校验失败 / corrupt profile".into());
        }
        if data[8..40] != self.digest {
            return Err("PGO 画像对应不同的程序 / program fingerprint mismatch".into());
        }
        Ok(body[PREFIX..]
            .chunks_exact(8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
            .collect())
    }
}

/// 不拆临界边。分支和跳转表在终结指令之前按同一个选择值只增量一次。
pub fn instrument(p: &mut Program) -> Result<Schema, String> {
    instrument_with_baseline(p, None)
}
pub fn instrument_with_baseline(
    p: &mut Program,
    plain: Option<&Program>,
) -> Result<Schema, String> {
    let schema = Schema::checked(p, plain)?;
    let mut slot = 0;
    for f in p.functions.values_mut() {
        for b in &mut f.blocks {
            let mut count = |counter: Counter| {
                let inst = Inst {
                    id: f.next_value,
                    op: Op::Count(slot, counter),
                };
                f.next_value += 1;
                slot += counter.slots() as u32;
                inst
            };
            b.insts.insert(0, count(Counter::Single));
            if let Some(edge) = edges(&b.term) {
                b.insts.push(count(edge));
            }
        }
    }
    debug_assert_eq!(slot, schema.slots);
    verify(p)?;
    Ok(schema)
}

/// 热度跟随符号传播，不依赖后续 Pass 重排后的块号。
#[derive(Debug, Default)]
pub struct Feedback {
    pub hot: BTreeSet<String>,
    pub cold_blocks: usize,
    pub edge_slots: usize,
    pub block_slots: usize,
}

pub fn apply(p: &mut Program, reader: impl Read) -> Result<Feedback, String> {
    apply_with_baseline(p, reader, None)
}
pub fn apply_with_baseline(
    p: &mut Program,
    reader: impl Read,
    plain: Option<&Program>,
) -> Result<Feedback, String> {
    let counts = Schema::checked(p, plain)?.decode(reader)?;
    let mut feedback = Feedback::default();
    let mut slot = 0;
    for (name, f) in &mut p.functions {
        let cfg = Cfg::new(f);
        let entry = counts[slot];
        if entry == 0 && name != "main" {
            f.hints.cold = true;
        }
        if entry >= 16 && !f.hints.cold {
            feedback.hot.insert(name.clone());
        }
        let mut cold = vec![false; f.blocks.len()];
        for (id, b) in f.blocks.iter().enumerate() {
            let visits = counts[slot];
            slot += 1;
            feedback.block_slots += 1;
            if id != 0 && (visits == 0 || visits <= entry / 32) {
                cold[id] = true;
            }
            let Some(counter) = edges(&b.term) else {
                continue;
            };
            let n = counter.slots() as usize;
            let hits = &counts[slot..slot + n];
            slot += n;
            feedback.edge_slots += n;
            if n < 2 {
                continue;
            }
            // 平行边可能指向同一目标。先合并，再为没有其它来源的冷臂打标。
            let mut by_target = std::collections::BTreeMap::<BlockId, u64>::new();
            let mut arm = 0;
            b.term.edges(|target, _| {
                let total = by_target.entry(target).or_default();
                *total = total.saturating_add(hits[arm]);
                arm += 1;
            });
            for (target, taken) in by_target {
                if cfg.preds[target] == [id] && visits >= 8 && taken <= visits / 4 {
                    cold[target] = true;
                }
            }
        }
        for (b, mark) in f.blocks.iter_mut().zip(cold) {
            b.cold |= mark;
            feedback.cold_blocks += usize::from(b.cold);
        }
    }
    verify(p)?;
    Ok(feedback)
}
