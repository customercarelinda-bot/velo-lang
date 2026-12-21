//! Decode Stage 1's SSA, independently check the graph, then execute the two
//! optimized programs on the same deterministic probes. We compare return
//! words (including f64 bits) and the observable print trace. This is bounded
//! differential execution, not a proof for all inputs. Unsupported effects,
//! unresolved instantiations and exhausted evaluation fuel are reported as
//! uncovered and are never credited for a matching graph.
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use velo_ir::{BasicBlock, Bin, Function, Inst, Op, Program, Ret, Term, Value};

type Result<T, E = String> = std::result::Result<T, E>;

#[derive(Default)]
struct Dump {
    ir: Program,
    meta: BTreeMap<String, BTreeMap<Value, Meta>>,
    records: BTreeMap<String, Record>,
    // Module-level @extern declarations, indexed by source and ABI name.
    externals: BTreeMap<String, String>,
    abi_returns: BTreeMap<String, String>,
    // Guest lambda names use token indices, native names use byte offsets
    // relative to the enclosing source function.
    lambdas: BTreeMap<String, (String, usize)>,
    enums: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    globals: BTreeMap<String, Val>,
}

impl Dump {
    fn enum_probe(&self, ty: &str, row: usize, n: i64) -> Option<Val> {
        let variants = self.enums.get(ty)?;
        let tag = row.checked_rem(variants.len())?;
        let payload = variants
            .values()
            .nth(tag)?
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                let v = n + i as i64;
                Some(match kind(ty)? {
                    0 | 1 => Word(v),
                    2 => Word(bits(v as f64 / 2.)),
                    3 => Word(v % 2),
                    4 => Word(65 + v),
                    5 => Val::text(format!("v{v}")),
                    _ => return None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Val::variant(tag as i64, &payload))
    }
    fn tag(&self, ty: &str, label: &str) -> Option<i64> {
        let name = label.rsplit('.').next()?;
        match (ty.split('[').next()?, name) {
            ("Result", "Ok") | ("Option", "none") => Some(1),
            ("Result", "Err") | ("Option", "Some") => Some(0),
            (owner, _) => Some(self.enums.get(owner)?.keys().position(|k| k == name)? as i64),
        }
    }
}

// Record fields must start at a word boundary. Native loads and stores still
// use Stage 0's byte offsets, independently of the Stage 1 field names.
struct Record {
    header: usize,
    fields: Vec<(String, String)>,
}
impl Record {
    fn field(&self, name: &str) -> Option<i64> {
        Some(((self.header + self.fields.iter().position(|(n, _)| n == name)?) * 8) as i64)
    }
    fn build(&self, values: &[Val]) -> Option<Val> {
        if values.len() != self.fields.len() {
            return None;
        }
        let mut data = vec![Word(0); self.header];
        data.extend_from_slice(values);
        Some(Val::memory(data))
    }
}

struct Meta {
    mutable: bool,
    op: String,
    label: String,
    ty: String,
    decoded: Option<String>,
}

fn decode(text: &str) -> String {
    text.replace("%09", "\t")
        .replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%25", "%")
}

fn number<T: std::str::FromStr>(s: &str) -> Result<T> {
    s.parse()
        .map_err(|_| format!("invalid integer {s:?} in IR"))
}

fn read_dump(text: &str, source: &str) -> Result<Dump> {
    let mut out = Dump::default();
    let mut lines = text.lines();
    let mut literals = Vec::new();
    let mut tokens: Vec<&str> = Vec::new();
    let mut offsets = Vec::new();
    let mut bodies = Vec::new();
    let mut lambda_start = BTreeMap::new();
    let mut globals = BTreeMap::new();
    let mut declarations: Vec<(usize, usize, &str)> = vec![];
    let mut fields = vec![];
    let mut types = BTreeMap::new();
    let mut mutable = BTreeSet::new();
    let mut functions = vec![];
    let mut lambdas = BTreeSet::new();
    let mut definitions = vec![];
    let mut blocks = BTreeSet::new();
    let mut lowered = BTreeSet::new();
    let mut owners = vec![];
    let mut params = BTreeMap::new();
    let mut extern_nodes = BTreeMap::new();
    let mut enum_defs = vec![];
    let mut variants = vec![];
    let mut type_nodes = BTreeMap::new();
    while let Some(row) = lines.next() {
        let cols: Vec<_> = row.split('\t').collect();
        match cols.as_slice() {
            // Directly imported bit primitives use the same ABI as a local
            // @extern declaration. Keep the source name separate from the ABI.
            ["N", _, "13", first, end, ..] => {
                if let Some(["from", "std", ".", "math", "import", names @ ..]) =
                    tokens.get(number::<usize>(first)?..number::<usize>(end)?)
                {
                    for clause in names.split(|s| *s == ",") {
                        let Some(&name @ ("bit_and" | "bit_or" | "bit_xor")) = clause.first()
                        else {
                            continue;
                        };
                        let local = if clause.get(1) == Some(&"as") {
                            clause.get(2).copied().unwrap_or(name)
                        } else {
                            name
                        };
                        out.externals
                            .insert(local.to_owned(), format!("velo_std_{name}"));
                    }
                }
            }
            ["N", _, "9", _, end, pivot, ..] => {
                enum_defs.push((number::<usize>(pivot)?, number::<usize>(end)?));
            }
            ["N", _, "17", _, _, pivot, child, ..] => {
                variants.push((number::<usize>(pivot)?, *child));
            }
            ["N", node, "6", _, _, _, _, next, ..] => {
                type_nodes.insert(*node, *next);
            }
            ["N", _, tag @ ("7" | "8"), _, end, pivot, ..] => {
                declarations.push((number(pivot)?, number(end)?, tag))
            }
            ["N", n, "16", _, _, pivot, ..] => fields.push((*n, number::<usize>(pivot)?)),
            ["N", n, "20", _, _, pos, _, _, "102", _] => {
                if let Some(name) = tokens.get(number::<usize>(pos)?) {
                    globals.insert(*n, *name);
                }
            }
            ["Y", n, ty, mode, facts @ ..] => {
                if let Some(name) = globals.get(n)
                    && let [known, value, ctfe] = facts
                {
                    let ctfe = decode(ctfe);
                    let val = match kind(ty) {
                        Some(0 | 1 | 3 | 4) if *known == "1" => Some(Word(number(value)?)),
                        Some(2) => ctfe.parse::<f64>().ok().map(|v| Word(bits(v))),
                        Some(5) if !ctfe.is_empty() => Some(Val::text(ctfe)),
                        _ => None,
                    };
                    if let Some(val) = val {
                        out.globals.insert(name.to_string(), val);
                    }
                }
                if *mode == "2"
                    && let Some(p) = params.get(n)
                {
                    mutable.insert(*p);
                }
                types.insert(*n, decode(ty));
            }
            ["T", kind, lo, hi, value] => {
                offsets.push(number::<usize>(lo)?);
                tokens.push(
                    source
                        .get(number::<usize>(lo)?..number::<usize>(hi)?)
                        .ok_or("invalid token span")?,
                );
                literals.push(matches!(*kind, "4" | "5" | "6" | "7" | "9").then(|| decode(value)));
            }
            ["N", n, "5", _, _, pivot, _, _, flag, _] => {
                params.insert(*n, *pivot);
                if *flag == "2" {
                    mutable.insert(*pivot);
                }
            }
            ["N", _, "11", _, end, pivot, ..] => {
                let start = number::<usize>(pivot)?;
                let mut last = start;
                while tokens.get(last + 1) == Some(&".") {
                    last += 2
                }
                if let Some(path) = tokens.get(start..=last) {
                    owners.push((start, number::<usize>(end)?, path.concat()));
                }
            }
            ["N", node, "3", first, end, pivot, _, _, _, tail] => {
                functions.push((*pivot, *tail));
                let (first, pivot) = (number::<usize>(first)?, number::<usize>(pivot)?);
                bodies.push((first, number::<usize>(end)?));
                if let Some(name) = tokens.get(pivot) {
                    let mut i = first;
                    while i > 0 && matches!(tokens[i - 1], "pub" | "\n" | "\r\n") {
                        i -= 1;
                    }
                    if i >= 5
                        && tokens[i - 5..i - 2] == ["@", "extern", "("]
                        && tokens[i - 1] == ")"
                        && let Some(symbol) = &literals[i - 2]
                    {
                        out.externals.insert(name.to_string(), symbol.clone());
                        extern_nodes.insert(*node, symbol.clone());
                    }
                }
            }
            ["N", n, "2", ..] => {
                blocks.insert(*n);
            }
            ["N", _, "63", first, _, pivot, ..] => {
                lambdas.insert(*pivot);
                lambda_start.insert(*pivot, number::<usize>(first)?);
            }
            ["F", pos, name, unique] => {
                lowered.insert(*pos); // Concrete instances can share one declaration.
                definitions.push((*pos, *name));
                let idx = number::<usize>(pos)?;
                let id = if let Some((_, _, owner)) =
                    owners.iter().find(|(lo, hi, _)| *lo < idx && idx < *hi)
                    && !name.contains('.')
                {
                    format!("{owner}.{name}@{pos}")
                } else {
                    format!("{name}@{pos}")
                };
                let mut fun = Function::default();
                let mut captures = 0;
                fun.hints.noarc = unique
                    .parse()
                    .map_err(|_| format!("bad noarc flag on {id}"))?;
                fun.next_value = 1;
                let mut names = BTreeMap::new();
                let mut exits = vec![];
                let mut phi: BTreeMap<Value, BTreeMap<usize, Value>> = BTreeMap::new();
                let mut meta = BTreeMap::new();
                loop {
                    let row = lines
                        .next()
                        .ok_or_else(|| format!("unterminated graph {id}"))?;
                    let cols: Vec<_> = row.split('\t').collect();
                    match cols.as_slice() {
                        ["Z"] => break,
                        ["B", b, op, test, yes, no] => {
                            let raw: usize = number(b)?;
                            if names.insert(raw, fun.blocks.len()).is_some() {
                                return Err(format!("duplicate block {raw} in {id}"));
                            }
                            exits.push((raw, *op, number::<Value>(test)?, *yes, *no));
                            let mut block = BasicBlock {
                                cold: false,
                                params: vec![],
                                insts: vec![],
                                term: Term::Unreachable,
                            };
                            if raw == 0 {
                                // Stage 1 reserves value zero for Unit and moved-from slots.
                                block.insts.push(Inst {
                                    id: 0,
                                    op: Op::Const(0),
                                });
                            }
                            fun.blocks.push(block);
                        }
                        ["I", v, op, label, imm, site, ty, args @ ..] => {
                            let v = number::<Value>(v)?;
                            if v == 0 || v > 1_000_000 || meta.contains_key(&v) {
                                return Err(format!("invalid definition %{v} in {id}"));
                            }
                            fun.next_value = fun.next_value.max(v + 1);
                            let block =
                                fun.blocks.last_mut().ok_or("IR instruction before block")?;
                            let decoded =
                                literals.get(number::<usize>(site)?).and_then(Clone::clone);
                            meta.insert(
                                v,
                                Meta {
                                    mutable: mutable.contains(site),
                                    op: op.to_string(),
                                    label: decode(label),
                                    ty: ty.to_string(),
                                    decoded,
                                },
                            );
                            if *op == "param" {
                                captures += usize::from(*site == *pos);
                                if exits.last().unwrap().0 != 0 || !args.is_empty() {
                                    return Err(format!("invalid parameter %{v} in {id}"));
                                }
                                block.params.push(v);
                            } else if *op == "phi" {
                                block.params.push(v);
                                let incoming = phi.entry(v).or_default();
                                for arg in args {
                                    let (pred, x) =
                                        arg.split_once(':').ok_or("missing phi predecessor")?;
                                    if incoming.insert(number(pred)?, number(x)?).is_some() {
                                        return Err(format!(
                                            "duplicate phi edge {pred} -> %{v} in {id}"
                                        ));
                                    }
                                }
                            } else {
                                let args = args
                                    .iter()
                                    .map(|x| number(x))
                                    .collect::<Result<Vec<Value>>>()?;
                                // Opaque operations preserve their operands for independent dominance
                                // checking. Their Velo semantics are interpreted from Meta below.
                                let op = match (*op, args.as_slice()) {
                                    ("const", []) => Op::Const(number(imm)?),
                                    ("retain", [x]) => Op::Retain(*x),
                                    ("release", [x]) => Op::Release(*x),
                                    ("const" | "retain" | "release", _) => {
                                        return Err(format!("bad {op} arity in {id}"));
                                    }
                                    _ => Op::Runtime(
                                        format!("velo_guest_{}_{}", op, args.len()),
                                        args,
                                        Ret::I64,
                                    ),
                                };
                                block.insts.push(Inst { id: v, op });
                            }
                        }
                        _ => return Err(format!("malformed IR record in {id}: {row:?}")),
                    }
                }
                if names.get(&0) != Some(&0) {
                    return Err(format!("missing entry block in {id}"));
                }
                let mut edges = BTreeSet::new();
                for (i, (src, op, test, yes, no)) in exits.into_iter().enumerate() {
                    let mut edge = |dest: &str| -> Result<_> {
                        let raw = number::<usize>(dest)?;
                        let target = *names
                            .get(&raw)
                            .ok_or_else(|| format!("{id}: missing block {raw}"))?;
                        let mut args = vec![];
                        for x in &fun.blocks[target].params {
                            let arg =
                                phi.get(x).and_then(|map| map.get(&src)).ok_or_else(|| {
                                    format!("{id}: missing predecessor {src} for phi %{x}")
                                })?;
                            args.push(*arg);
                            edges.insert((*x, src));
                        }
                        Ok((target, args))
                    };
                    fun.blocks[i].term = match op {
                        "jump" => {
                            let (b, a) = edge(yes)?;
                            Term::Jump(b, a)
                        }
                        "branch" => {
                            let (b, a) = edge(yes)?;
                            let (d, c) = edge(no)?;
                            Term::Branch(test, b, a, d, c)
                        }
                        "return" => Term::Return(test),
                        "raise" => {
                            let value = fun.next_value;
                            fun.next_value += 1;
                            fun.blocks[i].insts.push(Inst {
                                id: value,
                                op: Op::Runtime("velo_guest_raise".into(), vec![test], Ret::Void),
                            });
                            Term::Unreachable
                        }
                        "unreachable" => Term::Unreachable,
                        _ => return Err(format!("unknown terminator {op:?} in {id}")),
                    };
                }
                for (x, incoming) in phi {
                    if incoming.is_empty() || incoming.keys().any(|&src| !edges.contains(&(x, src)))
                    {
                        return Err(format!("{id}: phi %{x} has incorrect predecessors"));
                    }
                }
                if let Some(first) = lambda_start.get(pos)
                    && let Some((outer, _)) = bodies
                        .iter()
                        .filter(|(lo, hi)| lo < first && first < hi)
                        .max()
                    && let (Some(base), Some(start)) = (offsets.get(*outer), offsets.get(*first))
                    && let Some((parent, _)) = id.rsplit_once("$lambda")
                    && let Some(relative) = start.checked_sub(*base)
                {
                    out.lambdas
                        .insert(id.clone(), (format!("{parent}$lambda{relative}"), captures));
                }
                if out.ir.functions.insert(id.clone(), fun).is_some() {
                    return Err(format!("duplicate function {id}"));
                }
                out.meta.insert(id, meta);
            }
            ["I" | "B" | "Z", ..] => return Err(format!("orphan IR record {row:?}")),
            _ => {}
        }
    }
    for (node, symbol) in extern_nodes {
        if let Some(ty) = types.get(node) {
            out.abi_returns.insert(symbol, ty.clone());
        }
    }
    for (start, end) in enum_defs {
        let Some(name) = tokens.get(start) else {
            continue;
        };
        let mut layout = BTreeMap::new();
        for &(pivot, mut child) in &variants {
            if pivot <= start || pivot >= end {
                continue;
            }
            let mut payload = vec![];
            while child != "0" {
                if payload.len() >= type_nodes.len() {
                    return Err("cyclic variant payload".into());
                }
                payload.push(types.get(child).cloned().unwrap_or_default());
                child = type_nodes
                    .get(child)
                    .copied()
                    .ok_or("unknown variant type")?;
            }
            layout.insert(
                tokens.get(pivot).ok_or("bad variant name")?.to_string(),
                payload,
            );
        }
        out.enums.insert(name.to_string(), layout);
    }
    for (start, end, tag) in declarations {
        // Header declarations are appended to the arena, but their spelling
        // lives in another file and is outside the primary token stream.
        if start >= tokens.len().saturating_sub(1) {
            continue;
        }
        let Some(name) = tokens.get(start) else {
            return Err("bad record name".into());
        };
        let mut record = Record {
            header: if tag == "8" { 3 } else { 2 },
            fields: vec![],
        };
        let mut ok = true;
        for (node, pivot) in &fields {
            if *pivot <= start || *pivot >= end {
                continue;
            }
            let Some(ty) = types.get(node) else {
                ok = false;
                break;
            };
            record.fields.push((
                tokens.get(*pivot).ok_or("bad field name")?.to_string(),
                ty.clone(),
            ));
        }
        if ok && !record.fields.is_empty() {
            probe_values::register(&mut out, &tokens, start, name, record);
        }
    }
    for (site, tail) in &functions {
        if blocks.contains(tail) != lowered.contains(site) {
            return Err(format!("function body/IR mismatch at token {site}"));
        }
    }
    if !tokens.is_empty() {
        for (site, name) in definitions {
            let lambda = name
                .rsplit_once("$lambda")
                .is_some_and(|(_, pos)| pos == site);
            if lambda && !lambdas.contains(site)
                || !lambda && !functions.iter().any(|&(pivot, _)| pivot == site)
            {
                return Err(format!("unknown IR definition {name} at token {site}"));
            }
        }
    }
    velo_opt::verify_library(&out.ir).map_err(|e| format!("Stage 1 SSA: {e}"))?;
    for (name, f) in &out.ir.functions {
        // Exhaustive matches have an explicit impossible fall-through after
        // the last failed pattern. Other reachable exits must return or raise.
        let mut pending = vec![0usize];
        let mut seen = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if !seen.insert(i) {
                continue;
            }
            let b = &f.blocks[i];
            if matches!(b.term, Term::Unreachable)
                && !matches!(b.insts.last().map(|i| &i.op), Some(Op::Runtime(op,_,_)) if op=="velo_guest_raise")
                && !f.blocks.iter().any(|pred|matches!(pred.term,Term::Branch(v,_,_,no,_) if no==i && out.meta[name].get(&v).is_some_and(|m|m.op=="pattern")))
            {
                return Err(format!("{name}: reachable unterminated block {i}"));
            }
            b.term.edges(|target, _| pending.push(target));
        }
        if seen.len() != f.blocks.len() {
            return Err(format!("{name}: dead blocks survived optimization"));
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Word(i64),
    Text(Rc<RefCell<String>>),
    Tuple(Vec<Val>),
    Closure(String, Vec<Val>),
    Reference(Rc<RefCell<Val>>),
    FunctionAddress(String),
    Callback(usize, String),
    Range(Rc<Cell<i64>>, i64),
    Memory(Rc<RefCell<Vec<Val>>>, i64),
    Bytes(Rc<Vec<u8>>, i64),
    Items(Rc<Cell<usize>>, Vec<Val>),
    Uninitialized,
    Parameter(usize),
    ExternalResult(usize),
    Formula(String),
    Panic(String),
    Namespace(String),
}
use Val::Word;

impl Val {
    fn reference(self) -> Self {
        Self::Reference(Rc::new(RefCell::new(self)))
    }
    fn snapshot(&self) -> Self {
        match self {
            Self::Reference(cell) => cell.borrow().clone(),
            _ => self.clone(),
        }
    }
    fn variant(tag: i64, payload: &[Val]) -> Self {
        let mut data = vec![Word(0), Word(0), Word(tag)];
        data.extend_from_slice(payload);
        Self::memory(data)
    }
    fn memory(items: Vec<Self>) -> Self {
        Self::Memory(Rc::new(RefCell::new(items)), 0)
    }
    // Both interpreters get independent mutable inputs.
    fn copy_arg(&self) -> Self {
        match self {
            Self::Memory(xs, _) => Self::memory(xs.borrow().iter().map(Self::copy_arg).collect()),
            Self::Text(s) => Self::text(s.borrow().clone()),
            _ => self.clone(),
        }
    }
    fn load(&self, offset: i64) -> Option<Self> {
        if let Self::Callback(..) = self
            && offset == 16
        {
            return Some(self.clone());
        }
        if let Self::Bytes(bytes, base) = self {
            let pos = usize::try_from(base.checked_add(offset)?).ok()?;
            return Some(Word(i64::from_ne_bytes(
                bytes.get(pos..pos.checked_add(8)?)?.try_into().ok()?,
            )));
        }
        let Self::Memory(xs, base) = self else {
            return None;
        };
        let offset = base.checked_add(offset)?;
        if offset % 8 != 0 {
            return None;
        }
        let value = xs.borrow().get((offset / 8) as usize)?.clone();
        (!matches!(value, Self::Uninitialized)).then_some(value)
    }
    fn store(&self, offset: i64, value: &Self) -> Option<Self> {
        let Self::Memory(xs, base) = self else {
            return None;
        };
        let offset = base.checked_add(offset)?;
        if offset % 8 != 0 || matches!(value,Self::Memory(other,_) if Rc::ptr_eq(xs,other)) {
            return None;
        }
        *xs.borrow_mut().get_mut((offset / 8) as usize)? = value.clone();
        Some(Word(0))
    }
    fn condition(&self) -> Option<bool> {
        match self {
            Self::Memory(..) | Self::Text(_) => Some(true),
            _ => Some(self.word()? != 0),
        }
    }
    fn text(s: String) -> Self {
        Self::Text(Rc::new(RefCell::new(s)))
    }
    fn word(&self) -> Option<i64> {
        if let Self::Word(x) = self {
            Some(*x)
        } else {
            None
        }
    }
    fn show(&self, kind: i64) -> Option<String> {
        if kind == 5
            && let Self::Bytes(bytes, 0) = self
        {
            return String::from_utf8(bytes.as_ref().clone()).ok();
        }
        Some(match kind {
            0 => self.word()?.to_string(),
            1 => (self.word()? as u64).to_string(),
            2 => f64::from_bits(self.word()? as u64).to_string(),
            3 => (self.word()? != 0).to_string(),
            4 => char::from_u32(self.word()? as u32)?.to_string(),
            5 => {
                if let Self::Text(x) = self {
                    x.borrow().clone()
                } else {
                    return None;
                }
            }
            _ => return None,
        })
    }
}

fn kind(ty: &str) -> Option<i64> {
    Some(match ty {
        "Int" | "i64" | "Unit" => 0,
        "UInt" | "u64" => 1,
        "Float" | "f64" => 2,
        "Bool" | "bool" => 3,
        "Char" | "char" => 4,
        "String" | "str" => 5,
        _ => return None,
    })
}

fn bits(x: f64) -> i64 {
    x.to_bits() as i64
}

fn binary(op: Bin, left: &Val, right: &Val) -> Option<Val> {
    if let (Word(x), Word(y)) = (left, right) {
        return scalar(op, *x, *y);
    }
    let supported = |x: &Val| matches!(x, Word(_) | Val::ExternalResult(_) | Val::Formula(_));
    if !supported(left) || !supported(right) {
        return None;
    }
    let op = match op {
        Bin::UAdd => Bin::Add,
        Bin::UMul => Bin::Mul,
        Bin::USub => Bin::Sub,
        other => other,
    };
    let text = |v: &Val| match v {
        Val::Formula(s) => s.clone(),
        _ => format!("{v:?}"),
    };
    let formula = format!("{op:?}({},{})", text(left), text(right));
    (formula.len() <= 4096).then_some(Val::Formula(formula))
}

fn scalar(op: Bin, x: i64, y: i64) -> Option<Val> {
    use Bin::*;
    let (a, b) = (x as u64, y as u64);
    let (left, right) = (f64::from_bits(a), f64::from_bits(b));
    Some(Word(match op {
        Add | UAdd => x.wrapping_add(y),
        Sub | USub => x.wrapping_sub(y),
        Mul | UMul => x.wrapping_mul(y),
        Div => x.checked_div(y)?,
        Rem => x.checked_rem(y)?,
        UDiv => a.checked_div(b)? as i64,
        URem => a.checked_rem(b)? as i64,
        Eq => (x == y) as i64,
        Ne => (x != y) as i64,
        Lt => (x < y) as i64,
        Le => (x <= y) as i64,
        Gt => (x > y) as i64,
        Ge => (x >= y) as i64,
        Ult => (a < b) as i64,
        Ule => (a <= b) as i64,
        Ugt => (a > b) as i64,
        Uge => (a >= b) as i64,
        And => x & y,
        Or => x | y,
        FAdd => bits(left + right),
        FSub => bits(left - right),
        FMul => bits(left * right),
        FDiv => bits(left / right),
        FEq => (left == right) as i64,
        FNe => (left != right) as i64,
        FLt => (left < right) as i64,
        FLe => (left <= right) as i64,
        FGt => (left > right) as i64,
        FGe => (left >= right) as i64,
    }))
}

fn operator(op: &str, k: i64) -> Option<Bin> {
    use Bin::*;
    Some(match (k, op) {
        (2, "add") => FAdd,
        (2, "sub") => FSub,
        (2, "mul") => FMul,
        (2, "div") => FDiv,
        (2, "eq") => FEq,
        (2, "ne") => FNe,
        (2, "lt") => FLt,
        (2, "le") => FLe,
        (2, "gt") => FGt,
        (2, "ge") => FGe,
        (1, "div") => UDiv,
        (1, "rem") => URem,
        (1, "lt") => Ult,
        (1, "le") => Ule,
        (1, "gt") => Ugt,
        (1, "ge") => Uge,
        (_, "add") => Add,
        (_, "sub") => Sub,
        (_, "mul") => Mul,
        (_, "div") => Div,
        (_, "rem") => Rem,
        (_, "eq" | "is") => Eq,
        (_, "ne") => Ne,
        (_, "lt") => Lt,
        (_, "le") => Le,
        (_, "gt") => Gt,
        (_, "ge") => Ge,
        (_, "and") => And,
        (_, "or") => Or,
        _ => return None,
    })
}

fn integer(s: &str) -> Option<i64> {
    let s = s.replace('_', "");
    for (prefix, base) in [("0b", 2), ("0x", 16), ("0o", 8)] {
        if let Some(v) = s.strip_prefix(prefix) {
            return u64::from_str_radix(v, base).ok().map(|x| x as i64);
        }
    }
    s.parse::<u64>().ok().map(|x| x as i64)
}

fn literal(m: &Meta) -> Option<Val> {
    Some(match kind(&m.ty)? {
        0 | 1 => Word(integer(&m.label)?),
        2 => Word(bits(m.label.replace('_', "").parse().ok()?)),
        3 => Word(m.label.parse::<bool>().ok()? as i64),
        4 => Word(m.decoded.as_ref()?.chars().next()? as i64),
        5 => Val::text(m.decoded.clone()?),
        _ => return None,
    })
}

// Commas in nested arrays and record constructors are internal delimiters.
fn components(text: &str) -> Option<Vec<&str>> {
    let mut result = vec![];
    let mut start = 0;
    let mut depth = 0usize;
    for (i, ch) in text.char_indices() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                result.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < text.len() {
        result.push(text[start..].trim());
    }
    (depth == 0).then_some(result)
}

fn constant(guest: &Dump, ty: &str, text: &str, depth: usize) -> Option<Val> {
    if depth > 32 {
        return None;
    }
    if let Some(k) = kind(ty) {
        return Some(match k {
            0 | 1 | 3 | 4 => Word(text.parse().ok()?),
            2 => Word(bits(text.parse().ok()?)),
            5 => Val::text(text.to_string()),
            _ => return None,
        });
    }
    if let Some(args) = ty.strip_prefix("Array[").and_then(|s| s.strip_suffix(']')) {
        let types = components(args)?;
        let items = components(text.strip_prefix('[')?.strip_suffix(']')?)?;
        if types.len() != 2 || items.len() > 16384 {
            return None;
        }
        let n = types[1]
            .parse::<usize>()
            .ok()
            .or_else(|| usize::try_from(guest.globals.get(types[1])?.word()?).ok())?;
        if n != items.len() {
            return None;
        }
        let data = items
            .into_iter()
            .map(|item| constant(guest, types[0], item, depth + 1))
            .collect::<Option<_>>()?;
        return Some(Val::memory(data));
    }
    let info = guest.records.get(ty)?;
    let items = components(
        text.strip_prefix(ty)?
            .strip_prefix('(')?
            .strip_suffix(')')?,
    )?;
    if items.len() != info.fields.len() {
        return None;
    }
    let data = info
        .fields
        .iter()
        .zip(items)
        .map(|((_, ty), value)| constant(guest, ty, value, depth + 1))
        .collect::<Option<Vec<_>>>()?;
    info.build(&data)
}

fn fixed(ty: &str) -> Option<(&str, usize)> {
    let (elem, count) = ty
        .strip_prefix("Array[")?
        .strip_suffix(']')?
        .rsplit_once(',')?;
    let n = count.trim().parse().ok()?;
    (n <= 16384 && kind(elem).is_some()).then_some((elem, n))
}

struct Machine<'a> {
    regions: i64,
    program: &'a Program,
    guest: Option<&'a Dump>,
    trace: Vec<String>,
    abi: &'a BTreeMap<String, String>,
    abi_returns: &'a BTreeMap<String, String>,
    seed: usize,
    fuel: usize,
    cursor: Option<(&'a str, usize, &'a Inst)>,
    panic: Option<String>,
    pending: Option<Val>,
}

fn arguments(slots: &[Val], ids: &[Value]) -> Vec<Val> {
    ids.iter().map(|&id| slots[id as usize].clone()).collect()
}

impl Machine<'_> {
    fn run(
        mut self,
        name: &str,
        args: &[Val],
        mutable: &[bool],
        return_slots: Option<(usize, usize)>,
        captures: Option<usize>,
    ) -> (Option<(Val, Vec<Val>)>, Vec<String>, Option<String>) {
        let host = self.guest.is_none();
        let cells: Vec<_> = args
            .iter()
            .zip(mutable)
            .map(|(arg, m)| {
                if host && *m {
                    Val::memory(vec![arg.copy_arg()])
                } else if *m {
                    arg.copy_arg().reference()
                } else {
                    arg.copy_arg()
                }
            })
            .collect();
        let mut actual = cells.clone();
        if host && let Some(k) = captures {
            let mut env = vec![Word(0), Word(0), Val::FunctionAddress(name.into())];
            env.extend_from_slice(&actual[..k]);
            actual.splice(..k, [Val::memory(env)]);
        } else if let Some(k) = captures {
            for arg in &mut actual[..k] {
                *arg = arg.snapshot().reference();
            }
        }
        if host && let Some((header, n)) = return_slots {
            // A stack-allocated record returns via an additional destination
            // pointer. Its reserved header is outside the user field area.
            let mut data = vec![Val::Uninitialized; n];
            data[..header].fill(Word(0));
            actual.push(Val::memory(data));
        }
        let result = self
            .call(name, actual, 0)
            .or_else(|| self.panic.take().map(Val::Panic))
            .filter(|_| self.regions == 0)
            .and_then(|ret| {
                let final_args = cells
                    .iter()
                    .zip(mutable)
                    .map(|(arg, m)| {
                        if host && *m {
                            arg.load(0)
                        } else {
                            Some(arg.snapshot())
                        }
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some((ret, final_args))
            });
        let stop = if result.is_none() {
            Some(match self.cursor {
                Some((key, b, i)) => {
                    let op = self
                        .guest
                        .and_then(|d| d.meta.get(key)?.get(&i.id))
                        .map(|m| format!("{} {:?} type {}", m.op, m.label, m.ty))
                        .unwrap_or_else(|| format!("{}", i.op));
                    format!("{key} b{b} %{} {op} (fuel {})", i.id, self.fuel)
                }
                None => "entry arguments or unsupported control transfer".into(),
            })
        } else {
            None
        };
        (result, self.trace, stop)
    }

    fn call(&mut self, name: &str, mut args: Vec<Val>, depth: usize) -> Option<Val> {
        if depth > 30 {
            return None;
        }
        let (key, f) = self.program.functions.get_key_value(name)?;
        let meta = self.guest.and_then(|d| d.meta.get(name));
        let mut values = vec![Word(0); f.next_value as usize];
        // The parameter's SSA value is a snapshot, separate from the
        // caller-owned cell accessed via ref and writeback instructions.
        let mut references = BTreeMap::new();
        let mut block = 0;
        loop {
            let b = f.blocks.get(block)?;
            self.fuel = self.fuel.checked_sub(b.insts.len() + 1)?;
            if b.params.len() != args.len() {
                return None;
            }
            // Simultaneous assignment matters for phi swaps on a back edge.
            for (&id, v) in b.params.iter().zip(args) {
                values[id as usize] = v.snapshot();
                if let Val::Reference(cell) = v {
                    references.insert(id, cell);
                }
            }
            for i in &b.insts {
                self.cursor = Some((key, block, i));
                use Op::*;
                let res = match &i.op {
                    Const(v) => Word(*v),
                    Data(data) => Val::Bytes(Rc::new(data.clone()), 0),
                    Stack { size, .. } if *size <= 131072 => {
                        Val::memory(vec![Val::Uninitialized; (*size as usize).div_ceil(8)])
                    }
                    Load(
                        addr,
                        offset,
                        velo_ir::Width::I64 | velo_ir::Width::U8 | velo_ir::Width::U32,
                    ) => values[*addr as usize].load(*offset as i64)?,
                    Store(
                        addr,
                        offset,
                        v,
                        velo_ir::Width::I64 | velo_ir::Width::U8 | velo_ir::Width::U32,
                    ) => values[*addr as usize].store(*offset as i64, &values[*v as usize])?,
                    Binary(Bin::Add, x, y) if matches!(values[*x as usize], Val::Memory(..)) => {
                        let Val::Memory(xs, offset) = &values[*x as usize] else {
                            return None;
                        };
                        Val::Memory(xs.clone(), offset.checked_add(values[*y as usize].word()?)?)
                    }
                    Binary(Bin::Add, x, y) if matches!(values[*x as usize], Val::Bytes(..)) => {
                        let Val::Bytes(xs, offset) = &values[*x as usize] else {
                            return None;
                        };
                        Val::Bytes(xs.clone(), offset.checked_add(values[*y as usize].word()?)?)
                    }
                    Binary(op, x, y) => binary(*op, &values[*x as usize], &values[*y as usize])?,
                    Call(target, args) => self.call(target, arguments(&values, args), depth + 1)?,
                    FuncAddr(name) => Val::FunctionAddress(name.clone()),
                    Indirect(code, args) => match &values[*code as usize] {
                        Val::FunctionAddress(target) => {
                            self.call(target, arguments(&values, args), depth + 1)?
                        }
                        Val::Callback(id, ty) => {
                            self.callback(*id, ty, &arguments(&values, args.get(1..)?))?
                        }
                        _ => return None,
                    },
                    Runtime(symbol, args, _) => {
                        let mut actual = arguments(&values, args);
                        if let Some(meta) = meta {
                            if symbol == "velo_guest_raise" {
                                let arg = actual.first()?;
                                if meta.get(args.first()?)?.ty.starts_with("Result[") {
                                    if arg.load(16)?.word()? != 0 {
                                        return None;
                                    }
                                    return Some(arg.clone());
                                }
                                return Some(Val::variant(0, &actual));
                            }
                            let m = meta.get(&i.id)?;
                            if m.op == "writeback" {
                                let [dst, _] = args.as_slice() else {
                                    return None;
                                };
                                *references.get(dst)?.borrow_mut() = actual[1].clone();
                                Word(0)
                            } else {
                                if m.op == "unary" && m.label == "ref" {
                                    let source = args.first()?;
                                    let cell = references
                                        .entry(*source)
                                        .or_insert_with(|| Rc::new(RefCell::new(actual[0].clone())))
                                        .clone();
                                    references.insert(i.id, cell);
                                }
                                if m.op == "call" && unique_name(self.program, &m.label).is_some() {
                                    for (id, arg) in args.iter().zip(&mut actual) {
                                        if meta
                                            .get(id)
                                            .is_some_and(|m| m.op == "unary" && m.label == "ref")
                                        {
                                            *arg = Val::Reference(references.get(id)?.clone());
                                        }
                                    }
                                }
                                self.operation(m, &actual, meta, args, depth)?
                            }
                        } else {
                            self.runtime(symbol, &actual)?
                        }
                    }
                    Retain(id) => values[*id as usize].clone(),
                    Release(_) | Count(..) => Word(0),
                    _ => return None,
                };
                values[i.id as usize] = res;
            }
            let (next, ids) = match &b.term {
                Term::Return(x) => return Some(values[*x as usize].clone()),
                Term::Jump(dst, a) => (*dst, a),
                Term::Branch(x, y, a, n, b) => {
                    if values[*x as usize].condition()? {
                        (*y, a)
                    } else {
                        (*n, b)
                    }
                }
                Term::Switch {
                    index,
                    targets,
                    default,
                } => {
                    let i = values[*index as usize].word()? as usize;
                    block = *targets.get(i).unwrap_or(default);
                    args = vec![];
                    continue;
                }
                Term::Unreachable => return None,
            };
            block = next;
            args = arguments(&values, ids);
        }
    }

    fn callback(&mut self, id: usize, ty: &str, args: &[Val]) -> Option<Val> {
        if self.trace.len() >= 4096 {
            return None;
        }
        self.trace.push(format!("callback {id} {args:?}"));
        match (ty.rsplit_once(" -> ")?.1, args) {
            ("Unit", _) => Some(Word(0)),
            ("Bool", [Word(x)]) => Some(Word(x & 1)),
            ("Bool", [Word(x), Word(y)]) => Some(Word((x < y) as i64)),
            ("Int", [Word(x)]) => Some(Word(x.wrapping_add(7))),
            _ => None,
        }
    }
    fn output(&mut self, s: String) -> Option<Val> {
        if self.trace.len() > 4096 || s.len() > 65536 {
            return None;
        }
        self.trace.push(s);
        Some(Word(0))
    }

    // Treat an opaque ABI call as a fresh symbolic result. Call order,
    // target, argument values and result dependencies are observable.
    // No external library, network or process is invoked by a probe.
    fn external(&mut self, name: &str, args: &[Val]) -> Option<Val> {
        if self.trace.len() >= 4096 {
            return None;
        }
        let event = format!("abi {name} {args:?}");
        if event.len() > 65536 {
            return None;
        }
        self.trace.push(event);
        match (name, args) {
            ("velo_std_bit_and", [Word(a), Word(b)]) => return Some(Word(a & b)),
            ("velo_std_bit_or", [Word(a), Word(b)]) => return Some(Word(a | b)),
            ("velo_std_bit_xor", [Word(a), Word(b)]) => return Some(Word(a ^ b)),
            ("velo_std_str_starts_with", [text, prefix]) => {
                return Some(Word(text.show(5)?.starts_with(&prefix.show(5)?) as i64));
            }
            ("velo_std_str_ends_with", [text, suffix]) => {
                return Some(Word(text.show(5)?.ends_with(&suffix.show(5)?) as i64));
            }
            _ => {}
        }
        let value = Val::ExternalResult(self.trace.len());
        // Probe both success and failure for tagged results of opaque calls.
        // The payload remains symbolic, including in later ABI calls.
        let tag = ((self.seed + self.trace.len()) % 2) as i64;
        Some(
            match self.abi_returns.get(name).and_then(|s| s.split('[').next()) {
                Some("Option") if tag == 1 => Val::variant(1, &[]),
                Some("Option" | "Result") => Val::variant(tag, &[value]),
                Some("Bool") => Word(tag),
                _ => value,
            },
        )
    }
    fn runtime(&mut self, name: &str, args: &[Val]) -> Option<Val> {
        if self.abi.values().any(|s| s == name) {
            return self.external(name, args);
        }
        match (name, args) {
            ("velo_region_enter", []) => {
                self.regions += 1;
                self.trace.push(format!("region enter {}", self.regions));
                Some(Word(self.regions))
            }
            ("velo_region_exit", [Word(mark)]) if *mark > 0 && *mark == self.regions => {
                self.trace.push(format!("region leave {mark}"));
                self.regions -= 1;
                Some(Word(0))
            }
            ("velo_region_words_new", [_]) | ("velo_region_words_with_capacity", [_, _])
                if self.regions > 0 =>
            {
                Some(Val::memory(vec![]))
            }
            ("velo_region_words_filled", [v, Word(n)])
                if self.regions > 0 && (0..=16384).contains(n) =>
            {
                Some(Val::memory(vec![v.clone(); *n as usize]))
            }
            ("velo_panic", [message, Word(n)]) => {
                let s = message.show(5)?;
                if s.len() == *n as usize {
                    self.panic = Some(s);
                }
                None
            }
            ("velo_print_word", [v, Word(k)]) => self.output(v.show(*k)?),
            ("velo_format_word", [v, Word(k)]) => Some(Val::text(v.show(*k)?)),
            ("velo_str_new" | "velo_str_intern", [data, Word(n)]) => {
                let s = data.show(5)?;
                if s.len() != *n as usize {
                    return None;
                }
                Some(Val::text(s))
            }
            ("velo_str_push_str", [Val::Text(target), data]) => {
                let part = data.show(5)?;
                if target.borrow().len() + part.len() > 65536 {
                    return None;
                }
                target.borrow_mut().push_str(&part);
                Some(Word(0))
            }
            ("velo_str_len", [v]) => Some(Word(v.show(5)?.len() as i64)),
            ("velo_str_slice", [v, Word(lo), Word(hi)]) => Some(Val::text(
                v.show(5)?.get(*lo as usize..*hi as usize)?.into(),
            )),
            ("velo_record_new", [Word(bytes), _, _]) if (1..=131072).contains(bytes) => {
                let mut cells = vec![Val::Uninitialized; (*bytes as usize).div_ceil(8) + 2];
                cells[..2].fill(Word(0));
                Some(Val::memory(cells))
            }
            ("velo_words_new", [_]) | ("velo_words_with_capacity", [_, _]) => {
                Some(Val::memory(vec![]))
            }
            ("velo_words_filled", [value, Word(n)]) if (0..=16384).contains(n) => {
                Some(Val::memory(vec![value.clone(); *n as usize]))
            }
            ("velo_words_len", [Val::Memory(xs, 0)]) => Some(Word(xs.borrow().len() as i64)),
            ("velo_words_get", [xs, Word(i)]) => xs.load(i.checked_mul(8)?),
            ("velo_words_set", [xs, Word(i), x]) => xs.store(i.checked_mul(8)?, x),
            ("velo_words_push", [Val::Memory(xs, 0), v])
                if xs.borrow().len() < 16384
                    && !matches!(v,Val::Memory(data,_) if Rc::ptr_eq(data,xs)) =>
            {
                xs.borrow_mut().push(v.clone());
                Some(Word(0))
            }
            ("velo_str_concat", [a, b]) => concat(a, b),
            ("velo_str_compare", [a, b]) => Some(Word(a.show(5)?.cmp(&b.show(5)?) as i64)),
            ("velo_std_mul_mod", [Word(a), Word(b), Word(m)]) if *m > 0 => {
                Some(Word(((*a as i128) * (*b as i128) % (*m as i128)) as i64))
            }
            _ => None,
        }
    }

    fn operation(
        &mut self,
        m: &Meta,
        args: &[Val],
        types: &BTreeMap<Value, Meta>,
        ids: &[Value],
        depth: usize,
    ) -> Option<Val> {
        let input = |i: usize| kind(&types.get(ids.get(i)?)?.ty);
        let label = m.label.as_str();
        match (m.op.as_str(), args) {
            ("region.enter", []) => self.runtime("velo_region_enter", args),
            ("region.leave", [_]) => self.runtime("velo_region_exit", args),
            ("call", [Word(mark), value])
                if label.ends_with(".alloc")
                    && types.get(ids.first()?)?.ty == "Region"
                    && *mark == self.regions
                    && *mark > 0 =>
            {
                Some(value.clone())
            }
            ("literal", []) => literal(m),
            ("is_ok", [result]) => result.load(16),
            ("unwrap", [result]) if result.load(16)?.word()? == 1 => result.load(24),
            ("error", [value]) => {
                let err = if label == "unwrap_err" {
                    if value.load(16)?.word()? != 0 {
                        return None;
                    }
                    value.load(24)?
                } else {
                    value.clone()
                };
                self.pending = Some(err);
                Some(Word(0))
            }
            ("caught", []) => self.pending.take(),
            ("call", payload) if self.guest?.tag(&m.ty, label).is_some() => {
                let payload = payload
                    .strip_prefix(&[Val::Namespace(m.ty.clone())])
                    .unwrap_or(payload);
                Some(Val::variant(self.guest?.tag(&m.ty, label)?, payload))
            }
            ("pattern", [value @ Val::Memory(..)]) => {
                let ty = &types.get(ids.first()?)?.ty;
                Some(Word(
                    (label == "_" || value.load(16)?.word()? == self.guest?.tag(ty, label)?) as i64,
                ))
            }
            ("extract", [obj @ Val::Memory(..), Word(i)]) => {
                obj.load(i.checked_mul(8)?.checked_add(24)?)
            }
            ("closure", captures) => {
                let target = unique_name(self.program, label)?;
                Some(Val::Closure(
                    target.into(),
                    captures.iter().cloned().map(Val::reference).collect(),
                ))
            }
            ("invoke", [Val::Closure(target, captures), user @ ..]) => {
                let mut actual = captures.clone();
                actual.extend_from_slice(user);
                self.call(target, actual, depth + 1)
            }
            ("invoke", [Val::Callback(id, ty), args @ ..]) => self.callback(*id, ty, args),
            ("slice", [v @ Val::Text(_), bounds @ ..]) => {
                let s = v.show(5)?;
                let (lo, hi) = match (label, bounds) {
                    (":", []) => (0, s.len()),
                    (":hi", [Word(hi)]) => (0, *hi as usize),
                    ("lo:", [Word(lo)]) => (*lo as usize, s.len()),
                    ("lo:hi", [Word(lo), Word(hi)]) => (*lo as usize, *hi as usize),
                    _ => return None,
                };
                Some(Val::text(s.get(lo..hi)?.into()))
            }
            ("global", []) if m.ty.starts_with("fn(") => Some(Val::Closure(
                unique_name(self.program, label)?.into(),
                Vec::new(),
            )),
            ("copy", [value]) => Some(value.copy_arg()),
            ("data", []) => constant(self.guest?, &m.ty, label, 0),
            ("call", []) if label == "Vec.new" => Some(Val::memory(vec![])),
            ("call", params)
                if matches!(
                    label,
                    "assert_eq" | "assert_ne" | "assert_near" | "assert_true" | "assert_false"
                ) && unique_name(self.program, label).is_none() =>
            {
                let success = match (label, params) {
                    ("assert_true", [Word(x)]) => *x != 0,
                    ("assert_false", [Word(x)]) => *x == 0,
                    ("assert_eq" | "assert_ne", [x, y]) => {
                        let equal = match input(0)? {
                            2 => {
                                f64::from_bits(x.word()? as u64) == f64::from_bits(y.word()? as u64)
                            }
                            5 => x.show(5)? == y.show(5)?,
                            _ => x.word()? == y.word()?,
                        };
                        equal == (label == "assert_eq")
                    }
                    ("assert_near", [Word(a), Word(b), Word(e)]) => {
                        let f = |x: &i64| f64::from_bits(*x as u64);
                        let d = f(a) - f(b);
                        f(e) >= 0. && d <= f(e) && d >= -f(e)
                    }
                    _ => return None,
                };
                if !success {
                    self.panic = Some("assertion failed".into());
                    return None;
                }
                Some(Word(0))
            }
            ("call", [v]) if label == "std.text.byte_len" => Some(Word(v.show(5)?.len() as i64)),
            ("global", []) if self.guest?.globals.contains_key(label) => {
                Some(self.guest?.globals[label].copy_arg())
            }
            ("global", [])
                if matches!(label, "std" | "Vec" | "Map")
                    || self.guest?.enums.contains_key(label) =>
            {
                Some(Val::Namespace(label.into()))
            }
            ("field", [Val::Namespace(parent)]) => {
                if let Some(tag) = self.guest?.tag(parent, label) {
                    return Some(Val::variant(tag, &[]));
                }
                Some(Val::Namespace(format!("{parent}.{label}")))
            }
            ("call", [Val::Namespace(path)]) if path == "Vec" && label == "Vec.new" => {
                Some(Val::memory(vec![]))
            }
            ("call", [Word(value)] | [Val::Namespace(_), Word(value)])
                if matches!(label, "assert" | "std.test.assert") =>
            {
                if *value == 0 {
                    self.panic = Some("assertion failed".into());
                    return None;
                }
                Some(Word(0))
            }
            ("call", [Val::Namespace(module), v])
                if label == "std.text.byte_len" && module == "std.text" =>
            {
                Some(Word(v.show(5)?.len() as i64))
            }
            ("call", args) if self.guest?.records.contains_key(label) => {
                self.guest?.records[label].build(args)
            }
            ("field", [obj]) => {
                let record = self.guest?.records.get(&types.get(ids.first()?)?.ty)?;
                obj.load(record.field(label)?)
            }
            ("store.field", [obj, x]) => {
                let record = self.guest?.records.get(&types.get(ids.first()?)?.ty)?;
                obj.store(record.field(label)?, x)
            }
            ("vec", _) => Some(Val::memory(args.to_vec())),
            ("index", [xs, Word(i)]) => xs.load(i.checked_mul(8)?),
            ("store.index", [xs, Word(i), x]) => xs.store(i.checked_mul(8)?, x),
            ("call", [Val::Memory(xs, 0)])
                if label.ends_with(".len")
                    && (types.get(ids.first()?)?.ty.starts_with("Vec[")
                        || fixed(&types.get(ids.first()?)?.ty).is_some()) =>
            {
                Some(Word(xs.borrow().len() as i64))
            }
            ("call", [v @ Val::Text(_)]) if label.ends_with(".len") => {
                Some(Word(v.show(5)?.len() as i64))
            }
            ("call", [Val::Memory(xs, 0), v])
                if (label.ends_with(".push") || label == "push")
                    && types.get(ids.first()?)?.ty.starts_with("Vec[")
                    && xs.borrow().len() < 16384
                    && !matches!(v, Val::Memory(..)) =>
            {
                xs.borrow_mut().push(v.clone());
                Some(Word(0))
            }
            ("mul", [Val::Memory(xs, 0), Word(n)])
                if (0..=16384).contains(n) && xs.borrow().len() == 1 =>
            {
                Some(Val::memory(vec![xs.borrow()[0].clone(); *n as usize]))
            }
            ("iter", [Val::Memory(xs, 0)]) => {
                Some(Val::Items(Rc::new(Cell::new(0)), xs.borrow().clone()))
            }
            ("has_next", [Val::Items(cur, xs)]) => Some(Word((cur.get() < xs.len()) as i64)),
            ("next", [Val::Items(cur, xs)]) => {
                let item = xs.get(cur.get())?.clone();
                cur.set(cur.get() + 1);
                Some(item)
            }
            ("call", [v]) if matches!(label, "print" | "println" | "std.io.print") => {
                self.output(v.show(input(0)?)?)
            }
            ("call", [Word(a), Word(b)]) if label == "divmod" => Some(Val::Tuple(vec![
                Word(a.checked_div(*b)?),
                Word(a.checked_rem(*b)?),
            ])),
            ("call", _) => {
                let (base, typespec) = label
                    .split_once('[')
                    .map_or((label, None), |(base, types)| {
                        (base, types.strip_suffix(']'))
                    });
                if let Some(abi) = self.abi.get(base) {
                    let mut slots = args.to_vec();
                    if let Some(parameters) = typespec {
                        // Generic runtime wrappers receive the concrete display
                        // kind of each type argument after their value slots.
                        for p in parameters.split(',') {
                            slots.push(Word(kind(p.trim())?));
                        }
                    }
                    return self.external(abi, &slots);
                }
                let target = unique_name(self.program, label).or_else(|| {
                    let (_, method) = label.rsplit_once('.')?;
                    let owner = &types.get(ids.first()?)?.ty;
                    unique_name(self.program, &format!("{owner}.{method}"))
                })?;
                self.call(target, args.to_vec(), depth + 1)
            }
            ("tuple", _) => Some(Val::Tuple(args.to_vec())),
            ("extract", [Val::Tuple(xs), Word(i)]) => xs.get(*i as usize).cloned(),
            ("range", [Word(a), Word(b)]) => Some(Val::Range(
                Rc::new(Cell::new(*a)),
                b.checked_add((label == "..=") as i64)?,
            )),
            ("iter", [v @ Val::Range(..)]) => Some(v.clone()),
            ("has_next", [Val::Range(cur, to)]) => Some(Word((cur.get() < *to) as i64)),
            ("next", [Val::Range(cur, to)]) if cur.get() < *to => {
                let old = cur.get();
                cur.set(old + 1);
                Some(Word(old))
            }
            ("neg", [Word(x)]) => Some(Word(if input(0)? == 2 {
                bits(-f64::from_bits(*x as u64))
            } else {
                x.wrapping_neg()
            })),
            ("unary", [x]) if label == "+" || label == "ref" => Some(x.clone()),
            ("unary", [Word(x)]) if label == "not" => Some(Word((*x == 0) as i64)),
            ("format", _) => {
                let mut s = String::new();
                for (i, v) in args.iter().enumerate() {
                    s.push_str(&v.show(input(i)?)?);
                    if s.len() > 65536 {
                        return None;
                    }
                }
                Some(Val::text(s))
            }
            ("pattern", [Word(x)]) => {
                let ok = match label {
                    "_" => true,
                    "true" => *x != 0,
                    "false" => *x == 0,
                    _ => integer(label)? == *x,
                };
                Some(Word(ok as i64))
            }
            ("add", [a @ Val::Text(_), b]) => concat(a, b),
            (op, [a @ Val::Text(_), b @ Val::Text(_)]) => {
                scalar(operator(op, 0)?, a.show(5)?.cmp(&b.show(5)?) as i64, 0)
            }
            (op, [a, b]) => binary(operator(op, input(0)?)?, a, b),
            _ => None,
        }
    }
}

fn concat(a: &Val, b: &Val) -> Option<Val> {
    let (a, b) = (a.show(5)?, b.show(5)?);
    if a.len() + b.len() > 65536 {
        return None;
    }
    Some(Val::text(a + &b))
}

// Names in the host graph may have module prefixes and monomorphization
// suffixes. Never guess between overloaded methods or multiple instances.
fn unique_name<'a>(program: &'a Program, name: &str) -> Option<&'a str> {
    if let Some((key, _)) = program.functions.get_key_value(name) {
        return Some(key);
    }
    let mut winner = None;
    let mut best = usize::MAX;
    for (key, fun) in &program.functions {
        let raw = key.split('@').next().unwrap();
        let qualified;
        // Trait dispatch uses <Owner as Trait>.method in the native backend.
        let raw = if let Some((owner, tail)) =
            raw.strip_prefix('<').and_then(|s| s.split_once(" as "))
            && let Some((_, method)) = tail.split_once(">.")
        {
            qualified = format!("{owner}.{method}");
            qualified.as_str()
        } else {
            raw
        };
        let local = raw
            .strip_prefix(&fun.module)
            .and_then(|s| s.strip_prefix('.'))
            .unwrap_or(raw);
        let rank = if raw == name || local == name {
            0
        } else if (!name.contains('[')
            || has_formal(name)
            || key.contains('@') && has_formal(local))
            && (erase_generics(local) == erase_generics(name)
                || erase_generics(raw) == erase_generics(name))
        {
            1
        } else if local.strip_suffix(name).is_some_and(|s| s.ends_with('.')) {
            2
        } else {
            continue;
        };
        if rank < best {
            best = rank;
            winner = Some(key.as_str())
        } else if rank == best {
            winner = None
        }
    }
    winner
}

