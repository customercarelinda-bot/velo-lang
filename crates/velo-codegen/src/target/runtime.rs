//! Generate a small target-ABI runtime using the same Cranelift ISA as the
//! program. Linux needs only a syscall gateway. Other platforms use the
//! operating system's CRT for byte I/O, allocation and process termination.
mod input;
mod memory;
mod text;
use super::NativeTarget;
use cranelift_codegen::ir::{
    AbiParam, Block, InstBuilder, MemFlags, Value, condcodes::IntCC::*, types::I64,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::ops::{Deref, DerefMut};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Runtime {
    module: ObjectModule,
    target: NativeTarget,
}
struct Body<'a> {
    rt: &'a mut Runtime,
    b: FunctionBuilder<'a>,
    error: Option<String>,
}

impl<'a> Deref for Body<'a> {
    type Target = FunctionBuilder<'a>;
    fn deref(&self) -> &Self::Target {
        &self.b
    }
}
impl DerefMut for Body<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.b
    }
}

impl Body<'_> {
    fn num(&mut self, x: i64) -> Value {
        self.ins().iconst(I64, x)
    }
    fn load(&mut self, ptr: Value, offset: i32) -> Value {
        self.ins().load(I64, MemFlags::new(), ptr, offset)
    }
    fn store(&mut self, ptr: Value, offset: i32, v: Value) {
        self.ins().store(MemFlags::new(), v, ptr, offset);
    }
    fn call(&mut self, name: &'static str, args: &[Value]) -> Value {
        let id = match self.rt.declare(name, args.len(), Linkage::Import) {
            Ok(id) => id,
            Err(e) => {
                self.error = Some(e);
                return self.num(0);
            }
        };
        let callee = self.rt.module.declare_func_in_func(id, self.b.func);
        let call = self.b.ins().call(callee, args);
        self.b.inst_results(call)[0]
    }
    fn data(&mut self, bytes: &[u8]) -> Value {
        let m = &mut self.rt.module;
        let mut d = DataDescription::new();
        d.define(bytes.into());
        let obj = m.declare_anonymous_data(false, false).and_then(|id| {
            m.define_data(id, &d)?;
            Ok(id)
        });
        match obj {
            Ok(id) => {
                let gv = m.declare_data_in_func(id, self.b.func);
                self.b.ins().global_value(I64, gv)
            }
            Err(e) => {
                self.error = Some(err(e));
                self.num(0)
            }
        }
    }
    fn ret(&mut self, v: Value) {
        self.ins().return_(&[v]);
    }
    fn zero(&mut self) {
        let z = self.num(0);
        self.ret(z);
    }
    fn block(&mut self, n: usize) -> Block {
        let block = self.create_block();
        for _ in 0..n {
            self.append_block_param(block, I64);
        }
        block
    }
    fn guard(&mut self, good: Value, msg: &'static [u8]) {
        let ok = self.create_block();
        let bad = self.create_block();
        self.set_cold_block(bad);
        self.ins().brif(good, ok, &[], bad, &[]);
        self.switch_to_block(bad);
        let p = self.data(msg);
        let n = self.num(msg.len() as i64);
        self.call("velo_panic", &[p, n]);
        self.ins()
            .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
        self.switch_to_block(ok);
    }
}

