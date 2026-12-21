//! 按需降低已经实例化的函数。块参数在控制流合并点传递可变绑定。
mod calls;
mod codec;
mod comprehension;
mod control;
mod debug;
mod expr;
mod fixed;
mod foreign;
mod futures;
mod generators;
mod ownership;
mod patterns;
mod prelude;
mod records;
pub(crate) mod repl;
mod simd;
mod soa;
mod threads;
mod tuples;
use crate::{incremental::*, layout::*, ssa::*};
use std::collections::{BTreeSet, VecDeque};
use velo_ast::{
    self as ast, Block, Borrow, Diagnostic, Expr, ExprKind as E, Name, Pattern, PatternKind as P,
    Span, StmtKind as S,
};
use velo_sema::{Analysis, ConstValue, Instance, Ty};

type Result<T> = std::result::Result<T, Diagnostic>;
fn error(span: &Span, msg: impl Into<String>) -> Diagnostic {
    let msg = msg.into();
    Diagnostic {
        span: span.clone(),
        message: format!("无法降低到原生 IR，{msg} / Cannot lower to native IR: {msg}").into(),
        help: "检查此表达式和当前原生后端支持的类型 / Check this expression and supported native types",
    }
}
fn args<'a>(t: &'a Ty, name: &str) -> Option<&'a [Ty]> {
    match t {
        Ty::Named(n, ts) if n == name => Some(ts),
        _ => None,
    }
}
fn width(t: &Ty) -> Width {
    match t {
        Ty::Bool => Width::U8,
        Ty::Char => Width::U32,
        _ => Width::I64,
    }
}

pub fn lower_program(a: &Analysis) -> Result<Program> {
    lower_entry(a, "main")
}

/// 测试和普通程序使用同一条调用、清理和重定位路径。
pub fn lower_entry(a: &Analysis, entry: &str) -> Result<Program> {
    lower(a, entry, None)
}

/// 使用函数级缓存按需降低入口和直接或间接可达的实例。
pub fn lower_incremental(a: &Analysis, entry: &str, cache: &mut dyn IrCache) -> Result<Program> {
    lower_with_cache(a, entry, None, Some(cache), None)
}

/// Debug points depend on the current files and absolute byte spans. Do not
/// reuse a release unit or a unit whose source positions have since moved.
pub fn lower_debug(
    a: &Analysis,
    entry: &str,
    locate: &dyn Fn(usize) -> crate::SourcePoint,
) -> Result<Program> {
    lower_with_cache(a, entry, None, None, Some(locate))
}

fn lower(a: &Analysis, entry: &str, session: Option<repl::Frame<'_>>) -> Result<Program> {
    lower_with_cache(a, entry, session, None, None)
}

