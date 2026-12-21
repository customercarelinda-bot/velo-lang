//! 维度在类型参数表中使用独立的 #N 键，不能作为运行时类型使用。
//! 尚有形参的算式保留为符号树，替换时由 types::named 自底向上重新折叠。
use super::*;
use velo_ast::{BinaryOp as B, ExprKind as E};

pub(crate) fn zero_fill(item: &Expr) -> bool {
    matches!(&item.kind, E::Literal(Literal::Integer(text)) if text=="0")
}

pub(crate) fn key(param: &GenericParam) -> String {
    if param.is_const {
        format!("#{}", param.text)
    } else {
        param.text.clone()
    }
}

pub(crate) fn as_expr(ty: &Type) -> Option<Expr> {
    ty.argument_expr()
}

pub(crate) fn combine(op: &str, a: usize, b: usize) -> Option<usize> {
    match op {
        "+" => a.checked_add(b),
        "-" => a.checked_sub(b),
        "*" => a.checked_mul(b),
        "/" => a.checked_div(b),
        "%" => a.checked_rem(b),
        _ => None,
    }
    .filter(|n| i64::try_from(*n).is_ok())
}

fn expression(w: &World<'_>, e: &Expr, env: &Subst) -> Option<Ty> {
    match &e.kind {
        E::Name(n) if env.contains_key(&format!("#{}", n.text)) => {
            return env.get(&format!("#{}", n.text)).cloned();
        }
        E::Group(inner)
        | E::Unary {
            op: UnaryOp::Plus,
            operand: inner,
        } => {
            return expression(w, inner, env);
        }
        E::Binary { op, left, right } => {
            let op = match op {
                B::Add => "$dim.+",
                B::Sub => "$dim.-",
                B::Mul => "$dim.*",
                B::Div => "$dim./",
                B::Rem => "$dim.%",
                _ => return None,
            };
            let left = expression(w, left, env)?;
            let right = expression(w, right, env)?;
            let t = named(op, vec![left, right]);
            return (!t.concrete() || matches!(t, Ty::Const(_))).then_some(t);
        }
        _ => (),
    }
    constant::dimension(w, e, env)
        .filter(|n| i64::try_from(*n).is_ok())
        .map(Ty::Const)
}

impl World<'_> {
    /// 固定数组的槽位是 8 字节。结构体按值内嵌，类字段自身只占引用槽。
    /// shape 返回 (槽位数, 是否包含栈数组)，递归类型诊断由 validate_layout 负责。
    fn shape(
        &self,
        t: &Ty,
        cache: &mut BTreeMap<Ty, (usize, bool)>,
        depth: usize,
    ) -> (usize, bool) {
        let Ty::Named(n, args) = t else {
            return (1, false);
        };
        if depth > 48 || t.to_string().len() > 8192 {
            return (1, false);
        }
        if let ("Array", [elem, Ty::Const(len)]) = (n.as_str(), args.as_slice()) {
            return (
                self.shape(elem, cache, depth + 1).0.saturating_mul(*len),
                true,
            );
        }
        if let Some(items) = t.tuple_fields() {
            return self.fields_shape(items, cache, depth + 1);
        }
        let Some(def) = self.defs.get(n) else {
            return (1, false);
        };
        // 带析构的资源有稳定对象身份。容器只接收其拥有的句柄，内嵌数据不离开对象。
        if !matches!(def.item.kind, ItemKind::Struct { .. }) || self.has_operator(t, "__drop__") {
            return (1, false);
        }
        if let Some(layout) = cache.get(t) {
            return *layout;
        }
        // Wrapper[Wrapper[Array[Int,2]]] 的内层 Wrapper 具有不同布局。
        cache.insert(t.clone(), (1, false));
        let subst = def
            .params
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let fields = def
            .fields
            .iter()
            .map(|(_, _, ty)| ty.subst(&subst))
            .collect::<Vec<_>>();
        let layout = self.fields_shape(&fields, cache, depth + 1);
        cache.insert(t.clone(), layout);
        layout
    }

    fn fields_shape(
        &self,
        fields: &[Ty],
        cache: &mut BTreeMap<Ty, (usize, bool)>,
        depth: usize,
    ) -> (usize, bool) {
        fields.iter().fold((0usize, false), |(slots, inline), ty| {
            let (n, array) = self.shape(ty, cache, depth);
            (slots.saturating_add(n), inline || array)
        })
    }

    pub(crate) fn reject_array_escape(&mut self, ty: &Ty, span: &Span) {
        if self.shape(ty, &mut BTreeMap::new(), 0).1 {
            self.error(span, format!("包含定长数组的值 {ty} 不能存入堆容器 / Stack array cannot escape into a heap container: {ty}"),
                "将数据复制到 Vec 或在局部作用域中传参 / Copy into a Vec or pass the value within its scope");
        }
    }

    pub(crate) fn check_arrays(&mut self, t: &Ty, fields: &[Ty], span: &Span) {
        let Ty::Named(name, args) = t else { return };
        let mut cache = BTreeMap::new();
        let (slots, inline) = if name == "Array" {
            if args.len() != 2 {
                return;
            }
            if !matches!(
                &args[0],
                Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char
            ) && args[0].args("Array").is_none()
            {
                self.error(
                    span,
                    format!(
                        "不支持的定长数组元素 {} / Unsupported array element {}",
                        args[0], args[0]
                    ),
                    "使用数值、Bool、Char 或嵌套 Array / Use numbers, Bool, Char or nested Array",
                );
            }
            self.shape(t, &mut cache, 0)
        } else if let Some(def) = self.defs.get(name) {
            if matches!(def.item.kind, ItemKind::Enum { .. }) {
                for field in fields {
                    self.reject_array_escape(field, span);
                }
                return;
            }
            self.fields_shape(fields, &mut cache, 0)
        } else if t.tuple_fields().is_some() {
            self.fields_shape(fields, &mut cache, 0)
        } else {
            for arg in args {
                self.reject_array_escape(arg, span);
            }
            return;
        };
        if inline && slots > 256 * 1024 / 8 {
            self.error(
                span,
                format!("定长值 {t} 超过 256 KiB 栈限制 / Array exceeds the 256 KiB stack limit"),
                "减小维度或使用动态 Vec / Reduce dimensions or use a dynamic Vec",
            );
        }
    }

    pub(crate) fn dimension_error(&mut self, span: &Span) -> Ty {
        self.error(
            span,
            "维度必须为非负编译期整数 / Expected a non-negative compile-time integer dimension",
            "传入常量或 const N: usize 参数，检查溢出和除零 / Use a constant or const N: usize and check overflow and division by zero",
        );
        Ty::Error
    }

    pub(crate) fn dimension_arg(&mut self, t: &Type, env: &Subst) -> Ty {
        as_expr(t)
            .as_ref()
            .and_then(|e| expression(self, e, env))
            .unwrap_or_else(|| self.dimension_error(&t.span))
    }

    pub(crate) fn repeat_len(&mut self, expr: &Expr, env: &Subst) -> Ty {
        expression(self, expr, env).unwrap_or_else(|| self.dimension_error(&expr.span))
    }
}
