use crate::{Fingerprint, VeloDb, storage::fingerprint};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Instant,
};
use velo_ast::{Block, Function, Item, ItemKind, Method, Module, map_spans};
use velo_parser::ParseResult;

/// An immutable revision. Older requests can finish concurrently with later edits.
#[derive(Clone)]
pub struct FileId(pub(crate) Arc<Revision>);

pub(crate) struct Revision {
    path: PathBuf,
    text: String,
    key: Fingerprint,
    header: bool,
    parse: OnceLock<ParseResult>,
    symbols: OnceLock<FileSymbols>,
    previous_interface: Option<Fingerprint>,
    interface: OnceLock<Fingerprint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSymbols {
    pub names: Vec<String>,
    pub interface: Fingerprint,
}

fn declaration(f: &Function, comptime: bool) -> Function {
    Function {
        signature: f.signature.clone(),
        test: f.test,
        external: f.external.clone(),
        span: 0..0,
        body: if comptime {
            f.body.clone()
        } else {
            Block {
                statements: vec![],
                span: 0..0,
            }
        },
    }
}

// Construct the interface without copying every statement in a large editor
// buffer. Only executable compile-time definitions belong in the interface.
fn symbols(module: &Module) -> FileSymbols {
    let mut api = Module {
        noarc: module.noarc,
        includes: module.includes.clone(),
        macros: module.macros.clone(),
        ..Module::default()
    };
    for item in &module.items {
        let kind = match &item.kind {
            ItemKind::Function(f) => ItemKind::Function(declaration(f, item.attrs.comptime)),
            ItemKind::Impl {
                generics,
                trait_ty,
                target,
                bounds,
                methods,
            } => ItemKind::Impl {
                generics: generics.clone(),
                trait_ty: trait_ty.clone(),
                target: target.clone(),
                bounds: bounds.clone(),
                methods: methods
                    .iter()
                    .map(|m| Method {
                        attrs: m.attrs.clone(),
                        public: m.public,
                        function: declaration(&m.function, m.attrs.comptime),
                        span: 0..0,
                    })
                    .collect(),
            },
            other => other.clone(),
        };
        api.items.push(Item {
            attrs: item.attrs.clone(),
            public: item.public,
            kind,
            span: 0..0,
        });
    }
    map_spans(&mut api, |span| *span = 0..0);
    let mut names = Vec::new();
    for item in &api.items {
        let name = match &item.kind {
            ItemKind::Function(f) => &f.signature.name,
            ItemKind::Impl { methods, .. } => {
                for m in methods {
                    names.push(m.function.signature.name.text.clone());
                }
                continue;
            }
            ItemKind::Module(name)
            | ItemKind::Global { name, .. }
            | ItemKind::Alias { name, .. } => name,
            ItemKind::Struct { header, .. }
            | ItemKind::Class { header, .. }
            | ItemKind::Enum { header, .. }
            | ItemKind::Trait { header, .. } => &header.name,
            _ => continue,
        };
        names.push(name.text.clone());
    }
    names.extend(api.macros.iter().map(|m| m.name.text.clone()));
    FileSymbols {
        names,
        interface: fingerprint(&api),
    }
}

fn valid(module: &mut Module, text: &str) -> bool {
    if module.span != (0..text.len()) {
        return false;
    }
    let mut valid = true;
    map_spans(module, |s| valid &= text.get(s.clone()).is_some());
    valid
}

impl VeloDb {
    pub fn set_source(&self, path: impl AsRef<Path>, text: &str) -> FileId {
        let start = Instant::now();
        let path = path.as_ref();
        let mut files = self.inner.files.lock().unwrap();
        if let Some(file) = files.get(path).filter(|id| id.0.text == text) {
            self.record("source_text", "", true, start);
            return file.clone();
        }
        let header = path.extension().is_some_and(|e| e == "vlh");
        let key = fingerprint(&(header, text));
        let id = FileId(Arc::new(Revision {
            path: path.to_owned(),
            text: text.to_owned(),
            key,
            header,
            parse: OnceLock::new(),
            symbols: OnceLock::new(),
            previous_interface: files
                .get(path)
                .and_then(|old| old.0.interface.get().copied()),
            interface: OnceLock::new(),
        }));
        if files.len() >= 256 {
            files.retain(|_, v| Arc::strong_count(&v.0) > 1);
        }
        files.insert(path.to_owned(), id.clone());
        self.record("source_text", "", false, start);
        id
    }

