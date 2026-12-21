//! 仅消费本次语义分析的结果。未实例化的泛型和未折叠的调用均不猜测值。
use super::*;
use std::collections::BTreeSet;
use velo_ast::{ExprKind, GenericParam};
use velo_sema::ConstValue;

// 编译期查找表可能有上百万项。限制展开深度、宽度和字符串长度。
fn preview(value: &ConstValue, depth: usize) -> String {
    use ConstValue as V;
    match value {
        V::Int(v) => v.to_string(),
        V::UInt(v) => v.to_string(),
        V::Float(v) => format!("{v:?}"),
        V::Bool(v) => v.to_string(),
        V::Char(v) => format!("{v:?}"),
        V::String(s) => {
            let mut chars = s.chars();
            let mut prefix: String = chars.by_ref().take(48).collect();
            if chars.next().is_some() {
                prefix.push('…');
            }
            format!("{prefix:?}")
        }
        V::Array(_, values) | V::Struct(_, values) => {
            if depth == 0 {
                return "…".into();
            }
            let mut parts: Vec<_> = values
                .iter()
                .take(4)
                .map(|v| preview(v, depth - 1))
                .collect();
            if values.len() > parts.len() {
                parts.push(format!("… 共 {} 项", values.len()));
            }
            let inner = parts.join(", ");
            if let V::Struct(ty, _) = value {
                format!("{ty}({inner})")
            } else {
                format!("[{inner}]")
            }
        }
        V::Unit => "()".into(),
        V::None => "none".into(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Type,
    Dimension,
    Arguments,
    Result,
}

struct Hints<'a> {
    file: &'a File,
    range: Range,
    // 同一源码处可能有多个单态化实例，不能任取其中之一。
    entries: BTreeMap<(Position, Kind), BTreeSet<String>>,
}

impl Hints<'_> {
    fn push(&mut self, at: usize, kind: Kind, value: String) {
        let position = self.file.range(at..at).start;
        if (self.range.start..=self.range.end).contains(&position) {
            self.entries
                .entry((position, kind))
                .or_default()
                .insert(value);
        }
    }

    fn folded(&mut self, span: &Span, value: &ConstValue) {
        if span.start < self.file.base || span.end > self.file.base + self.file.source.len() {
            return;
        }
        let source = &self.file.source;
        let Some(expr) = source.get(span.start - self.file.base..span.end - self.file.base) else {
            return;
        };
        // 块的 DEDENT 可以落在下一条语句之前。
        let end = span.start + expr.trim_end().len();
        self.push(end, Kind::Result, preview(value, 2));
    }

    fn dimensions<'a>(&mut self, params: impl Iterator<Item = &'a GenericParam>, args: &[Ty]) {
        for (param, ty) in params.zip(args) {
            if let Ty::Const(n) = ty {
                self.push(param.span.end, Kind::Dimension, n.to_string());
            }
        }
    }

    fn finish(self) -> Vec<InlayHint> {
        self.entries
            .into_iter()
            .filter_map(|((position, kind), values)| {
                let (label, tip) = if values.len() > 1 {
                    // 同一泛型函数体内的局部变量没有唯一静态显示类型。
                    if kind != Kind::Dimension {
                        return None;
                    }
                    let mut choices: Vec<_> = values.iter().take(6).cloned().collect();
                    if values.len() > choices.len() {
                        choices.push("…".into());
                    }
                    (
                        format!(" ∈ {{{}}}", choices.join(", ")),
                        "已实例化的常量泛型值",
                    )
                } else {
                    let value = values.into_iter().next()?;
                    match kind {
                        Kind::Type => (format!(": {value}"), "推导出的静态类型"),
                        Kind::Dimension => (format!(" = {value}"), "已实例化的常量泛型值"),
                        Kind::Arguments => (format!(" [{value}]"), "本次调用的常量泛型实参"),
                        Kind::Result => (format!(" = {value}"), "编译期求值结果"),
                    }
                };
                Some(InlayHint {
                    position,
                    label: InlayHintLabel::String(label),
                    kind: (kind == Kind::Type).then_some(InlayHintKind::TYPE),
                    text_edits: None,
                    tooltip: Some(InlayHintTooltip::String(tip.into())),
                    padding_left: None,
                    padding_right: None,
                    data: None,
                })
            })
            .collect()
    }
}

