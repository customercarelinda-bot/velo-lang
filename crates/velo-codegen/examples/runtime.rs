//! 同一份 Velo 程序可以直接 JIT 运行，也可以写为待静态链接的目标文件。
use cranelift_codegen::isa;
use cranelift_module::default_libcall_names;
use cranelift_object::ObjectBuilder;
use velo_codegen::{Module, ObjectModule, define_entry_at, runtime_jit};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = include_str!("../../../examples/runtime.vl");
    let module = velo_parser::parse(source).map_err(|d| d.render("runtime.vl", source))?;
    let entry = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            velo_ast::ItemKind::Function(f) if f.signature.name.text == "main" => {
                Some(&f.signature.name)
            }
            _ => None,
        })
        .ok_or("runtime.vl has no main function")?;
    let prefix = &source[..entry.span.start];
    let frame = velo_rt::Frame {
        function: entry.text.clone(),
        file: "examples/runtime.vl".into(),
        line: 1 + prefix.bytes().filter(|&b| b == b'\n').count() as u32,
        column: 1 + prefix.rsplit('\n').next().unwrap_or("").chars().count() as u32,
    };
    let input = velo_sema::check(module).map_err(|d| d.render("runtime.vl", source))?;
    let body = velo_ir::lower(input);
    let mut jit = runtime_jit()?;
    if let Some(output) = std::env::args_os().nth(1) {
        let target = isa::lookup(jit.isa().triple().clone())?.finish(jit.isa().flags().clone())?;
        let mut object = ObjectModule::new(ObjectBuilder::new(
            target,
            "runtime",
            default_libcall_names(),
        )?);
        define_entry_at(&mut object, body, Some(&frame))?;
        std::fs::write(output, object.finish().emit()?)?;
    } else {
        let entry = define_entry_at(&mut jit, body, Some(&frame))?;
        jit.finalize_definitions()?;
        // SAFETY: define_entry 的签名固定为无参、无返回值的系统 C 调用约定。
        // 该示例只有同步写操作，入口返回时已没有引用生成代码的任务。
        unsafe {
            let run: unsafe extern "C" fn() =
                std::mem::transmute(jit.get_finalized_function(entry));
            run();
            jit.free_memory();
        }
        if let Some(error) = velo_rt::take_error() {
            return Err(error.into());
        }
    }
    Ok(())
}
