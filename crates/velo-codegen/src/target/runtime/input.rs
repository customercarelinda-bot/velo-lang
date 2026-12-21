//! The compact reader stores [cursor, valid length, 64 KiB data] in
//! one managed block. A token may straddle an arbitrary number of reads.
use super::*;
const CHUNK: i64 = 64 * 1024;

pub(super) fn define(rt: &mut Runtime) -> Result<()> {
    rt.function("velo_std_scanner_stdin", 0, |b, _| {
        let size = b.num(CHUNK + 16);
        let plain = b.num(0);
        let handle = b.call("__vrt_new", &[size, plain]);
        b.ret(handle);
    })?;
    rt.function("__vrt_next", 1, |b, a| {
        let index = b.load(a[0], 0);
        let count = b.load(a[0], 8);
        let data = b.ins().iadd_imm(a[0], 16);
        let len = b.num(CHUNK);
        let zero = b.num(0);
        let refill = b.create_block();
        let take = b.block(1);
        let available = b.ins().icmp(UnsignedLessThan, index, count);
        b.ins().brif(available, take, &[index.into()], refill, &[]);
        b.switch_to_block(refill);
        let n = match b.rt.target {
            NativeTarget::LinuxX86_64 => {
                let n = b.call("__vrt_syscall", &[zero, zero, data, len, zero, zero, zero]);
                let restart = b.ins().icmp_imm(Equal, n, -4);
                let check = b.create_block();
                b.ins().brif(restart, refill, &[], check, &[]);
                b.switch_to_block(check);
                n
            }
            NativeTarget::MacosArm64 => b.call("read", &[zero, data, len]),
            NativeTarget::WindowsX86_64 => {
                let x = b.call("_read", &[zero, data, len]);
                let low = b.ins().ireduce(cranelift_codegen::ir::types::I32, x);
                b.ins().sextend(I64, low)
            }
        };
        let success = b.ins().icmp_imm(SignedGreaterThanOrEqual, n, 0);
        b.guard(success, b"read failed\n");
        b.store(a[0], 8, n);
        let eof = b.create_block();
        b.ins().brif(n, take, &[zero.into()], eof, &[]);
        b.switch_to_block(eof);
        let end = b.num(-1);
        b.ret(end);
        b.switch_to_block(take);
        let i = b.block_params(take)[0];
        let ptr = b.ins().iadd(data, i);
        let val = b.ins().uload8(I64, MemFlags::new(), ptr, 0);
        let next = b.ins().iadd_imm(i, 1);
        b.store(a[0], 0, next);
        b.ret(val);
    })?;
    for (name, signed) in [
        ("velo_std_scanner_int", true),
        ("velo_std_scanner_uint", false),
    ] {
        rt.function(name, 1, |b, a| integer(b, a, signed))?;
    }
    rt.function("velo_std_scanner_ints", 2, |b, a| {
        let z = b.num(0);
        let out = b.call("velo_words_with_capacity", &[z, a[1]]);
        let check = b.block(1);
        let read = b.create_block();
        let done = b.create_block();
        b.ins().jump(check, &[a[1].into()]);
        b.switch_to_block(check);
        let n = b.block_params(check)[0];
        b.ins().brif(n, read, &[], done, &[]);
        b.switch_to_block(read);
        let val = b.call("velo_std_scanner_int", &[a[0]]);
        b.call("velo_words_push", &[out, val]);
        let next = b.ins().iadd_imm(n, -1);
        b.ins().jump(check, &[next.into()]);
        b.switch_to_block(done);
        b.ret(out);
    })
}

fn integer(b: &mut Body<'_>, a: &[Value], signed: bool) {
    let space = b.create_block();
    let begin = b.create_block();
    b.ins().jump(space, &[]);
    b.switch_to_block(space);
    let ch = b.call("__vrt_next", a);
    let skip = b.ins().icmp_imm(UnsignedLessThanOrEqual, ch, 32);
    b.ins().brif(skip, space, &[], begin, &[]);
    b.switch_to_block(begin);
    let minus = b.ins().icmp_imm(Equal, ch, 45);
    let plus = b.ins().icmp_imm(Equal, ch, 43);
    let sign = if signed {
        b.ins().bor(minus, plus)
    } else {
        plus
    };
    let first = b.create_block();
    let read = b.block(2);
    let done = b.create_block();
    let z = b.num(0);
    let limit = b.num(if signed {
        i64::MAX / 10
    } else {
        (u64::MAX / 10) as i64
    });
    let max_digit = if signed {
        let abs_min = b.num(8);
        let max = b.num(7);
        b.ins().select(minus, abs_min, max)
    } else {
        b.num(5)
    };
    b.ins().brif(sign, first, &[], read, &[ch.into(), z.into()]);
    b.switch_to_block(first);
    let next = b.call("__vrt_next", a);
    b.ins().jump(read, &[next.into(), z.into()]);
    b.switch_to_block(read);
    let byte = b.block_params(read)[0];
    let n = b.block_params(read)[1];
    let digit = b.ins().iadd_imm(byte, -48);
    let ok = b.ins().icmp_imm(UnsignedLessThan, digit, 10);
    b.guard(ok, b"expected an integer on stdin\n");
    let small = b.ins().icmp(UnsignedLessThan, n, limit);
    let last = b.ins().icmp(Equal, n, limit);
    let valid_last = b.ins().icmp(UnsignedLessThanOrEqual, digit, max_digit);
    let tail = b.ins().band(last, valid_last);
    let valid = b.ins().bor(small, tail);
    b.guard(valid, b"input integer overflow\n");
    let product = b.ins().imul_imm(n, 10);
    let value = b.ins().iadd(product, digit);
    let next = b.call("__vrt_next", a);
    let end = b.ins().icmp_imm(SignedLessThanOrEqual, next, 32);
    b.ins()
        .brif(end, done, &[], read, &[next.into(), value.into()]);
    b.switch_to_block(done);
    let negative = b.ins().ineg(value);
    let result = b.ins().select(minus, negative, value);
    b.ret(result);
}