    pub fn source_text<'a>(&self, id: &'a FileId) -> &'a str {
        &id.0.text
    }

    fn parse_using<'a>(
        &self,
        id: &'a FileId,
        custom: Option<impl FnOnce() -> (ParseResult, bool)>,
    ) -> &'a ParseResult {
        let rev = &id.0;
        let mut hit = true;
        let start = Instant::now();
        let result = rev.parse.get_or_init(|| {
            // CLI headers retain the independent .vlh.pch timestamp/--no-pch policy.
            let disk = self.disk_for(&rev.path);
            if custom.is_none() {
                if let Some(module) = disk
                    .as_ref()
                    .and_then(|d| d.load::<Module>("parse", &rev.key, "ast"))
                    .filter(|m| m.span == (0..rev.text.len()))
                {
                    let mut module = module;
                    if valid(&mut module, &rev.text) {
                        return ParseResult {
                            module,
                            diagnostics: vec![],
                        };
                    }
                }
            }
            hit = false;
            let parsed = match custom {
                Some(parse) => {
                    let (result, pch_hit) = parse();
                    hit = pch_hit;
                    result
                }
                None if rev.header => velo_parser::parse_header_at(self.source_text(id), 0),
                None => velo_parser::parse_recovering(self.source_text(id)),
            };
            if !hit && parsed.diagnostics.is_empty() {
                self.save(disk.as_ref(), "parse", &rev.key, "ast", &parsed.module);
            }
            parsed
        });
        self.record("parse_file", "", hit, start);
        result
    }

    pub fn parse_file<'a>(&self, id: &'a FileId) -> &'a ParseResult {
        self.parse_using(id, None::<fn() -> (ParseResult, bool)>)
    }

    pub fn file_symbols<'a>(&self, id: &'a FileId) -> &'a FileSymbols {
        let rev = &id.0;
        let parsed = rev.parse.get().unwrap_or_else(|| self.parse_file(id));
        let start = Instant::now();
        let mut hit = true;
        let result = rev.symbols.get_or_init(|| {
            let disk = self.disk_for(&rev.path);
            if let Some(cached) = disk
                .as_ref()
                .and_then(|d| d.load("symbols", &rev.key, "symbols"))
            {
                return cached;
            }
            hit = false;
            let table = symbols(&parsed.module);
            if parsed.diagnostics.is_empty() {
                self.save(disk.as_ref(), "symbols", &rev.key, "symbols", &table);
            }
            table
        });
        self.record("file_symbols", "", hit, start);
        result
    }

    pub fn header_interface(&self, id: &FileId) -> Fingerprint {
        let rev = &id.0;
        let table = rev.symbols.get().unwrap_or_else(|| self.file_symbols(id));
        let start = Instant::now();
        let mut hit = true;
        let result = *rev.interface.get_or_init(|| {
            let disk = self.disk_for(&rev.path);
            let key = fingerprint(rev.path.as_os_str().as_encoded_bytes());
            let old = rev.previous_interface.or_else(|| {
                disk.as_ref()
                    .and_then(|d| d.load::<Fingerprint>("headers", &key, "interface"))
            });
            hit = old == Some(table.interface);
            if !hit && self.inner.disk.is_some() && rev.parse.get().unwrap().diagnostics.is_empty()
            {
                // Unlike the content-addressed AST, the interface file has
                // a single slot per path. Keep the revision check and the
                // rename atomic with respect to set_source() and forget().
                let files = self.inner.files.lock().unwrap();
                if files
                    .get(&rev.path)
                    .is_some_and(|id| Arc::ptr_eq(&id.0, rev))
                {
                    self.save(
                        disk.as_ref(),
                        "headers",
                        &key,
                        "interface",
                        &table.interface,
                    );
                }
            }
            table.interface
        });
        self.record("header_interface", "", hit, start);
        result
    }

    /// Move cached file-local coordinates to the current translation unit only on consumption.
    pub fn parse_at(&self, id: &FileId, base: usize) -> ParseResult {
        self.rebase(id, base, self.parse_file(id))
    }

    pub fn parse_header_with(
        &self,
        id: &FileId,
        base: usize,
        parse: impl FnOnce() -> (ParseResult, bool),
    ) -> ParseResult {
        self.rebase(id, base, self.parse_using(id, Some(parse)))
    }

    fn rebase(&self, id: &FileId, base: usize, parsed: &ParseResult) -> ParseResult {
        if id.0.header {
            self.header_interface(id);
        } else {
            self.file_symbols(id);
        }
        let mut module = parsed.module.clone();
        let mut diagnostics = parsed.diagnostics.clone();
        if base != 0 {
            map_spans(&mut module, |s| *s = base + s.start..base + s.end);
            for err in &mut diagnostics {
                err.span = base + err.span.start..base + err.span.end;
            }
        }
        ParseResult {
            module,
            diagnostics,
        }
    }
}
