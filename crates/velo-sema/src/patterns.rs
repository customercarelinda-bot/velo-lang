//! 模式与被匹配值共享类型变量，载荷按枚举的实际类型参数实例化。
use super::*;
use crate::body::Body;
use crate::coverage::{coverage, coverage_of};

impl World<'_> {
    pub fn variants(&self, ty: &Ty) -> Option<BTreeMap<String, Vec<Ty>>> {
        let Ty::Named(name, args) = ty else {
            return None;
        };
        if let Some(def) = self.defs.get(name) {
            if !matches!(def.item.kind, ItemKind::Enum { .. }) {
                return None;
            }
            let subst = def
                .params
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect();
            return Some(
                def.variants
                    .iter()
                    .map(|(name, fields)| {
                        (
                            name.clone(),
                            fields.iter().map(|t| t.subst(&subst)).collect(),
                        )
                    })
                    .collect(),
            );
        }
        match (name.as_str(), args.as_slice()) {
            _ if ty.tuple_fields().is_some() => {
                Some(BTreeMap::from([(name.clone(), args.clone())]))
            }
            ("Option", [item]) => Some(BTreeMap::from([
                ("none".into(), vec![]),
                ("Some".into(), vec![item.clone()]),
            ])),
            ("Result", [item, err]) => Some(BTreeMap::from([
                ("Ok".into(), vec![item.clone()]),
                ("Err".into(), vec![err.clone()]),
            ])),
            _ => None,
        }
    }
}

impl Body<'_, '_> {
    /// 允许通过导入别名引用预导入的构造器。覆盖检查按原变体名进行。
    fn canonicalize(&self, pattern: &mut Pattern) -> bool {
        let PatternKind::Constructor { path, fields } = &mut pattern.kind else {
            return false;
        };
        let mut changed = false;
        if let Ok(id) = self.w.names.resolve(pattern.span.start, &path_text(path)) {
            if matches!(
                id.as_str(),
                "std.option.Some" | "std.result.Ok" | "std.result.Err"
            ) {
                let short = prelude::short(&id);
                if let Some(last) = path.last_mut() {
                    changed = last.text != short;
                    last.text = short.into();
                }
            }
        }
        for field in fields {
            changed |= self.canonicalize(field);
        }
        changed
    }

    fn variant_fields(&mut self, path: &[Name], ty: &Ty, span: &Span) -> Option<Vec<Ty>> {
        let (variant, qualifier) = path.split_last()?;
        let full = path_text(path);
        if let Some(arity) = full
            .strip_prefix("$Tuple")
            .and_then(|n| n.parse::<usize>().ok())
        {
            if matches!(ty, Ty::Var(_)) {
                let items: Vec<_> = (0..arity).map(|_| self.infer.fresh(span)).collect();
                self.expect(ty, &named(&full, items.clone()), span);
                return Some(items);
            }
            if let Some(items) = ty.tuple_fields().filter(|ts| ts.len() == arity) {
                return Some(items.to_vec());
            }
            self.w.error(
                span,
                format!("无法将 {ty} 解包为 {arity} 项 / Cannot unpack {ty} into {arity} fields"),
                "确认元素类型与解包数量 / Match the tuple type and arity",
            );
            return None;
        }
        let id = self.w.names.resolve(span.start, &full).ok();
        if let Some(name) = &id {
            self.globals.insert(span.start, name.clone());
        }
        let builtin = match id.as_deref().unwrap_or(&full) {
            "Some" | "std.option.Some" => Some(("Option", "Some")),
            "Err" | "std.result.Err" => Some(("Result", "Err")),
            "Ok" | "std.result.Ok" => Some(("Result", "Ok")),
            _ => None,
        };
        let (owner, name) = if let Some((owner, name)) = builtin {
            (owner.to_owned(), name)
        } else if !qualifier.is_empty() {
            let raw = path_text(qualifier);
            let owner = match self.w.names.resolve(span.start, &raw) {
                // An enum declared in a bundled .vl module has a qualified
                // identity just like a user enum. Only builtins use short names.
                Ok(id) if self.w.defs.contains_key(&id) => id,
                Ok(id) => prelude::short(&id).to_owned(),
                Err(_) if matches!(raw.as_str(), "Option" | "Result") => raw,
                Err(d) => {
                    self.w.out.diagnostics.push(d);
                    return None;
                }
            };
            (owner, variant.text.as_str())
        } else if let Ty::Named(owner, _) = ty {
            (owner.clone(), variant.text.as_str())
        } else {
            (String::new(), variant.text.as_str())
        };

        let mut resolved = ty.clone();
        if matches!(ty, Ty::Var(_)) {
            let count = self
                .w
                .defs
                .get(&owner)
                .map(|def| def.params.len())
                .or_else(|| prelude::type_info(&owner).map(|(n, _)| n));
            if let Some(count) = count {
                let args = (0..count).map(|_| self.infer.fresh(span)).collect();
                resolved = self.expect(ty, &named(&owner, args), span);
            }
        }
        if matches!(&resolved,Ty::Named(n,_) if *n==owner) {
            if let Some(fields) = self
                .w
                .variants(&resolved)
                .and_then(|mut variants| variants.remove(name))
            {
                return Some(fields);
            }
        }
        self.w.error(
            &variant.span,
            format!("{full} 不是 {resolved} 的变体 / {full} is not a variant of {resolved}"),
            "检查枚举类型与变体名 / Check the enum type and variant name",
        );
        None
    }

