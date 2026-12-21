//! 单态化后的 Velo SSA 直接映射为 Cranelift IR。JIT 与目标文件共用声明、
//! 数据段、基本块、运行时调用和错误路径的翻译，仅目标设置和最终产物不同。
mod abi;
mod arithmetic;
mod bitwise;
mod cache;
#[cfg(target_arch = "x86_64")]
mod disasm;
mod foreign;
mod jit;
mod profile;
mod simd;
mod translate;
pub use cache::{ObjectCache, emit_cached_object};
pub use jit::JitCode;

use crate::Listings;
use cranelift_codegen::ir::{AbiParam, InstBuilder, Signature, UserFuncName, types::I64};
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use velo_ir::{OptLevel, Program};

type Result<T> = std::result::Result<T, String>;
fn describe(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// 由单态化后的函数符号定位到源码。缺少位置的函数不生成栈帧调用。
pub type SourceMap = BTreeMap<String, velo_rt::Frame>;

/// Generic 只使用目标架构的基线指令，Native 仅在当前主机支持时启用扩展。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetCpu {
    #[default]
    Generic,
    Native,
}

impl TargetCpu {
    fn isa(self, level: OptLevel, jit: bool, machine_cfg: bool) -> Result<OwnedTargetIsa> {
        self.build_isa(level, jit, machine_cfg, None)
    }

    pub(crate) fn build_isa(
        self,
        level: OptLevel,
        jit: bool,
        machine_cfg: bool,
        target: Option<crate::NativeTarget>,
    ) -> Result<OwnedTargetIsa> {
        if self == Self::Native && target.is_some_and(|t| !t.is_host()) {
            return Err("target-cpu=native requires the host target; use target-cpu=generic for cross compilation".into());
        }
        let mut config = settings::builder();
        let opt = match level {
            OptLevel::O0 => "none",
            OptLevel::O1 | OptLevel::O2 | OptLevel::O3 => "speed",
        };
        config.set("opt_level", opt).map_err(describe)?;
        if level == OptLevel::O3 {
            // Cranelift 0.123 supports the range-splitting allocator. Pin
            // the throughput choices for JIT/AOT, including cached objects.
            for (key, value) in [
                ("regalloc_algorithm", "backtracking"),
                ("enable_alias_analysis", "true"),
                ("enable_licm", "true"),
            ] {
                config.set(key, value).map_err(describe)?;
            }
        }
        if machine_cfg {
            config
                .set("machine_code_cfg_info", "true")
                .map_err(describe)?;
        }
        config.set("enable_probestack", "true").map_err(describe)?;
        config
            .set("probestack_strategy", "inline")
            .map_err(describe)?;
        // JIT 的外部符号可能超出短跳范围。与 Cranelift JITBuilder 的约束一致。
        if jit {
            config
                .set("use_colocated_libcalls", "false")
                .map_err(describe)?;
            config.set("is_pic", "false").map_err(describe)?;
        } else if target.map_or(!cfg!(windows), |t| t != crate::NativeTarget::WindowsX86_64) {
            config.set("is_pic", "true").map_err(describe)?;
        }
        // Cranelift-native 同时检测 CPU 与 OS 对 SIMD 寄存器状态的支持。
        // AArch64 的基线已包括 NEON，没有独立的 has_neon 设置。
        let builder = match target {
            Some(t) if self == Self::Generic => {
                let triple = t
                    .triple()
                    .parse::<target_lexicon::Triple>()
                    .map_err(describe)?;
                cranelift_codegen::isa::lookup(triple).map_err(describe)?
            }
            _ => cranelift_native::builder_with_options(self == Self::Native).map_err(describe)?,
        };
        builder
            .finish(settings::Flags::new(config))
            .map_err(describe)
    }
}

/// 在当前进程中编译并调用入口。即使生成或重定位失败也会回收可执行内存。
///
/// # Safety
/// 调用者必须保证 IR 由可信的语义检查和降级流程生成。SSA 验证不证明任意
/// 裸指针访问、借用、析构和间接调用安全。入口返回前必须结束所有引用 JIT
/// 代码的任务和回调，不允许保留指向该模块代码或静态数据的外部指针。
pub unsafe fn run_jit(program: &Program) -> Result<()> {
    // SAFETY: 调用方遵守同一份 IR 和代码存活期约束。
    unsafe { run_jit_with_frames(program, &SourceMap::new()) }
}

