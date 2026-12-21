//! Decode the same x86-64 buffer that Cranelift hands to the object writer.
//! The prologue starts at 0. Additional code roots come from finalized machine
//! blocks, so cases targeted only via an indirect jump are also discoverable.
use cranelift_codegen::{
    CompiledCode, FinalizedMachReloc, FinalizedRelocTarget,
    ir::{ExternalName, Function},
};
use cranelift_module::{DataId, FuncId, Module};
use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Formatter, Instruction, IntelFormatter, OpKind,
};
use std::fmt::Write;

fn relocation<'a>(
    relocs: &[&'a FinalizedMachReloc],
    inst: &Instruction,
) -> Option<&'a FinalizedMachReloc> {
    let i = relocs.partition_point(|r| u64::from(r.offset) < inst.ip());
    relocs
        .get(i)
        .copied()
        .filter(|r| u64::from(r.offset) < inst.next_ip())
}

fn decode(bytes: &[u8], blocks: &[u32], relocs: &[&FinalizedMachReloc]) -> Vec<Instruction> {
    let mut pending: Vec<_> = blocks.iter().rev().map(|&b| b as usize).collect();
    pending.push(0);
    let mut seen = vec![false; bytes.len()];
    let mut instructions = Vec::new();
    while let Some(start) = pending.pop() {
        if start >= bytes.len() || seen[start] {
            continue;
        }
        let mut decoder = Decoder::with_ip(64, &bytes[start..], start as u64, DecoderOptions::NONE);
        while decoder.can_decode() && !seen[decoder.ip() as usize] {
            let inst = decoder.decode();
            if inst.is_invalid() {
                break;
            }
            let flow = inst.flow_control();
            seen[inst.ip() as usize..inst.next_ip() as usize].fill(true);
            // Internal branch targets can also be inside one VCode block.
            // Never interpret a linker's placeholder as a local destination.
            if matches!(
                flow,
                FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch
            ) && inst.op0_kind() == OpKind::NearBranch64
                && relocation(relocs, &inst).is_none()
            {
                pending.push(inst.near_branch_target() as usize);
            }
            instructions.push(inst);
            // In particular, an indirect jump can be followed immediately by
            // its table and a return by a pool of vector or floating constants.
            if !matches!(
                flow,
                FlowControl::Next
                    | FlowControl::Call
                    | FlowControl::IndirectCall
                    | FlowControl::ConditionalBranch
            ) {
                break;
            }
        }
    }
    instructions.sort_unstable_by_key(Instruction::ip);
    instructions
}

fn symbol(module: &impl Module, func: &Function, target: &FinalizedRelocTarget) -> String {
    if let FinalizedRelocTarget::ExternalName(ExternalName::User(index)) = target {
        let name = &func.params.user_named_funcs()[*index];
        match name.namespace {
            0 => {
                let id = FuncId::from_u32(name.index);
                return module
                    .declarations()
                    .get_function_decl(id)
                    .linkage_name(id)
                    .into_owned();
            }
            1 => {
                let id = DataId::from_u32(name.index);
                return module
                    .declarations()
                    .get_data_decl(id)
                    .linkage_name(id)
                    .into_owned();
            }
            _ => {}
        }
    }
    target.display(Some(&func.params))
}

fn gap(out: &mut String, start: usize, end: usize) {
    if start < end {
        writeln!(
            out,
            "# +{start:08x}..+{end:08x}  not decoded (data, padding or unreachable)"
        )
        .unwrap();
    }
}

pub(super) fn append(out: &mut String, module: &impl Module, func: &Function, code: &CompiledCode) {
    let bytes = code.code_buffer();
    let locs = code.buffer.get_srclocs_sorted();
    let mut relocs = code.buffer.relocs().iter().collect::<Vec<_>>();
    relocs.sort_unstable_by_key(|r| r.offset);
    let mut fmt = IntelFormatter::new();
    let opts = fmt.options_mut();
    opts.set_hex_prefix("0x");
    opts.set_hex_suffix("");
    opts.set_uppercase_hex(false);
    opts.set_branch_leading_zeros(false);
    opts.set_space_after_operand_separator(true);
    opts.set_rip_relative_addresses(true);
    out.push_str("# x86-64 disassembly (Intel, before relocation)\n");
    out.push_str("# offset   bytes                                         SSA     instruction\n");
    let mut prev = 0;
    for inst in decode(bytes, &code.bb_starts, &relocs) {
        let (start, end) = (inst.ip() as usize, inst.next_ip() as usize);
        gap(out, prev, start);
        prev = end;
        write!(out, "+{start:08x} ").unwrap();
        for byte in &bytes[start..end] {
            write!(out, " {byte:02x}").unwrap();
        }
        let pad = 3 * (15 - inst.len());
        write!(out, "{:pad$}  ", "").unwrap();
        let idx = locs.partition_point(|range| range.end as usize <= start);
        match locs.get(idx) {
            Some(r) if r.start as usize <= start && !r.loc.is_default() => {
                write!(out, "{}   ", r.loc).unwrap()
            }
            _ => out.push_str("  -     "),
        }
        if let Some(r) = relocation(&relocs, &inst) {
            let name = symbol(module, func, &r.target);
            if inst.op0_kind() == OpKind::NearBranch64 {
                fmt.format_mnemonic(&inst, out);
                write!(out, " {name}").unwrap();
            } else {
                fmt.format(&inst, out);
            }
            write!(out, "  # reloc {:?} {name} {:+}", r.kind, r.addend).unwrap();
        } else {
            fmt.format(&inst, out);
        }
        out.push('\n');
    }
    gap(out, prev, bytes.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_only_target_and_indirect_case_skip_inline_data_and_trailing_constants() {
        // jne +4, jmp rax, table bytes, ret, padding, nop, ret, pool bytes
        let bytes = [
            0x75, 4, 0xff, 0xe0, 0x90, 0x90, 0xc3, 0x90, 0x90, 0xc3, 0x90,
        ];
        let visited = decode(&bytes, &[0, 8], &[])
            .iter()
            .map(Instruction::ip)
            .collect::<Vec<_>>();
        assert_eq!(visited, [0, 2, 6, 8, 9]);
    }
}
