//! Cranelift 原生后端的模块接口。JIT 和 AOT 共享同一套 IR。

mod debug;
mod link;
mod listings;
mod native;
mod target;
use cranelift_codegen::ir::{AbiParam, InstBuilder, UserFuncName, Value, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
pub use cranelift_jit::JITModule;
pub use cranelift_module::Module;
use cranelift_module::{DataDescription, FuncId, Linkage, ModuleResult};
pub use cranelift_object::ObjectModule;
pub use link::*;
pub use listings::Listings;
pub use native::*;
pub use target::*;
use velo_ir::Instruction;

/// 注册静态链接时由 velo-rt 提供的同名符号，JIT 不依赖宿主进程导出表。
pub fn runtime_jit() -> ModuleResult<JITModule> {
    let mut builder = cranelift_jit::JITBuilder::new(cranelift_module::default_libcall_names())?;
    builder.symbols(velo_rt::runtime_symbols());
    Ok(JITModule::new(builder))
}

/// 生成无参、无返回值的 `velo_main`。链接时由运行时提供目标 ABI 的
/// `velo_write(ptr, len)`，两个参数均为指针宽度，长度单位为字节。
pub fn define_entry<M: Module>(
    module: &mut M,
    body: impl IntoIterator<Item = Instruction>,
) -> ModuleResult<FuncId> {
    define_entry_at(module, body, None)
}

fn data_ref<M: Module>(
    module: &mut M,
    builder: &mut FunctionBuilder<'_>,
    bytes: Box<[u8]>,
) -> ModuleResult<(Value, Value)> {
    let ptr = module.target_config().pointer_type();
    let len = builder.ins().iconst(ptr, bytes.len() as i64);
    if bytes.is_empty() {
        return Ok((len, len));
    }
    let mut data = DataDescription::new();
    data.define(bytes);
    let id = module.declare_anonymous_data(false, false)?;
    module.define_data(id, &data)?;
    let symbol = module.declare_data_in_func(id, builder.func);
    Ok((builder.ins().global_value(ptr, symbol), len))
}

/// 有源码位置时把 Velo 入口帧写入生成代码。JIT 和 AOT 共享相同的帧协议。
pub fn define_entry_at<M: Module>(
    module: &mut M,
    body: impl IntoIterator<Item = Instruction>,
    frame: Option<&velo_rt::Frame>,
) -> ModuleResult<FuncId> {
    let ptr = module.target_config().pointer_type();
    let mut sig = module.make_signature();
    sig.params.extend([AbiParam::new(ptr), AbiParam::new(ptr)]);
    let write = module.declare_function("velo_write", Linkage::Import, &sig)?;

    let mut ctx = module.make_context();
    let entry = module.declare_function("velo_main", Linkage::Export, &ctx.func.signature)?;
    ctx.func.name = UserFuncName::user(0, entry.as_u32());
    let write = module.declare_func_in_func(write, &mut ctx.func);
    let mut builder_ctx = FunctionBuilderContext::new();
    let mut builder = FunctionBuilder::new(&mut ctx.func, &mut builder_ctx);
    let block = builder.create_block();
    builder.switch_to_block(block);
    builder.seal_block(block);

    let pop = if let Some(source) = frame {
        let mut sig = module.make_signature();
        sig.returns.push(AbiParam::new(types::I32));
        let pop = module.declare_function("velo_frame_pop", Linkage::Import, &sig)?;
        sig.params.extend([AbiParam::new(ptr); 4]);
        sig.params.extend([AbiParam::new(types::I32); 2]);
        let push = module.declare_function("velo_frame_push", Linkage::Import, &sig)?;
        let push = module.declare_func_in_func(push, builder.func);
        let (name, n) = data_ref(module, &mut builder, source.function.as_bytes().into())?;
        let (file, m) = data_ref(module, &mut builder, source.file.as_bytes().into())?;
        let line = builder.ins().iconst(types::I32, source.line as i64);
        let column = builder.ins().iconst(types::I32, source.column as i64);
        builder.ins().call(push, &[name, n, file, m, line, column]);
        Some(module.declare_func_in_func(pop, builder.func))
    } else {
        None
    };
    for Instruction::Write(bytes) in body {
        if bytes.is_empty() {
            continue;
        }
        let (address, len) = data_ref(module, &mut builder, bytes.into_boxed_slice())?;
        builder.ins().call(write, &[address, len]);
    }
    if let Some(pop) = pop {
        builder.ins().call(pop, &[]);
    }
    builder.ins().return_(&[]);
    builder.finalize();
    module.define_function(entry, &mut ctx)?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_codegen::isa;
    use cranelift_jit::JITBuilder;
    use cranelift_module::default_libcall_names;
    use cranelift_object::ObjectBuilder;
    use object::{Object, ObjectSymbol};

    #[test]
    fn generates_entry_for_jit_and_object() -> ModuleResult<()> {
        let body = || [Instruction::Write(b"Velo\n".to_vec())];
        let mut jit = JITModule::new(JITBuilder::new(default_libcall_names())?);
        define_entry(&mut jit, body())?;
        assert_eq!(jit.declarations().get_data_objects().count(), 1);

        let target = isa::lookup(jit.isa().triple().clone())
            .unwrap()
            .finish(jit.isa().flags().clone())
            .unwrap();
        let builder = ObjectBuilder::new(target, "test", default_libcall_names())?;
        let mut module = ObjectModule::new(builder);
        define_entry(&mut module, body())?;
        let bytes = module.finish().emit().unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        assert!(
            file.symbols().any(|s| {
                s.is_definition() && matches!(s.name(), Ok("velo_main" | "_velo_main"))
            })
        );
        Ok(())
    }
}