/// 和 [`run_jit`] 相同，并为有源码位置的函数生成 Velo 调用栈。
///
/// # Safety
/// 调用者必须满足 [`run_jit`] 对指针、调用约定、任务和模块生命周期的约束。
pub unsafe fn run_jit_with_frames(program: &Program, frames: &SourceMap) -> Result<()> {
    // SAFETY: 调用方保证所有指向此模块的引用在运行结束时已失效。
    unsafe { run_jit_for_cpu(program, frames, TargetCpu::default()) }
}

/// 指定目标 CPU 并运行本机 JIT。
///
/// # Safety
/// 调用者必须满足 [`run_jit`] 的所有内存安全和代码生命周期要求。
pub unsafe fn run_jit_for_cpu(program: &Program, frames: &SourceMap, cpu: TargetCpu) -> Result<()> {
    // SAFETY: 调用方保证所有指向此模块的引用在运行结束时已失效。
    unsafe { JitCode::compile_for_cpu(program, frames, cpu)?.run() }
}

/// 发出本机目标文件。O3 的额外中端优化在进入后端前完成，O2 与 O3 均选择 speed。
pub fn emit_object(program: &Program, level: OptLevel) -> Result<Vec<u8>> {
    emit_object_with_frames(program, level, &SourceMap::new())
}

/// 发出带有 Velo 源码调用栈的本机目标文件。
pub fn emit_object_with_frames(
    program: &Program,
    level: OptLevel,
    frames: &SourceMap,
) -> Result<Vec<u8>> {
    emit_object_for_build(
        program,
        level,
        frames,
        &mut Listings::default(),
        TargetCpu::default(),
        None,
    )
}

pub(crate) fn emit_object_for_build(
    program: &Program,
    level: OptLevel,
    frames: &SourceMap,
    listings: &mut Listings,
    cpu: TargetCpu,
    training: Option<velo_opt::pgo::Schema>,
) -> Result<Vec<u8>> {
    let isa = prepare(program, level, frames, listings, cpu)?;
    let builder = ObjectBuilder::new(isa, "velo", default_libcall_names()).map_err(describe)?;
    let mut module = ObjectModule::new(builder);
    compile(&mut module, program, frames, listings, training)?;
    crate::debug::finish(module, listings)
}

fn prepare(
    program: &Program,
    level: OptLevel,
    frames: &SourceMap,
    listings: &mut Listings,
    cpu: TargetCpu,
) -> Result<OwnedTargetIsa> {
    prepare_target(program, level, frames, listings, cpu, None)
}
fn prepare_target(
    program: &Program,
    level: OptLevel,
    frames: &SourceMap,
    listings: &mut Listings,
    cpu: TargetCpu,
    target: Option<crate::NativeTarget>,
) -> Result<OwnedTargetIsa> {
    let track_blocks = cfg!(target_arch = "x86_64") && listings.assembly.is_some();
    let isa = cpu.build_isa(level, false, track_blocks, target)?;
    listings.start(program, level, frames);
    if let Some(clif) = &mut listings.clif {
        writeln!(clif, "; Velo target {} {cpu:?} -{level:?}\n", isa.triple()).unwrap();
    }
    if let Some(listing) = &mut listings.assembly {
        let mut flags = isa
            .isa_flags()
            .into_iter()
            .filter(|flag| flag.as_bool() == Some(true))
            .map(|flag| flag.name.trim_start_matches("has_"))
            .collect::<Vec<_>>();
        if matches!(
            isa.triple().architecture,
            target_lexicon::Architecture::Aarch64(_)
        ) {
            flags.push("neon");
        }
        listing.push_str(&format!(
            "# Velo target {} {cpu:?} [{}]\n",
            isa.triple(),
            flags.join(", ")
        ));
    }
    Ok(isa)
}

fn signature(module: &impl Module, count: usize) -> Signature {
    let mut sig = module.make_signature();
    sig.params.resize(count, AbiParam::new(I64));
    sig.returns.push(AbiParam::new(I64));
    sig
}