    pub fn pattern(&mut self, pattern: &Pattern, ty: &Ty) {
        let ty = self.infer.resolve(ty);
        match &pattern.kind {
            PatternKind::Wildcard => {}
            PatternKind::Binding(name) => {
                self.declare(name, ty, false);
            }
            PatternKind::Literal(value) => {
                if ty != Ty::Error {
                    let actual = self.literal(value, Some(&ty), &pattern.span, false);
                    self.expect(&ty, &actual, &pattern.span);
                }
            }
            PatternKind::Constructor { path, fields } => {
                let payload = if ty == Ty::Error {
                    None
                } else {
                    self.variant_fields(path, &ty, &pattern.span)
                };
                if let Some(types) = payload.as_ref().filter(|types| types.len() != fields.len()) {
                    self.w.error(&pattern.span,
                        format!("变体需要 {} 个载荷，实际有 {} 个 / Expected {} variant fields, found {}",
                            types.len(),fields.len(),types.len(),fields.len()),
                        "为每个载荷写一个模式，用 _ 忽略不需要的值 / Write one pattern per field, using _ to ignore a field");
                }
                // 即使上层模式有误也继续声明名字，避免分支中出现连锁未定义错误。
                for (i, field) in fields.iter().enumerate() {
                    let ty = payload
                        .as_ref()
                        .and_then(|types| types.get(i))
                        .unwrap_or(&Ty::Error);
                    self.pattern(field, ty);
                }
            }
        }
    }

    pub fn irrefutable_pattern(&mut self, pattern: &Pattern, ty: &Ty) {
        let before = self.w.out.diagnostics.len();
        self.pattern(pattern, ty);
        let ty = self.infer.resolve(ty);
        if ty == Ty::Error || before != self.w.out.diagnostics.len() {
            return;
        }
        let mut normalized = pattern.clone();
        self.canonicalize(&mut normalized);
        if coverage_of(&ty, [(&normalized, false)], |t| self.w.variants(t))
            .0
            .is_some()
        {
            self.w.error(
                &pattern.span,
                "循环模式不能匹配所有元素 / Refutable pattern in for loop",
                "使用简单绑定，再在循环体中 match / Use a binding and match inside the loop",
            );
        }
    }

    pub fn catches_all(&self, handlers: &[Handler], ty: &Ty) -> bool {
        let patterns: Vec<_> = handlers
            .iter()
            .map(|h| {
                let mut p = h.pattern.clone();
                self.canonicalize(&mut p);
                p
            })
            .collect();
        coverage_of(
            &self.infer.resolve(ty),
            patterns.iter().map(|p| (p, false)),
            |t| self.w.variants(t),
        )
        .0
        .is_none()
    }

