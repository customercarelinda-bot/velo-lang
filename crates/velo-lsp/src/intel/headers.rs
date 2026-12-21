//! 头文件查询遵循解析器的搜索次序和语义链接器建立的符号配对。
use super::*;
use crate::analysis::{path_uri, same_path};
use std::path::{Path, PathBuf};

fn pair(s: &Snapshot, at: usize) -> Option<&(Span, Span)> {
    if s.links.is_empty() || !is_code(s, at) {
        return None;
    }
    let q = Query::new(s, at);
    s.links.get(&q.word.start).or_else(|| {
        let d = q.resolve()?;
        if d.selection.is_empty() {
            return None;
        }
        s.links.get(&d.selection.start)
    })
}

fn location(s: &Snapshot, span: &Span) -> Location {
    let file = s.at(span.start);
    Location::new(file.uri.clone(), file.range(span.clone()))
}

pub fn declaration(s: &Snapshot, at: usize) -> Option<Location> {
    if s.includes.iter().any(|(span, _)| span.contains(&at)) {
        return definition(s, at);
    }
    pair(s, at)
        .map(|(declaration, _)| location(s, declaration))
        .or_else(|| definition(s, at))
}

pub fn implementation(s: &Snapshot, at: usize) -> Option<Location> {
    if let Some((_, uri)) = s.includes.iter().find(|(span, _)| span.contains(&at)) {
        // 同一头文件的符号也可能由多个文件分别实现，此时不能猜测目标。
        let mut files = s
            .links
            .values()
            .filter(|(decl, _)| s.at(decl.start).uri == *uri)
            .map(|(_, def)| &s.at(def.start).uri);
        let file = files.next()?;
        return files
            .all(|f| f == file)
            .then(|| Location::new(file.clone(), Range::default()));
    }
    pair(s, at).map(|(_, implementation)| location(s, implementation))
}

/// 返回当前目录的一个层级，合并磁盘与尚未创建文件的编辑器缓冲区。
fn children(dir: &Path, open: &[PathBuf], mut add: impl FnMut(&str, bool)) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let path = entry.path();
            if path.is_dir() {
                add(&name, true);
            } else if name.ends_with(".vlh") && path.is_file() {
                add(&name, false);
            }
        }
    }
    let Some(folder) = path_uri(dir).and_then(|u| u.to_file_path().ok()) else {
        return;
    };
    for file in open {
        if let Some(child) = file
            .ancestors()
            .find(|p| p.parent().is_some_and(|d| same_path(d, &folder)))
        {
            if let Some(name) = child.file_name().and_then(|n| n.to_str()) {
                add(name, child != file);
            }
        }
    }
}

pub(super) fn completion(s: &Snapshot, at: usize) -> Option<Vec<CompletionItem>> {
    let file = s.file();
    let offset = at.checked_sub(file.base)?;
    let before = file.source.get(..offset)?.rsplit('\n').next()?.trim_start();
    let directive = before.strip_prefix("include")?.trim_start();
    let (local, closer, path) = match directive.chars().next()? {
        '"' => (true, '"', &directive[1..]),
        '<' => (false, '>', &directive[1..]),
        _ => return None,
    };
    if path.contains(closer) || !is_code(s, at - before.len()) {
        return Some(vec![]);
    }
    let (directory, partial) = path.split_at(path.rfind(['/', '\\']).map_or(0, |i| i + 1));
    let suffix = file.source[offset..].split(['\r', '\n']).next()?;
    let tail = suffix.split(closer).next()?;
    let rest = tail.split(['/', '\\']).next()?;
    // 使用实际的 UTF-16 编辑区间，光标位于已有文件名中间时也不会残留后缀。
    let range = file.range(at - partial.len()..at + rest.len());
    let mut items = BTreeMap::new();
    let source_path = file.uri.to_file_path().ok();
    let current = source_path
        .as_deref()
        .and_then(Path::parent)
        .filter(|_| local);
    let dirs = current
        .into_iter()
        .chain(s.include_dirs.iter().map(PathBuf::as_path));
    let directory = directory.replace('\\', "/");
    if !local && Path::new(&directory).is_absolute() {
        return Some(vec![]);
    }
    let partial = partial.to_lowercase();
    for base in dirs {
        let folder = base.join(&directory);
        children(&folder, &s.open_headers, |name, is_dir| {
            if !name.to_lowercase().starts_with(&partial) {
                return;
            }
            let mut new_text = name.to_owned();
            if is_dir && tail == rest {
                new_text.push('/');
            } else if !is_dir && !suffix.contains(closer) {
                new_text.push(closer);
            }
            let label = if is_dir {
                format!("{name}/")
            } else {
                name.to_owned()
            };
            items
                .entry(label.clone())
                .or_insert_with(|| CompletionItem {
                    label,
                    kind: Some(if is_dir {
                        CompletionItemKind::FOLDER
                    } else {
                        CompletionItemKind::FILE
                    }),
                    detail: Some(folder.join(name).display().to_string()),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
                    ..Default::default()
                });
        });
    }
    Some(items.into_values().collect())
}

#[cfg(test)]
mod tests;
