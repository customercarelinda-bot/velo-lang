//! 按导入图加载标准库，模块源文本随编译器发布。每个文件拥有独立字节区间。
use std::collections::BTreeSet;
use velo_ast::{Diagnostic, ItemKind, Module};
include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));

pub static IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stdlib.vlib"));

pub fn precompiled(name: &str) -> Option<Module> {
    let bytes = IMAGE.get(byte_range(name)?)?;
    bincode::deserialize(bytes).ok()
}

pub fn source(name: &str) -> Option<&'static str> {
    SOURCES.iter().find_map(|(n, s)| (*n == name).then_some(*s))
}

fn imports(module: &Module, pending: &mut BTreeSet<String>) {
    pending.extend(module.std_modules.iter().cloned());
    for item in &module.items {
        for derive in &item.attrs.derives {
            match derive.as_str() {
                "Json" => {
                    pending.insert("std.json".into());
                }
                "Save" => {
                    pending.insert("std.save".into());
                }
                _ => {}
            }
        }
        let path = match &item.kind {
            ItemKind::Import { path, .. } if path.len() == 1 && path[0].text == "std" => {
                pending.extend(SOURCES.iter().map(|(name, _)| name.to_string()));
                continue;
            }
            ItemKind::Import { path, .. } => path,
            ItemKind::FromImport { path, names } => {
                if path.len() == 1 && path[0].text == "std" {
                    for m in names {
                        pending.insert(format!("std.{}", m.name.text));
                    }
                }
                path
            }
            _ => continue,
        };
        if path.len() > 1 && path[0].text == "std" {
            pending.insert(
                path.iter()
                    .map(|n| n.text.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            );
        }
    }
}
pub fn extend(
    module: &mut Module,
    modules: &mut Vec<(usize, String)>,
    pending: BTreeSet<String>,
) -> Vec<Diagnostic> {
    extend_with(module, modules, pending, precompiled)
}

pub fn extend_with(
    module: &mut Module,
    modules: &mut Vec<(usize, String)>,
    mut pending: BTreeSet<String>,
    mut load: impl FnMut(&str) -> Option<Module>,
) -> Vec<Diagnostic> {
    imports(module, &mut pending);
    let mut errors = vec![];
    while let Some(name) = pending.pop_first() {
        if modules.iter().any(|(_, n)| *n == name) {
            continue;
        }
        let Some(text) = source(&name) else { continue };
        let start = module.span.end + 1;
        let part = if let Some(mut m) = load(&name) {
            velo_ast::map_spans(&mut m, |span| *span = start + span.start..start + span.end);
            m
        } else {
            let parsed = velo_parser::parse_at(text, start);
            errors.extend(parsed.diagnostics);
            parsed.module
        };
        modules.push((start, name));
        imports(&part, &mut pending);
        module.span.end = start + text.len();
        module.items.extend(part.items);
        module.docs.extend(part.docs);
    }
    errors
}
