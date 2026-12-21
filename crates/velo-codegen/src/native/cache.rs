//! AOT 增量单元。磁盘上每个函数都是标准本机目标文件，附加 .vmeta 节
//! 记录 Cranelift 的原始重定位语义。合并时重新分配 FuncId / DataId，
//! 因而无关的符号增删、常量池重排都不要求重新编译调用方。
mod format;

use super::*;
use cranelift_module::{DataDescription, DataId, FuncOrDataId};
use format::UnitObject;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use velo_ir::Op;
use velo_opt::pgo::Schema;

/// 缓存层负责隔离编译器版本、原子写入及校验目标文件完整性。
/// key 包含单态化并优化后的函数内容、依赖的调用约定和目标机配置。
pub trait ObjectCache {
    /// Upper bound on simultaneous *misses*. Cache lookup and publication
    /// remain ordered on the driver thread. Small builds use no worker pool.
    fn codegen_units(&self) -> usize {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8)
    }
    fn load(&mut self, function: &str, key: &[u8; 32]) -> Option<Vec<u8>>;
    fn store(&mut self, function: &str, key: &[u8; 32], object: &[u8]);
}

fn object_module(isa: &OwnedTargetIsa) -> Result<ObjectModule> {
    Ok(ObjectModule::new(
        ObjectBuilder::new(isa.clone(), "velo", default_libcall_names()).map_err(describe)?,
    ))
}

pub fn emit_cached_object(
    program: &Program,
    level: OptLevel,
    frames: &SourceMap,
    listings: &mut Listings,
    cpu: TargetCpu,
    training: Option<Schema>,
    cache: &mut dyn ObjectCache,
) -> Result<Vec<u8>> {
    let isa = prepare(program, level, frames, listings, cpu)?;
    let mut module = object_module(&isa)?;
    validate(&module, program)?;
    let counters = training
        .map(|s| profile::Table::create(&mut module, s))
        .transpose()?;
    let mut symbols = BTreeMap::new();
    for (name, f) in &program.functions {
        // 同一个函数在不同的编译单元里有不同的数字 ID，只有符号名稳定。
        let symbol = format!("velo_fn_{:x}", Sha256::digest(name.as_bytes()));
        let sig = signature(&module, f.blocks[0].params.len());
        module
            .declare_function(&symbol, Linkage::Local, &sig)
            .map_err(describe)?;
        symbols.insert(name.as_str(), symbol);
    }
    module
        .declare_function("velo_main", Linkage::Export, &module.make_signature())
        .map_err(describe)?;
    let clif = listings.clif.is_some();
    let asm = listings.assembly.is_some();
    let target = format!(
        "velo-object-v5|{}|{}|{:?}|{cpu:?}|{level:?}|{training:?}|{clif}|{asm}",
        isa.triple(),
        isa.flags(),
        isa.isa_flags()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    let target: [u8; 32] = Sha256::digest(target).into();
    let compiler = Compiler {
        isa,
        program,
        symbols,
        names: velo_rt::runtime_symbols().map(|(n, _)| n).collect(),
        training,
        clif,
        asm,
    };
    let mut pool = BTreeMap::new();
    let mut order = program.functions.iter().collect::<Vec<_>>();
    order.sort_by_key(|(_, f)| f.hints.cold);
    let mut ready = Vec::with_capacity(order.len());
    let mut pending = Vec::new();
    for (name, f) in order {
        let frame = frames.get(name);
        let mut deps = BTreeMap::new();
        deps.insert(name.as_str(), f.blocks[0].params.len());
        for inst in f.blocks.iter().flat_map(|block| &block.insts) {
            if let Op::Call(target, _) | Op::FuncAddr(target) = &inst.op {
                deps.insert(
                    target.as_str(),
                    program.functions[target].blocks[0].params.len(),
                );
            }
        }
        let source = frame.map(|f| (&f.file, &f.function));
        let mut hasher = Sha256::new();
        bincode::serialize_into(&mut hasher, &(&target, name, f, &deps, source))
            .map_err(describe)?;
        let key = hasher.finalize().into();
        let cached = cache
            .load(name, &key)
            .and_then(|bytes| UnitObject::read(&bytes, &key));
        if cached.is_none() {
            pending.push((name, deps, frame, key));
        }
        ready.push((name, frame, key, cached));
    }
    let compiled = parallel_units(
        pending,
        cache.codegen_units(),
        |(name, deps, frame, key)| {
            let bytes = compiler.compile(name, deps, frame, key)?;
            let unit = UnitObject::read(&bytes, &key)
                .ok_or_else(|| format!("{name}: invalid generated object"))?;
            Ok::<_, String>((unit, bytes))
        },
    );
    let mut compiled = compiled.into_iter();
    for (name, frame, key, cached) in ready {
        let unit = match cached {
            Some(hit) => hit,
            None => {
                let (unit, bytes) = compiled.next().expect("one result per cache miss")?;
                cache.store(name, &key, &bytes);
                unit
            }
        };
        listings.function(name, frame);
        unit.merge(&mut module, &mut pool, counters, frame, listings)
            .map_err(|e| format!("{name}: {e}"))?;
    }
    crate::debug::finish(module, listings)
}

/// Dynamic scheduling keeps a large game callback from blocking a group of
/// smaller functions. Merge in the original hot/cold order, never finish order.
fn parallel_units<T: Send, U: Send + Sync>(
    tasks: Vec<T>,
    limit: usize,
    compile: impl Fn(T) -> U + Sync,
) -> Vec<U> {
    let workers = limit.clamp(1, 64).min(tasks.len());
    if workers < 2 {
        return tasks.into_iter().map(compile).collect();
    }
    let count = tasks.len();
    let tasks = std::sync::Mutex::new(tasks.into_iter().enumerate());
    let output: Vec<_> = (0..count).map(|_| OnceLock::new()).collect();
    let work = || loop {
        let Some((index, task)) = tasks.lock().unwrap().next() else {
            break;
        };
        let _ = output[index].set(compile(task));
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            if std::thread::Builder::new()
                .name("velo-cgu".into())
                .spawn_scoped(scope, work)
                .is_err()
            {
                break;
            }
        }
        work();
    });
    output
        .into_iter()
        .map(|slot| slot.into_inner().unwrap())
        .collect()
}

