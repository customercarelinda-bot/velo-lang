//! C13 CodeView records. The platform linker assigns the final PDB streams,
//! type indices and procedure addresses. All code addresses here are pairs
//! of IMAGE_REL_*_SECREL and IMAGE_REL_*_SECTION relocations.
use super::*;
use object::{RelocationEncoding, RelocationFlags, RelocationKind, SectionKind, write::Relocation};

const SYMBOLS: u32 = 0xf1;
const LINES: u32 = 0xf2;
const STRINGS: u32 = 0xf3;
const CHECKSUMS: u32 = 0xf4;
const S_END: u16 = 0x0006;
const S_LPROC32: u16 = 0x110f;
const S_BLOCK32: u16 = 0x1103;
const S_LOCAL: u16 = 0x113e;
const S_DEFRANGE_REGISTER_REL: u16 = 0x1145;
const LF_STRUCTURE: u16 = 0x1505;
const LF_MEMBER: u16 = 0x150d;
const LF_FIELDLIST: u16 = 0x1203;
const LF_POINTER: u16 = 0x1002;
const LF_ARGLIST: u16 = 0x1201;
const LF_PROCEDURE: u16 = 0x1008;

#[derive(Default)]
struct Stream {
    data: Vec<u8>,
    relocs: Vec<Relocation>,
}
impl Stream {
    fn word(&mut self, n: u16) {
        self.data.extend_from_slice(&n.to_le_bytes())
    }
    fn dword(&mut self, n: u32) {
        self.data.extend_from_slice(&n.to_le_bytes())
    }
    fn name(&mut self, s: &str) {
        self.data.extend_from_slice(s.as_bytes());
        self.data.push(0)
    }
    fn numeric(&mut self, n: u32) {
        if n < 0x8000 {
            self.word(n as u16)
        } else {
            self.word(0x8004);
            self.dword(n)
        }
    }
    fn align(&mut self, types: bool) {
        let pad = self.data.len().next_multiple_of(4) - self.data.len();
        for i in (1..=pad).rev() {
            self.data.push(if types { 0xf0 + i as u8 } else { 0 });
        }
    }
    fn address(&mut self, symbol: SymbolId, addend: u32) {
        for (kind, size, addend) in [
            (RelocationKind::SectionOffset, 32, i64::from(addend)),
            (RelocationKind::SectionIndex, 16, 0),
        ] {
            self.relocs.push(Relocation {
                offset: self.data.len() as u64,
                symbol,
                addend,
                flags: RelocationFlags::Generic {
                    kind,
                    size,
                    encoding: RelocationEncoding::Generic,
                },
            });
            self.data.resize(self.data.len() + usize::from(size) / 8, 0);
        }
    }
    fn subsection(&mut self, kind: u32) -> usize {
        self.dword(kind);
        let mark = self.data.len();
        self.dword(0);
        mark
    }
    fn end(&mut self, mark: usize) {
        let len = (self.data.len() - mark - 4) as u32;
        self.data[mark..mark + 4].copy_from_slice(&len.to_le_bytes());
        self.align(false);
    }
    fn record(&mut self, kind: u16, body: impl FnOnce(&mut Self)) -> Result<()> {
        let start = self.data.len();
        self.word(0);
        self.word(kind);
        body(self);
        self.align(
            kind == LF_STRUCTURE
                || kind == LF_FIELDLIST
                || kind == LF_ARGLIST
                || kind == LF_PROCEDURE
                || kind == LF_POINTER,
        );
        let n = u16::try_from(self.data.len() - start - 2)
            .map_err(|_| "CodeView record exceeds 64 KiB")?;
        self.data[start..start + 2].copy_from_slice(&n.to_le_bytes());
        Ok(())
    }
    fn publish(self, obj: &mut Object<'_>, name: &[u8]) -> Result<()> {
        let id = obj.add_section(Vec::new(), name.to_vec(), SectionKind::Debug);
        obj.append_section_data(id, &self.data, 4);
        for relocation in self.relocs {
            obj.add_relocation(id, relocation)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

struct Table<'a> {
    stream: Stream,
    next: u32,
    by_name: BTreeMap<&'a str, u32>,
    pointers: BTreeMap<&'a str, u32>,
}
impl<'a> Table<'a> {
    fn add(&mut self, kind: u16, body: impl FnOnce(&mut Stream)) -> Result<u32> {
        self.stream.record(kind, body)?;
        self.next += 1;
        Ok(self.next - 1)
    }
    fn ty(&self, name: &str, indirect: bool) -> u32 {
        if indirect {
            if let Some(id) = self.pointers.get(name) {
                return *id;
            }
        }
        self.by_name.get(name).copied().unwrap_or(0x0603) // T_64PVOID
    }
    fn new(types: &Types<'a>) -> Result<Self> {
        let mut table = Self {
            stream: Stream::default(),
            next: 0x1000,
            by_name: BTreeMap::from([
                ("i64", 0x0076),
                ("i8", 0x0068),
                ("u8", 0x0069),
                ("i16", 0x0072),
                ("u16", 0x0073),
                ("i32", 0x0074),
                ("u32", 0x0075),
                ("f32", 0x0040),
                ("u64", 0x0077),
                ("f64", 0x0041),
                ("bool", 0x0030),
                ("char", 0x007b),
            ]),
            pointers: BTreeMap::new(),
        };
        table.stream.dword(4);
        // Forward records permit pointers to recursive records. Inlined
        // fields refer to the completed record whenever it already exists.
        for &name in types.keys() {
            let id = table.add(LF_STRUCTURE, |s| {
                s.word(0);
                s.word(0x80);
                s.dword(0);
                s.dword(0);
                s.dword(0);
                s.numeric(0);
                s.name(name)
            })?;
            table.by_name.insert(name, id);
            let pointer = table.add(LF_POINTER, |s| {
                s.dword(id);
                s.dword(0x1000c)
            })?;
            table.pointers.insert(name, pointer);
        }
        for (&name, ty) in types {
            let fields = ty
                .fields
                .iter()
                .map(|field| (field, table.ty(&field.ty, !field.inline)))
                .collect::<Vec<_>>();
            let field_list = table.add(LF_FIELDLIST, |s| {
                for (field, id) in fields {
                    s.word(LF_MEMBER);
                    s.word(3);
                    s.dword(id);
                    s.numeric(field.offset);
                    s.name(&field.name);
                    s.align(true);
                }
            })?;
            let id = table.add(LF_STRUCTURE, |s| {
                s.word(ty.fields.len() as u16);
                s.word(0);
                s.dword(field_list);
                s.dword(0);
                s.dword(0);
                s.numeric(ty.size);
                s.name(name);
            })?;
            table.by_name.insert(name, id);
        }
        Ok(table)
    }
    fn procedure(&mut self, f: &Function) -> Result<u32> {
        let args = f
            .entry()
            .locals
            .iter()
            .filter(|v| v.parameter)
            .map(|v| self.ty(&v.ty, true))
            .collect::<Vec<_>>();
        let list = self.add(LF_ARGLIST, |s| {
            s.dword(args.len() as u32);
            for &id in &args {
                s.dword(id);
            }
        })?;
        // All Velo functions exchange one 64-bit result slot.
        self.add(LF_PROCEDURE, |s| {
            s.dword(0x0076);
            s.word(0);
            s.word(args.len() as u16);
            s.dword(list)
        })
    }
}

fn scopes(
    s: &mut Stream,
    symbol: SymbolId,
    table: &Table<'_>,
    scope: &Scope<'_>,
    start: u32,
    end: u32,
) -> Result<()> {
    for var in scope.variables.values() {
        let local = var.local;
        if !var.ranges.iter().any(|&(a, b, _)| a < end && b > start) {
            continue;
        }
        s.record(S_LOCAL, |s| {
            s.dword(table.ty(&local.ty, true));
            s.word(u16::from(local.parameter));
            s.name(&local.name);
        })?;
        for &(a, b, offset) in &var.ranges {
            let mut addr = start.max(a);
            let stop = end.min(b);
            while addr < stop {
                let len = (stop - addr).min(0xf000);
                s.record(S_DEFRANGE_REGISTER_REL, |s| {
                    s.word(334); // CV_AMD64_RBP
                    s.word(0);
                    s.dword(offset as u32);
                    s.address(symbol, addr);
                    s.word(len as u16);
                })?;
                addr += len;
            }
        }
    }
    for child in scope.children.values() {
        for &(a, b) in &child.spans {
            let (lo, hi) = (a.max(start), b.min(end));
            if hi <= lo {
                continue;
            }
            s.record(S_BLOCK32, |s| {
                s.dword(0);
                s.dword(0);
                s.dword(hi - lo);
                s.address(symbol, lo);
                s.name("");
            })?;
            scopes(s, symbol, table, child, lo, hi)?;
            s.record(S_END, |_| {})?;
        }
    }
    Ok(())
}

pub(super) fn emit(
    obj: &mut Object<'_>,
    functions: &[&Function],
    symbols: &[SymbolId],
    types: &Types<'_>,
) -> Result<()> {
    let mut table = Table::new(types)?;
    let mut s = Stream::default();
    s.dword(4);
    let mut strings = Stream::default();
    strings.name("");
    let mut sums = Stream::default();
    let mut files = BTreeMap::new();
    let mut file = |path: &str| {
        *files.entry(path.to_string()).or_insert_with(|| {
            let id = sums.data.len() as u32;
            sums.dword(strings.data.len() as u32);
            sums.dword(0); // no stale checksum for in-memory sources
            strings.name(path);
            id
        })
    };
    let mark = s.subsection(SYMBOLS);
    s.record(0x1101, |s| {
        s.dword(0);
        s.name("velo.obj")
    })?; // S_OBJNAME
    s.record(0x113c, |s| {
        // S_COMPILE3
        s.dword(0xff);
        s.word(0xd0); // CV_CFL_X64
        for n in [0, 1, 0, 0, 0, 123, 24, 0] {
            s.word(n);
        }
        s.name("Velo (Cranelift)");
    })?;
    s.end(mark);
    for (&f, &symbol) in functions.iter().zip(symbols) {
        let proc = table.procedure(f)?;
        let start = s.subsection(SYMBOLS);
        s.record(S_LPROC32, |s| {
            s.dword(0);
            s.dword(0);
            s.dword(0);
            s.dword(f.size);
            s.dword(f.rows[0].pc);
            s.dword(f.size);
            s.dword(proc);
            s.address(symbol, 0);
            s.data.push(1); // frame pointer
            s.name(&f.entry().function);
        })?;
        scopes(&mut s, symbol, &table, &f.scope(), 0, f.size)?;
        s.record(S_END, |_| {})?;
        s.end(start);

        let lines = s.subsection(LINES);
        s.address(symbol, 0);
        s.word(1); // columns present
        s.dword(f.size);
        let prologue = (f.rows[0].pc != 0).then_some((0, &f.entry().declaration));
        let rows = prologue
            .into_iter()
            .chain(f.rows.iter().map(|r| (r.pc, &r.point.location)))
            .collect::<Vec<_>>();
        for group in rows.chunk_by(|a, b| a.1.path == b.1.path) {
            s.dword(file(&group[0].1.path));
            s.dword(group.len() as u32);
            s.dword((12 + group.len() * 12) as u32);
            for &(pc, src) in group {
                s.dword(pc);
                s.dword(src.line.min(0xffffff) | if pc == 0 { 0 } else { 1 << 31 });
            }
            for &(_, src) in group {
                s.word(src.column.min(0xffff) as u16);
                s.word(0);
            }
        }
        s.end(lines);
    }
    for (kind, buf) in [(CHECKSUMS, sums), (STRINGS, strings)] {
        let at = s.subsection(kind);
        s.data.extend(buf.data);
        s.end(at);
    }
    table.stream.publish(obj, b".debug$T")?;
    s.publish(obj, b".debug$S")
}