fn lower_with_cache(
    a: &Analysis,
    entry: &str,
    mut session: Option<repl::Frame<'_>>,
    mut cache: Option<&mut dyn IrCache>,
    locate: Option<&dyn Fn(usize) -> crate::SourcePoint>,
) -> Result<Program> {
    let interactive = session.is_some();
    if let Some(d) = a.diagnostics.first() {
        return Err(d.clone());
    }
    let library = entry == "main" && !a.instances.contains_key("main") && !a.exports.is_empty();
    if !library
        && !a
            .instances
            .get(entry)
            .is_some_and(|f| f.params.is_empty() && f.result == Ty::Unit && f.external.is_none())
    {
        return Err(Diagnostic {
            span: 0..0,
            message: "找不到程序入口 / Missing program entry point".into(),
            help: "添加无参数的 fn main() / Add fn main()".into(),
        });
    }
    let mut program = Program::default();
    let mut todo = VecDeque::new();
    if !library {
        todo.push_back(entry.to_owned());
    }
    if entry == "main" && !interactive {
        todo.extend(a.exports.keys().cloned());
    }
    while let Some(name) = todo.pop_front() {
        if program.functions.contains_key(&name) {
            continue;
        }
        let unpack = name.strip_suffix(tuples::UNPACK);
        let inst = a
            .instances
            .get(unpack.unwrap_or(&name))
            .ok_or_else(|| error(&(0..0), format!("unknown symbol {name}")))?;
        let mut compute = || -> Result<Program> {
            let mut module = Module {
                locate,
                analysis: a,
                interactive,
                program: Program::default(),
            };
            lower_instance(&mut module, inst, &name, session.take_if(|_| name == entry))?;
            Ok(module.program)
        };
        let unit = if let Some(cache) = cache.as_deref_mut() {
            let key = lower_key(cache, a, &name, inst);
            match cache.load(IrStage::Lower, &name, key) {
                Some(unit) if unit.functions.contains_key(&name) => unit,
                _ => {
                    let unit = compute()?;
                    cache.store(IrStage::Lower, &name, key, &unit);
                    unit
                }
            }
        } else {
            compute()?
        };
        // 冷、热路径都从实际 IR 边继续按需遍历。缓存单元不隐含本次队列的状态。
        for (symbol, function) in unit.functions {
            for inst in function.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Call(target, _) | Op::FuncAddr(target) = &inst.op {
                    if a.instances.contains_key(target) || target.ends_with(tuples::UNPACK) {
                        todo.push_back(target.clone());
                    }
                }
            }
            program.functions.entry(symbol).or_insert(function);
        }
    }
    if entry != "main" {
        if program.functions.contains_key("main") {
            return Err(error(
                &a.instances[entry].span,
                "tests cannot call the main entry",
            ));
        }
        program.functions.insert(
            "main".into(),
            Function {
                module: a.instances[entry].module.clone(),
                inline: false,
                hints: Default::default(),
                next_value: 1,
                blocks: vec![BasicBlock {
                    cold: false,
                    params: vec![],
                    insts: vec![Inst {
                        id: 0,
                        op: Op::Call(entry.into(), vec![]),
                    }],
                    term: Term::Return(0),
                }],
            },
        );
    }
    // REPL 可以间接调用以前模块中的闭包，其 spawn 不一定出现在本轮 IR。
    if interactive
        || !library
            && program.functions.values().any(|f| {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .any(|i| matches!(&i.op,Op::Runtime(n,..) if n=="velo_std_spawn"))
            })
    {
        let main = program.functions.get_mut("main").unwrap();
        for block in &mut main.blocks {
            if matches!(block.term, Term::Return(_)) {
                block.insts.push(Inst {
                    id: main.next_value,
                    op: Op::Runtime("velo_std_drain_tasks".into(), vec![], Ret::I64),
                });
                main.next_value += 1;
            }
        }
    }
    Ok(program)
}

fn lower_instance<'a>(
    module: &mut Module<'a>,
    inst: &'a Instance,
    name: &str,
    frame: Option<repl::Frame<'_>>,
) -> Result<()> {
    if inst.is_generator {
        return generators::lower(module, inst, name);
    }
    if inst.is_async {
        return futures::lower(module, inst, name);
    }
    let mut b = Builder::new(
        module,
        inst,
        name.to_owned(),
        inst.result.clone(),
        inst.params.len() + usize::from(name.ends_with(tuples::UNPACK)),
    );
    b.fun.inline = inst.inline;
    b.fun.hints = inst.hints;
    if let Some(symbol) = &inst.external {
        if velo_sema::table::is_decoder(inst) {
            b.decode_table_row()?;
            b.finish();
            return Ok(());
        }
        if matches!(
            symbol.as_str(),
            "velo_game_net_encode" | "velo_game_net_decode"
        ) {
            b.packet(symbol.ends_with("_decode"))?;
            b.finish();
            return Ok(());
        }
        if let Some(name) = symbol.strip_prefix(ast::C_ABI_PREFIX) {
            b.foreign(name)?;
            b.finish();
            return Ok(());
        }
        if !symbol.starts_with("velo_std_") && !symbol.starts_with("velo_game_") {
            return Err(error(&inst.span, "invalid external symbol"));
        }
        let mut args: Vec<_> = (0..inst.params.len() as u32).collect();
        for ty in &inst.args {
            let kind = expr::display_kind(ty).unwrap_or(if managed(ty) { 6 } else { 7 });
            args.push(b.num(kind));
        }
        let value = if b.soa_vec(&inst.result) || inst.params.iter().any(|(_, t)| b.soa_vec(t)) {
            b.soa_external(symbol, args)?
        } else {
            b.rt(symbol, args, Ret::I64)
        };
        b.end(Term::Return(value));
        b.finish();
        return Ok(());
    }
    for (i, (mode, ty)) in inst.params.iter().enumerate() {
        let own = inst.owned_params.contains(&i);
        let mutable =
            own && b.managed(ty) && inst.transfers.contains(&inst.locals[i].name.span.start);
        b.env[0].vars.push(Var {
            key: inst.locals[i].name.span.start,
            val: i as Value,
            ty: ty.clone(),
            mutable,
            own,
            cell: *mode == Borrow::RefMut,
        });
    }
    if let Some(frame) = frame {
        b.interactive(frame)?;
    } else {
        b.statements(&inst.body)?;
    }
    if b.live {
        let zero = b.num(0);
        b.exit(zero)?;
    }
    b.finish();
    Ok(())
}