impl Runtime {
    fn declare(
        &mut self,
        name: &str,
        count: usize,
        linkage: Linkage,
    ) -> Result<cranelift_module::FuncId> {
        let mut sig = self.module.make_signature();
        sig.params.resize(count, AbiParam::new(I64));
        sig.returns.push(AbiParam::new(I64));
        self.module
            .declare_function(name, linkage, &sig)
            .map_err(err)
    }
    fn function(
        &mut self,
        name: &str,
        n: usize,
        emit: impl FnOnce(&mut Body<'_>, &[Value]),
    ) -> Result<()> {
        let linkage = if name.starts_with("__vrt_") {
            Linkage::Hidden
        } else {
            Linkage::Export
        };
        let id = self.declare(name, n, linkage)?;
        let mut ctx = self.module.make_context();
        ctx.func.signature = self
            .module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        let mut frontend = FunctionBuilderContext::new();
        let b = FunctionBuilder::new(&mut ctx.func, &mut frontend);
        let mut code = Body {
            rt: self,
            b,
            error: None,
        };
        let entry = code.create_block();
        code.append_block_params_for_function_params(entry);
        code.switch_to_block(entry);
        let args = code.block_params(entry).to_vec();
        emit(&mut code, &args);
        if let Some(e) = code.error {
            return Err(e);
        }
        code.seal_all_blocks();
        code.b.finalize();
        self.module
            .define_function(id, &mut ctx)
            .map_err(|e| format!("compact runtime {name}: {e}"))?;
        Ok(())
    }
}

// Linux x86-64 syscall convention differs from System V in its fourth
// argument register. This gateway takes number, arg1...arg6 and returns
// RAX unchanged, including negative error numbers.
fn platform(rt: &mut Runtime) -> Result<()> {
    if rt.target == NativeTarget::LinuxX86_64 {
        let id = rt.declare("__vrt_syscall", 7, Linkage::Hidden)?;
        rt.module
            .define_function_bytes(
                id,
                16,
                &[
                    0x48, 0x89, 0xf8, // mov rax,rdi
                    0x48, 0x89, 0xf7, // mov rdi,rsi
                    0x48, 0x89, 0xd6, // mov rsi,rdx
                    0x48, 0x89, 0xca, // mov rdx,rcx
                    0x4d, 0x89, 0xc2, // mov r10,r8
                    0x4d, 0x89, 0xc8, // mov r8,r9
                    0x4c, 0x8b, 0x4c, 0x24, 0x08, // mov r9,[rsp+8]
                    0x0f, 0x05, 0xc3, // syscall; ret
                ],
                &[],
            )
            .map_err(err)?;
    }
    rt.function("__vrt_exit", 1, |b, a| {
        if b.rt.target == NativeTarget::LinuxX86_64 {
            let exit = b.num(60);
            let z = b.num(0);
            b.call("__vrt_syscall", &[exit, a[0], z, z, z, z, z]);
        } else {
            b.call("_exit", a);
        }
        b.ins()
            .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
    })?;
    rt.function("__vrt_output", 3, |b, a| {
        let next = b.block(2);
        let write = b.create_block();
        let done = b.create_block();
        let fail = b.create_block();
        b.ins().jump(next, &[a[1].into(), a[2].into()]);
        b.switch_to_block(next);
        let ptr = b.block_params(next)[0];
        let len = b.block_params(next)[1];
        b.ins().brif(len, write, &[], done, &[]);
        b.switch_to_block(write);
        let wrote = match b.rt.target {
            NativeTarget::LinuxX86_64 => {
                let nr = b.num(1);
                let z = b.num(0);
                let n = b.call("__vrt_syscall", &[nr, a[0], ptr, len, z, z, z]);
                let restart = b.ins().icmp_imm(Equal, n, -4);
                let check = b.create_block();
                b.ins()
                    .brif(restart, next, &[ptr.into(), len.into()], check, &[]);
                b.switch_to_block(check);
                n
            }
            NativeTarget::WindowsX86_64 => {
                let n = b.call("_write", &[a[0], ptr, len]);
                let v = b.ins().ireduce(cranelift_codegen::ir::types::I32, n);
                b.ins().sextend(I64, v)
            }
            NativeTarget::MacosArm64 => b.call("write", &[a[0], ptr, len]),
        };
        let ok = b.ins().icmp_imm(SignedGreaterThan, wrote, 0);
        let new = b.ins().iadd(ptr, wrote);
        let rem = b.ins().isub(len, wrote);
        b.ins().brif(ok, next, &[new.into(), rem.into()], fail, &[]);
        b.switch_to_block(fail);
        let status = b.num(1);
        b.call("__vrt_exit", &[status]);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.zero();
    })?;
    rt.function("velo_write", 2, |b, a| {
        let out = b.num(1);
        let written = b.call("__vrt_output", &[out, a[0], a[1]]);
        b.ret(written);
    })?;
    rt.function("velo_panic", 2, |b, a| {
        let stderr = b.num(2);
        b.call("__vrt_output", &[stderr, a[0], a[1]]);
        b.call("velo_error_print", &[]);
        let code = b.num(1);
        b.call("__vrt_exit", &[code]);
        b.ins()
            .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
    })?;
    Ok(())
}

pub(super) fn object(target: NativeTarget) -> Result<Vec<u8>> {
    let isa =
        crate::TargetCpu::Generic.build_isa(velo_ir::OptLevel::O2, false, false, Some(target))?;
    let builder = ObjectBuilder::new(
        isa,
        "velo-rt-compact",
        cranelift_module::default_libcall_names(),
    )
    .map_err(err)?;
    let mut rt = Runtime {
        module: ObjectModule::new(builder),
        target,
    };
    platform(&mut rt)?;
    memory::define(&mut rt)?;
    input::define(&mut rt)?;
    text::define(&mut rt)?;
    rt.module.finish().emit().map_err(err)
}
