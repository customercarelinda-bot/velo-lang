//! 函数级 SSA 查询。存储、并发与编译器版本隔离交给上层数据库。
//! 一个降低单元包含函数和它合成的闭包、包装器，不包含普通被调函数。
use crate::Program;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use velo_sema::{Analysis, Instance, Layout, Ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IrStage {
    Lower,
    Local,
    Inline,
    Optimize,
}

pub trait IrCache {
    /// 来自本次语义查询的稳定实例指纹，已考虑函数体、签名和语义依赖。
    /// 未提供时使用归一化后的已检查实例，若存在跨函数位置则保守地保留绝对偏移。
    fn checked_fingerprint(&self, _symbol: &str) -> Option<[u8; 32]> {
        None
    }
    fn load(&mut self, stage: IrStage, name: &str, key: [u8; 32]) -> Option<Program>;
    fn store(&mut self, stage: IrStage, name: &str, key: [u8; 32], value: &Program);
}

fn add(hash: &mut Sha256, value: &impl Serialize) {
    // 直接串行写入哈希器，不额外复制大型编译期查找表。
    bincode::serialize_into(hash, value).expect("hashing checked IR inputs");
}

struct Layouts<'a> {
    analysis: &'a Analysis,
    records: BTreeMap<String, &'a Layout>,
}

impl Layouts<'_> {
    fn visit(&mut self, ty: &Ty) {
        match ty {
            Ty::Named(_, args) => {
                let key = ty.to_string();
                if self.records.contains_key(&key) {
                    return;
                }
                if let Some(record) = self.analysis.layouts.get(&key) {
                    self.records.insert(key, record);
                    for field in record
                        .fields
                        .iter()
                        .map(|(_, t)| t)
                        .chain(record.variants.values().flatten())
                    {
                        self.visit(field);
                    }
                }
                for t in args {
                    self.visit(t);
                }
            }
            Ty::Fn(params, result) => {
                for (_, t) in params {
                    self.visit(t);
                }
                self.visit(result);
            }
            _ => {}
        }
    }
}

/// 读到的布局不只来自函数声明。逃逸分析可以改变栈 ABI，虚方法实例集合
/// 可以改变间接调用的槽号。二者都在语义检查完成之后才能确定。
pub(crate) fn lower_key(
    cache: &dyn IrCache,
    analysis: &Analysis,
    name: &str,
    f: &Instance,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    add(&mut hash, &("lower-v1", name));
    if let Some(id) = cache.checked_fingerprint(&f.symbol) {
        add(&mut hash, &(0u8, id));
    } else if let Some(relative) = f.relative_clone(f.span.start) {
        add(&mut hash, &(1u8, relative));
    } else {
        add(&mut hash, &(2u8, f));
    }
    add(
        &mut hash,
        &(
            &f.module,
            &f.hints,
            &f.owned_params,
            f.borrowed_result,
            f.inline,
            f.receiver,
            &f.external,
            &f.c_abi,
            &f.params,
            &f.result,
            &f.args,
        ),
    );
    let mut layouts = Layouts {
        analysis,
        records: BTreeMap::new(),
    };
    for ty in f
        .locals
        .iter()
        .map(|l| &l.ty)
        .chain(f.expressions.values())
        .chain(f.catches.values())
        .chain(f.params.iter().map(|(_, t)| t))
        .chain(&f.args)
        .chain(std::iter::once(&f.result))
    {
        layouts.visit(ty);
    }
    let globals: BTreeSet<_> = f.globals.values().collect();
    add(&mut hash, &globals.len());
    for id in globals {
        add(&mut hash, &(id, analysis.constants.get(id)));
    }
    // The host call signature can survive a kernel edit, but the payload
    // embedded in a dispatching function must be rebuilt.
    for id in f.plans.values().filter_map(|p| p.dispatch.as_ref()) {
        if let Some(k) = analysis.kernels.get(id) {
            add(&mut hash, &(id, &k.shader.wgsl, &k.shader.spirv));
        }
    }
    let targets: BTreeSet<_> = f
        .calls
        .values()
        .chain(f.plans.values().filter_map(|p| p.display.as_ref()))
        .collect();
    add(&mut hash, &targets.len());
    for id in targets {
        let abi = analysis.instances.get(id).map(|target| {
            for (_, t) in &target.params {
                layouts.visit(t);
            }
            // spawn / Channel / Mutex 的线程安全检查还会读取泛型实参的布局。
            for t in &target.args {
                layouts.visit(t);
            }
            layouts.visit(&target.result);
            (
                &target.params,
                &target.result,
                &target.args,
                target.receiver,
                target.hints.noarc,
                target.borrowed_result,
                &target.owned_params,
                target.is_async,
                target.is_generator,
                &target.external,
                &target.c_abi,
            )
        });
        add(&mut hash, &(id, abi));
    }
    add(&mut hash, &layouts.records);
    for record in layouts.records.values().filter(|l| l.is_class) {
        let virtuals: Vec<_> = analysis
            .instances
            .iter()
            .filter_map(|(id, method)| {
                (id.starts_with('<')
                    && method.receiver
                    && method.params.first().is_some_and(|(_, t)| t == &record.ty))
                .then_some(id)
            })
            .collect();
        add(&mut hash, &virtuals);
    }
    hash.finalize().into()
}
