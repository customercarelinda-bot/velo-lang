use super::expr::display_kind;
use super::*;
use ast::{Argument, LambdaParam};

enum Dest {
    Local(usize),
    Columns(soa::Place, Ty),
    Field(Value, i32, Ty, Option<CScalar>),
    Index(Value, Value),
}
struct Writeback {
    dest: Dest,
    slot: Value,
    temp: Option<usize>,
}

impl Builder<'_, '_> {
    /// One immutable data object keeps both validated representations alive
    /// through AOT section GC. The runtime borrows only the UTF-8 prefix.
    fn gpu_dispatch(&mut self, id: &str, inputs: &[Argument], span: &Span) -> Result<Value> {
        let kernel = self
            .module
            .analysis
            .kernels
            .get(id)
            .ok_or_else(|| error(span, "missing GPU kernel"))?;
        let shader = &kernel.shader;
        let mut bytes = shader.wgsl.as_bytes().to_vec();
        let len = bytes.len();
        bytes.extend(shader.spirv.iter().flat_map(|word| word.to_le_bytes()));
        let source = self.emit(Op::Data(bytes));
        let size = self.num(len as i64);
        let (grid, buffers) = inputs
            .split_first()
            .ok_or_else(|| error(span, "missing dispatch grid"))?;
        let grid = &grid.value;
        let mut dims = Vec::with_capacity(3);
        match &grid.kind {
            E::Vector(items) | E::Tuple(items) => {
                for item in items {
                    dims.push(self.eval(item)?);
                }
            }
            _ => {
                let ty = self.type_of(grid)?;
                let val = self.eval(grid)?;
                if let Some(fields) = ty.tuple_fields() {
                    for (i, t) in fields.iter().enumerate() {
                        dims.push(self.borrow_tuple_field(val, &ty, i, t)?);
                    }
                } else if args(&ty, "Vec").is_some() {
                    for axis in 0..3 {
                        let index = self.num(axis);
                        dims.push(self.rt("velo_gpu_grid_dim", vec![val, index], Ret::I64));
                    }
                } else {
                    dims.push(val);
                }
            }
        }
        while dims.len() < 3 {
            dims.push(self.num(1));
        }
        let handles = self.emit(Op::Stack {
            size: 8 * (buffers.len() as u32).max(1),
            align: 8,
        });
        for (i, arg) in buffers.iter().enumerate() {
            let handle = self.eval(&arg.value)?;
            self.store(handles, i as i32 * 8, handle);
        }
        let count = self.num(buffers.len() as i64);
        Ok(self.rt(
            "velo_gpu_dispatch",
            vec![source, size, dims[0], dims[1], dims[2], handles, count],
            Ret::I64,
        ))
    }

    /// 读入个数在语义阶段已编码进结果类型，运行时只计算接收者一次。
    fn scanner_read(
        &mut self,
        actual: &[&Expr],
        t: &Ty,
        output: Option<Value>,
        stdin: bool,
    ) -> Result<Value> {
        let source = actual[0];
        let input = if stdin {
            // The default scanner carries no state. Preserve any receiver side
            // effects, but don't materialize the global constant or a handle.
            if !matches!(&source.kind, E::Name(_))
                && !self.inst.globals.contains_key(&source.span.start)
            {
                self.eval(source)?;
            }
            if args(t, "Vec").is_some() {
                let count = self.eval(actual[1])?;
                let zero = self.num(0);
                let valid = self.binary(Bin::Gt, count, zero);
                self.guard(valid, "scan.i64 requires a positive count");
                return Ok(self.rt("velo_std_scanner_ints", vec![zero, count], Ret::I64));
            }
            if t.tuple_fields().is_none() {
                return Ok(self.rt("velo_std_input_int", vec![], Ret::I64));
            }
            self.num(0)
        } else {
            match &source.kind {
                E::Name(n) if self.inst.names.contains_key(&n.span.start) => {
                    self.read(self.key(n)?)
                }
                _ => self.eval(source)?,
            }
        };
        let Some(fields) = t.tuple_fields() else {
            return Ok(self.rt("velo_std_scanner_int", vec![input], Ret::I64));
        };
        // 解包时复用普通多返回值的 ABI。只有元组本身被保存时才物化记录。
        let count = self.num(fields.len() as i64);
        if let Some(slot) = output {
            return Ok(self.rt("velo_scanner_pack", vec![input, slot, count], Ret::I64));
        }
        let tuple = self.record(fields.len() as u32 * 8, &[]);
        let rest = self.offset(tuple, 24);
        let first = self.rt("velo_scanner_pack", vec![input, rest, count], Ret::I64);
        self.emit(Op::Store(tuple, 16, first, Width::I64));
        Ok(tuple)
    }