fn validate(module: &impl Module, program: &Program) -> Result<()> {
    if module.target_config().pointer_type() != I64 {
        return Err("Velo SSA currently requires a 64-bit target".into());
    }
    velo_opt::verify(program)?;
    let main = program
        .functions
        .get("main")
        .ok_or("missing Velo entry point: fn main()")?;
    if !main.blocks.first().is_some_and(|b| b.params.is_empty()) {
        return Err("main must have zero parameters".into());
    }
    Ok(())
}

fn compile(
    module: &mut impl Module,
    program: &Program,
    frames: &SourceMap,
    listings: &mut Listings,
    training: Option<velo_opt::pgo::Schema>,
) -> Result<FuncId> {
    validate(module, program)?;
    compile_module(
        module,
        program,
        frames,
        listings,
        training,
        &BTreeMap::new(),
        translate::Layout::Host,
    )?
    .ok_or("missing Velo entry point: fn main()".into())
}

/// Compile a native program or a library with explicitly named exports. The
/// same Cranelift translation is used on every platform, including all calls.
pub fn emit_target_object(
    program: &Program,
    level: OptLevel,
    target: crate::NativeTarget,
    exports: &BTreeMap<String, String>,
    frames: &SourceMap,
    listings: &mut Listings,
    cpu: TargetCpu,
) -> Result<Vec<u8>> {
    let isa = prepare_target(program, level, frames, listings, cpu, Some(target))?;
    let builder = ObjectBuilder::new(isa, "velo", default_libcall_names()).map_err(describe)?;
    let mut module = ObjectModule::new(builder);
    if program.functions.contains_key("main") || exports.is_empty() {
        validate(&module, program)?;
    } else {
        velo_opt::verify(program)?;
    }
    let mut public = BTreeSet::new();
    for (name, symbol) in exports {
        if !program.functions.contains_key(name) {
            return Err(format!("export {symbol}: no such function {name}"));
        }
        if symbol.is_empty()
            || symbol.contains('\0')
            || symbol == "main"
            || symbol == "_start"
            || symbol == "velo_main"
            || symbol.starts_with("velo_fn_")
            || !public.insert(symbol)
            || velo_rt::runtime_symbols().any(|(n, _)| n == symbol)
        {
            return Err(format!(
                "invalid, reserved or duplicate native export {symbol:?}"
            ));
        }
    }
    let compact = target == crate::NativeTarget::LinuxX86_64
        && std::env::var_os(target.linker_env()).is_none();
    compile_module(
        &mut module,
        program,
        frames,
        listings,
        None,
        exports,
        if compact {
            translate::Layout::CompactLinux
        } else {
            translate::Layout::External
        },
    )?;
    let bytes = crate::debug::finish(module, listings)?;
    crate::validate_target_object(target, &bytes, exports)?;
    Ok(bytes)
}

fn compile_module(
    module: &mut impl Module,
    program: &Program,
    frames: &SourceMap,
    listings: &mut Listings,
    training: Option<velo_opt::pgo::Schema>,
    exports: &BTreeMap<String, String>,
    layout: translate::Layout,
) -> Result<Option<FuncId>> {
    let counters = training
        .map(|schema| profile::Table::create(module, schema))
        .transpose()?;
    // 先声明后定义，支持前向引用、递归与相互递归。私有符号只用稳定序号，
    // 使泛型形参、中文名称与运行时或链接器保留的名字互不干扰。
    let mut functions = BTreeMap::new();
    for (index, (name, f)) in program.functions.iter().enumerate() {
        let entry = f
            .blocks
            .first()
            .ok_or_else(|| format!("{name}: missing entry block"))?;
        let sig = signature(module, entry.params.len());
        let id = if let Some(symbol) = exports.get(name) {
            module.declare_function(symbol, Linkage::Export, &sig)
        } else {
            module.declare_function(&format!("velo_fn_{index}"), Linkage::Local, &sig)
        }
        .map_err(describe)?;
        functions.insert(name.as_str(), id);
    }
    let mut imports = BTreeMap::new();
    let names = velo_rt::runtime_symbols()
        .map(|(n, _)| n)
        .collect::<BTreeSet<_>>();
    let mut data = BTreeMap::new();
    let mut ctx = module.make_context();
    let mut frontend = FunctionBuilderContext::new();
    // 声明序号保持稳定，定义时把冷函数放在常用函数之后。
    let mut order = program.functions.iter().collect::<Vec<_>>();
    order.sort_by_key(|(_, f)| f.hints.cold);
    for (name, f) in order {
        let id = functions[name.as_str()];
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        ctx.func.signature = signature(module, f.blocks[0].params.len());
        let builder = FunctionBuilder::new(&mut ctx.func, &mut frontend);
        let mut unit = translate::Unit {
            counters,
            location: None,
            track_values: listings.track_values() || crate::debug::enabled(f),
            layout,
            module,
            functions: &functions,
            imports: &mut imports,
            names: &names,
            data: &mut data,
            refs: Default::default(),
            globals: Default::default(),
        };
        let slots = unit
            .translate(builder, f, frames.get(name))
            .map_err(|e| format!("{name}: {e}"))?;
        listings.function(name, frames.get(name));
        define(module, id, &mut ctx, name, listings)?;
        crate::debug::capture(listings, id, f, &ctx, &slots)?;
        module.clear_context(&mut ctx);
    }
    functions
        .get("main")
        .map(|&id| define_entry(module, id, listings, counters).map(|(entry, _)| entry))
        .transpose()
}

