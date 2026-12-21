use super::*;

/// 持有可执行内存。交互式会话中，已生成的闭包可能跨多次输入引用此模块。
pub struct JitCode {
    module: Option<JITModule>,
    entry: *const u8,
}

impl JitCode {
    pub fn compile(program: &Program, frames: &SourceMap) -> Result<Self> {
        Self::compile_for_cpu(program, frames, TargetCpu::default())
    }

    pub fn compile_for_cpu(program: &Program, frames: &SourceMap, cpu: TargetCpu) -> Result<Self> {
        let isa = cpu.isa(OptLevel::O0, true, false)?;
        let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
        builder.symbols(velo_rt::runtime_symbols());
        let mut code = Self {
            module: Some(JITModule::new(builder)),
            entry: std::ptr::null(),
        };
        let module = code.module.as_mut().unwrap();
        let entry = compile(module, program, frames, &mut Listings::default(), None)?;
        module.finalize_definitions().map_err(describe)?;
        code.entry = module.get_finalized_function(entry);
        Ok(code)
    }

    /// # Safety
    /// 只运行由可信前端生成的 IR，所有输入地址必须有效，调用约定必须匹配。
    /// 在本对象销毁前需结束依赖它的任务，释放引用其代码和数据的全部对象。
    pub unsafe fn run(&self) -> Result<()> {
        velo_rt::velo_error_clear();
        // SAFETY: define_entry 总是声明无参、无返回值的本机 C ABI 入口。
        unsafe {
            let start: unsafe extern "C" fn() = std::mem::transmute(self.entry);
            start();
        }
        match velo_rt::take_error() {
            Some(error) => Err(error.to_string()),
            None => Ok(()),
        }
    }
}

impl Drop for JitCode {
    fn drop(&mut self) {
        if let Some(module) = self.module.take() {
            // SAFETY: 未调用时没有外部地址，调用后由 run 的调用方保证。
            unsafe { module.free_memory() };
        }
    }
}