    pub fn match_arms(&mut self, ty: &Ty, arms: &[MatchArm], span: &Span) {
        let initial = self.moved.clone();
        let mut moved = BTreeSet::new();
        let mut valid = true;
        for arm in arms {
            self.moved = initial.clone();
            self.enter();
            let before = self.w.out.diagnostics.len();
            self.pattern(&arm.pattern, ty);
            valid &= before == self.w.out.diagnostics.len();
            if let Some(guard) = &arm.guard {
                self.expr(guard, Some(&Ty::Bool));
            }
            self.statements(&arm.body);
            self.leave();
            if crate::body::falls_through(&arm.body) {
                moved.append(&mut self.moved);
            }
        }
        self.moved = moved;
        let ty = self.infer.resolve(ty);
        if !valid || ty == Ty::Error {
            return;
        }
        let mut aliased = false;
        let patterns: Vec<_> = arms
            .iter()
            .map(|arm| {
                let mut p = arm.pattern.clone();
                aliased |= self.canonicalize(&mut p);
                (p, arm.guard.is_some())
            })
            .collect();
        let (missing, unreachable) = if aliased {
            coverage_of(&ty, patterns.iter().map(|(p, g)| (p, *g)), |t| {
                self.w.variants(t)
            })
        } else {
            coverage(&ty, arms, |t| self.w.variants(t))
        };
        if let Some(example) = missing {
            self.w.error(&(span.start..span.start.saturating_add(5).min(span.end)),
                format!("match 不穷尽，缺少 {example} / Non-exhaustive match, missing {example}"),
                "补充缺失模式或添加无守卫的 case _ 分支 / Cover the missing pattern or add an unguarded case _ arm");
        }
        for index in unreachable {
            self.w.error(&arms[index].pattern.span,
                "此模式已被先前分支覆盖 / Unreachable match arm",
                "删除重复分支或调整更具体模式的顺序 / Remove the duplicate or put more specific patterns first");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(source: &str) -> Analysis {
        analyze(&velo_parser::parse(source).unwrap())
    }

    fn valid(source: &str) -> Analysis {
        let analysis = check(source);
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
        analysis
    }

    fn rejects(source: &str, part: &str) {
        let ds = check(source).diagnostics;
        assert!(
            ds.iter().any(|d| d.message.contains(part)),
            "expected {part:?} in {ds:?}"
        );
    }

    const ENUM: &str = "enum Pair[T]:\n    Empty\n    Both(T, T)\n";

    #[test]
    fn nested_enum_payloads_specialize_and_bind_locally() {
        let source = format!(
            "{ENUM}fn f(x: Pair[Option[Int]]) -> Int:
    match x:
        case Pair.Both(Some(n), Some(m)):
            return n + m
        case Pair.Both(none, _):
            return 0
        case Pair.Both(Some(n), none):
            return n
        case Pair.Empty:
            return 0
"
        );
        let a = valid(&source);
        let ns: Vec<_> = a.instances["f"]
            .locals
            .iter()
            .filter(|l| l.name.text == "n")
            .collect();
        assert_eq!(ns.len(), 2);
        assert!(ns.iter().all(|n| n.ty == Ty::Int && !n.mutable));
        rejects(
            &source.replace("return n + m", "return n + true"),
            "Type mismatch",
        );
        rejects(
            &source.replace(
                "Pair.Empty:\n            return 0",
                "Pair.Empty:\n            return n",
            ),
            "Undefined name",
        );
    }

    #[test]
    fn wrong_constructor_owner_arity_literal_or_duplicate_identifier_are_errors() {
        let prefix = format!("{ENUM}enum Other:\n    Empty\nfn f(x: Pair[Int]):\n    match x:\n");
        for (pattern, message) in [
            ("Other.Empty", "not a variant"),
            ("Pair.Unknown", "not a variant"),
            ("Pair.Both(x)", "variant fields"),
            ("Pair.Both(x, x)", "Duplicate definition"),
            ("Pair.Both(true, _)", "Type mismatch"),
        ] {
            rejects(
                &format!("{prefix}        case {pattern}:\n            return\n"),
                message,
            );
        }
    }

    #[test]
    fn witnesses_and_unreachable_spans_point_to_the_relevant_pattern() {
        let source = "fn f(x: Result[Option[Bool], String]):
    match x:
        case Err(e):
            return
        case Ok(Some(true)):
            return
        case Ok(none):
            return
        case Err(_):
            return
";
        let ds = check(source).diagnostics;
        assert_eq!(ds.len(), 2, "{ds:?}");
        assert_eq!(&source[ds[0].span.clone()], "match");
        assert!(ds[0].message.contains("Ok(Some(false))"));
        assert_eq!(&source[ds[1].span.clone()], "Err(_)");
        assert!(ds[1].message.contains("Unreachable"));
    }

    #[test]
    fn guards_check_bool_without_contributing_coverage() {
        let source = "fn f(x: Option[Int]):\n    match x:\n        case Some(n) if n > 0:\n            return\n        case none:\n            return\n";
        rejects(source, "Non-exhaustive");
        rejects(&source.replace("n > 0", "n"), "Type mismatch");
        valid(&format!(
            "{source}        case Some(n):\n            print(n)\n"
        ));
    }

    #[test]
    fn imported_constructor_alias_has_the_same_coverage_identity() {
        let source = "from std.option import Some as Present\nfn f(x: Option[Bool]):\n    match x:\n        case Present(v):\n            return\n        case none:\n            return\n";
        valid(source);
        rejects(
            &format!("{source}        case Some(false):\n            return\n"),
            "Unreachable",
        );
    }

    #[test]
    fn each_loop_pattern_must_be_irrefutable() {
        valid(
            "enum Single:\n    Only(Int)\nfn f(xs: Vec[Single]):\n    for Single.Only(n) in xs:\n        print(n)\n",
        );
        rejects(
            "fn f(xs: Vec[Option[Int]]):\n    for Some(n) in xs:\n        print(n)\n",
            "Refutable",
        );
    }

    #[test]
    fn exhaustive_enum_handlers_consume_the_error() {
        let source = "enum Failure:\n    A\n    B\nfn f(x: Failure) -> Int:\n    try:\n        raise x\n    catch Failure.A:\n        return 1\n";
        rejects(source, "Unhandled error");
        valid(&format!("{source}    catch Failure.B:\n        return 2\n"));
    }
}