struct Module<'a> {
    locate: Option<&'a dyn Fn(usize) -> crate::SourcePoint>,
    analysis: &'a Analysis,
    interactive: bool,
    program: Program,
}
#[derive(Clone)]
struct Var {
    key: usize,
    val: Value,
    ty: Ty,
    mutable: bool,
    own: bool,
    cell: bool,
}
#[derive(Clone, Default)]
struct Scope {
    source: usize,
    vars: Vec<Var>,
    defers: Vec<Block>,
    aliases: Vec<(usize, usize)>,
    region: Option<(usize, Value)>,
}
#[derive(Clone)]
struct Join {
    block: BlockId,
    env: Vec<Scope>,
    temps: Vec<Value>,
    depth: usize,
    extra: Vec<Value>,
}
#[derive(Clone)]
struct Loop {
    next: Join,
    end: Join,
}
struct Builder<'m, 'a> {
    debug_slots: Option<Value>,
    module: &'m mut Module<'a>,
    inst: &'a Instance,
    name: String,
    result: Ty,
    fun: Function,
    current: BlockId,
    live: bool,
    env: Vec<Scope>,
    temps: Vec<Value>,
    loops: Vec<Loop>,
    handlers: Vec<Join>,
    // Non-owning SSA pointers may also occur in ordinary ARC callers.
    views: BTreeSet<Value>,
    // Slice descriptors are owned even when their backing store is a loan.
    borrowed_slices: BTreeSet<Value>,
    allocating_region: bool,
}