/// 从生成目标文件的同一个 Context 提取寄存器分配后的指令，不重复编译。
fn define(
    module: &mut impl Module,
    id: FuncId,
    ctx: &mut cranelift_codegen::Context,
    name: &str,
    listings: &mut Listings,
) -> Result<()> {
    if let Some(clif) = &mut listings.clif {
        // define_function performs its own CLIF transformations in place.
        writeln!(clif, "{}", ctx.func.display()).unwrap();
    }
    ctx.set_disasm(listings.assembly.is_some());
    module
        .define_function(id, ctx)
        .map_err(|e| format!("{name}: {e}"))?;
    if let Some(listing) = &mut listings.assembly {
        let code = ctx
            .compiled_code()
            .ok_or_else(|| format!("{name}: missing compiled code"))?;
        let assembly = code
            .vcode
            .as_deref()
            .ok_or_else(|| format!("{name}: Cranelift did not emit an assembly listing"))?;
        let symbol = module.declarations().get_function_decl(id).linkage_name(id);
        writeln!(listing, "{symbol}:").unwrap();
        listing.push_str(assembly);
        // Use the actual machine buffer, not instruction counts from VCode. A single
        // SSA value can produce multiple disjoint fragments, or none after folding.
        let bytes = code.code_buffer();
        writeln!(
            listing,
            "\n# {} bytes before relocation, function-relative offsets",
            bytes.len()
        )
        .unwrap();
        for part in code.buffer.get_srclocs_sorted() {
            if part.loc.is_default() || part.start >= part.end {
                continue;
            }
            write!(
                listing,
                "# {}  +{:04x}..+{:04x}",
                part.loc, part.start, part.end
            )
            .unwrap();
            for byte in &bytes[part.start as usize..part.end as usize] {
                write!(listing, " {byte:02x}").unwrap();
            }
            listing.push('\n');
        }
        #[cfg(target_arch = "x86_64")]
        if module.isa().triple().architecture == target_lexicon::Architecture::X86_64 {
            disasm::append(listing, module, &ctx.func, code);
        }
        listing.push('\n');
    }
    Ok(())
}

/// Velo 函数使用单字结果；宿主入口固定为 extern "C" fn()。
fn define_entry(
    module: &mut impl Module,
    main: FuncId,
    listings: &mut Listings,
    counters: Option<profile::Table>,
) -> Result<(FuncId, cranelift_codegen::Context)> {
    let mut ctx = module.make_context();
    let entry = module
        .declare_function("velo_main", Linkage::Export, &ctx.func.signature)
        .map_err(describe)?;
    ctx.func.name = UserFuncName::user(0, entry.as_u32());
    let main = module.declare_func_in_func(main, &mut ctx.func);
    let mut frontend = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut frontend);
    let first = b.create_block();
    b.switch_to_block(first);
    b.seal_block(first);
    b.ins().call(main, &[]);
    if let Some(table) = counters {
        table.flush(module, &mut b)?;
    }
    b.ins().return_(&[]);
    b.finalize();
    listings.function("velo_main", None);
    define(module, entry, &mut ctx, "velo_main", listings)?;
    Ok((entry, ctx))
}

#[cfg(test)]
mod tests;