struct Compiler<'a> {
    isa: OwnedTargetIsa,
    program: &'a Program,
    symbols: BTreeMap<&'a str, String>,
    names: BTreeSet<&'static str>,
    training: Option<Schema>,
    clif: bool,
    asm: bool,
}

impl Compiler<'_> {
    fn compile(
        &self,
        name: &str,
        deps: BTreeMap<&str, usize>,
        frame: Option<&velo_rt::Frame>,
        key: [u8; 32],
    ) -> Result<Vec<u8>> {
        let mut module = object_module(&self.isa)?;
        let mut functions = BTreeMap::new();
        for (dep, count) in deps {
            // 所有内部符号最终都会合并到同一对象中，允许生成直接调用。
            let sig = signature(&module, count);
            let id = module
                .declare_function(&self.symbols[dep], Linkage::Hidden, &sig)
                .map_err(describe)?;
            functions.insert(dep, id);
        }
        // 数据 ID 按计数表、源码位置、只读常量排列，回放时沿用同一顺序。
        let counters = if let Some(schema) = self.training {
            Some(profile::Table {
                id: module
                    .declare_data("velo_profile", Linkage::Hidden, true, false)
                    .map_err(describe)?,
                slots: schema.slots,
            })
        } else {
            None
        };
        let location = if frame.is_some() {
            let symbol = format!("{}_location", self.symbols[name]);
            Some(
                module
                    .declare_data(&symbol, Linkage::Hidden, false, false)
                    .map_err(describe)?,
            )
        } else {
            None
        };
        let mut data = BTreeMap::new();
        let mut listings = Listings::new(self.clif, self.asm);
        let id = functions[name];
        let mut ctx = module.make_context();
        let f = &self.program.functions[name];
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        ctx.func.signature = signature(&module, f.blocks[0].params.len());
        let mut frontend = FunctionBuilderContext::new();
        let builder = FunctionBuilder::new(&mut ctx.func, &mut frontend);
        let mut unit = translate::Unit {
            counters,
            location,
            track_values: listings.track_values() || crate::debug::enabled(f),
            layout: translate::Layout::Host,
            module: &mut module,
            functions: &functions,
            imports: &mut BTreeMap::new(),
            names: &self.names,
            data: &mut data,
            refs: Default::default(),
            globals: Default::default(),
        };
        let slots = unit
            .translate(builder, f, frame)
            .map_err(|e| format!("{name}: {e}"))?;
        define(&mut module, id, &mut ctx, name, &mut listings)?;
        crate::debug::capture(&mut listings, id, f, &ctx, &slots)?;
        let mut code = vec![(id, ctx)];
        // 入口桩与 main 同生共死，命中时也不调用一次 Cranelift。
        if name == "main" {
            code.push(define_entry(&mut module, id, &mut listings, counters)?);
        }
        let mut constants = data.into_values().collect::<Vec<_>>();
        constants.sort_by_key(|id| id.as_u32());
        UnitObject::write(key, module, code, constants, listings)
    }
}

fn resolve(module: &mut ObjectModule, name: &str) -> Result<FuncId> {
    if let Some(FuncOrDataId::Func(id)) = module.get_name(name) {
        return Ok(id);
    }
    let (arity, ret) = abi::contract(name).ok_or_else(|| format!("unknown import: {name}"))?;
    let sig = abi::signature(module, name, arity, ret);
    module
        .declare_function(name, Linkage::Import, &sig)
        .map_err(describe)
}

fn intern(
    module: &mut ObjectModule,
    pool: &mut BTreeMap<Vec<u8>, DataId>,
    bytes: Vec<u8>,
) -> Result<DataId> {
    if let Some(&id) = pool.get(&bytes) {
        return Ok(id);
    }
    let mut desc = DataDescription::new();
    desc.set_align(8);
    desc.define(bytes.clone().into_boxed_slice());
    let id = module
        .declare_anonymous_data(false, false)
        .map_err(describe)?;
    module.define_data(id, &desc).map_err(describe)?;
    pool.insert(bytes, id);
    Ok(id)
}