fn has_formal(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|p| matches!(p, "K" | "V" | "T" | "U"))
}

fn erase_generics(s: &str) -> String {
    let mut depth = 0usize;
    s.chars()
        .filter(|c| match c {
            '[' => {
                depth += 1;
                false
            }
            ']' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

fn substitute_int(s: &str) -> String {
    let mut out = String::new();
    let mut start = 0;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
        if !(c.is_ascii_alphanumeric() || c == '_') {
            let id = &s[start..i];
            out.push_str(if matches!(id, "K" | "V" | "T" | "U") {
                "Int"
            } else {
                id
            });
            if i < s.len() {
                out.push(c);
            }
            start = i + c.len_utf8();
        }
    }
    out
}

#[path = "probe_values.rs"]
mod probe_values;
use probe_values::probes;

pub fn compare(host: &Program, dump: &str, source: &str) -> Result<(usize, usize)> {
    let mut guest = read_dump(dump, source)?;
    // The generic probe driver requests concrete Int instantiations. Bind
    // unresolved formal slots only for a matching all-Int host instance.
    for (key, meta) in &mut guest.meta {
        let name = key.split_once('@').unwrap().0;
        if let Some(host_key) = unique_name(host, name)
            && let Some((_, tail)) = host_key.rsplit_once('[')
            && let Some(args) = tail.strip_suffix(']')
            && args.split(',').all(|p| p.trim() == "Int")
        {
            for m in meta.values_mut() {
                if has_formal(&m.ty) {
                    m.ty = substitute_int(&m.ty)
                }
                if m.op == "call" && has_formal(&m.label) {
                    m.label = substitute_int(&m.label)
                }
            }
        }
    }
    let trace = std::env::var_os("VELO_TRACE_UNCOVERED").is_some();
    let mut covered = 0;
    for (key, f) in &guest.ir.functions {
        let name = key.split_once('@').unwrap().0;
        let note = |reason: &str| {
            if trace {
                eprintln!("IR uncovered {key}  {reason}")
            }
        };
        let lambda = guest.lambdas.get(key);
        let Some(symbol) = unique_name(host, lambda.map_or(name, |(target, _)| target.as_str()))
        else {
            note("no unique concrete Stage 0 instance");
            continue;
        };
        if unique_name(&guest.ir, name) != Some(key.as_str()) {
            note("ambiguous Stage 1 specialization");
            continue;
        }
        let Some(samples) = probes(&f.blocks[0].params, &guest.meta[key], &guest) else {
            note("no supported probe for this parameter layout");
            continue;
        };
        let mutable: Vec<_> = f.blocks[0]
            .params
            .iter()
            .map(|x| guest.meta[key][x].mutable)
            .collect();
        let return_slots = if lambda.is_none()
            && host.functions[symbol].blocks[0].params.len() == mutable.len() + 1
        {
            f.blocks.iter().find_map(|b| {
                let Term::Return(x) = b.term else { return None };
                let ty = &guest.meta[key].get(&x)?.ty;
                if let Some((_, n)) = fixed(ty) {
                    return Some((0, n));
                }
                let record = guest.records.get(ty)?;
                Some((record.header, record.header + record.fields.len()))
            })
        } else {
            None
        };
        let mut complete = true;
        for (seed, mut args) in samples.into_iter().enumerate() {
            for (i, (v, id)) in args.iter_mut().zip(&f.blocks[0].params).enumerate() {
                let ty = &guest.meta[key][id].ty;
                if ty.starts_with("fn(") {
                    *v = Val::Callback(i, ty.clone())
                }
            }
            let bindings = &guest.externals;
            let abi_returns = &guest.abi_returns;
            let run = |program, guest, key: &str| {
                Machine {
                    regions: 0,
                    program,
                    guest,
                    panic: None,
                    pending: None,
                    abi_returns,
                    seed,
                    abi: bindings,
                    trace: vec![],
                    fuel: 300_000,
                    cursor: None,
                }
                .run(key, &args, &mutable, return_slots, lambda.map(|(_, k)| *k))
            };
            let mut actual = run(&guest.ir, Some(&guest), key);
            if let Some((ret @ Val::Closure(..), _)) = &mut actual.0 {
                let Val::Closure(target, environment) = ret else {
                    unreachable!()
                };
                let Some((target, _)) = guest.lambdas.get(target) else {
                    complete = false;
                    continue;
                };
                let mut env = vec![Word(0), Word(0), Val::FunctionAddress(target.clone())];
                env.extend(environment.iter().map(Val::snapshot));
                *ret = Val::memory(env);
            }
            let mut expected = run(host, None, symbol);
            // Native tuple returns use flat records after the two header words.
            if let (Some((Val::Tuple(values), _)), Some((v @ Val::Memory(..), _))) =
                (&actual.0, &mut expected.0)
            {
                let items = (0..values.len())
                    .map(|i| v.load((i as i64 + 2) * 8))
                    .collect::<Option<_>>();
                let Some(items) = items else {
                    if complete {
                        note("unsupported packed tuple layout");
                    }
                    complete = false;
                    continue;
                };
                *v = Val::Tuple(items);
            }
            // Even when an opaque runtime call stops either evaluator, the
            // common observable prefix is comparable. Never count that as a
            // successful return from the entire function.
            if actual.1.iter().zip(&expected.1).any(|(a, b)| a != b) {
                return Err(format!(
                    "{symbol} {args:?}: divergent output {:?} vs {:?}",
                    expected.1, actual.1
                ));
            }
            if actual.0.is_none() || expected.0.is_none() {
                if complete && trace {
                    note(&format!(
                        "Stage 0 {} / Stage 1 {}",
                        expected.2.as_deref().unwrap_or("returned"),
                        actual.2.as_deref().unwrap_or("returned")
                    ));
                }
                complete = false;
                continue;
            }
            if expected != actual {
                return Err(format!(
                    "{symbol} {args:?}: Stage 0 result/trace {expected:?}, Stage 1 {actual:?}"
                ));
            }
        }
        covered += usize::from(complete);
    }
    Ok((covered, guest.ir.functions.len() - covered))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_program() -> Program {
        let mut host = Program::default();
        let mut function = Function::default();
        function.blocks.push(BasicBlock {
            cold: false,
            params: vec![],
            insts: vec![Inst {
                id: 0,
                op: Op::Const(42),
            }],
            term: Term::Return(0),
        });
        function.next_value = 1;
        host.functions.insert("answer".into(), function);
        host
    }

    #[test]
    fn compare_result_independent_of_block_and_value_numbers() {
        let dump = "F\t1\tanswer\tfalse\nB\t0\tjump\t0\t7\t-1\nI\t5\tconst\t\t42\t0\tInt\nB\t7\treturn\t9\t-1\t-1\nI\t9\tphi\t\t0\t0\tInt\t0:5\nZ";
        let host = constant_program();
        assert_eq!(compare(&host, dump, "").unwrap(), (1, 0));
        let wrong = compare(&host, &dump.replace("42", "41"), "").unwrap_err();
        assert!(wrong.contains("Stage 0 result"));
        assert!(
            compare(&host, &dump.replace("0:5", "3:5"), "")
                .unwrap_err()
                .contains("predecessor")
        );
        assert!(
            compare(&host, &dump.replace("0:5", "0:4"), "")
                .unwrap_err()
                .contains("undefined value")
        );
    }

    #[test]
    fn opaque_instruction_is_not_credited_as_equivalent() {
        let dump =
            "F\t1\tanswer\tfalse\nB\t0\treturn\t1\t-1\t-1\nI\t1\tcall\tunknown\t0\t0\tInt\nZ";
        assert_eq!(compare(&constant_program(), dump, "").unwrap(), (0, 1));
    }

    #[test]
    fn nested_constant_arrays_keep_their_dimensions() {
        let dump = Dump::default();
        let t = "Array[Array[Int, 2], 2]";
        let rows = constant(&dump, t, "[[1, 2], [3, 4]]", 0).unwrap();
        assert_eq!(rows.load(8).unwrap().load(0), Some(Word(3)));
        assert!(constant(&dump, t, "[[1, 2], [3]]", 0).is_none());
    }
}
