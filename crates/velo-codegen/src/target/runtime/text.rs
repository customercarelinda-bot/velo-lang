use super::*;
use cranelift_codegen::ir::{StackSlotData, StackSlotKind};

fn byte(b: &mut Body<'_>, addr: Value, v: Value) {
    b.ins().istore8(MemFlags::new(), v, addr, 0);
}

fn fmt_number(b: &mut Body<'_>, a: &[Value]) {
    let ptr = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 32, 3));
    let end = b.ins().stack_addr(I64, ptr, 32);
    let signed = b.create_block();
    let unsigned = b.create_block();
    let boolean = b.create_block();
    let other = b.create_block();
    let kind = b.ins().icmp_imm(Equal, a[1], 0);
    b.ins().brif(kind, signed, &[], unsigned, &[]);
    b.switch_to_block(unsigned);
    let is_bool = b.ins().icmp_imm(Equal, a[1], 3);
    b.ins().brif(is_bool, boolean, &[], other, &[]);
    b.switch_to_block(boolean);
    let yes = b.data(b"true");
    let no = b.data(b"false");
    let n = b.num(4);
    let m = b.num(5);
    let p = b.ins().select(a[0], yes, no);
    let len = b.ins().select(a[0], n, m);
    let s = b.call("velo_str_new", &[p, len]);
    b.ret(s);
    b.switch_to_block(other);
    let is_char = b.ins().icmp_imm(Equal, a[1], 4);
    let character = b.create_block();
    let uint = b.create_block();
    b.ins().brif(is_char, character, &[], uint, &[]);
    b.switch_to_block(character);
    let write = b.block(3);
    let mut limit = 0x80;
    let mut addr = end;
    let mut scalar = a[0];
    for (prefix, width) in [(0, 1), (0xc0, 2), (0xe0, 3), (0xf0, 4)] {
        let done = b.ins().icmp_imm(UnsignedLessThan, a[0], limit);
        let next = b.create_block();
        let len = b.num(width);
        let head = b.ins().bor_imm(scalar, prefix);
        addr = b.ins().iadd_imm(addr, -1);
        b.ins().brif(
            done,
            write,
            &[addr.into(), head.into(), len.into()],
            next,
            &[],
        );
        b.switch_to_block(next);
        let suffix = b.ins().band_imm(scalar, 63);
        let suffix = b.ins().bor_imm(suffix, 128);
        byte(b, addr, suffix);
        scalar = b.ins().ushr_imm(scalar, 6);
        limit = match width {
            1 => 2048,
            2 => 65536,
            _ => 0x110000,
        };
    }
    b.ins()
        .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
    b.switch_to_block(write);
    let ptr = b.block_params(write)[0];
    let head = b.block_params(write)[1];
    let bytes = b.block_params(write)[2];
    byte(b, ptr, head);
    let s = b.call("velo_str_new", &[ptr, bytes]);
    b.ret(s);
    b.switch_to_block(uint);
    let valid = b.ins().icmp_imm(Equal, a[1], 1);
    b.guard(
        valid,
        b"floating-point display needs the full Velo runtime\n",
    );
    b.ins().jump(signed, &[]);
    b.switch_to_block(signed);
    let is_signed = b.ins().icmp_imm(Equal, a[1], 0);
    let negative = b.ins().icmp_imm(SignedLessThan, a[0], 0);
    let neg = b.ins().band(is_signed, negative);
    let absolute = b.ins().ineg(a[0]);
    let x = b.ins().select(neg, absolute, a[0]);
    let radix = b.num(10);
    let digits = b.block(2);
    let finish = b.create_block();
    b.ins().jump(digits, &[end.into(), x.into()]);
    b.switch_to_block(digits);
    let cursor = b.block_params(digits)[0];
    let v = b.block_params(digits)[1];
    let at = b.ins().iadd_imm(cursor, -1);
    let digit = b.ins().urem(v, radix);
    let q = b.ins().udiv(v, radix);
    let digit = b.ins().iadd_imm(digit, 48);
    byte(b, at, digit);
    b.ins().brif(q, digits, &[at.into(), q.into()], finish, &[]);
    b.switch_to_block(finish);
    let sign = b.ins().iadd_imm(at, -1);
    let minus = b.num(45);
    byte(b, sign, minus);
    let start = b.ins().select(neg, sign, at);
    let len = b.ins().isub(end, start);
    let s = b.call("velo_str_new", &[start, len]);
    b.ret(s);
}

