//! 函数检查是纯查询，但单态化工作队列、布局和 self 可写性反馈依赖于它。
//! 一个命中也要重放这些请求。只记住上次真正被插入集合的元素会丢掉共享依赖。
use super::*;
use sha2::{Digest, Sha256};
use std::{cell::OnceCell, sync::Arc};

type Hash = [u8; 32];

/// 泛型模板或具体实例、完全限定的特化符号。
type Key = (bool, String);

/// 可序列化的快照。多个编辑版本可以共享不变的实例。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FunctionCache {
    // self 可变性求不动点时，只有读取了不同接口的函数才需要多个版本。
    entries: BTreeMap<Key, Vec<Arc<Memo>>>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct CheckStats {
    pub hits: BTreeSet<String>,
    pub misses: BTreeSet<String>,
    pub dependencies: BTreeMap<String, BTreeSet<String>>,
    pub fingerprints: BTreeMap<String, Hash>,
    pub interfaces: BTreeMap<String, Hash>,
}

/// 与 analyze_package 输入一致。仅保留本次可达的查询，错误函数不会写入缓存。
pub fn analyze_incremental(
    module: &Module,
    modules: &[(usize, String)],
    cache: &mut FunctionCache,
) -> (Analysis, CheckStats) {
    query(module, modules, cache, None)
}

/// 按需检查指定的非泛型入口。包级声明和编译期初始化仍共享，函数体沿
/// 调用、函数值、析构和单态化边入队。未访问的缓存供后续根查询复用。
pub fn analyze_from(
    module: &Module,
    modules: &[(usize, String)],
    cache: &mut FunctionCache,
    root: &str,
) -> (Analysis, CheckStats) {
    query(module, modules, cache, Some(root.to_owned()))
}

fn query(
    module: &Module,
    modules: &[(usize, String)],
    cache: &mut FunctionCache,
    root: Option<String>,
) -> (Analysis, CheckStats) {
    let mut queries = Queries {
        previous: std::mem::take(cache),
        root,
        ..Default::default()
    };
    let result = analyze_using(module, modules, Some(&mut queries));
    if queries.root.is_some() {
        queries.previous.entries.extend(queries.next.entries);
        *cache = queries.previous;
    } else {
        *cache = queries.next;
    }
    (result, queries.stats)
}

