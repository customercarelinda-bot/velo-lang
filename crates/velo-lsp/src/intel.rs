//! 基于解析结果、词法作用域和单态化后类型表的只读查询。所有查询内部使用
//! 合并包中的字节位置，仅在生成 LSP 响应时转换到文件内的 UTF-16 坐标。
mod decl;
mod game;
mod headers;
pub use headers::{declaration, implementation};
mod hints;
mod hover_detail;
pub use hints::inlay_hints;
mod members;
mod scope;
#[cfg(test)]
mod tests;

use crate::analysis::{File, Snapshot};
use decl::{Decl, Text};
use scope::Scope;
use std::collections::BTreeMap;
use tower_lsp::lsp_types::*;
use velo_ast::{Item, ItemKind, Name, Span};
use velo_sema::Ty;

fn text<'a>(s: &'a Snapshot, f: &'a File) -> Text<'a> {
    Text {
        base: f.base,
        source: &f.source,
        docs: &s.module.docs,
    }
}

fn items<'a>(s: &'a Snapshot, f: &'a File) -> impl Iterator<Item = &'a Item> {
    let range = f.base..f.base + f.source.len();
    s.module
        .items
        .iter()
        .filter(move |i| range.contains(&i.span.start))
}

fn declarations(s: &Snapshot, f: &File) -> Vec<Decl> {
    let view = text(s, f);
    let mut declarations: Vec<_> = items(s, f).filter_map(|i| view.declaration(i)).collect();
    let range = f.base..f.base + f.source.len();
    for m in s
        .module
        .macros
        .iter()
        .filter(|m| range.contains(&m.span.start))
    {
        let args = m
            .params
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        declarations.push(
            Decl::new(
                &m.name.text,
                format!("macro {}({args})", m.name.text),
                SymbolKind::FUNCTION,
            )
            .located(&m.name, m.span.clone()),
        );
    }
    declarations.sort_by_key(|d| d.span.start);
    declarations
}

pub fn symbols(s: &Snapshot) -> Vec<DocumentSymbol> {
    let file = s.file();
    declarations(s, file)
        .into_iter()
        .filter(|d| !d.span.is_empty())
        .map(|d| d.outline(file))
        .collect()
}

fn join(scope: &str, member: &str) -> String {
    if scope.is_empty() {
        member.into()
    } else {
        format!("{scope}.{member}")
    }
}

fn ident(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

// 点号两侧可以有空白。逆向读取接收者，不越过前面的表达式。
fn path_suffix(mut prefix: &str) -> String {
    let mut parts = Vec::new();
    loop {
        prefix = prefix.trim_end();
        let before = prefix.trim_end_matches(ident);
        if before.len() == prefix.len() {
            break;
        }
        parts.push(&prefix[before.len()..]);
        let Some(parent) = before.trim_end().strip_suffix('.') else {
            break;
        };
        prefix = parent;
    }
    parts.reverse();
    parts.join(".")
}

// 普通注释只存在于词法记号的间隙中。插值表达式则有自己的完整记号流。
fn is_code(s: &Snapshot, at: usize) -> bool {
    use velo_lexer::TokenKind as K;
    let file = s.file();
    let at = at.saturating_sub(file.base);
    let mut previous = 0;
    for token in velo_lexer::lex(&file.source).tokens {
        if token.span.start >= at {
            break;
        }
        if token.span.end > at || (token.span.end == at && token.kind == K::DocComment) {
            return !matches!(
                token.kind,
                K::String | K::RawString | K::Char | K::MultilineString | K::FText | K::DocComment
            );
        }
        previous = token.span.end;
    }
    file.source
        .get(previous..at)
        .is_some_and(|gap| !gap.rsplit('\n').next().unwrap_or("").contains('#'))
}

struct Query<'a> {
    s: &'a Snapshot,
    scope: Scope<'a>,
    current: Vec<Decl>,
    imports: BTreeMap<String, String>,
    word: Span,
}