    pub(super) fn call(
        &mut self,
        callee: &Expr,
        inputs: &[Argument],
        type_args: &[ast::Type],
        span: &Span,
        t: &Ty,
    ) -> Result<Value> {
        self.call_with_output(callee, inputs, type_args, span, t, None)
    }

    pub(super) fn call_with_output(
        &mut self,
        callee: &Expr,
        inputs: &[Argument],
        type_args: &[ast::Type],
        span: &Span,
        t: &Ty,
        output: Option<Value>,
    ) -> Result<Value> {
        if let Some(id) = self
            .inst
            .plans
            .get(&(span.start, span.end))
            .and_then(|p| p.dispatch.as_deref())
        {
            return self.gpu_dispatch(id, inputs, span);
        }
        let id = self
            .inst
            .calls
            .get(&(span.start, span.end))
            .map(String::as_str);
        let member = if self.is_operator(span) {
            Some(callee)
        } else {
            match &callee.kind {
                E::Member { object, .. } => Some(object.as_ref()),
                _ => None,
            }
        };
        let Some(id) = id else {
            let mut closure = self.eval(callee)?;
            let mut ty = self.type_of(callee)?;
            // fs[i](x) 与 f[T](x) 共享语法，名称解析后才知道方括号是下标。
            if let Some([elem]) = args(&ty, "Vec").or_else(|| args(&ty, "Slice")) {
                let [arg] = type_args else {
                    return Err(error(span, "missing function index"));
                };
                let index = arg
                    .argument_expr()
                    .ok_or_else(|| error(&arg.span, "invalid function index"))?;
                let idx = self.eval(&index)?;
                closure = self.index(closure, idx, &ty, elem)?;
                self.temps.push(closure);
                ty = elem.clone();
            }
            let Ty::Fn(params, _) = ty else {
                return Err(error(span, "indirect call type"));
            };
            if inputs.len() != params.len() {
                return Err(error(span, "indirect call arity"));
            }
            let func = self.load(closure, 16);
            let mut xs = vec![closure];
            let mut changes = vec![];
            for (arg, (mode, ty)) in inputs.iter().zip(&params) {
                xs.push(self.argument(&arg.value, *mode, ty, &mut changes)?);
            }
            self.prepare_locals(&changes);
            if stack_value(self.module.analysis, t) {
                xs.push(self.stack_slot(t)?);
            }
            let r = self.emit(Op::Indirect(func, xs));
            self.writebacks(changes)?;
            return Ok(r);
        };
        if let Some(f) = self.module.analysis.instances.get(id) {
            let mut actual: Vec<_> = inputs.iter().map(|a| &a.value).collect();
            // Only a method or operator supplies a separate receiver. For a
            // free call such as len(container) the first argument already is
            // the receiver, even when macro hygiene has renamed the callee.
            if let (true, Some(receiver)) = (f.receiver, member) {
                actual.insert(0, receiver);
            }
            let plan = self
                .inst
                .plans
                .get(&(span.start, span.end))
                .cloned()
                .unwrap_or_default();
            if f.params.len() != actual.len() + plan.defaults.len() + plan.captures.len() {
                return Err(error(span, "wrong call arity"));
            }
            if f.external.as_deref() == Some(ast::SIMD_INTRINSIC) {
                return self.simd(f, &actual, &plan, span);
            }
            if id == "std.io.FastScanner.next_i64" || id == "std.prelude.DefaultScanner.i64" {
                return self.scanner_read(
                    &actual,
                    t,
                    output,
                    id == "std.prelude.DefaultScanner.i64",
                );
            }
            self.validate_thread_call(f, &actual, span)?;
            if let Some(v) = &plan.folded {
                return self.const_value(v, t);
            }
            let mut xs = vec![0; f.params.len()];
            let mut changes = vec![];
            for (pos, e) in actual.iter().enumerate() {
                let slot = plan.slots.get(pos).copied().unwrap_or(pos);
                let (mode, ty) = &f.params[slot];
                if f.owned_params.contains(&slot) {
                    xs[slot] = self.eval(e)?;
                    continue;
                }
                // No ARC handles are acquired for a read-only cross-mode view.
                // The caller's owner remains live until the call returns.
                if f.hints.noarc && *mode != Borrow::RefMut && managed(ty) {
                    if let E::Name(n) = &e.kind {
                        if self.inst.names.contains_key(&n.span.start) {
                            xs[slot] = self.read(self.key(n)?);
                            continue;
                        }
                    }
                    xs[slot] = self.eval(e)?;
                    continue;
                }
                // 后续实参若可能改写此位置，eval 会保留原值直到调用完成。
                if *mode == Borrow::Ref
                    && actual[pos + 1..]
                        .iter()
                        .all(|arg| matches!(arg.kind, E::Literal(_) | E::Name(_)))
                {
                    if let E::Name(n) = &e.kind {
                        if self.inst.names.contains_key(&n.span.start) {
                            xs[slot] = self.read(self.key(n)?);
                            continue;
                        }
                    }
                }
                xs[slot] = self.argument(e, *mode, ty, &mut changes)?;
            }
            for (slot, value) in &plan.defaults {
                let ty = &f.params[*slot].1;
                let v = self.const_value(value, ty)?;
                if self.managed(ty) {
                    self.temps.push(v);
                }
                xs[*slot] = v;
            }
            for (slot, key) in (f.params.len() - plan.captures.len()..).zip(plan.captures) {
                let key = self.original_key(key);
                xs[slot] = if f.params[slot].0 == Borrow::RefMut {
                    self.mutable_local(key, span, &mut changes)?
                } else {
                    if self.find(key).is_none() {
                        return Err(error(span, "capture out of scope"));
                    }
                    self.read(key)
                };
            }
            self.prepare_locals(&changes);
            // Commit the transfer only once all arguments have been evaluated.
            // Before that point a short-circuit exit still destroys the owner.
            let mut transfers = Vec::new();
            for &i in &f.owned_params {
                if self.managed(&f.params[i].1) {
                    let v = xs[i];
                    if !self.noarc() && f.hints.noarc {
                        let unique = self.rt("velo_unique_check", vec![v], Ret::I64);
                        self.guard(unique, "move into @noarc requires unique ownership");
                    }
                    transfers.push(v);
                }
            }
            // REPL 的新 impl 可能改变虚表顺序，旧对象仍沿用创建时的布局。
            // 单态化已知具体目标，跨轮次直接调用本轮解析到的方法。
            let dispatch = if !self.module.interactive && f.receiver && id.starts_with('<') {
                let ty = &f.params[0].1;
                record_layout(self.module.analysis, ty)
                    .and_then(|l| l.virtuals.iter().position(|n| n == id))
            } else {
                None
            };
            if !f.is_async && stack_value(self.module.analysis, &f.result) {
                xs.push(self.stack_slot(&f.result)?);
            }
            let v = if let Some(slot) = output {
                let target = format!("{id}{}", tuples::UNPACK);
                xs.push(slot);
                self.emit(Op::Call(target, xs))
            } else if let Some(i) = dispatch {
                let obj = if f.params[0].0 == Borrow::RefMut {
                    self.load(xs[0], 0)
                } else {
                    xs[0]
                };
                let table = self.load(obj, 16);
                let func = self.load(table, i as i32 * 8);
                self.emit(Op::Indirect(func, xs))
            } else {
                self.emit(Op::Call(id.into(), xs))
            };
            self.writebacks(changes)?;
            for v in transfers {
                self.handoff(v);
            }
            if f.borrowed_result && managed(t) {
                self.views.insert(v);
            }
            return Ok(v);
        }
        let base = id.split('[').next().unwrap();
        if matches!(
            base,
            "$len" | "$sum" | "$min" | "$max" | "$abs" | "$pow" | "$print"
        ) {
            return self.prelude_call(base, inputs, t, span);
        }
        let receiver = matches!(
            base,
            "Array.len"
                | "Vec.len"
                | "Vec.pop"
                | "Vec.get"
                | "Vec.push"
                | "Slice.len"
                | "Map.len"
                | "Map.get"
                | "Map.insert"
        );
        let mut xs = vec![];
        let mut ts = vec![];
        if receiver {
            let e = member.ok_or_else(|| error(span, "collection receiver"))?;
            ts.push(self.type_of(e)?);
            xs.push(self.sequence_base(e)?);
        }
        for arg in inputs {
            if matches!(base, "std.io.print" | "std.fmt.format") {
                let (value, ty) = self.display(&arg.value)?;
                ts.push(ty);
                xs.push(value);
            } else {
                ts.push(self.type_of(&arg.value)?);
                xs.push(self.eval(&arg.value)?);
            }
        }
        if let Some(plan) = self.inst.plans.get(&(span.start, span.end)) {
            let source = xs.clone();
            for (&slot, v) in plan.slots.iter().zip(source) {
                xs[slot] = v;
            }
        }
        if base == "$divmod" {
            let fields = self.divmod(&xs, span)?;
            return self.construct(t, &fields);
        }
        if let Some(layout) = self.module.analysis.layouts.get(&t.to_string()) {
            if !layout.variants.is_empty() {
                let variant = base.rsplit('.').next().unwrap();
                if layout.variants.contains_key(variant) {
                    return self.variant(t, variant, &xs);
                }
            } else if !layout.fields.is_empty() || layout.is_class {
                return self.construct(t, &xs);
            }
        }
        match base {
            "std.io.print" | "std.fmt.format" => {
                let k =
                    display_kind(&ts[0]).ok_or_else(|| error(span, "Display implementation"))?;
                let kind = self.num(k);
                if base == "std.io.print" {
                    self.rt("velo_print_word", vec![xs[0], kind], Ret::I32);
                    Ok(self.num(0))
                } else if ts[0] == Ty::String && (self.noarc() || self.views.contains(&xs[0])) {
                    // str(s) returns an owner, so an ordinary borrowed string
                    // cannot also serve as its result without retaining it.
                    let zero = self.num(0);
                    let len = self.rt("velo_str_len", vec![xs[0]], Ret::I64);
                    Ok(self.rt("velo_str_slice", vec![xs[0], zero, len], Ret::I64))
                } else if ts[0] == Ty::String {
                    Ok(self.retain(xs[0], &Ty::String))
                } else {
                    Ok(self.rt("velo_format_word", vec![xs[0], kind], Ret::I64))
                }
            }
            "std.iter.next" => {
                if args(&ts[0], "Iterator").is_none() {
                    return Err(error(span, "expected a native Iterator"));
                }
                let slot = self.slot();
                let status = self.cursor_next(xs[0], slot);
                self.optional(t, status, slot, false)
            }
            "std.text.byte_len" => Ok(self.rt("velo_str_len", xs, Ret::I64)),
            "std.test.assert" => {
                self.guard(xs[0], "assertion failed");
                Ok(self.num(0))
            }
            "std.option.is_some" | "std.result.is_ok" => {
                let (tag, _) = self.variant_info(
                    &ts[0],
                    if base == "std.option.is_some" {
                        "Some"
                    } else {
                        "Ok"
                    },
                )?;
                let k = self.num(tag);
                let value = self.load(xs[0], 16);
                Ok(self.binary(Bin::Eq, k, value))
            }
            "Vec.new" => {
                let elem = &args(t, "Vec").ok_or_else(|| error(span, "Vec.new type"))?[0];
                if self.soa(elem) {
                    let n = self.num(0);
                    return self.soa_new(elem, n);
                }
                let refs = self.num(managed(elem) as i64);
                Ok(self.rt("velo_words_new", vec![refs], Ret::I64))
            }
            "Vec.push" | "std.collections.push" => {
                if self.soa_vec(&ts[0]) {
                    self.soa_push(xs[0], xs[1], &ts[1])?;
                    return Ok(self.num(0));
                }
                let val = self.store_value(xs[1], &ts[1])?;
                self.rt("velo_words_push", vec![xs[0], val], Ret::I32);
                Ok(self.num(0))
            }
            "Vec.get" => self.vec_option(xs[0], &ts[0], t, Some(xs[1])),
            "Vec.pop" if self.soa_vec(&ts[0]) => self.vec_option(xs[0], &ts[0], t, None),
            "Vec.pop" => {
                let out = self.slot();
                let status = self.rt("velo_words_pop", vec![xs[0], out], Ret::I32);
                self.optional(t, status, out, true)
            }
            "Array.len" | "Vec.len" | "Slice.len" | "Map.len" => self.collection_len(xs[0], &ts[0]),
            "Map.new" => {
                let types = args(t, "Map").ok_or_else(|| error(span, "Map.new type"))?;
                if managed(&types[0]) && types[0] != Ty::String {
                    return Err(error(span, "map key type"));
                }
                let key = self.num((types[0] == Ty::String) as i64);
                let refs = self.num(managed(&types[1]) as i64);
                Ok(self.rt("velo_dict_new", vec![key, refs], Ret::I64))
            }
            "Map.insert" => {
                let val = self.store_value(xs[2], &ts[2])?;
                self.rt("velo_dict_insert", vec![xs[0], xs[1], val], Ret::I32);
                Ok(self.num(0))
            }
            "Map.get" => self.index(xs[0], xs[1], &ts[0], t),
            _ => Err(error(span, format!("unsupported runtime function {id}"))),
        }
    }
    fn mutable_local(
        &mut self,
        key: usize,
        span: &Span,
        changes: &mut Vec<Writeback>,
    ) -> Result<Value> {
        let var = self
            .find(key)
            .ok_or_else(|| error(span, "unknown mutable place"))?;
        if var.cell {
            return Ok(var.val);
        }
        if let Some(w) = changes
            .iter()
            .find(|w| matches!(w.dest,Dest::Local(k) if k==key))
        {
            return Ok(w.slot);
        }
        let slot = self.slot();
        changes.push(Writeback {
            dest: Dest::Local(key),
            slot,
            temp: None,
        });
        Ok(slot)
    }
    /// 普通赋值和解包在这里共用预先求值的右值，接收者只计算一次。
    pub(super) fn set_index(
        &mut self,
        object: &Expr,
        index: &Expr,
        value: Value,
        span: &Span,
    ) -> Result<()> {
        let id = self
            .inst
            .calls
            .get(&(span.start, span.end))
            .ok_or_else(|| error(span, "missing index setter"))?;
        let setter = self
            .module
            .analysis
            .instances
            .get(id)
            .ok_or_else(|| error(span, "unknown index setter"))?;
        let mut changes = vec![];
        let receiver = self.argument(object, Borrow::RefMut, &setter.params[0].1, &mut changes)?;
        let (mode, ty) = &setter.params[1];
        let key = self.argument(index, *mode, ty, &mut changes)?;
        self.prepare_locals(&changes);
        self.emit(Op::Call(id.clone(), vec![receiver, key, value]));
        self.writebacks(changes)
    }
    fn argument(
        &mut self,
        e: &Expr,
        mode: Borrow,
        t: &Ty,
        changes: &mut Vec<Writeback>,
    ) -> Result<Value> {
        if mode == Borrow::RefMut {
            // 参数只求值一次。保留容器及下标，避免写回时重复执行有副作用的代码。
            let (dest, old) = match &e.kind {
                E::Group(inner)
                | E::Unary {
                    op: ast::UnaryOp::RefMut,
                    operand: inner,
                } => return self.argument(inner, mode, t, changes),
                E::Name(n) => {
                    let key = self.key(n)?;
                    return self.mutable_local(key, &e.span, changes);
                }
                E::Member { object, field } => {
                    if let Some(place) = self.soa_projection(e, t, true)? {
                        let old = self.soa_read(&place, t)?;
                        (Dest::Columns(place, t.clone()), old)
                    } else {
                        let (base, offset) = self.place(object)?;
                        let at = offset + self.field_at(&self.type_of(object)?, field)?;
                        if self.borrowed_field(object, field) {
                            // This slot contains a pointer, even for a value struct.
                            return Ok(self.offset(base, at));
                        }
                        let kind = self.c_field(&self.type_of(object)?, &field.text);
                        (
                            Dest::Field(base, at, t.clone(), kind),
                            self.read_member(base, at, t, kind)?,
                        )
                    }
                }
                E::Index { object, index } => {
                    let seq = self.sequence_base(object)?;
                    let idx = self.eval(index)?;
                    let ty = self.type_of(object)?;
                    if is_array(&ty) {
                        self.check_index(seq, idx, &ty)?;
                        let address = self.fixed_at(seq, idx, t)?;
                        if !is_array(t) {
                            return Ok(address);
                        }
                        let slot = self.slot();
                        self.store(slot, 0, address);
                        return Ok(slot);
                    }
                    if args(&ty, "Vec").is_none() {
                        return Err(error(&e.span, "mutable index requires a vector"));
                    }
                    let mut v = self.index(seq, idx, &ty, t)?;
                    if self.soa_vec(&ty) {
                        (Dest::Columns(self.soa_row(seq, idx, t)?, t.clone()), v)
                    } else {
                        if value_record(self.module.analysis, t)
                            && !self.noarc()
                            && !self.views.contains(&seq)
                        {
                            let copy = self.duplicate(v, t)?;
                            self.release(v, t);
                            v = copy;
                        }
                        (Dest::Index(seq, idx), v)
                    }
                }
                _ => return Err(error(&e.span, "invalid mutable place")),
            };
            // 后续参数的 ? 可能提前退出，此时尚未调用，临时值仍归调用方所有。
            let temp = if self.managed(t) && !self.noarc() && !self.views.contains(&old) {
                self.temps.push(old);
                Some(self.temps.len() - 1)
            } else {
                None
            };
            let p = self.slot();
            self.store(p, 0, old);
            // Managed loans in @noarc permit in-place mutation only. A
            // writeback would replace the very same handle and destroy it.
            if managed(t)
                && (self.noarc() || self.views.contains(&old))
                && !matches!(dest, Dest::Columns(..))
            {
                return Ok(p);
            }
            changes.push(Writeback {
                dest,
                slot: p,
                temp,
            });
            Ok(p)
        } else {
            let v = self.eval(e)?;
            if mode == Borrow::Value && self.needs_copy(e, t) && !self.noarc() {
                let x = self.duplicate(v, t)?;
                if self.managed(t) {
                    self.temps.push(x);
                }
                Ok(x)
            } else {
                Ok(v)
            }
        }
    }
    // 先算完其余实参再交出局部变量的所有权，以免嵌套调用已替换原值。
    fn prepare_locals(&mut self, changes: &[Writeback]) {
        for w in changes {
            if let Dest::Local(key) = w.dest {
                let value = self.read(key);
                self.store(w.slot, 0, value);
            }
        }
    }
    fn writebacks(&mut self, changes: Vec<Writeback>) -> Result<()> {
        for at in changes.iter().rev().filter_map(|w| w.temp) {
            self.temps.remove(at);
        }
        for Writeback { dest, slot, .. } in changes {
            let v = self.load(slot, 0);
            match dest {
                Dest::Local(key) => self.update(key, v),
                Dest::Columns(place, ty) => {
                    self.soa_write(&place, v, &ty)?;
                    if self.managed(&ty) {
                        self.destroy(v);
                    }
                }
                Dest::Field(base, at, t, kind) => {
                    self.write_member(base, at, v, &t, kind)?;
                    self.release(v, &t);
                }
                Dest::Index(seq, i) => {
                    let status = self.rt("velo_words_set", vec![seq, i, v], Ret::I32);
                    let zero = self.num(0);
                    let ok = self.binary(Bin::Eq, status, zero);
                    self.guard(ok, "invalidated vector index");
                }
            }
        }
        Ok(())
    }

