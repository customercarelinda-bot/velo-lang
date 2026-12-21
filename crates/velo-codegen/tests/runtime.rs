//! 从生成代码执行一次容器操作和错误传播，避免只验证导入声明。
use cranelift_codegen::ir::{AbiParam, InstBuilder, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{Linkage, ModuleResult};
use velo_codegen::{Module, runtime_jit};
use velo_rt::{ErrorKind, VeloVec, enter_frame, take_error, velo_vec_new};

#[test]
fn generated_code_reads_a_vector_and_releases_it_on_both_paths() -> ModuleResult<()> {
    let mut jit = runtime_jit()?;
    let ptr = jit.target_config().pointer_type();
    let mut import = |name: &str, params: &[cranelift_codegen::ir::Type]| {
        let mut sig = jit.make_signature();
        sig.params.extend(params.iter().copied().map(AbiParam::new));
        sig.returns.push(AbiParam::new(types::I32));
        jit.declare_function(name, Linkage::Import, &sig)
    };
    let push = import("velo_vec_push", &[ptr, types::I64])?;
    let get = import("velo_vec_get", &[ptr, ptr, ptr])?;
    let release = import("velo_arc_release", &[ptr])?;
    let mut ctx = jit.make_context();
    let sig = &mut ctx.func.signature;
    sig.params.extend([AbiParam::new(ptr); 3]);
    sig.returns.push(AbiParam::new(types::I32));
    let entry = jit.declare_function("read_entry", Linkage::Export, sig)?;
    let push = jit.declare_func_in_func(push, &mut ctx.func);
    let get = jit.declare_func_in_func(get, &mut ctx.func);
    let release = jit.declare_func_in_func(release, &mut ctx.func);

    let mut builder_ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut builder_ctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    b.seal_block(block);
    let [vector, index, out] = b.block_params(block) else {
        unreachable!()
    };
    let (vector, index, out) = (*vector, *index, *out);
    let answer = b.ins().iconst(types::I64, 42);
    b.ins().call(push, &[vector, answer]);
    let call = b.ins().call(get, &[vector, index, out]);
    let code = b.inst_results(call)[0];
    b.ins().call(release, &[vector]);
    b.ins().return_(&[code]);
    b.finalize();
    jit.define_function(entry, &mut ctx)?;
    jit.finalize_definitions()?;

    type Entry = unsafe extern "C" fn(*mut VeloVec<i64>, usize, *mut i64) -> i32;
    let _frame = enter_frame("read", "test.vl", 6, 11);
    // SAFETY: 上述 IR 与 Entry 参数和返回类型完全一致。每次交出一份独占的强引用。
    unsafe {
        let run: Entry = std::mem::transmute(jit.get_finalized_function(entry));
        let mut out = 0;
        assert_eq!(run(velo_vec_new(1), 0, &mut out), 0);
        assert_eq!(out, 42);
        assert_eq!(run(velo_vec_new(1), 1, &mut out), ErrorKind::Bounds.code());
        assert_eq!(out, 42);
        assert!(
            take_error()
                .unwrap()
                .to_string()
                .contains("at read (test.vl:6:11)")
        );
        jit.free_memory();
    }
    Ok(())
}