impl<'a> Query<'a> {
    fn new(s: &'a Snapshot, at: usize) -> Self {
        let file = s.file();
        let mut imports = BTreeMap::new();
        let module = |path: &[Name]| {
            let raw = path
                .iter()
                .map(|n| n.text.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let here = join(&file.name, &raw);
            if path.first().is_some_and(|n| n.text == "super") {
                let parent = file.name.rsplit_once('.').map_or("", |(p, _)| p);
                raw.strip_prefix("super.")
                    .map_or_else(|| parent.into(), |tail| join(parent, tail))
            } else if s.files.iter().any(|f| f.name == here) {
                here
            } else {
                raw
            }
        };
        let siblings = || s.files.iter().filter(|f| f.name == file.name);
        for item in siblings().flat_map(|part| items(s, part)) {
            match &item.kind {
                ItemKind::Import { path, alias } => {
                    if let Some(alias) = alias.as_ref().or(path.last()) {
                        imports.insert(alias.text.clone(), module(path));
                    }
                }
                ItemKind::FromImport { path, names } => {
                    let owner = module(path);
                    if game::module(&owner) {
                        game::namespace_imports(
                            text(s, s.at(item.span.start)).cut(&item.span),
                            &mut imports,
                        );
                    }
                    for member in names {
                        let alias = member.alias.as_ref().unwrap_or(&member.name);
                        imports.insert(alias.text.clone(), join(&owner, &member.name.text));
                    }
                }
                _ => {}
            }
        }
        let offset = at.saturating_sub(file.base);
        let prefix = file.source.get(..offset).unwrap_or("");
        let suffix = file.source.get(offset..).unwrap_or("");
        let start = file.base + prefix.trim_end_matches(ident).len();
        let end = at + (suffix.len() - suffix.trim_start_matches(ident).len());
        // 补全用的语法树会将未完成的成员改为空格。末尾的点号可能已经
        // 超过块的最后一个记号，因此使用接收者末端作为作用域查询点。
        let scope_at = prefix
            .trim_end_matches(ident)
            .trim_end()
            .strip_suffix('.')
            .map_or(start, |p| file.base + p.trim_end().len());
        Self {
            s,
            scope: Scope::new(s, scope_at),
            current: siblings().flat_map(|part| declarations(s, part)).collect(),
            imports,
            word: start..end,
        }
    }

    fn input(&self) -> Text<'a> {
        text(self.s, self.s.file())
    }

    fn expand(&self, path: &str) -> String {
        let (head, tail) = path.split_once('.').unwrap_or((path, ""));
        let file = self.s.file();
        let base = if head == "super" {
            file.name.rsplit_once('.').map_or("", |(p, _)| p).to_owned()
        } else if let Some(id) = self.imports.get(head) {
            id.clone()
        } else if self.current.iter().any(|d| d.name == head) {
            join(&file.name, head)
        } else {
            head.to_owned()
        };
        if tail.is_empty() {
            base
        } else {
            join(&base, tail)
        }
    }

    fn before_word(&self) -> &'a str {
        self.input().cut(&(self.s.file().base..self.word.start))
    }

    fn module_import(&self) -> Option<String> {
        let line = self.before_word().rsplit('\n').next()?.trim_start();
        let mut tokens = line.split_whitespace();
        if tokens.next()? != "from" {
            return None;
        }
        let path = tokens.next()?;
        (tokens.next()? == "import").then(|| self.expand(path))
    }

    fn accessible(&self) -> Vec<Decl> {
        let mut names: BTreeMap<_, _> = self
            .current
            .iter()
            .filter(|d| d.target.is_none())
            .cloned()
            .map(|d| (d.name.clone(), d))
            .collect();
        // @game supplies dozens of imports. Build a module's declaration index
        // once per request, even if several names are imported from it.
        let mut modules: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
        for (alias, target) in &self.imports {
            let (owner, name) = target.rsplit_once('.').unwrap_or(("", target));
            let exports = modules.entry(owner).or_insert_with(|| {
                self.exports(owner)
                    .into_iter()
                    .map(|d| (d.name.clone(), d))
                    .collect()
            });
            let mut d = exports.get(name).cloned().unwrap_or_else(|| {
                Decl::new(alias, format!("import {target}"), SymbolKind::MODULE)
            });
            d.name = alias.clone();
            names.insert(alias.clone(), d);
        }
        if self.imports.values().any(|path| game::module(path)) {
            for d in game::namespaces() {
                names.entry(d.name.clone()).or_insert(d);
            }
        }
        names.extend(self.scope.vars.clone());
        names.into_values().collect()
    }

    fn candidates(&self) -> Option<Vec<Decl>> {
        if let Some(prefix) = self.before_word().trim_end().strip_suffix('.') {
            return Some(self.members(prefix.trim_end()));
        }
        self.module_import().map(|module| {
            let mut entries = self.exports(&module);
            if game::module(&module) {
                entries.extend(game::namespaces());
            }
            entries
        })
    }

    fn resolve(&self) -> Option<Decl> {
        let name = self.input().cut(&self.word);
        if name.is_empty() {
            return None;
        }
        if name == "game" && self.before_word().rsplit('\n').next() == Some("@") {
            return Some(game::entry());
        }
        if let Some(members) = self.candidates() {
            if let Some(decl) = members.into_iter().find(|d| d.name == name) {
                return Some(decl);
            }
            if self.module_import().is_some() {
                return self.imports.get(name).and_then(|path| self.imported(path));
            }
            return None;
        }
        if let Some(local) = self.scope.vars.get(name) {
            return Some(local.clone());
        }
        for d in &self.current {
            if let Some(child) = d
                .children
                .iter()
                .find(|c| c.selection.contains(&self.word.start))
            {
                return Some(child.clone());
            }
        }
        if let Some(path) = self.imports.get(name) {
            return self.imported(path);
        }
        self.current
            .iter()
            .find(|d| d.name == name)
            .cloned()
            .or_else(|| {
                // Prefer real source ranges for hover and go-to-definition.
                if let Some(module) = velo_ast::implicit_module(name) {
                    return self.imported(&join(module, name));
                }
                members::PRELUDE.get(name).cloned()
            })
    }

    fn signature(&self, decl: &Decl) -> String {
        // 同一泛型函数的不同调用可能有不同返回值。选包含本次名称的最小调用，
        // 且光标必须在 callee 上，不能把实参的类型误认为调用结果。
        if matches!(decl.kind, SymbolKind::FUNCTION | SymbolKind::METHOD) {
            if let Some(inst) = self.scope.instance {
                let result = inst
                    .calls
                    .keys()
                    .filter(|&&key| {
                        let (start, end) = self.s.source_bounds(key);
                        start <= self.word.start
                            && end > self.word.end
                            && !self.input().cut(&(start..self.word.start)).contains('(')
                    })
                    .min_by_key(|&&(start, end)| end - start)
                    .and_then(|key| inst.expressions.get(key));
                if let Some(ty) = result.filter(|t| t.concrete()) {
                    if !decl.detail.ends_with(&format!(" -> {ty}")) {
                        return format!("{}\n→ {ty}", decl.detail);
                    }
                }
            }
        }
        decl.detail.clone()
    }
}