#[derive(Debug, Serialize, Deserialize)]
struct Memo {
    base: usize,
    fingerprint: Hash,
    tentative: bool,
    trace: Trace,
    instances: Vec<Instance>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Request {
    Layout(Ty),
    Instance(String, Vec<Ty>, usize),
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Trace {
    pub deps: BTreeSet<String>,
    ctfe: BTreeSet<String>,
    pub writes: BTreeSet<usize>,
    pub required: BTreeMap<usize, Ty>,
    pub instances: BTreeSet<String>,
    requests: Vec<Request>,
}

impl Trace {
    pub fn enqueue(&mut self, id: &str, args: &[Ty], depth: usize) {
        self.deps.insert(id.into());
        self.requests
            .push(Request::Instance(id.into(), args.to_vec(), depth));
    }

    pub fn layout(&mut self, ty: &Ty) {
        self.requests.push(Request::Layout(ty.clone()));
    }
}

fn hash(x: impl Serialize) -> Hash {
    let mut digest = Sha256::new();
    bincode::serialize_into(&mut digest, &x).expect("serializable query inputs");
    digest.finalize().into()
}

#[derive(Default)]
pub(crate) struct Queries {
    pub root: Option<String>,
    previous: FunctionCache,
    next: FunctionCache,
    stats: CheckStats,
    context: Hash,
    interfaces: BTreeMap<String, Hash>,
    bodies: BTreeMap<String, OnceCell<Hash>>,
}

impl Queries {
    pub fn begin(&mut self, world: &World, module: &Module) {
        // 名字集合影响遮蔽与重载决议。类型定义、实现头、常量和导入是共享的
        // 解析环境。普通函数签名只通过下面实际读取的调用边参与比较。
        let mut environment = Sha256::new();
        for item in &module.items {
            let owner = world.names.module_at(item.span.start);
            // 不可见的导入可能暂时回退到同名预定义函数。导入恢复时也要失效。
            if let ItemKind::FromImport { names, .. } = &item.kind {
                for imported in names {
                    let n = imported.alias.as_ref().unwrap_or(&imported.name);
                    environment.update(hash(world.names.resolve(n.span.start, &n.text).ok()));
                }
            }
            let mut kind = match &item.kind {
                ItemKind::Function(f) => {
                    if item.attrs.kernel.is_some() {
                        environment.update(hash((owner, &f.signature.name.text, item.public)));
                    }
                    continue;
                }
                ItemKind::Impl {
                    generics,
                    trait_ty,
                    target,
                    bounds,
                    ..
                } => ItemKind::Impl {
                    generics: generics.clone(),
                    trait_ty: trait_ty.clone(),
                    target: target.clone(),
                    bounds: bounds.clone(),
                    methods: vec![],
                },
                other => other.clone(),
            };
            map_spans(&mut kind, |s| *s = 0..0);
            environment.update(hash((owner, item.public, &item.attrs, kind)));
        }
        environment.update(hash((&world.globals, &world.out.constants)));
        for (id, device) in &world.out.kernels {
            let ir = &device.ir;
            let params: Vec<_> = ir
                .buffers
                .iter()
                .map(|b| (b.ty.scalar as u8, b.writable))
                .collect();
            environment.update(hash((id, world.names.module_at(device.span.start))));
            self.interfaces
                .insert(id.clone(), hash((ir.workgroup, params)));
        }
        for (id, (sig, f)) in &world.funcs {
            let owner = world.names.module_at(sig.span.start);
            environment.update(hash((owner, id, sig.receiver)));
            let mut declaration = f.signature.clone();
            map_spans(&mut declaration, |s| *s = 0..0);
            let defaults = sig
                .params
                .iter()
                .map(|p| world.defaults.get(&p.name.span.start))
                .collect::<Vec<_>>();
            let interface = hash((
                declaration,
                defaults,
                &sig.inputs,
                &sig.result,
                &sig.bounds,
                &sig.owner,
                &sig.generics,
                sig.public,
                sig.comptime,
                sig.inline,
                sig.hints,
                f.test,
                &f.external,
                f.is_extern_c().then(|| world.c_interface(sig)),
                flow::is_generator(f),
            ));
            self.interfaces.insert(id.clone(), interface);
            self.bodies.entry(id.clone()).or_default();
        }
        self.context = environment.finalize().into();
    }

    /// 未查询的函数不复制 AST。多轮 self 推断和不同泛型实参共用一次哈希。
    fn body(&self, world: &World, id: &str) -> Hash {
        *self.bodies[id].get_or_init(|| {
            let f = world.funcs[id].1;
            let mut relative = f.clone();
            // 从 .vlh 继承的默认实参可能位于另一个源文件，其 AST 和实际值
            // 已计入接口。只归一化会随函数实例一同迁移的坐标。
            for param in &mut relative.signature.params {
                param.default = None;
            }
            map_spans(&mut relative, |s| {
                *s = s.start.wrapping_sub(f.span.start)..s.end.wrapping_sub(f.span.start);
            });
            hash(relative)
        })
    }

    fn fingerprint(&self, world: &World, input: Hash, trace: &Trace) -> Hash {
        let mut h = Sha256::new();
        h.update(input);
        for id in &trace.deps {
            h.update(hash((id, self.interfaces.get(id))));
        }
        // 只有解释器执行过的函数才对调用者形成函数体依赖，含间接 CTFE。
        for id in &trace.ctfe {
            let body = self
                .interfaces
                .get(id)
                .map(|sig| (sig, self.body(world, id)));
            h.update(hash((id, body)));
        }
        h.finalize().into()
    }

    fn record(
        &mut self,
        root: &str,
        fp: Hash,
        signature: Hash,
        trace: &Trace,
        hit: bool,
        out: &Analysis,
    ) {
        let mut deps = BTreeSet::new();
        for request in &trace.requests {
            if let Request::Instance(id, args, _) = request {
                deps.insert(specialize(id, args));
            }
        }
        deps.extend(trace.ctfe.iter().cloned());
        // 局部函数与外层作用域一起缓存，但各自的静态调用边仍属于各自的符号。
        let mut edges = BTreeMap::new();
        if trace.instances.len() > 1 {
            let mut indirect = deps.clone();
            for symbol in &trace.instances {
                let instance = &out.instances[symbol];
                let display = instance.plans.values().filter_map(|p| p.display.as_ref());
                let mut direct = BTreeSet::new();
                for id in instance.calls.values().chain(display) {
                    if trace.instances.contains(id) || deps.contains(id) {
                        direct.insert(id.clone());
                        indirect.remove(id);
                    }
                }
                edges.insert(symbol.clone(), direct);
            }
            deps = indirect;
        }
        edges.entry(root.to_owned()).or_default().extend(deps);
        for symbol in &trace.instances {
            if hit {
                if !self.stats.misses.contains(symbol) {
                    self.stats.hits.insert(symbol.clone());
                }
            } else {
                self.stats.hits.remove(symbol);
                self.stats.misses.insert(symbol.clone());
            }
            self.stats
                .dependencies
                .insert(symbol.clone(), edges.remove(symbol).unwrap_or_default());
            self.stats.interfaces.insert(symbol.clone(), signature);
            let value = if symbol == root {
                fp
            } else {
                hash((symbol, fp))
            };
            self.stats.fingerprints.insert(symbol.clone(), value);
        }
    }
}

impl World<'_> {
    pub(crate) fn typecheck_fn(
        &mut self,
        queries: Option<&mut Queries>,
        sig: Sig,
        f: &Function,
        args: Vec<Ty>,
        depth: usize,
        emit: bool,
    ) {
        let Some(q) = queries else {
            self.check_root(sig, f, args, depth, emit);
            return;
        };
        let key = (emit, specialize(&sig.id, &args));
        let signature = hash((q.interfaces[&sig.id], &args));
        let base = f.span.start;
        let required: Vec<_> = self
            .required_calls
            .range(f.span.clone())
            .map(|(&offset, ty)| (offset - base, ty))
            .collect();
        let input = hash((
            q.context,
            &sig.id,
            signature,
            q.body(self, &sig.id),
            required,
            emit,
            depth,
        ));
        let known = q.next.entries.get(&key);
        let cached = known
            .into_iter()
            .chain(q.previous.entries.get(&key))
            .flatten()
            .find(|entry| {
                q.fingerprint(self, input, &entry.trace) == entry.fingerprint
                    && self.replay(entry, base, &sig.span)
            })
            .cloned();
        if let Some(entry) = cached {
            let repeated = known.is_some_and(|v| v.iter().any(|m| Arc::ptr_eq(m, &entry)));
            q.record(
                &key.1,
                entry.fingerprint,
                signature,
                &entry.trace,
                true,
                &self.out,
            );
            if !repeated {
                q.next.entries.entry(key).or_default().push(entry);
            }
            return;
        }
        let before = self.out.diagnostics.len();
        self.trace = Some(Trace::default());
        self.check_root(sig, f, args, depth, emit);
        let mut trace = self.trace.take().unwrap();
        trace.ctfe = self.ctfe_reads.take();
        let fingerprint = q.fingerprint(self, input, &trace);
        q.record(&key.1, fingerprint, signature, &trace, false, &self.out);
        // 推断 self 可变性的中间轮次会先报告只读写入错误，整个轮次
        // 的诊断将在下一轮丢弃。只有确定还要迭代时才可重放此类结果。
        let tentative = self.out.diagnostics.len() > before;
        if !tentative || !trace.writes.is_subset(&self.receivers) {
            let instances = trace
                .instances
                .iter()
                .map(|s| self.out.instances[s].clone())
                .collect();
            q.next.entries.entry(key).or_default().push(Arc::new(Memo {
                base,
                fingerprint,
                tentative,
                trace,
                instances,
            }));
        }
    }

    fn replay(&mut self, entry: &Memo, base: usize, at: &Span) -> bool {
        let delta = base as i128 - entry.base as i128;
        let mut valid = true;
        let mut map = |v: usize| {
            usize::try_from(v as i128 + delta).unwrap_or_else(|_| {
                valid = false;
                0
            })
        };
        let mut instances = entry.instances.clone();
        if delta != 0 {
            for instance in &mut instances {
                instance.relocate(&mut map);
            }
        }
        let writes: Vec<_> = entry.trace.writes.iter().map(|&k| map(k)).collect();
        let required: Vec<_> = entry
            .trace
            .required
            .iter()
            .map(|(&k, t)| (map(k), t.clone()))
            .collect();
        if !valid || (entry.tentative && writes.iter().all(|k| self.receivers.contains(k))) {
            return false;
        }
        self.writes.extend(writes);
        self.required_calls.extend(required);
        for request in &entry.trace.requests {
            match request {
                Request::Layout(ty) => self.layout(ty, at, 0),
                Request::Instance(id, args, depth) => {
                    self.enqueue(id.clone(), args.clone(), *depth, at)
                }
            }
        }
        for instance in instances {
            self.out.instances.insert(instance.symbol.clone(), instance);
        }
        true
    }
}

impl Instance {
    /// 用相对坐标比较同一实例。包含基址前的外部引用时返回 None。
    pub fn relative_clone(&self, base: usize) -> Option<Self> {
        let mut result = self.clone();
        let mut valid = true;
        result.relocate(&mut |v| {
            v.checked_sub(base).unwrap_or_else(|| {
                valid = false;
                0
            })
        });
        valid.then_some(result)
    }

