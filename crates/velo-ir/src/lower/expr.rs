use super::*;
use ast::{BinaryOp as B, Literal as L, StringPart, UnaryOp as U};

mod comparison;

pub(super) fn display_kind(t: &Ty) -> Option<i64> {
    Some(match t {
        Ty::Int => 0,
        Ty::UInt => 1,
        Ty::Float => 2,
        Ty::Bool => 3,
        Ty::Char => 4,
        Ty::String => 5,
        _ => return None,
    })
}

pub(super) fn integer(s: &str) -> Option<u64> {
    let clean = s.replace('_', "");
    for (prefix, base) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = clean.strip_prefix(prefix) {
            return u64::from_str_radix(digits, base).ok();
        }
    }
    clean.parse().ok()
}

/// 静态表沿最内层维度连续布局，与本机栈数组使用相同的字节序和步长。
fn encode_elements(value: &ConstValue, data: &mut Vec<u8>, at: &Span) -> Result<()> {
    let word = match value {
        ConstValue::Array(_, xs) => {
            for x in xs.iter() {
                encode_elements(x, data, at)?;
            }
            return Ok(());
        }
        ConstValue::Int(n) => *n as u64,
        ConstValue::UInt(n) => *n,
        ConstValue::Float(n) => n.to_bits(),
        ConstValue::Char(c) => *c as u64,
        ConstValue::Bool(b) => *b as u64,
        _ => return Err(error(at, "non-scalar in constant array")),
    };
    data.extend_from_slice(&word.to_ne_bytes());
    Ok(())
}

