//! 模式矩阵的有用性检查。查询一行是否还能匹配以前各行没有覆盖的值。
//! 查询当前分支用于找不可达分支，最后查询通配行用于找遗漏。

use crate::Ty;
use std::collections::{BTreeMap, BTreeSet};
use velo_ast::{Literal, MatchArm, Pattern, PatternKind};

type Variants = BTreeMap<String, Vec<Ty>>;
type Cell<'a> = Option<&'a Pattern>;
type Row<'a> = Vec<Cell<'a>>;

fn cell(pattern: &Pattern) -> Cell<'_> {
    match pattern.kind {
        PatternKind::Wildcard | PatternKind::Binding(_) => None,
        _ => Some(pattern),
    }
}

fn tag(pattern: &Pattern) -> String {
    match &pattern.kind {
        PatternKind::Constructor { path, .. } => path
            .last()
            .map(|name| name.text.clone())
            .unwrap_or_default(),
        PatternKind::Literal(value) => match value {
            Literal::Bool(value) => value.to_string(),
            Literal::None => "none".into(),
            Literal::Integer(s) => {
                crate::constant::magnitude(s).map_or_else(|| s.clone(), |n| n.to_string())
            }
            Literal::Float(s) => s
                .replace('_', "")
                .parse::<f64>()
                .map_or_else(|_| s.clone(), |n| format!("{n:?}")),
            Literal::Char(ch) => format!("{ch:?}"),
            Literal::String(s) => format!("{s:?}"),
            Literal::Unit => "()".into(),
        },
        PatternKind::Wildcard | PatternKind::Binding(_) => "_".into(),
    }
}

fn display(ty: &Ty, name: &str, args: Vec<String>) -> String {
    let mut text = match ty {
        Ty::Named(n, _) if n != "Option" && n != "Result" => format!("{n}.{name}"),
        _ => name.to_owned(),
    };
    if !args.is_empty() {
        text.push_str(&format!("({})", args.join(", ")));
    }
    text
}

/// 匹配构造器时将首列换成它的载荷，通配模式则为每个载荷补一个通配。
fn specialize<'a>(row: &[Cell<'a>], arity: usize) -> Option<Row<'a>> {
    let mut expanded = match row[0].map(|p| &p.kind) {
        None => vec![None; arity],
        Some(PatternKind::Constructor { fields, .. }) if fields.len() == arity => {
            fields.iter().map(cell).collect()
        }
        Some(PatternKind::Literal(_)) if arity == 0 => Vec::new(),
        _ => return None, // 载荷数量错误由模式类型检查报告。
    };
    expanded.extend_from_slice(&row[1..]);
    Some(expanded)
}

struct Limit;
const BUDGET: usize = 262_144;

struct Search<F> {
    variants: F,
    remaining: usize,
}

