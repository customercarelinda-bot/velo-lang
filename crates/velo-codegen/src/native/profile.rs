//! AOT 计数区是目标文件私有数据，不需要全局注册或逐次调用运行时。
use super::{Result, abi, describe};
use cranelift_codegen::ir::{
    AtomicRmwOp, InstBuilder, MemFlags, Value, condcodes::IntCC, types::I64,
};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::{DataDescription, DataId, Linkage, Module};
use velo_ir::{Counter, Ret};
use velo_opt::pgo::Schema;

#[derive(Clone, Copy)]
pub(super) struct Table {
    pub id: DataId,
    pub(super) slots: u32,
}

impl Table {
    pub fn create(module: &mut impl Module, schema: Schema) -> Result<Self> {
        if schema.slots == 0 || schema.slots > (i32::MAX as u32 - 32) / 8 {
            return Err("invalid profile table size".into());
        }
        let mut bytes = vec![0u8; 32 + schema.slots as usize * 8];
        bytes[..32].copy_from_slice(&schema.digest);
        let mut desc = DataDescription::new();
        desc.set_align(8);
        desc.define(bytes.into_boxed_slice());
        let id = module
            .declare_anonymous_data(true, false)
            .map_err(describe)?;
        module.define_data(id, &desc).map_err(describe)?;
        Ok(Self {
            id,
            slots: schema.slots,
        })
    }

    pub fn increment(
        self,
        b: &mut FunctionBuilder<'_>,
        base: Value,
        start: u32,
        counter: Counter,
        value: impl Fn(u32) -> Value,
    ) -> Result<Value> {
        if u64::from(start) + counter.slots() > u64::from(self.slots) {
            return Err("counter outside PGO table".into());
        }
        let first = b.ins().iadd_imm(base, 32 + 8 * i64::from(start));
        let ptr = match counter {
            Counter::Single => first,
            Counter::Branch(c) => {
                let second = b.ins().iadd_imm(first, 8);
                b.ins().select(value(c), first, second)
            }
            Counter::Switch(i, n) => {
                let v = value(i);
                let count = b.ins().iconst(I64, i64::from(n));
                let in_range = b.ins().icmp(IntCC::UnsignedLessThan, v, count);
                let index = b.ins().select(in_range, v, count);
                let offset = b.ins().ishl_imm(index, 3);
                b.ins().iadd(first, offset)
            }
        };
        let one = b.ins().iconst(I64, 1);
        b.ins()
            .atomic_rmw(I64, MemFlags::new(), AtomicRmwOp::Add, ptr, one);
        Ok(b.ins().iconst(I64, 0))
    }

    pub fn flush(self, module: &mut impl Module, b: &mut FunctionBuilder<'_>) -> Result<()> {
        let name = "velo_profile_write";
        let sig = abi::signature(module, name, 2, Ret::I32);
        let id = module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(describe)?;
        let callee = module.declare_func_in_func(id, b.func);
        let data = module.declare_data_in_func(self.id, b.func);
        let ptr = b.ins().global_value(I64, data);
        let n = b.ins().iconst(I64, i64::from(self.slots));
        b.ins().call(callee, &[ptr, n]);
        Ok(())
    }
}