    fn relocate(&mut self, map: &mut impl FnMut(usize) -> usize) {
        let mut shift = |s: &mut Span| *s = map(s.start)..map(s.end);
        shift(&mut self.span);
        map_spans(&mut self.body, &mut shift);
        for local in &mut self.locals {
            shift(&mut local.name.span);
        }
        self.names = std::mem::take(&mut self.names)
            .into_iter()
            .map(|(k, v)| (map(k), map(v)))
            .collect();
        self.transfers = std::mem::take(&mut self.transfers)
            .into_iter()
            .map(&mut *map)
            .collect();
        for plan in self.plans.values_mut() {
            for capture in &mut plan.captures {
                *capture = map(*capture);
            }
        }
        fn points<T>(items: &mut BTreeMap<usize, T>, map: &mut impl FnMut(usize) -> usize) {
            *items = std::mem::take(items)
                .into_iter()
                .map(|(k, v)| (map(k), v))
                .collect();
        }
        fn ranges<T>(
            items: &mut BTreeMap<(usize, usize), T>,
            map: &mut impl FnMut(usize) -> usize,
        ) {
            *items = std::mem::take(items)
                .into_iter()
                .map(|((a, b), v)| ((map(a), map(b)), v))
                .collect();
        }
        points(&mut self.globals, map);
        points(&mut self.borrows, map);
        points(&mut self.regions, map);
        for owner in self.regions.values_mut() {
            *owner = map(*owner);
        }
        points(&mut self.catches, map);
        ranges(&mut self.expressions, map);
        ranges(&mut self.calls, map);
        ranges(&mut self.plans, map);
    }
}