impl<F: Fn(&Ty) -> Option<Variants>> Search<F> {
    fn useful(
        &mut self,
        matrix: &[Row<'_>],
        query: &[Cell<'_>],
        types: &[&Ty],
        depth: usize,
    ) -> Result<Option<Vec<String>>, Limit> {
        // 每次递归消去一列或具体模式的一层。宽矩阵和笛卡尔积设总工作量上限。
        if depth > 96 {
            return Err(Limit);
        }
        let cells = (matrix.len() + 1).saturating_mul(types.len() + 1);
        self.remaining = self.remaining.checked_sub(cells).ok_or(Limit)?;
        if matrix.iter().any(|row| row.iter().all(Option::is_none)) {
            return Ok(None);
        }
        let Some((&ty, tail)) = types.split_first() else {
            return Ok(Some(Vec::new()));
        };
        let universe = if *ty == Ty::Bool {
            Some(BTreeMap::from([
                ("false".into(), Vec::new()),
                ("true".into(), Vec::new()),
            ]))
        } else {
            (self.variants)(ty)
        };
        let heads: Vec<_> = matrix.iter().map(|row| row[0].map(tag)).collect();
        let constructors = if let Some(pattern) = query[0] {
            let name = tag(pattern);
            let fields = universe
                .and_then(|mut map| map.remove(&name))
                .unwrap_or_default();
            vec![(name, fields)]
        } else {
            let seen: BTreeSet<_> = heads.iter().flatten().collect();
            let missing = universe
                .as_ref()
                .and_then(|all| all.iter().find(|(k, _)| !seen.contains(k)));
            if universe.is_none() || missing.is_some() {
                // 有未出现的构造器时，只需检查能覆盖它的通配行。不会展开无限递归的枚举。
                let defaults: Vec<_> = matrix
                    .iter()
                    .filter(|r| r[0].is_none())
                    .map(|r| r[1..].to_vec())
                    .collect();
                let found = self.useful(&defaults, &query[1..], tail, depth + 1)?;
                return Ok(found.map(|mut witness| {
                    witness.insert(
                        0,
                        missing.map_or_else(
                            || "_".into(),
                            |(name, args)| display(ty, name, vec!["_".into(); args.len()]),
                        ),
                    );
                    witness
                }));
            }
            universe.unwrap().into_iter().collect()
        };
        for (name, fields) in constructors {
            let arity = fields.len();
            if (arity + 1).saturating_mul(matrix.len() + 1) > self.remaining {
                return Err(Limit);
            }
            let Some(candidate) = specialize(query, arity) else {
                continue;
            };
            let rows: Vec<_> = matrix
                .iter()
                .zip(&heads)
                .filter(|(_, h)| h.as_ref().is_none_or(|h| *h == name))
                .filter_map(|(r, _)| specialize(r, arity))
                .collect();
            let columns: Vec<_> = fields.iter().chain(tail.iter().copied()).collect();
            if let Some(mut witness) = self.useful(&rows, &candidate, &columns, depth + 1)? {
                let args = witness.drain(..arity).collect();
                witness.insert(0, display(ty, &name, args));
                return Ok(Some(witness));
            }
        }
        Ok(None)
    }
}

pub(crate) fn coverage(
    ty: &Ty,
    arms: &[MatchArm],
    variants: impl Fn(&Ty) -> Option<Variants>,
) -> (Option<String>, Vec<usize>) {
    coverage_of(
        ty,
        arms.iter().map(|a| (&a.pattern, a.guard.is_some())),
        variants,
    )
}

pub(crate) fn coverage_of<'a>(
    ty: &Ty,
    patterns: impl IntoIterator<Item = (&'a Pattern, bool)>,
    variants: impl Fn(&Ty) -> Option<Variants>,
) -> (Option<String>, Vec<usize>) {
    let mut search = Search {
        variants,
        remaining: BUDGET,
    };
    let mut matrix = Vec::new();
    let mut unreachable = Vec::new();
    let mut complete = false;
    for (index, (pattern, guarded)) in patterns.into_iter().enumerate() {
        let query = vec![cell(pattern)];
        if complete || matches!(search.useful(&matrix, &query, &[ty], 0), Ok(None)) {
            unreachable.push(index);
        } else if !guarded {
            complete = query[0].is_none();
            matrix.push(query);
        }
    }
    if complete {
        return (None, unreachable);
    }
    search.remaining = BUDGET;
    let missing = match search.useful(&matrix, &[None], &[ty], 0) {
        Ok(value) => value.and_then(|mut row| row.pop()),
        Err(_) => Some("_".into()), // 复杂度超限时不能声称已经覆盖所有情况。
    };
    (missing, unreachable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_ast::{ItemKind, StmtKind};

    fn named(name: &str) -> Ty {
        Ty::Named(name.into(), vec![])
    }

    fn variants(ty: &Ty) -> Option<Variants> {
        let Ty::Named(name, _) = ty else { return None };
        Some(match name.as_str() {
            "Color" => BTreeMap::from([("Red".into(), vec![]), ("Blue".into(), vec![])]),
            "Option" => BTreeMap::from([("Some".into(), vec![Ty::Bool]), ("none".into(), vec![])]),
            "Result" => BTreeMap::from([
                ("Ok".into(), vec![named("Option")]),
                ("Err".into(), vec![Ty::Int]),
            ]),
            "Bits" => BTreeMap::from([("Two".into(), vec![Ty::Bool, Ty::Bool])]),
            "List" => BTreeMap::from([
                ("Empty".into(), vec![]),
                ("Cons".into(), vec![Ty::Int, named("List")]),
            ]),
            _ => return None,
        })
    }

    fn check(ty: Ty, patterns: &[&str]) -> (Option<String>, Vec<usize>) {
        let mut source = String::from("fn f():\n    match x:\n");
        for pat in patterns {
            source.push_str(&format!("        case {pat}:\n            return\n"));
        }
        let m = velo_parser::parse(&source).unwrap();
        let ItemKind::Function(f) = &m.items[0].kind else {
            panic!()
        };
        let StmtKind::Match { arms, .. } = &f.body.statements[0].kind else {
            panic!()
        };
        coverage(&ty, arms, variants)
    }

    #[test]
    fn named_variants_report_an_actionable_missing_case() {
        assert_eq!(
            check(named("Color"), &["Color.Red"]),
            (Some("Color.Blue".into()), vec![])
        );
        assert_eq!(
            check(named("Color"), &["Color.Red", "Color.Blue", "_"]),
            (None, vec![2])
        );
    }

    #[test]
    fn guards_do_not_complete_a_constructor() {
        assert_eq!(
            check(Ty::Bool, &["true if enabled", "false"]),
            (Some("true".into()), vec![])
        );
        assert_eq!(
            check(Ty::Bool, &["true", "true if enabled", "false"]),
            (None, vec![1])
        );
    }

    #[test]
    fn nested_witness_in_option_and_result() {
        assert_eq!(
            check(named("Result"), &["Err(e)", "Ok(none)", "Ok(Some(true))"]),
            (Some("Ok(Some(false))".into()), vec![])
        );
        assert_eq!(
            check(named("Result"), &["Err(_)", "Ok(Some(x))", "Ok(none)"]),
            (None, vec![])
        );
    }

    #[test]
    fn product_patterns_must_cover_the_cartesian_product() {
        assert_eq!(
            check(named("Bits"), &["Bits.Two(true, _)", "Bits.Two(_, true)"]),
            (Some("Bits.Two(false, false)".into()), vec![])
        );
        assert_eq!(
            check(
                named("Bits"),
                &[
                    "Bits.Two(true, _)",
                    "Bits.Two(_, true)",
                    "Bits.Two(false, false)",
                    "_"
                ]
            ),
            (None, vec![3])
        );
    }

    #[test]
    fn unbounded_payload_requires_wildcard_or_binding() {
        assert_eq!(
            check(named("Result"), &["Ok(x)", "Err(0)"]),
            (Some("Err(_)".into()), vec![])
        );
        assert_eq!(
            check(Ty::Int, &["0x10", "16", "n", "0"]),
            (None, vec![1, 3])
        );
    }

    #[test]
    fn catches_redundant_nested_patterns() {
        assert_eq!(
            check(named("Option"), &["Some(x)", "Some(false)", "none", "_"]),
            (None, vec![1, 3])
        );
        assert_eq!(
            check(
                named("Option"),
                &["Some(true)", "Some(false)", "Some(x)", "none"]
            ),
            (None, vec![2])
        );
    }

    #[test]
    fn recursive_types_expand_only_when_a_pattern_inspects_them() {
        assert_eq!(
            check(named("List"), &["List.Empty", "List.Cons(_,List.Empty)"]),
            (Some("List.Cons(_, List.Cons(_, _))".into()), vec![])
        );
        assert_eq!(
            check(named("List"), &["List.Empty", "List.Cons(n,rest)"]),
            (None, vec![])
        );
    }
}