pub(super) fn define(rt: &mut Runtime) -> Result<()> {
    rt.function("velo_str_intern", 2, |b, a| {
        let value = b.call("velo_str_new", a);
        b.ret(value);
    })?;
    rt.function("velo_str_new", 2, |b, a| {
        let z = b.num(0);
        let size = b.ins().iadd_imm(a[1], 8);
        let p = b.call("__vrt_new", &[size, z]);
        b.store(p, 0, a[1]);
        let dst = b.ins().iadd_imm(p, 8);
        b.call("__vrt_copy", &[dst, a[0], a[1]]);
        b.ret(p);
    })?;
    rt.function("velo_str_data", 1, |b, a| {
        let ptr = b.ins().iadd_imm(a[0], 8);
        b.ret(ptr);
    })?;
    rt.function("velo_str_len", 1, |b, a| {
        let n = b.load(a[0], 0);
        b.ret(n);
    })?;
    rt.function("velo_str_concat", 2, |b, a| {
        let n = b.load(a[0], 0);
        let m = b.load(a[1], 0);
        let len = b.ins().iadd(n, m);
        let size = b.ins().iadd_imm(len, 8);
        let z = b.num(0);
        let ptr = b.call("__vrt_new", &[size, z]);
        b.store(ptr, 0, len);
        let left = b.ins().iadd_imm(a[0], 8);
        let right = b.ins().iadd_imm(a[1], 8);
        let dst = b.ins().iadd_imm(ptr, 8);
        b.call("__vrt_copy", &[dst, left, n]);
        let second = b.ins().iadd(dst, n);
        b.call("__vrt_copy", &[second, right, m]);
        b.ret(ptr);
    })?;
    rt.function("velo_format_word", 2, fmt_number)?;
    rt.function("velo_std_io_write", 1, |b, a| {
        let start = b.ins().iadd_imm(a[0], 8);
        let len = b.load(a[0], 0);
        b.call("velo_write", &[start, len]);
        b.zero();
    })?;
    rt.function("velo_print_word", 2, |b, a| {
        let is_string = b.ins().icmp_imm(Equal, a[1], 5);
        let text = b.create_block();
        let other = b.create_block();
        let done = b.create_block();
        b.ins().brif(is_string, text, &[], other, &[]);
        b.switch_to_block(text);
        b.call("velo_std_io_write", &[a[0]]);
        b.ins().jump(done, &[]);
        b.switch_to_block(other);
        let formatted = b.call("velo_format_word", a);
        b.call("velo_std_io_write", &[formatted]);
        b.call("velo_unique_destroy", &[formatted]);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        let nl = b.data(b"\n");
        let n = b.num(1);
        b.call("velo_write", &[nl, n]);
        b.zero();
    })?;
    frames(rt)
}

// Backtrace stack for compact applications: retain the first 128 frames.
// The stack count also lets the Rust CRT entry detect unbalanced calls.
fn frames(rt: &mut Runtime) -> Result<()> {
    let mut d = DataDescription::new();
    d.define_zeroinit(8 + 128 * 32);
    d.set_align(8);
    let id = rt.module.declare_anonymous_data(true, false).map_err(err)?;
    rt.module.define_data(id, &d).map_err(err)?;
    let stack = |b: &mut Body<'_>| {
        let gv = b.rt.module.declare_data_in_func(id, b.b.func);
        let data = b.b.ins().global_value(I64, gv);
        (data, b.load(data, 0))
    };
    rt.function("velo_frame_push", 6, |b, a| {
        let (base, count) = stack(b);
        let next = b.ins().iadd_imm(count, 1);
        b.store(base, 0, next);
        let ok = b.ins().icmp_imm(UnsignedLessThan, count, 128);
        let push = b.create_block();
        let done = b.create_block();
        b.ins().brif(ok, push, &[], done, &[]);
        b.switch_to_block(push);
        let offset = b.ins().ishl_imm(count, 5);
        let row = b.ins().iadd(base, offset);
        for i in 0..4 {
            b.store(row, (i * 8 + 8) as i32, a[i]);
        }
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.zero();
    })?;
    rt.function("velo_frame_pop", 0, |b, _| {
        let (base, count) = stack(b);
        let prev = b.ins().iadd_imm(count, -1);
        b.store(base, 0, prev);
        b.zero();
    })?;
    rt.function("velo_error_code", 0, |b, _| {
        let (_, depth) = stack(b);
        b.ret(depth);
    })?;
    rt.function("velo_error_print", 0, |b, _| {
        let (base, count) = stack(b);
        let cap = b.num(128);
        let n = b.ins().umin(count, cap);
        let check = b.block(1);
        let show = b.create_block();
        let done = b.create_block();
        b.ins().jump(check, &[n.into()]);
        b.switch_to_block(check);
        let i = b.block_params(check)[0];
        b.ins().brif(i, show, &[], done, &[]);
        b.switch_to_block(show);
        let prev = b.ins().iadd_imm(i, -1);
        let offset = b.ins().ishl_imm(prev, 5);
        let row = b.ins().iadd(base, offset);
        let out = b.num(2);
        let at = b.data(b"\n  at ");
        let six = b.num(6);
        b.call("__vrt_output", &[out, at, six]);
        let name = b.load(row, 8);
        let size = b.load(row, 16);
        b.call("__vrt_output", &[out, name, size]);
        let space = b.data(b" ");
        let one = b.num(1);
        b.call("__vrt_output", &[out, space, one]);
        let file = b.load(row, 24);
        let size = b.load(row, 32);
        b.call("__vrt_output", &[out, file, size]);
        b.ins().jump(check, &[prev.into()]);
        b.switch_to_block(done);
        b.zero();
    })
}
