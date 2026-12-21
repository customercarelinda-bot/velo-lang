use super::*;
use cranelift_codegen::ir::types::I8;

// Object header immediately before each returned pointer: allocated
// size, strong count, kind, reserved. Strings own their trailing bytes.
// Numeric vector backings have their own allocation for geometric growth.
pub(super) fn define(rt: &mut Runtime) -> Result<()> {
    rt.function("__vrt_new", 2, |b, a| {
        let safe = b.ins().icmp_imm(UnsignedLessThan, a[0], i64::MAX - 32);
        b.guard(safe, b"allocation overflow\n");
        let size = b.ins().iadd_imm(a[0], 32);
        let z = b.num(0);
        let ptr = if b.rt.target == NativeTarget::LinuxX86_64 {
            let nr = b.num(9);
            let rw = b.num(3);
            let flags = b.num(0x22);
            let fd = b.num(-1);
            b.call("__vrt_syscall", &[nr, z, size, rw, flags, fd, z])
        } else {
            let one = b.num(1);
            b.call("calloc", &[one, size])
        };
        let good = b.ins().icmp_imm(SignedGreaterThan, ptr, 0);
        b.guard(good, b"allocation failed\n");
        b.store(ptr, 0, size);
        let count = b.num(1);
        b.store(ptr, 8, count);
        b.store(ptr, 16, a[1]);
        let value = b.ins().iadd_imm(ptr, 32);
        b.ret(value);
    })?;
    rt.function("__vrt_copy", 3, |b, a| {
        let next = b.block(1);
        let copy = b.create_block();
        let done = b.create_block();
        let z = b.num(0);
        b.ins().jump(next, &[z.into()]);
        b.switch_to_block(next);
        let i = b.block_params(next)[0];
        let more = b.ins().icmp(UnsignedLessThan, i, a[2]);
        b.ins().brif(more, copy, &[], done, &[]);
        b.switch_to_block(copy);
        let dst = b.ins().iadd(a[0], i);
        let src = b.ins().iadd(a[1], i);
        let byte = b.ins().load(I8, MemFlags::new(), src, 0);
        b.ins().store(MemFlags::new(), byte, dst, 0);
        let inc = b.ins().iadd_imm(i, 1);
        b.ins().jump(next, &[inc.into()]);
        b.switch_to_block(done);
        b.ret(a[0]);
    })?;
    rt.function("velo_arc_retain", 1, |b, a| {
        let add = b.create_block();
        let done = b.create_block();
        b.ins().brif(a[0], add, &[], done, &[]);
        b.switch_to_block(add);
        let refs = b.load(a[0], -24);
        let n = b.ins().iadd_imm(refs, 1);
        b.store(a[0], -24, n);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.zero();
    })?;
    rt.function("velo_arc_release", 1, |b, a| {
        let drop = b.create_block();
        let release = b.create_block();
        let done = b.create_block();
        b.ins().brif(a[0], release, &[], done, &[]);
        b.switch_to_block(release);
        let refs = b.load(a[0], -24);
        let n = b.ins().iadd_imm(refs, -1);
        b.store(a[0], -24, n);
        b.ins().brif(n, done, &[], drop, &[]);
        b.switch_to_block(drop);
        b.call("velo_unique_destroy", a);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.zero();
    })?;
    rt.function("velo_unique_destroy", 1, |b, a| {
        let release = b.create_block();
        let vector = b.create_block();
        let free = b.create_block();
        let done = b.create_block();
        b.ins().brif(a[0], release, &[], done, &[]);
        b.switch_to_block(release);
        let kind = b.load(a[0], -16);
        b.ins().brif(kind, vector, &[], free, &[]);
        b.switch_to_block(vector);
        let backing = b.load(a[0], 0);
        b.call("velo_unique_destroy", &[backing]);
        b.ins().jump(free, &[]);
        b.switch_to_block(free);
        let p = b.ins().iadd_imm(a[0], -32);
        if b.rt.target == NativeTarget::LinuxX86_64 {
            let len = b.load(p, 0);
            let nr = b.num(11);
            let z = b.num(0);
            b.call("__vrt_syscall", &[nr, p, len, z, z, z, z]);
        } else {
            b.call("free", &[p]);
        }
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.zero();
    })?;
    rt.function("velo_unique_check", 1, |b, a| {
        let count = b.load(a[0], -24);
        let ok = b.ins().icmp_imm(Equal, count, 1);
        let result = b.ins().uextend(I64, ok);
        b.ret(result);
    })?;
    rt.function("velo_record_new", 3, |b, a| {
        let plain = b.ins().icmp_imm(Equal, a[2], 0);
        b.guard(plain, b"reference fields need a full Velo runtime\n");
        let size = b.ins().iadd_imm(a[0], 16);
        let z = b.num(0);
        let obj = b.call("__vrt_new", &[size, z]);
        b.store(obj, 0, a[0]);
        b.ret(obj);
    })?;
    vector(rt)
}