impl Builder<'_, '_> {
    /// 只有持有所有权的表达式才进入临时清理栈。投影视图的临时基址须保持到使用结束。
    pub(super) fn eval(&mut self, e: &Expr) -> Result<Value> {
        let t = self.type_of(e)?;
        let mark = self.temps.len();
        let allocating = std::mem::take(&mut self.allocating_region);
        let result = self.inner(e, &t);
        self.allocating_region = allocating;
        let val = result?;
        if self.views.contains(&val) || (self.managed(&t) && self.view_expr(e)) {
            return Ok(val);
        }
        self.clear(mark);
        if self.managed(&t) {
            self.temps.push(val);
        }
        Ok(val)
    }
    pub(super) fn text(&mut self, s: &str) -> Value {
        let bytes = self.emit(Op::Data(s.as_bytes().to_vec()));
        let len = self.num(s.len() as i64);
        // A unique destructor must never free the pool's strong reference.
        // Empty strings also serve as mutable interpolation builders.
        let ctor = if s.is_empty() || self.noarc() {
            "velo_str_new"
        } else {
            "velo_str_intern"
        };
        self.rt(ctor, vec![bytes, len], Ret::I64)
    }
    pub(super) fn literal(&mut self, l: &L, t: &Ty) -> Result<Value> {
        Ok(match l {
            L::Integer(s) => self
                .num(integer(s).ok_or_else(|| error(&self.inst.span, "integer literal"))? as i64),
            L::Float(s) => self.num(
                s.replace('_', "")
                    .parse::<f64>()
                    .map_err(|_| error(&self.inst.span, "float literal"))?
                    .to_bits() as i64,
            ),
            L::Bool(v) => self.num(*v as i64),
            L::Unit => self.num(0),
            L::Char(v) => self.num(*v as i64),
            L::None => self.variant(t, "none", &[])?,
            L::String(s) => self.text(s),
        })
    }
    // 全局名与其成员具有相同的起始位置。模块路径没有表达式类型，
    // 其余字段逐级投影，避免只读一个整数时在运行时构造整个常量结构。
    fn constant_projection<'a>(&self, e: &Expr, value: &'a ConstValue) -> Option<&'a ConstValue> {
        match &e.kind {
            E::Name(_) => Some(value),
            E::Member { object, field } => {
                if !self
                    .inst
                    .expressions
                    .contains_key(&(object.span.start, object.span.end))
                {
                    return Some(value);
                }
                let ConstValue::Struct(t, fields) = self.constant_projection(object, value)? else {
                    return None;
                };
                let def = self.module.analysis.layouts.get(&t.to_string())?;
                let index = def
                    .fields
                    .iter()
                    .position(|(name, _)| *name == field.text)?;
                fields.get(index)
            }
            _ => None,
        }
    }
    pub(super) fn const_value(&mut self, value: &ConstValue, ty: &Ty) -> Result<Value> {
        Ok(match value {
            ConstValue::Int(n) => self.num(*n),
            ConstValue::UInt(n) => self.num(*n as i64),
            ConstValue::Float(n) => self.num(n.to_bits() as i64),
            ConstValue::Char(c) => self.num(*c as i64),
            ConstValue::Bool(b) => self.num(*b as i64),
            ConstValue::Unit => self.num(0),
            ConstValue::None => self.variant(ty, "none", &[])?,
            ConstValue::String(s) => self.text(s),
            ConstValue::Array(..) => {
                let mut data = Vec::new();
                encode_elements(value, &mut data, &self.inst.span)?;
                self.emit(Op::Data(data))
            }
            ConstValue::Struct(_, fields) => {
                let mut xs = Vec::with_capacity(fields.len());
                for field in fields.iter() {
                    let field_ty = field
                        .ty()
                        .ok_or_else(|| error(&self.inst.span, "unknown constant field type"))?;
                    xs.push((self.const_value(field, &field_ty)?, field_ty));
                }
                let values: Vec<_> = xs.iter().map(|(v, _)| *v).collect();
                let result = self.construct(ty, &values)?;
                for (v, t) in xs {
                    if self.noarc() && self.managed(&t) && value_record(self.module.analysis, &t) {
                        self.destroy(v);
                    } else {
                        self.release(v, &t);
                    }
                }
                result
            }
        })
    }
    pub(super) fn display(&mut self, e: &Expr) -> Result<(Value, Ty)> {
        let v = self.eval(e)?;
        if let Some(id) = self
            .inst
            .plans
            .get(&(e.span.start, e.span.end))
            .and_then(|p| p.display.as_ref())
        {
            let s = self.emit(Op::Call(id.clone(), vec![v]));
            self.temps.push(s);
            Ok((s, Ty::String))
        } else {
            let ty = self.type_of(e)?;
            if ty.display_aggregate() {
                let s = self.text("");
                self.temps.push(s);
                self.append_display(s, v, &ty)?;
                Ok((s, Ty::String))
            } else {
                Ok((v, ty))
            }
        }
    }

    fn append_literal(&mut self, out: Value, text: &str) {
        let piece = self.text(text);
        self.rt("velo_str_push_str", vec![out, piece], Ret::I32);
        self.destroy(piece);
    }

    // All element handles are borrowed from the evaluated root expression.
    // Recursive lowering follows the static type, never a dynamic pointer tag.
    fn append_display(&mut self, out: Value, v: Value, ty: &Ty) -> Result<()> {
        if let Some(fields) = ty.tuple_fields() {
            self.append_literal(out, "(");
            for (i, field) in fields.iter().enumerate() {
                if i != 0 {
                    self.append_literal(out, ", ");
                }
                let x = self.borrow_tuple_field(v, ty, i, field)?;
                self.append_display(out, x, field)?;
            }
            self.append_literal(out, ")");
        } else if let Some(elem) = args(ty, "Vec")
            .or_else(|| args(ty, "Slice"))
            .or_else(|| args(ty, "Array"))
            .and_then(|a| a.first())
        {
            self.append_literal(out, "[");
            let separator = self.text(", ");
            let len = self.collection_len(v, ty)?;
            self.indices(len, |b, i| {
                let between = b.fork();
                let next = b.fork();
                b.branch(i, &between, &next);
                b.begin(&between);
                b.rt("velo_str_push_str", vec![out, separator], Ret::I32);
                b.end(Term::Jump(next.block, vec![]));
                b.begin(&next);
                let x = if is_array(ty) {
                    let p = b.fixed_at(v, i, elem)?;
                    if is_array(elem) { p } else { b.load(p, 0) }
                } else {
                    let (source, index) = b.sequence_at(v, i, ty);
                    b.rt("velo_words_get", vec![source, index], Ret::I64)
                };
                b.append_display(out, x, elem)
            })?;
            self.destroy(separator);
            self.append_literal(out, "]");
        } else if *ty == Ty::String {
            self.rt("velo_str_push_str", vec![out, v], Ret::I32);
        } else {
            let code = display_kind(ty).ok_or_else(|| error(&self.inst.span, "display element"))?;
            let kind = self.num(code);
            let text = self.rt("velo_format_word", vec![v, kind], Ret::I64);
            self.rt("velo_str_push_str", vec![out, text], Ret::I32);
            self.destroy(text);
        }
        Ok(())
    }

    pub(super) fn is_operator(&self, span: &Span) -> bool {
        self.inst
            .plans
            .get(&(span.start, span.end))
            .is_some_and(|p| p.operator)
    }

    pub(super) fn operator(
        &mut self,
        object: &Expr,
        operands: &[&Expr],
        span: &Span,
        t: &Ty,
    ) -> Result<Value> {
        let args = operands
            .iter()
            .map(|&x| ast::Argument {
                name: None,
                mode: Borrow::Value,
                value: x.clone(),
                span: x.span.clone(),
            })
            .collect::<Vec<_>>();
        self.call(object, &args, &[], span, t)
    }

    pub(super) fn inner(&mut self, e: &Expr, t: &Ty) -> Result<Value> {
        if self.is_operator(&e.span) {
            match &e.kind {
                E::Binary { op, left, right } => {
                    let x = self.operator(left, &[right], &e.span, t)?;
                    return Ok(if *op == B::Ne {
                        let zero = self.num(0);
                        self.binary(Bin::Eq, x, zero)
                    } else {
                        x
                    });
                }
                E::Unary { operand, .. } => return self.operator(operand, &[], &e.span, t),
                E::Index { object, index } => return self.operator(object, &[index], &e.span, t),
                _ => {}
            }
        }
        let at = (e.span.start, e.span.end);
        if matches!(e.kind, E::Name(_) | E::Member { .. }) {
            if let Some(id) = self.inst.globals.get(&e.span.start) {
                let value = self
                    .module
                    .analysis
                    .constants
                    .get(id)
                    .ok_or_else(|| error(&e.span, format!("unknown constant {id}")))?;
                if let Some(projected) = self.constant_projection(e, value) {
                    return self.const_value(projected, t);
                }
            }
            if let Some(id) = self.inst.calls.get(&at) {
                if matches!(t, Ty::Fn(..)) {
                    return self.function_value(e, id, t);
                }
                if let E::Member { field, .. } = &e.kind {
                    return self.variant(t, &field.text, &[]);
                }
            }
        }
        match &e.kind {
            E::Comptime(_) => {
                let value = self
                    .inst
                    .plans
                    .get(&at)
                    .and_then(|p| p.folded.as_ref())
                    .ok_or_else(|| error(&e.span, "missing comptime result"))?;
                self.const_value(value, t)
            }
            E::Name(n) => {
                if !self.inst.names.contains_key(&n.span.start) {
                    if let Some(Ty::Const(v)) = self.inst.substitutions.get(&format!("#{}", n.text))
                    {
                        return Ok(self.num(*v as i64));
                    }
                }
                let v = self.read(self.key(n)?);
                Ok(if self.view_expr(e) {
                    v
                } else {
                    self.retain(v, t)
                })
            }
            E::Literal(l) => self.literal(l, t),
            E::Unary {
                op: U::Ref | U::RefMut,
                operand,
            } => {
                if let E::Name(n) = &operand.kind {
                    return Ok(self.read(self.key(n)?));
                }
                self.eval(operand)
            }
            E::Unary {
                op: U::Move,
                operand,
            } if self.managed(t) => {
                let mut e = operand.as_ref();
                while let E::Group(inner) = &e.kind {
                    e = inner;
                }
                if let E::Name(n) = &e.kind {
                    let key = self.key(n)?;
                    if let Some(value) = self.take_resource(key) {
                        return Ok(value);
                    }
                }
                let value = self.eval(operand)?;
                Ok(self.consume(value, t))
            }
            E::Group(g)
            | E::Unary {
                op: U::Move,
                operand: g,
            } => {
                let v = self.eval(g)?;
                Ok(self.consume(v, t))
            }
            E::Unary {
                op: U::Await,
                operand,
            } => self.await_value(operand, t),
            E::Unary {
                op: U::Spawn,
                operand,
            } => self.spawn_future(operand),
            E::Unary { op, operand } => {
                if *op == U::Minus
                    && matches!(&operand.kind,E::Literal(L::Integer(n)) if integer(n)==Some(1<<63))
                {
                    return Ok(self.num(i64::MIN));
                }
                let v = self.eval(operand)?;
                let zero = self.num(0);
                Ok(match op {
                    U::Not => self.binary(Bin::Eq, v, zero),
                    U::Minus if *t == Ty::Float => {
                        let minus_zero = self.num(i64::MIN);
                        self.binary(Bin::FSub, minus_zero, v)
                    }
                    U::Minus => self.binary(Bin::Sub, zero, v),
                    U::Plus => v,
                    _ => return Err(error(&e.span, "async operand")),
                })
            }
            E::Binary {
                op: B::Mul,
                left,
                right,
            } if matches!(&left.kind, E::Vector(xs) if xs.len() == 1) => {
                let E::Vector(xs) = &left.kind else {
                    unreachable!()
                };
                if is_array(t) {
                    return self.fixed_literal(t, xs, true);
                }
                self.repeated_vector(&xs[0], right, t)
            }
            E::Binary { op, left, right } => self.calc(*op, left, right),
            E::Comparison {
                operands,
                operators,
            } => self.comparison(operands, operators),
            E::Coalesce { left, right } => self.optional_chain(left, Some(right), t),
            E::OptionalField { object, field }
                if args(&self.type_of(object)?, "Result").is_some() =>
            {
                let result = self.type_of(object)?;
                let target = &args(&result, "Result").unwrap()[0];
                let value = self.eval(object)?;
                let obj = self.propagate(value, &result)?;
                if self.managed(target) {
                    self.temps.push(obj);
                }
                let off = self.field_at(target, field)?;
                self.read_member(obj, off, t, self.c_field(target, &field.text))
            }
            E::OptionalField { .. } => self.optional_chain(e, None, t),
            E::Member { object, field } => {
                if let Some(place) = self.soa_projection(e, t, false)? {
                    return self.soa_read(&place, t);
                }
                let obj = self.eval(object)?;
                let off = self.field_at(&self.type_of(object)?, field)?;
                if self.borrowed_field(object, field) {
                    let ptr = self.load(obj, off);
                    self.views.insert(ptr);
                    return Ok(ptr);
                }
                let kind = self.c_field(&self.type_of(object)?, &field.text);
                self.read_member(obj, off, t, kind)
            }
            E::Tuple(items) => self.tuple_value(items, t),
            E::Vector(items) if is_array(t) => self.fixed_literal(t, items, false),
            E::Vector(items) => {
                self.collection_literal(items.iter().map(|v| (None, v)), t, &e.span)
            }
            E::Dictionary(items) => {
                self.collection_literal(items.iter().map(|(k, v)| (Some(k), v)), t, &e.span)
            }
            E::Comprehension { .. } => self.comprehension(e, t),
            E::Range { .. } => Err(error(&e.span, "range outside iteration")),
            E::Index { object, index } => {
                let seq = self.sequence_base(object)?;
                let i = self.eval(index)?;
                self.index(seq, i, &self.type_of(object)?, t)
            }
            E::Slice { object, start, end } => {
                let seq = self.eval(object)?;
                let ot = self.type_of(object)?;
                let first = if let Some(a) = start {
                    self.eval(a)?
                } else {
                    self.num(0)
                };
                let len = self.collection_len(seq, &ot)?;
                let last = if let Some(b) = end {
                    self.eval(b)?
                } else {
                    len
                };
                let ordered = self.binary(Bin::Ule, first, last);
                let inside = self.binary(Bin::Ule, last, len);
                let ok = self.binary(Bin::And, ordered, inside);
                self.guard(ok, "invalid slice bounds");
                if *t == Ty::String {
                    let str = self.rt("velo_str_slice", vec![seq, first, last], Ret::I64);
                    self.guard(str, "invalid UTF-8 slice boundary");
                    return Ok(str);
                }
                let n = self.binary(Bin::Sub, last, first);
                let (source, offset) = self.sequence_at(seq, first, &ot);
                let borrowed = self.noarc() || self.views.contains(&source);
                let out = self.record(24, if borrowed { &[] } else { &[0] });
                if borrowed {
                    self.borrowed_slices.insert(out);
                } else {
                    self.emit(Op::Retain(source));
                }
                self.store(out, 16, source);
                self.store(out, 24, offset);
                self.store(out, 32, n);
                Ok(out)
            }
            E::Interpolated(parts) => {
                let s = self.text("");
                self.temps.push(s);
                for part in parts {
                    let (piece, owned) = match part {
                        StringPart::Text(text, _) => (self.text(text), true),
                        StringPart::Expr(x) => {
                            let (v, ty) = self.display(x)?;
                            if ty == Ty::String {
                                (v, false)
                            } else {
                                let code = self.num(
                                    display_kind(&ty)
                                        .ok_or_else(|| error(&x.span, "display type"))?,
                                );
                                (self.rt("velo_format_word", vec![v, code], Ret::I64), true)
                            }
                        }
                    };
                    self.rt("velo_str_push_str", vec![s, piece], Ret::I32);
                    if owned {
                        self.destroy(piece);
                    }
                }
                self.handoff(s);
                Ok(s)
            }
            E::Call {
                callee,
                args,
                type_args,
            } => {
                if self.inst.regions.contains_key(&e.span.start)
                    && matches!(&callee.kind,E::Member {field,..} if field.text == "alloc")
                {
                    let [value] = args.as_slice() else {
                        return Err(error(&e.span, "region allocation arity"));
                    };
                    return self.region_value(&e.span, &value.value, t);
                }
                self.call(callee, args, type_args, &e.span, t)
            }
            E::Pipe { input, stage } => {
                let mut inputs = vec![ast::Argument {
                    name: None,
                    value: input.as_ref().clone(),
                    mode: Borrow::Value,
                    span: input.span.clone(),
                }];
                inputs.extend(stage.args.iter().cloned());
                let Some((n, rest)) = stage.path.split_first() else {
                    return Err(error(&e.span, "empty pipeline"));
                };
                let mut callee = Expr {
                    kind: E::Name(n.clone()),
                    span: n.span.clone(),
                };
                for field in rest {
                    callee = Expr {
                        kind: E::Member {
                            object: Box::new(callee),
                            field: field.clone(),
                        },
                        span: n.span.start..field.span.end,
                    };
                }
                let ty = self
                    .inst
                    .expressions
                    .get(&(stage.span.start, stage.span.end))
                    .ok_or_else(|| error(&stage.span, "missing pipeline stage type"))?;
                let out = self.call(&callee, &inputs, &stage.type_args, &stage.span, ty)?;
                if stage.propagate {
                    self.temps.push(out);
                    self.propagate(out, ty)
                } else {
                    Ok(out)
                }
            }
            E::Propagate(expr) => {
                let v = self.eval(expr)?;
                self.propagate(v, &self.type_of(expr)?)
            }
            E::Lambda { params, body, .. } => self.lambda(e, t, params, body),
        }
    }
    fn calc(&mut self, op: B, l: &Expr, r: &Expr) -> Result<Value> {
        let t = self.type_of(l)?;
        let left = self.eval(l)?;
        if op == B::And || op == B::Or {
            let skip = self.fork();
            let next = self.fork();
            let done = self.join(1);
            if op == B::And {
                self.branch(left, &next, &skip);
            } else {
                self.branch(left, &skip, &next);
            }
            self.begin(&skip);
            self.jump(&done, &[left]);
            self.begin(&next);
            let right = self.eval(r)?;
            self.jump(&done, &[right]);
            self.begin(&done);
            return Ok(done.extra[0]);
        }
        let right = self.eval(r)?;
        self.scalar(op, left, right, t, &l.span)
    }
    fn scalar(&mut self, op: B, left: Value, right: Value, t: Ty, at: &Span) -> Result<Value> {
        if t == Ty::String && op == B::Add {
            return Ok(self.rt("velo_str_concat", vec![left, right], Ret::I64));
        }
        let (left, right) = if t == Ty::String && op != B::Is {
            (
                self.rt("velo_str_compare", vec![left, right], Ret::I64),
                self.num(0),
            )
        } else {
            (left, right)
        };
        let k = match (&t, op) {
            (Ty::Float, B::Add) => Bin::FAdd,
            (Ty::Float, B::Sub) => Bin::FSub,
            (Ty::Float, B::Mul) => Bin::FMul,
            (Ty::Float, B::Div) => Bin::FDiv,
            (Ty::Float, B::Eq) => Bin::FEq,
            (Ty::Float, B::Ne) => Bin::FNe,
            (Ty::Float, B::Gt) => Bin::FGt,
            (Ty::Float, B::Ge) => Bin::FGe,
            (Ty::Float, B::Lt) => Bin::FLt,
            (Ty::Float, B::Le) => Bin::FLe,
            (Ty::UInt, B::Add) => Bin::UAdd,
            (Ty::UInt, B::Sub) => Bin::USub,
            (Ty::UInt, B::Mul) => Bin::UMul,
            (Ty::UInt, B::Div) => Bin::UDiv,
            (Ty::UInt, B::Rem) => Bin::URem,
            (Ty::UInt, B::Lt) => Bin::Ult,
            (Ty::UInt, B::Le) => Bin::Ule,
            (Ty::UInt, B::Gt) => Bin::Ugt,
            (Ty::UInt, B::Ge) => Bin::Uge,
            (_, B::Add) => Bin::Add,
            (_, B::Sub) => Bin::Sub,
            (_, B::Mul) => Bin::Mul,
            (_, B::Div) => Bin::Div,
            (_, B::Rem) => Bin::Rem,
            (_, B::Eq | B::Is) => Bin::Eq,
            (_, B::Ne) => Bin::Ne,
            (_, B::Lt) => Bin::Lt,
            (_, B::Le) => Bin::Le,
            (_, B::Gt) => Bin::Gt,
            (_, B::Ge) => Bin::Ge,
            _ => return Err(error(at, "binary operator")),
        };
        Ok(self.binary(k, left, right))
    }

    pub(super) fn collection_len(&mut self, seq: Value, t: &Ty) -> Result<Value> {
        if let Some((_, n)) = array(t) {
            return Ok(self.num(n as i64));
        }
        if args(t, "Slice").is_some() {
            return Ok(self.load(seq, 32));
        }
        if self.soa_vec(t) {
            let first = self.load(seq, 16);
            return Ok(self.rt("velo_words_len", vec![first], Ret::I64));
        }
        let name = if args(t, "Map").is_some() {
            "velo_dict_len"
        } else if *t == Ty::String {
            "velo_str_len"
        } else if args(t, "Vec").is_some() {
            "velo_words_len"
        } else {
            return Err(error(&self.inst.span, "collection length"));
        };
        Ok(self.rt(name, vec![seq], Ret::I64))
    }
    pub(super) fn check_index(&mut self, seq: Value, i: Value, t: &Ty) -> Result<()> {
        let len = self.collection_len(seq, t)?;
        let ok = self.binary(Bin::Ult, i, len);
        self.guard(ok, INDEX_BOUNDS_MESSAGE);
        Ok(())
    }
    pub(super) fn sequence_at(&mut self, seq: Value, i: Value, t: &Ty) -> (Value, Value) {
        if args(t, "Slice").is_some() {
            let first = self.load(seq, 24);
            let source = self.load(seq, 16);
            if self.borrowed_slices.contains(&seq) {
                self.views.insert(source);
            }
            (source, self.binary(Bin::Add, i, first))
        } else {
            (seq, i)
        }
    }
    pub(super) fn index(&mut self, seq: Value, i: Value, t: &Ty, elem: &Ty) -> Result<Value> {
        if args(t, "Map").is_some() {
            let slot = self.slot();
            let code = self.rt("velo_dict_get", vec![seq, i, slot], Ret::I32);
            return self.optional(elem, code, slot, false);
        }
        self.check_index(seq, i, t)?;
        if is_array(t) {
            let p = self.fixed_at(seq, i, elem)?;
            return if is_array(elem) {
                self.duplicate(p, elem)
            } else {
                Ok(self.load(p, 0))
            };
        }
        let (base, pos) = self.sequence_at(seq, i, t);
        if self.soa(elem) {
            let place = self.soa_row(base, pos, elem)?;
            return self.soa_read(&place, elem);
        }
        let x = self.rt("velo_words_get", vec![base, pos], Ret::I64);
        if self.views.contains(&base) && managed(elem) {
            self.views.insert(x);
        }
        Ok(self.retain(x, elem))
    }
}
