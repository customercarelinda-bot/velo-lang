//! 内联前后的函数内 Pass 独立缓存。全程序分析只决定本轮的内联计划，
//! 直接调用未展开时，被调函数体不参与调用者的优化键。
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn fingerprint(input: &impl serde::Serialize) -> [u8; 32] {
    let mut hash = Sha256::new();
    bincode::serialize_into(&mut hash, input).expect("hashing SSA inputs");
    hash.finalize().into()
}

pub(super) fn load(
    cache: &mut dyn IrCache,
    stage: IrStage,
    name: &str,
    key: [u8; 32],
) -> Option<Function> {
    let mut unit = cache.load(stage, name, key)?;
    if unit.functions.len() != 1 {
        return None;
    }
    unit.functions.remove(name)
}

pub(super) fn store(
    cache: &mut dyn IrCache,
    stage: IrStage,
    name: &str,
    key: [u8; 32],
    f: &mut Function,
) {
    let mut unit = Program::default();
    unit.functions.insert(name.to_owned(), std::mem::take(f));
    cache.store(stage, name, key, &unit);
    *f = unit.functions.remove(name).unwrap();
}

fn segment(
    p: &mut Program,
    passes: &[Pass],
    stage: IrStage,
    verify_each: bool,
    cache: &mut dyn IrCache,
) -> Result<(), String> {
    let mut pending = vec![];
    for (name, f) in &mut p.functions {
        let key = fingerprint(&("ssa29.2", stage, passes, name, &*f));
        if let Some(hit) = load(cache, stage, name, key) {
            *f = hit;
        } else {
            pending.push((name.clone(), key));
        }
    }
    if pending.is_empty() {
        return verify(p);
    }
    // 函数内 Pass 不改变 ABI，缓存命中和新编译的函数可以一起接受全局 SSA 验证。
    for pass in passes {
        for (name, _) in &pending {
            pass.local(name, p.functions.get_mut(name).unwrap());
        }
        if verify_each {
            pass.check(p)?;
        }
    }
    verify(p)?;
    for (name, key) in pending {
        store(
            cache,
            stage,
            &name,
            key,
            p.functions.get_mut(&name).unwrap(),
        );
    }
    Ok(())
}

/// 使用和批量编译相同的 Pass 顺序、内联预算与验证规则。启用 LTO 时，
/// 常量传播、字段压缩及死函数删除共同依赖整个程序，缓存完整链接单元。
pub fn optimize_incremental(
    p: &mut Program,
    level: OptLevel,
    options: Options,
    feedback: Option<&pgo::Feedback>,
    cache: &mut dyn IrCache,
) -> Result<(), String> {
    verify(p)?;
    if options.lto {
        let key = fingerprint(&(level, options, feedback.map(|x| &x.hot), &*p));
        if let Some(hit) = cache.load(IrStage::Optimize, "<lto>", key) {
            verify(&hit)?;
            *p = hit;
        } else {
            optimize_with_feedback(p, level, options, feedback)?;
            cache.store(IrStage::Optimize, "<lto>", key, p);
        }
        return Ok(());
    }
    let verify_each = cfg!(any(test, debug_assertions)) || options.verify_each;
    let passes = pipeline(level, options);
    let mut rest = passes.as_slice();
    if let Some(i) = passes
        .iter()
        .position(|pass| matches!(pass, Pass::Inline(_)))
    {
        segment(p, &passes[..i], IrStage::Local, verify_each, cache)?;
        inline::run(p, level, false, feedback, Some(cache))?;
        if verify_each {
            passes[i].check(p)?;
        }
        rest = &passes[i + 1..];
    }
    segment(p, rest, IrStage::Optimize, verify_each, cache)
}