    pub(super) fn function_value(&mut self, e: &Expr, id: &str, t: &Ty) -> Result<Value> {
        if id != "$divmod" {
            let f = self
                .module
                .analysis
                .instances
                .get(id)
                .ok_or_else(|| error(&e.span, "runtime function as value"))?;
            self.validate_thread_call(f, &[], &e.span)?;
        }
        let Ty::Fn(params, result) = t else {
            return Err(error(&e.span, "not a function"));
        };
        let thunk = format!("$wrap.{id}");
        if !self.module.program.functions.contains_key(&thunk) {
            let mut b = Builder::new(
                self.module,
                self.inst,
                thunk.clone(),
                *result.clone(),
                params.len() + 1,
            );
            let args = (1..b.fun.blocks[0].params.len() as Value).collect::<Vec<_>>();
            let v = if id == "$divmod" {
                let values = b.divmod(&args, &e.span)?;
                b.construct(result, &values)?
            } else {
                b.emit(Op::Call(id.to_owned(), args))
            };
            b.end(Term::Return(v));
            b.finish();
        }
        let p = self.record(8, &[]);
        let f = self.emit(Op::FuncAddr(thunk));
        self.store(p, 16, f);
        Ok(p)
    }
    pub(super) fn lambda(
        &mut self,
        e: &Expr,
        t: &Ty,
        params: &[LambdaParam],
        body: &Expr,
    ) -> Result<Value> {
        let Ty::Fn(inputs, result) = t else {
            return Err(error(&e.span, "lambda signature"));
        };
        // 所有嵌套闭包共享最外层语义实例的基址。更早的函数长度变化不会
        // 改写本函数及其闭包的符号，CLI 用本轮实例位置还原源码映射。
        let offset = e.span.start.wrapping_sub(self.inst.span.start);
        let name = format!("{}$lambda{offset}", self.name);
        let captures: Vec<_> = self
            .inst
            .names
            .range(body.span.clone())
            .map(|(_, key)| *key)
            .chain(
                self.inst
                    .plans
                    .range((body.span.start, 0)..(body.span.end, 0))
                    .flat_map(|(_, p)| p.captures.iter().copied()),
            )
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|key| self.find(key).cloned())
            .collect();
        if captures
            .iter()
            .any(|v| stack_value(self.module.analysis, &v.ty))
        {
            return Err(error(
                &e.span,
                "闭包不能捕获栈数组，请使用局部函数 / Use a local function for stack captures",
            ));
        }
        let refs = captures
            .iter()
            .enumerate()
            .filter_map(|(i, v)| managed(&v.ty).then_some((i as u32 + 1) * 8))
            .collect::<Vec<_>>();
        let p = self.record(8 + captures.len() as u32 * 8, &refs);
        let code = self.emit(Op::FuncAddr(name.clone()));
        self.store(p, 16, code);
        for (i, c) in captures.iter().enumerate() {
            if matches!(e.kind, E::Lambda { moved: true, .. }) {
                if let Some(value) = self.take_resource(c.key) {
                    self.store(p, 24 + i as i32 * 8, value);
                    continue;
                }
            }
            let value = self.read(c.key);
            let copy = self.duplicate(value, &c.ty)?;
            self.store(p, 24 + i as i32 * 8, copy);
        }
        if !self.module.program.functions.contains_key(&name) {
            let mut b = Builder::new(
                self.module,
                self.inst,
                name,
                *result.clone(),
                params.len() + 1,
            );
            for (i, c) in captures.into_iter().enumerate() {
                // 可变捕获写回闭包自身的环境。通过 ref var 替换内容时，
                // 析构表和下一次调用都必须看到更新后的引用。
                let cell = c.mutable || c.cell;
                let offset = 24 + i as i32 * 8;
                let val = if cell {
                    let delta = b.num(i64::from(offset));
                    b.binary(Bin::Add, 0, delta)
                } else {
                    b.load(0, offset)
                };
                b.env[0].vars.push(Var {
                    key: c.key,
                    val,
                    ty: c.ty,
                    own: false,
                    mutable: false,
                    cell,
                });
            }
            for (i, (param, (_, ty))) in params.iter().zip(inputs).enumerate() {
                b.env[0].vars.push(Var {
                    key: param.name.span.start,
                    val: i as Value + 1,
                    ty: ty.clone(),
                    own: false,
                    mutable: false,
                    cell: false,
                });
            }
            b.debug_point(body.span.start);
            let v = b.owned_expr(body)?;
            b.exit(v)?;
            b.finish();
        }
        Ok(p)
    }
}