pub fn completion(s: &Snapshot, at: usize) -> Vec<CompletionItem> {
    if let Some(paths) = headers::completion(s, at) {
        return paths;
    }
    if !is_code(s, at) {
        return vec![];
    }
    let q = Query::new(s, at);
    if let Some(options) = game::directive(&q) {
        return options;
    }
    let mut items = BTreeMap::new();
    let names = q.candidates().unwrap_or_else(|| {
        for keyword in crate::keyword_completions() {
            items.insert(keyword.label.clone(), keyword);
        }
        for name in [
            "Int", "UInt", "Float", "Bool", "Char", "String", "Unit", "Vec", "Map", "Slice",
            "Option", "Result", "i64", "u64", "f64", "str", "bool", "char",
        ] {
            let d = Decl::new(name, format!("type {name}"), SymbolKind::CLASS);
            items.insert(name.into(), d.completion());
        }
        items.insert(
            "std".into(),
            Decl::new("std", "std", SymbolKind::MODULE).completion(),
        );
        for (name, decl) in members::PRELUDE.iter() {
            items.insert(name.clone(), decl.completion());
        }
        q.accessible()
    });
    for d in names {
        items.insert(d.name.clone(), d.completion());
    }
    items.into_values().collect()
}

pub fn definition(s: &Snapshot, at: usize) -> Option<Location> {
    if let Some((_, target)) = s.includes.iter().find(|(span, _)| span.contains(&at)) {
        return Some(Location::new(target.clone(), Range::default()));
    }
    if !is_code(s, at) {
        return None;
    }
    let q = Query::new(s, at);
    let d = q.resolve()?;
    if d.kind == SymbolKind::MODULE {
        let name = q.input().cut(&q.word);
        let module = if let Some(prefix) = q.before_word().trim_end().strip_suffix('.') {
            q.expand(&join(&path_suffix(prefix), name))
        } else {
            q.expand(name)
        };
        if let Some(f) = s.files.iter().find(|f| f.name == module) {
            return Some(Location::new(f.uri.clone(), f.range(f.base..f.base)));
        }
    }
    if d.selection.is_empty() {
        return None;
    }
    let file = s.at(d.selection.start);
    Some(Location::new(file.uri.clone(), file.range(d.selection)))
}

pub fn hover(s: &Snapshot, at: usize) -> Option<Hover> {
    if !is_code(s, at) {
        return None;
    }
    let q = Query::new(s, at);
    let decl = q.resolve();
    let (signature, doc) = if let Some(d) = &decl {
        (q.signature(d), d.doc.as_str())
    } else {
        let ty = s.source_value(&q.scope.instance?.expressions, &q.word)?;
        if !ty.concrete() {
            return None;
        }
        (ty.to_string(), "")
    };
    let mut value = format!("~~~velo\n{signature}\n~~~");
    if let Some(d) = decl.as_ref() {
        hover_detail::append(&q, d, &mut value);
    }
    if !doc.is_empty() {
        value.push_str("\n\n");
        value.push_str(doc);
    }
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(s.file().range(q.word)),
    })
}