pub fn inlay_hints(s: &Snapshot, range: Range) -> Vec<InlayHint> {
    let file = s.file();
    let view = text(s, file);
    let bounds = file.base..file.base + file.source.len();
    let mut hints = Hints {
        file,
        range,
        entries: BTreeMap::new(),
    };
    let mut fields = BTreeMap::new();
    let mut parameters = BTreeMap::new();
    for item in items(s, file) {
        match &item.kind {
            ItemKind::Global { name, value, .. }
                if !matches!(&value.kind, ExprKind::Literal(_)) =>
            {
                if let Some(v) = s.analysis.constants.get(&join(&file.name, &name.text)) {
                    hints.folded(&value.span, v);
                }
            }
            ItemKind::Struct { header, .. } | ItemKind::Class { header, .. }
                if header.generics.iter().any(|p| p.is_const) =>
            {
                fields.insert(join(&file.name, &header.name.text), &header.generics);
            }
            ItemKind::Function(f) => {
                let sig = &f.signature;
                parameters.insert(sig.span.start, (&[][..], &sig.generics));
            }
            ItemKind::Impl {
                generics, methods, ..
            } => {
                for method in methods {
                    let sig = &method.function.signature;
                    parameters.insert(sig.span.start, (&generics[..], &sig.generics));
                }
            }
            _ => {}
        }
    }
    for layout in s.analysis.layouts.values() {
        if let Ty::Named(name, args) = &layout.ty {
            if let Some(params) = fields.get(name) {
                hints.dimensions(params.iter(), args);
            }
        }
    }
    for inst in s.analysis.instances.values() {
        let start = s.source_span(&inst.span).start;
        if !bounds.contains(&start) {
            continue;
        }
        if let Some((owner, params)) = parameters.get(&start) {
            hints.dimensions(owner.iter().chain(params.iter()), &inst.args);
        }
        for local in &inst.locals {
            let name = &local.name;
            let span = s.source_span(&name.span);
            if !local.ty.concrete()
                || matches!(name.text.as_str(), "_" | "self")
                || !bounds.contains(&span.start)
                || view.cut(&span) != name.text
            {
                continue;
            }
            // 不重复参数、局部变量等已有的类型标注。模式末端的冒号开启下一行的块。
            let rest = view.cut(&(span.end..bounds.end));
            let line = rest.split('\n').next().unwrap_or_default().trim_start();
            if line.strip_prefix(':').is_some_and(|s| {
                let s = s.trim_start();
                !s.is_empty() && !s.starts_with('#')
            }) {
                continue;
            }
            hints.push(span.end, Kind::Type, local.ty.to_string());
        }
        for (&key, plan) in &inst.plans {
            if let Some(value) = &plan.folded {
                let (start, end) = s.source_bounds(key);
                hints.folded(&(start..end), value);
            }
        }
        for (&key, symbol) in &inst.calls {
            let (start, end) = s.source_bounds(key);
            if !bounds.contains(&start) || end > bounds.end {
                continue;
            }
            if let Some(target) = s.analysis.instances.get(symbol) {
                let args: Vec<_> = target
                    .substitutions
                    .iter()
                    .filter_map(|(k, ty)| {
                        let Ty::Const(n) = ty else { return None };
                        Some(format!("{} = {n}", k.strip_prefix('#')?))
                    })
                    .collect();
                if !args.is_empty() {
                    hints.push(end, Kind::Arguments, args.join(", "));
                }
            }
        }
    }
    hints.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(src: &str) -> Snapshot {
        let s = Snapshot::single(src);
        assert!(s.syntax.is_empty(), "{:?}", s.syntax);
        assert!(
            s.analysis.diagnostics.is_empty(),
            "{:?}",
            s.analysis.diagnostics
        );
        s
    }

    fn labels(s: &Snapshot) -> Vec<(Position, String)> {
        let file = s.file();
        inlay_hints(s, file.range(file.base..file.base + file.source.len()))
            .into_iter()
            .map(|hint| {
                assert!(hint.text_edits.is_none());
                let InlayHintLabel::String(label) = hint.label else {
                    panic!()
                };
                (hint.position, label)
            })
            .collect()
    }

    fn markdown(s: &Snapshot, word: &str) -> String {
        let start = s.file().source.rfind(word).unwrap() + s.file().base;
        let HoverContents::Markup(content) = hover(s, start).unwrap().contents else {
            panic!()
        };
        content.value
    }

    #[test]
    fn inferred_types_respect_ranges_ascriptions_and_writes() {
        let s = checked(
            "fn main():\n    let arr = Vec.new()\n    arr.push(42)\n    let n: Int = 5\n    var a, b = 1, 2\n    a, b = b, a\n",
        );
        assert_eq!(
            labels(&s),
            vec![
                (Position::new(1, 11), ": Vec[Int]".into()),
                (Position::new(4, 9), ": Int".into()),
                (Position::new(4, 12), ": Int".into()),
            ]
        );
        let sub = Range::new(Position::new(4, 10), Position::new(4, 16));
        let hints = inlay_hints(&s, sub);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].kind, Some(InlayHintKind::TYPE));
    }

    #[test]
    fn ctfe_block_global_and_expression_use_semantic_values_and_utf16() {
        let s = checked(
            "const X: Int = 12 * 3\ncomptime fn twice(x: Int) -> Int:\n    return x + x\nfn main():\n    let a = comptime:\n        return X + 6\n    let b = (\"🌍\", twice(4))\n",
        );
        let hints = labels(&s);
        for (line, col, value) in [(0, 21, " = 36"), (5, 20, " = 42"), (6, 27, " = 8")] {
            assert!(
                hints.contains(&(Position::new(line, col), value.into())),
                "{hints:?}"
            );
        }
    }

    #[test]
    fn constant_generics_appear_at_inferred_calls_and_in_record_layouts() {
        let s = checked(
            "struct Row[const N: usize]:\n    items: Array[Int, N]\nfn size[const N: usize](x: Row[N]) -> Int:\n    return N\nfn main():\n    let row = Row[3]([1, 2, 3])\n    print(size(row))\n",
        );
        let hints = labels(&s);
        for value in [": Row[3]", " = 3", " [N = 3]"] {
            assert!(hints.iter().any(|(_, label)| label == value), "{hints:?}");
        }
        let text = markdown(&s, "row");
        assert!(
            text.contains("sizeof(Row[3]) = 24") && text.contains("Stack ABI"),
            "{text}"
        );
    }

    #[test]
    fn hover_distinguishes_layout_escape_markers_and_actual_inlining() {
        let s = checked(
            "struct Point:\n    flag: Bool\n    value: Int\n\n@inline(always)\nfn twice(x: Int) -> Int:\n    return x * 2\n\nfn main():\n    let p = Point(true, 7)\n    let n = comptime:\n        return 6 * 7\n    print(twice(n))\n",
        );
        let text = markdown(&s, "Point");
        assert!(
            text.contains("sizeof(Point) = 16") && text.contains("alignof(Point) = 8"),
            "{text}"
        );
        assert!(markdown(&s, "p =").contains("栈分配候选"));
        assert!(s.inline_preview.get().is_none());
        let text = markdown(&s, "twice");
        assert!(
            text.contains("@inline(always)") && text.contains("已内联 1/1"),
            "{text}"
        );
        let hints = labels(&s);
        for label in [": Point", ": Int", " = 42"] {
            assert!(hints.iter().any(|(_, value)| value == label), "{hints:?}");
        }
    }

    #[test]
    fn never_inline_is_not_reported_as_applied() {
        let s = checked(
            "@inline(never)\nfn twice(x: Int) -> Int:\n    return x * 2\nfn main():\n    print(twice(10))\n",
        );
        let text = markdown(&s, "twice");
        assert!(
            text.contains("@inline(never)") && text.contains("已内联 0/1"),
            "{text}"
        );
    }

    #[test]
    fn different_instantiations_do_not_leak_types_into_the_template() {
        let s = checked(
            "fn identity[T](x: T) -> T:\n    let value = x\n    return value\nfn main():\n    let flag = identity(true)\n    let count = identity(2)\n",
        );
        assert_eq!(
            labels(&s),
            vec![
                (Position::new(4, 12), ": Bool".into()),
                (Position::new(5, 13), ": Int".into()),
            ]
        );
    }

    #[test]
    fn no_values_guessed_for_unresolved_or_runtime_calls() {
        let s = Snapshot::single("fn main():\n    let x = unknown()\n");
        assert!(labels(&s).is_empty());
        let s = checked(
            "fn twice(x: Int) -> Int:\n    return x + x\nfn main():\n    let n = twice(20)\n",
        );
        assert_eq!(labels(&s), vec![(Position::new(3, 9), ": Int".into())]);
    }

    #[test]
    fn large_compile_time_tables_have_a_bounded_preview() {
        let s = checked(include_str!("../../../../examples/stage13/ctfe.vl"));
        let labels = labels(&s);
        assert!(
            labels
                .iter()
                .any(|(_, v)| v.contains("共 256 项") && v.len() < 90),
            "{labels:?}"
        );
        assert!(labels.iter().any(|(_, v)| v == " = 108"), "{labels:?}");
    }

    #[test]
    fn multiple_sizes_are_summarized_at_the_template_but_selected_at_uses() {
        let s = checked(
            "struct Row[const N: usize]:\n    items: Array[Int, N]\nfn size[const N: usize](x: Row[N]) -> Int:\n    return N\nfn main():\n    let a = Row[2]([0, 1])\n    let b = Row[3]([1, 2, 3])\n    print(size(a))\n    print(size(b))\n",
        );
        let hints = labels(&s);
        assert_eq!(
            hints.iter().filter(|(_, v)| v.contains("∈ {2, 3}")).count(),
            2,
            "{hints:?}"
        );
        let text = markdown(&s, "Row[2]");
        assert!(
            text.contains("sizeof(Row[2]) = 16") && !text.contains("Row[3]"),
            "{text}"
        );
    }

    #[test]
    fn header_attributes_reach_implementation_and_hints_stay_with_their_file() {
        use crate::analysis::{Cache, Inputs};
        use std::sync::Arc;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/header_demo")
            .canonicalize()
            .unwrap();
        let uri = |file: &str| Url::from_file_path(root.join(file)).unwrap();
        let main = uri("src/main.vl");
        let header = uri("include/geometry.vlh");
        let implementation = uri("src/geometry.vl");
        let mut inputs = Inputs {
            uri: main.clone(), cache: Cache::default(),
            open: [
                (main, Arc::new("include <geometry.vlh>\nfn main():\n    print(twice(4))\n".into())),
                (header, Arc::new("@inline(always)\nfn twice(n: Int) -> Int\n".into())),
                (implementation.clone(), Arc::new("include <geometry.vlh>\nfn twice(n: Int) -> Int:\n    let result = n + n\n    return result\n".into())),
            ].into(),
        };
        let entry = inputs.build(None);
        assert!(entry.syntax.is_empty(), "{:?}", entry.syntax);
        assert!(labels(&entry).is_empty());
        let text = markdown(&entry, "twice");
        assert!(
            text.contains("@inline(always)") && text.contains("已内联 1/1"),
            "{text}"
        );
        inputs.uri = implementation;
        let source = inputs.build(None);
        assert_eq!(
            labels(&source),
            vec![(Position::new(2, 14), ": Int".into())]
        );
        assert!(markdown(&source, "twice").contains("@inline(always)"));
    }
}