fn backing(b: &mut Body<'_>, count: Value) -> Value {
    let ok = b.ins().icmp_imm(UnsignedLessThan, count, 1 << 59);
    b.guard(ok, b"vector capacity overflow\n");
    let bytes = b.ins().ishl_imm(count, 3);
    let z = b.num(0);
    b.call("__vrt_new", &[bytes, z])
}
fn at(b: &mut Body<'_>, vec: Value, i: Value) -> Value {
    let ptr = b.load(vec, 0);
    let offset = b.ins().ishl_imm(i, 3);
    b.ins().iadd(ptr, offset)
}

fn vector(rt: &mut Runtime) -> Result<()> {
    rt.function("velo_words_with_capacity", 2, |b, a| {
        let scalar = b.ins().icmp_imm(Equal, a[0], 0);
        b.guard(scalar, b"reference vectors need a full Velo runtime\n");
        let size = b.num(24);
        let kind = b.num(1);
        let v = b.call("__vrt_new", &[size, kind]);
        let ptr = backing(b, a[1]);
        b.store(v, 0, ptr);
        b.store(v, 16, a[1]);
        b.ret(v);
    })?;
    rt.function("velo_words_new", 1, |b, a| {
        let z = b.num(0);
        let v = b.call("velo_words_with_capacity", &[a[0], z]);
        b.ret(v);
    })?;
    rt.function("velo_words_filled", 2, |b, a| {
        let z = b.num(0);
        let count = b.ins().smax(a[1], z);
        let v = b.call("velo_words_with_capacity", &[z, count]);
        b.store(v, 8, count);
        let check = b.block(1);
        let write = b.create_block();
        let done = b.create_block();
        b.ins().jump(check, &[z.into()]);
        b.switch_to_block(check);
        let i = b.block_params(check)[0];
        let more = b.ins().icmp(UnsignedLessThan, i, count);
        b.ins().brif(more, write, &[], done, &[]);
        b.switch_to_block(write);
        let addr = at(b, v, i);
        b.store(addr, 0, a[0]);
        let next = b.ins().iadd_imm(i, 1);
        b.ins().jump(check, &[next.into()]);
        b.switch_to_block(done);
        b.ret(v);
    })?;
    for (name, off) in [("velo_words_data", 0), ("velo_words_len", 8)] {
        rt.function(name, 1, |b, a| {
            let result = b.load(a[0], off);
            b.ret(result);
        })?;
    }
    rt.function("velo_words_push", 2, |b, a| {
        let len = b.load(a[0], 8);
        let cap = b.load(a[0], 16);
        let full = b.ins().icmp(Equal, len, cap);
        let grow = b.create_block();
        let put = b.create_block();
        b.ins().brif(full, grow, &[], put, &[]);
        b.switch_to_block(grow);
        let twice = b.ins().iadd(cap, cap);
        let min = b.num(4);
        let size = b.ins().umax(twice, min);
        let ptr = backing(b, size);
        let old = b.load(a[0], 0);
        let bytes = b.ins().ishl_imm(len, 3);
        b.call("__vrt_copy", &[ptr, old, bytes]);
        b.call("velo_unique_destroy", &[old]);
        b.store(a[0], 0, ptr);
        b.store(a[0], 16, size);
        b.ins().jump(put, &[]);
        b.switch_to_block(put);
        let addr = at(b, a[0], len);
        b.store(addr, 0, a[1]);
        let end = b.ins().iadd_imm(len, 1);
        b.store(a[0], 8, end);
        b.zero();
    })?;
    for (name, n) in [
        ("velo_words_get", 2),
        ("velo_words_set", 3),
        ("velo_unique_words_set", 3),
    ] {
        rt.function(name, n, |b, a| {
            let len = b.load(a[0], 8);
            let ok = b.ins().icmp(UnsignedLessThan, a[1], len);
            b.guard(ok, b"vector index out of bounds\n");
            let addr = at(b, a[0], a[1]);
            if n == 2 {
                let x = b.load(addr, 0);
                b.ret(x);
            } else {
                b.store(addr, 0, a[2]);
                b.zero();
            }
        })?;
    }
    Ok(())
}
