//! Edit only the requested dependency, preserving comments and other keys.
use super::{Dependency, Options, module_name, resolve_graph};
use std::{fs, path::Path};
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

fn change(
    root: &Path,
    name: &str,
    dep: Option<Dependency>,
    options: Options,
) -> Result<usize, String> {
    module_name(name)?;
    let path = root.join("velo.toml");
    let src = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut doc = src
        .parse::<DocumentMut>()
        .map_err(|e| format!("velo.toml: {e}"))?;
    if !doc.contains_key("dependencies") {
        doc["dependencies"] = Item::Table(Table::new())
    }
    let deps = doc["dependencies"]
        .as_table_like_mut()
        .ok_or("expected [dependencies] table")?;
    if let Some(dep) = dep {
        let mut detail = InlineTable::new();
        for (key, value) in [
            ("version", dep.version),
            ("registry", dep.registry),
            ("path", dep.path),
            ("git", dep.git),
            ("branch", dep.branch),
            ("tag", dep.tag),
            ("rev", dep.rev),
        ] {
            if let Some(v) = value {
                detail.insert(key, Value::from(v));
            }
        }
        let value = if detail.len() == 1 && detail.contains_key("version") {
            detail.remove("version").unwrap()
        } else {
            Value::InlineTable(detail)
        };
        deps.insert(name, Item::Value(value));
    } else if deps.remove(name).is_none() {
        return Err(format!("unknown dependency: {name}"));
    }
    let graph = resolve_graph(root, options, true, Some(&doc.to_string()))?;
    Ok(graph.len())
}

pub fn add(root: &Path, name: &str, dep: Dependency, options: Options) -> Result<usize, String> {
    change(root, name, Some(dep), options)
}
pub fn remove(root: &Path, name: &str, options: Options) -> Result<usize, String> {
    change(root, name, None, options)
}
