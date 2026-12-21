//! 用活动文件的副本建立翻译单元，原始语法树保留供补全、大纲和跨文件定位。
use super::*;
use std::collections::BTreeMap;
use velo_cli::includes;
use velo_sema::{headers, macros, original_span};

pub(super) fn analyze(
    s: &mut Snapshot,
    mut modules: Vec<(usize, String)>,
    db: &velo_db::VeloDb,
    completion: Option<usize>,
) {
    let entry = source_path(&s.files[0].uri);
    if !includes::needs_impl(&s.module)
        && s.module.macros.is_empty()
        && s.module.items.iter().all(|i| i.attrs.derives.is_empty())
    {
        // For a transient member edit only the enclosing function's expression
        // types are needed. Never publish this partial snapshot as diagnostics.
        if let Some(byte) = completion {
            let file = s.file();
            let at = file.base
                + member_edit(&file.source, byte)
                    .map(|edit| file.source[..edit.start].trim_end().len())
                    .unwrap_or(byte);
            if let Some(name) = s.module.items.iter().find_map(|item| {
                let velo_ast::ItemKind::Function(f) = &item.kind else {
                    return None;
                };
                let sig = &f.signature;
                if !sig.generics.is_empty() || !(f.body.span.start..=f.body.span.end).contains(&at)
                {
                    return None;
                }
                let owner = &s.file().name;
                Some(if owner.is_empty() {
                    sig.name.text.clone()
                } else {
                    format!("{owner}.{}", sig.name.text)
                })
            }) {
                s.analysis = db.typecheck_fn(&entry, &s.module, &modules, &name).analysis;
                return;
            }
        }
        s.analysis = db.check_package(&entry, &s.module, &modules).analysis;
        return;
    }
    let mut units: BTreeMap<String, Module> = BTreeMap::new();
    for item in &s.module.items {
        let unit = units.entry(s.at(item.span.start).name.clone()).or_default();
        unit.items.push(item.clone());
    }
    for m in &s.module.macros {
        let unit = units.entry(s.at(m.span.start).name.clone()).or_default();
        unit.macros.push(m.clone());
    }
    let mut origins = Vec::new();
    let mut next = s.module.span.end + 1;
    let mut combined = Module::default();
    for (name, mut unit) in units {
        if !unit.macros.is_empty() || unit.items.iter().any(|i| !i.attrs.derives.is_empty()) {
            let start = next;
            let mut errors = macros::expand_at(&mut unit, &mut next, &mut origins);
            if !errors.is_empty() {
                for d in &mut errors {
                    d.span = original_span(&origins, &d.span);
                }
                s.syntax.extend(errors);
                continue;
            }
            if next != start {
                modules.push((start, name));
            }
        }
        if includes::needs_impl(&unit) {
            let mut errors = headers::link_with_pairs(&mut unit, |decl, implementation| {
                let pair = (
                    original_span(&origins, &decl.span),
                    original_span(&origins, &implementation.span),
                );
                s.links.insert(pair.0.start, pair.clone());
                s.links.insert(pair.1.start, pair);
            });
            for d in &mut errors {
                d.span = original_span(&origins, &d.span);
            }
            s.syntax.extend(errors);
        }
        combined.items.extend(unit.items);
    }
    combined.span = 0..next - 1;
    s.analysis = db.check_package(&entry, &combined, &modules).analysis;
    if origins.is_empty() {
        return;
    }
    for d in &mut s.analysis.diagnostics {
        d.span = original_span(&origins, &d.span);
    }
    // 虚拟地址映射可能很多，展示类型和引用次数时按精确区间查表。
    s.origins = origins
        .into_iter()
        .map(|(v, r)| ((v.start, v.end), (r.start, r.end)))
        .collect();
}