impl<'m, 'a> Builder<'m, 'a> {
    fn new(
        module: &'m mut Module<'a>,
        inst: &'a Instance,
        name: String,
        result: Ty,
        arity: usize,
    ) -> Self {
        let mut b = Self {
            debug_slots: None,
            module,
            inst,
            name,
            result,
            fun: Function {
                module: inst.module.clone(),
                hints: ast::Hints {
                    noarc: inst.hints.noarc,
                    ..Default::default()
                },
                ..Function::default()
            },
            current: 0,
            live: true,
            env: vec![Scope::default()],
            temps: vec![],
            loops: vec![],
            handlers: vec![],
            views: BTreeSet::new(),
            borrowed_slices: BTreeSet::new(),
            allocating_region: false,
        };
        b.block(arity + usize::from(stack_value(b.module.analysis, &b.result)));
        if b.module.locate.is_some()
            && inst.external.is_none()
            && !b.name.starts_with("$wrap.")
            && !inst.module.starts_with("std.")
        {
            b.emit(Op::Runtime("velo_debug_enter".into(), vec![], Ret::Void));
            b.debug_slots = Some(b.emit(Op::Stack {
                size: (inst.locals.len() as u32).max(1) * 8,
                align: 8,
            }));
        }
        b
    }
    fn finish(mut self) {
        if self.debug_slots.is_some() {
            crate::debug::mark_callers(&mut self.fun);
        }
        self.module.program.functions.insert(self.name, self.fun);
    }
    fn type_of(&self, e: &Expr) -> Result<Ty> {
        self.inst
            .expressions
            .get(&(e.span.start, e.span.end))
            .cloned()
            .ok_or_else(|| error(&e.span, "missing expression type"))
    }
    fn local(&self, n: &Name) -> Result<Ty> {
        self.inst
            .locals
            .iter()
            .find(|l| l.name.span.start == n.span.start)
            .map(|l| l.ty.clone())
            .ok_or_else(|| error(&n.span, "unknown local"))
    }
    fn next(&mut self) -> Value {
        let v = self.fun.next_value;
        self.fun.next_value += 1;
        v
    }
    fn block(&mut self, count: usize) -> BlockId {
        let params = (0..count).map(|_| self.next()).collect();
        let id = self.fun.blocks.len();
        self.fun.blocks.push(BasicBlock {
            cold: false,
            params,
            insts: vec![],
            term: Term::Unreachable,
        });
        id
    }
    fn emit(&mut self, op: Op) -> Value {
        let id = self.next();
        self.fun.blocks[self.current].insts.push(Inst { id, op });
        id
    }
    fn num(&mut self, n: i64) -> Value {
        self.emit(Op::Const(n))
    }
    fn binary(&mut self, k: Bin, l: Value, r: Value) -> Value {
        self.emit(Op::Binary(k, l, r))
    }
    fn load(&mut self, v: Value, off: i32) -> Value {
        self.emit(Op::Load(v, off, Width::I64))
    }
    fn store(&mut self, v: Value, off: i32, x: Value) {
        self.emit(Op::Store(v, off, x, Width::I64));
    }
    fn slot(&mut self) -> Value {
        self.emit(Op::Stack { size: 8, align: 8 })
    }
    fn rt(&mut self, n: &str, x: Vec<Value>, r: Ret) -> Value {
        let name = match n {
            "velo_words_new" if self.allocating_region => "velo_region_words_new",
            "velo_words_with_capacity" if self.allocating_region => {
                "velo_region_words_with_capacity"
            }
            "velo_words_filled" if self.allocating_region => "velo_region_words_filled",
            "velo_words_set" if self.noarc() => "velo_unique_words_set",
            "velo_dict_insert" if self.noarc() => "velo_unique_dict_insert",
            _ => n,
        };
        let value = self.emit(Op::Runtime(name.into(), x, r));
        if name.starts_with("velo_region_words_") || name == "velo_region_alloc" {
            self.views.insert(value);
        }
        value
    }
    fn end(&mut self, t: Term) {
        if self.debug_slots.is_some() && matches!(t, Term::Return(_)) {
            self.emit(Op::Runtime("velo_debug_exit".into(), vec![], Ret::Void));
        }
        self.fun.blocks[self.current].term = t;
        self.live = false;
    }
    fn fork(&mut self) -> Join {
        let block = self.block(0);
        Join {
            block,
            env: self.env.clone(),
            temps: self.temps.clone(),
            depth: self.env.len(),
            extra: vec![],
        }
    }
    fn branch(&mut self, test: Value, yes: &Join, no: &Join) {
        self.end(Term::Branch(test, yes.block, vec![], no.block, vec![]));
    }
    fn join(&mut self, n: usize) -> Join {
        let mut env = self.env.clone();
        let count = env
            .iter()
            .flat_map(|s| &s.vars)
            .filter(|v| v.mutable)
            .count();
        let block = self.block(count + n);
        let mut params = self.fun.blocks[block].params.iter().copied();
        for v in env
            .iter_mut()
            .flat_map(|s| &mut s.vars)
            .filter(|v| v.mutable)
        {
            let val = params.next().unwrap();
            if self.views.contains(&v.val) {
                self.views.insert(val);
            }
            if self.borrowed_slices.contains(&v.val) {
                self.borrowed_slices.insert(val);
            }
            v.val = val;
        }
        Join {
            block,
            env,
            temps: self.temps.clone(),
            depth: self.env.len(),
            extra: params.collect(),
        }
    }
    fn jump(&mut self, j: &Join, extra: &[Value]) {
        let mut xs: Vec<_> = self
            .env
            .iter()
            .take(j.depth)
            .flat_map(|s| &s.vars)
            .filter(|v| v.mutable)
            .map(|v| v.val)
            .collect();
        xs.extend_from_slice(extra);
        self.end(Term::Jump(j.block, xs));
    }
    fn begin(&mut self, j: &Join) {
        self.current = j.block;
        self.env = j.env.clone();
        self.temps = j.temps.clone();
        self.live = true;
    }
    fn key(&self, n: &Name) -> Result<usize> {
        self.inst
            .names
            .get(&n.span.start)
            .copied()
            .filter(|key| self.find(self.original_key(*key)).is_some())
            .or_else(|| {
                self.inst
                    .locals
                    .iter()
                    .rev()
                    .find(|l| {
                        l.name.text == n.text
                            && self.find(self.original_key(l.name.span.start)).is_some()
                    })
                    .map(|l| l.name.span.start)
            })
            .map(|k| self.original_key(k))
            .ok_or_else(|| error(&n.span, format!("unknown binding {}", n.text)))
    }
    fn find(&self, key: usize) -> Option<&Var> {
        self.env
            .iter()
            .rev()
            .flat_map(|s| s.vars.iter().rev())
            .find(|v| v.key == key)
    }
    fn read(&mut self, key: usize) -> Value {
        let v = self.find(self.original_key(key)).unwrap();
        if v.cell { self.load(v.val, 0) } else { v.val }
    }
    fn take_resource(&mut self, key: usize) -> Option<Value> {
        let v = self.find(key)?;
        if !v.own || !self.managed(&v.ty) || !self.inst.transfers.contains(&key) {
            return None;
        }
        let value = self.read(key);
        let empty = self.num(0);
        self.update(key, empty);
        Some(value)
    }
    fn bind(&mut self, key: usize, val: Value, ty: Ty, mutable: bool) {
        // 即使源绑定为 let，move 也会转移其所有权，合流时要传递可能为空的句柄。
        let own = !self.inst.borrows.contains_key(&key) && !self.views.contains(&val);
        let mutable = mutable || (own && self.managed(&ty) && self.inst.transfers.contains(&key));
        self.env.last_mut().unwrap().vars.push(Var {
            key,
            val,
            ty,
            mutable,
            own,
            cell: false,
        });
    }
    fn update(&mut self, key: usize, x: Value) {
        let key = self.original_key(key);
        let var = self
            .env
            .iter_mut()
            .rev()
            .flat_map(|s| s.vars.iter_mut().rev())
            .find(|v| v.key == key)
            .unwrap();
        if var.cell {
            let p = var.val;
            self.store(p, 0, x);
        } else {
            if self.views.contains(&var.val) {
                self.views.insert(x);
            }
            var.val = x;
        }
    }
    fn managed(&self, t: &Ty) -> bool {
        managed(t) && !stack_value(self.module.analysis, t)
    }
    fn retain(&mut self, v: Value, t: &Ty) -> Value {
        if self.managed(t) && !self.noarc() && !self.views.contains(&v) {
            self.emit(Op::Retain(v));
        }
        v
    }
    fn release(&mut self, v: Value, t: &Ty) {
        if self.managed(t) && !self.noarc() && !self.views.contains(&v) {
            self.emit(Op::Release(v));
        }
    }
    fn clear(&mut self, mark: usize) {
        while self.temps.len() > mark {
            let x = self.temps.pop().unwrap();
            self.destroy(x);
        }
    }
    fn consume(&mut self, x: Value, t: &Ty) -> Value {
        if self.managed(t) && self.temps.last() == Some(&x) {
            self.temps.pop();
        }
        x
    }
    fn exit(&mut self, v: Value) -> Result<()> {
        // 调用者提供独立返回槽。先复制，再执行 defer，以免清理代码改写结果。
        let v = if stack_value(self.module.analysis, &self.result) && !self.inst.borrowed_result {
            let out = *self.fun.blocks[0].params.last().unwrap();
            self.copy_stack(out, v, &self.result.clone())?;
            out
        } else {
            v
        };
        self.clear(0);
        self.cleanup(0)?;
        self.end(Term::Return(v));
        Ok(())
    }
    fn destructor(&self, ty: &Ty) -> Option<&str> {
        if !matches!(ty, Ty::Named(..)) {
            return None;
        }
        self.module
            .analysis
            .layouts
            .get(&ty.to_string())?
            .destructor
            .as_deref()
    }
    /// 构造时为字段与临时值注册同一入口。在词法边界可静态调用单态化的析构，
    /// 仅当句柄已移走或仍有共享者时跳过，最后一份共享引用由运行时负责。
    fn drop_local(&mut self, value: Value, ty: &Ty) {
        if self.noarc() || self.views.contains(&value) {
            if self.managed(ty) {
                self.destroy(value);
            }
            return;
        }
        let Some(symbol) = self.destructor(ty).map(str::to_owned) else {
            self.release(value, ty);
            return;
        };
        let slot = self.slot();
        self.store(slot, 0, value);
        let unique = self.rt("velo_record_begin_drop", vec![value], Ret::I64);
        let invoke = self.fork();
        let done = self.fork();
        self.branch(unique, &invoke, &done);
        self.begin(&invoke);
        self.emit(Op::Call(symbol, vec![slot]));
        self.end(Term::Jump(done.block, vec![]));
        self.begin(&done);
        let current = self.load(slot, 0);
        self.release(current, ty);
    }
    fn cleanup(&mut self, depth: usize) -> Result<()> {
        while self.env.len() > depth {
            while let Some(block) = self.env.last_mut().unwrap().defers.pop() {
                self.scoped(&block)?;
            }
            let scope = self.env.pop().unwrap();
            for v in scope.vars.iter().rev() {
                if v.own {
                    self.drop_local(v.val, &v.ty);
                }
            }
            if let Some((_, mark)) = scope.region {
                self.rt("velo_region_exit", vec![mark], Ret::I32);
            }
        }
        Ok(())
    }
    fn scoped(&mut self, block: &Block) -> Result<()> {
        let depth = self.env.len();
        self.env.push(Scope::default());
        self.statements(block)?;
        if self.live {
            self.cleanup(depth)?;
        }
        Ok(())
    }
    fn guard(&mut self, ok: Value, msg: &str) {
        let yes = self.fork();
        let no = self.fork();
        self.branch(ok, &yes, &no);
        self.begin(&no);
        let p = self.emit(Op::Data(msg.as_bytes().to_vec()));
        let n = self.num(msg.len() as i64);
        self.rt("velo_panic", vec![p, n], Ret::Void);
        self.end(Term::Unreachable);
        self.begin(&yes);
    }
}
