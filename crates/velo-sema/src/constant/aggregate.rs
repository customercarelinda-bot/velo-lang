//! 定长表和结构体按值求值，不包含运行时地址。字段顺序和构造器使用布局声明顺序。
use super::*;
use crate::types::Subst;
use velo_ast::{Argument, Borrow, Name, Type, TypeKind};

fn bounds(at: &Span) -> Diagnostic {
    error(
        at,
        "编译期数组下标越界 / Constant array index out of bounds",
        "下标必须在 0 到长度减一之间 / Use an index in 0..length",
    )
}

fn invalid_length(at: &Span) -> Diagnostic {
    error(
        at,
        "无效的定长数组长度 / Invalid fixed array length",
        "使用与初始化器匹配的非负整数维度 / Match the initializer length with a nonnegative dimension",
    )
}

fn slot_size(t: &Ty) -> Option<usize> {
    match t {
        Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char => Some(8),
        _ => match t.args("Array")? {
            // 即使最内层行是空表，展开重复的行也需要访问这些节点。
            [elem, Ty::Const(n)] => slot_size(elem)?.checked_mul((*n).max(1)),
            _ => None,
        },
    }
}

impl Evaluator<'_> {
    pub(super) fn type_argument(&mut self, t: &Type, constant: bool, depth: usize) -> Result<Ty> {
        if !constant {
            return self.annotation(t, depth);
        }
        let e = crate::dimensions::as_expr(t).ok_or_else(|| mismatch(&t.span))?;
        self.length(&e, depth).map(Ty::Const)
    }

    pub(super) fn annotation(&mut self, t: &Type, depth: usize) -> Result<Ty> {
        self.tick(&t.span, depth)?;
        let TypeKind::Named { path, args } = &t.kind else {
            return Err(non_constant(&t.span));
        };
        let name = crate::path_text(path);
        if args.is_empty() {
            if let Some(ty) = Ty::primitive(&name).or_else(|| self.frame.types.get(&name).cloned())
            {
                return Ok(ty);
            }
        }
        if matches!(name.as_str(), "Array" | "FixedVec") {
            let [element, n] = args.as_slice() else {
                return Err(mismatch(&t.span));
            };
            return Ok(Ty::Named(
                "Array".into(),
                vec![
                    self.annotation(element, depth + 1)?,
                    self.type_argument(n, true, depth + 1)?,
                ],
            ));
        }
        let id = self.names.resolve(t.span.start, &name)?;
        let def = self.records.get(&id).ok_or_else(|| mismatch(&t.span))?;
        if args.len() != def.params.len() {
            return Err(mismatch(&t.span));
        }
        let types = args
            .iter()
            .zip(&def.params)
            .map(|(arg, p)| self.type_argument(arg, p.starts_with('#'), depth + 1))
            .collect::<Result<Vec<_>>>()?;
        Ok(Ty::Named(id, types))
    }

    fn length(&mut self, e: &Expr, depth: usize) -> Result<usize> {
        match self.expr(e, false, true, depth)? {
            V::Int(n) => usize::try_from(n).map_err(|_| invalid_length(&e.span)),
            V::UInt(n) => usize::try_from(n).map_err(|_| invalid_length(&e.span)),
            _ => Err(invalid_length(&e.span)),
        }
    }

    pub(super) fn array_literal(&self, e: &Expr, ty: &Ty) -> bool {
        ty.args("Array").is_some()
            && (matches!(e.kind, E::Vector(_))
                || matches!(&e.kind,E::Binary { op:B::Mul,left,.. } if matches!(left.kind,E::Vector(_))))
    }

    pub(super) fn array(&mut self, e: &Expr, hint: Option<&Ty>, depth: usize) -> Result<V> {
        self.tick(&e.span, depth)?;
        let (items, count, repeat) = match &e.kind {
            E::Vector(items) => (items, items.len(), false),
            E::Binary {
                left,
                right,
                op: B::Mul,
            } => {
                let E::Vector(items) = &left.kind else {
                    return Err(mismatch(&left.span));
                };
                if items.len() != 1 {
                    return Err(invalid_length(&left.span));
                }
                (items, self.length(right, depth)?, true)
            }
            _ => return Err(mismatch(&e.span)),
        };
        let mut element = match hint.and_then(|t| t.args("Array")) {
            Some([ty, Ty::Const(n)]) if *n == count => Some(ty.clone()),
            Some(_) => return Err(invalid_length(&e.span)),
            None => None,
        };
        let mut values = Vec::new();
        for item in items {
            let value = if let Some(ty) = &element {
                if repeat && *ty == Ty::Float && crate::dimensions::zero_fill(item) {
                    V::Float(0.0)
                } else {
                    self.initializer(item, ty, depth)?
                }
            } else {
                let value = self.expr(item, false, true, depth)?;
                element = Some(value.ty().ok_or_else(|| mismatch(&item.span))?);
                value
            };
            values.push(value);
        }
        let elem = element.ok_or_else(|| mismatch(&e.span))?;
        // 即使 Arc 共享重复的行，也必须按最终展开的静态数据段大小计费。
        let stride = slot_size(&elem).ok_or_else(|| mismatch(&e.span))?;
        self.reserve(count.saturating_mul(stride.max(size_of::<V>())), &e.span)?;
        if repeat {
            let v = values.pop().ok_or_else(|| mismatch(&e.span))?;
            values.resize(count, v);
        }
        Ok(V::Array(
            Ty::Named("Array".into(), vec![elem, Ty::Const(count)]),
            Arc::new(values),
        ))
    }

    pub(super) fn index(
        &mut self,
        object: &Expr,
        index: &Expr,
        run: bool,
        depth: usize,
    ) -> Result<V> {
        let V::Array(ty, values) = self.expr(object, false, run, depth)? else {
            return Err(mismatch(&object.span));
        };
        let V::Int(i) = self.expr(index, false, run, depth)? else {
            return Err(mismatch(&index.span));
        };
        if !run {
            let elem = ty
                .args("Array")
                .and_then(|args| args.first())
                .ok_or_else(|| mismatch(&index.span))?;
            return comptime::dummy(elem, &index.span);
        }
        values
            .get(i as usize)
            .cloned()
            .ok_or_else(|| bounds(&index.span))
    }

    fn check_access(&self, name: &Name, public: bool, at: &Span) -> Result<()> {
        if !public && self.names.module_at(name.span.start) != self.names.module_at(at.start) {
            return Err(error(
                at,
                "字段对当前模块不可见 / Private field",
                "通过公开接口访问或声明 pub 字段 / Use a public accessor or a pub field",
            ));
        }
        Ok(())
    }

    fn field_index(&self, ty: &Ty, field: &Name) -> Result<usize> {
        if let Ty::Named(id, _) = ty {
            if let Some(def) = self.records.get(id) {
                if let Some((i, (n, public, _))) = def
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _, _))| n.text == field.text)
                {
                    self.check_access(n, *public, &field.span)?;
                    return Ok(i);
                }
            }
        }
        Err(error(
            &field.span,
            "结构体字段不存在 / Unknown struct field",
            "检查字段名和所属类型 / Check the field name and owner type",
        ))
    }

    pub(super) fn field(&mut self, v: &V, field: &Name) -> Result<V> {
        match v {
            V::Array(_, xs) if field.text == "len" => Ok(V::Int(xs.len() as i64)),
            V::Struct(t, xs) => {
                let value = &xs[self.field_index(t, field)?];
                if let V::String(s) = value {
                    self.reserve(s.len(), &field.span)?;
                }
                Ok(value.clone())
            }
            _ => Err(mismatch(&field.span)),
        }
    }

    pub(super) fn construct(
        &mut self,
        id: &str,
        def: &crate::Def<'_>,
        args: &[Argument],
        types: &[Type],
        run: bool,
        depth: usize,
        at: &Span,
    ) -> Result<V> {
        if args.len() != def.fields.len() || (!types.is_empty() && types.len() != def.params.len())
        {
            return Err(comptime::invalid(at));
        }
        let mut subst = Subst::new();
        for (p, t) in def.params.iter().zip(types) {
            subst.insert(p.clone(), self.type_argument(t, p.starts_with('#'), depth)?);
        }
        self.reserve(args.len().saturating_mul(size_of::<V>()), at)?;
        let mut values = Vec::with_capacity(args.len());
        for ((name, public, ty), arg) in def.fields.iter().zip(args) {
            self.check_access(name, *public, at)?;
            if arg.mode != Borrow::Value || arg.name.is_some() {
                return Err(comptime::invalid(&arg.span));
            }
            let hint = ty.subst(&subst);
            let value = if hint.concrete() && run {
                self.initializer(&arg.value, &hint, depth)?
            } else {
                self.expr(&arg.value, hint == Ty::UInt, run, depth)?
            };
            let actual = value.ty().ok_or_else(|| mismatch(&arg.span))?;
            if !crate::bind(&hint, &actual, &mut subst) {
                return Err(conflict(&arg.span, &hint, &actual));
            }
            values.push(value);
        }
        let params = def
            .params
            .iter()
            .map(|p| subst.get(p).cloned().ok_or_else(|| comptime::invalid(at)))
            .collect::<Result<Vec<_>>>()?;
        let ty = Ty::Named(id.to_owned(), params);
        // 解释器不执行运行时析构。显式常量必须报错，普通调用则保留其副作用。
        if self.functions.values().any(|(sig, f)| {
            f.signature.name.text == "__drop__"
                && sig
                    .owner
                    .as_ref()
                    .is_some_and(|owner| crate::bind(owner, &ty, &mut Subst::new()))
        }) {
            return Err(error(
                at,
                "编译期不能构造需要析构的资源 / Runtime destructor in comptime evaluation",
                "在运行时创建资源，或用没有 __drop__ 的纯数据结构 / Create the resource at runtime or use a plain struct without __drop__",
            ));
        }
        Ok(V::Struct(ty, Arc::new(values)))
    }

    pub(super) fn assign(&mut self, target: &Expr, rhs: &Expr, depth: usize) -> Result<()> {
        enum Selector<'a> {
            Index(usize),
            Field(&'a Name),
        }
        let mut selectors = Vec::new();
        let mut expr = target;
        let name = loop {
            match &expr.kind {
                E::Group(inner) => expr = inner,
                E::Name(n) => break &n.text,
                E::Member { object, field } => {
                    selectors.push(Selector::Field(field));
                    expr = object;
                }
                E::Index { object, index } => {
                    let V::Int(i) = self.initializer(index, &Ty::Int, depth)? else {
                        return Err(mismatch(&index.span));
                    };
                    selectors.push(Selector::Index(i as usize));
                    expr = object;
                }
                _ => return Err(non_constant(&expr.span)),
            }
        };
        if !self.frame.mutable.contains(name) {
            return Err(error(
                &expr.span,
                "不可修改只读的编译期值 / Cannot mutate an immutable comptime value",
                "用 var 声明可修改的局部变量 / Declare a mutable local with var",
            ));
        }
        let mut node = self
            .frame
            .locals
            .get(name)
            .ok_or_else(|| non_constant(&expr.span))?;
        let mut slots = Vec::with_capacity(selectors.len());
        let mut copy_cost = 0usize;
        for selector in selectors.iter().rev() {
            let (items, slot) = match (node, selector) {
                (V::Struct(t, items), Selector::Field(field)) => {
                    (items, self.field_index(t, field)?)
                }
                (V::Array(_, items), Selector::Index(i)) => (items, *i),
                _ => return Err(mismatch(&target.span)),
            };
            // 复制外层后，每一层指向的子数组都至少有两个所有者。
            if copy_cost > 0 || Arc::strong_count(items) > 1 {
                copy_cost = copy_cost.saturating_add(items.len().saturating_mul(size_of::<V>()));
                if matches!(node, V::Struct(..)) {
                    for item in items.iter() {
                        if let V::String(s) = item {
                            copy_cost = copy_cost.saturating_add(s.len());
                        }
                    }
                }
            }
            node = items.get(slot).ok_or_else(|| bounds(&target.span))?;
            slots.push(slot);
        }
        let ty = node.ty().ok_or_else(|| mismatch(&target.span))?;
        self.reserve(copy_cost, &target.span)?;
        let value = self.initializer(rhs, &ty, depth)?;
        let mut node = self
            .frame
            .locals
            .get_mut(name)
            .ok_or_else(|| non_constant(&expr.span))?;
        for slot in slots {
            let (V::Struct(_, items) | V::Array(_, items)) = node else {
                return Err(mismatch(&target.span));
            };
            node = &mut Arc::make_mut(items)[slot];
        }
        *node = value;
        Ok(())
    }
}
