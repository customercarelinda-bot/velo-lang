//! 从 AST 提取带有声明区间、签名和文档的条目。大纲和查询共用此处的映射。
use super::*;
use velo_ast::{DocComment, Signature, Storage};

#[derive(Clone)]
pub(super) struct Decl {
    pub name: String,
    pub detail: String,
    pub kind: SymbolKind,
    pub public: bool,
    pub doc: String,
    pub span: Span,
    pub selection: Span,
    pub children: Vec<Decl>,
    /// impl 块中写出的目标类型，不含类型实参。
    pub target: Option<String>,
    pub receiver: bool,
    pub rgba: Option<u32>,
}

impl Decl {
    pub fn new(name: &str, detail: impl Into<String>, kind: SymbolKind) -> Self {
        Self {
            name: name.into(),
            detail: detail.into(),
            kind,
            public: true,
            doc: String::new(),
            span: 0..0,
            selection: 0..0,
            children: vec![],
            target: None,
            receiver: false,
            rgba: None,
        }
    }

    pub fn located(mut self, name: &Name, span: Span) -> Self {
        self.selection = name.span.clone();
        self.span = span;
        self
    }

    pub fn completion(&self) -> CompletionItem {
        use CompletionItemKind as K;
        use SymbolKind as S;
        let kind = match self.kind {
            S::CLASS => K::CLASS,
            S::STRUCT => K::STRUCT,
            S::ENUM => K::ENUM,
            S::ENUM_MEMBER => K::ENUM_MEMBER,
            S::MODULE => K::MODULE,
            S::INTERFACE => K::INTERFACE,
            S::FUNCTION => K::FUNCTION,
            S::METHOD => K::METHOD,
            S::FIELD => K::FIELD,
            S::PROPERTY => K::PROPERTY,
            S::CONSTANT if self.rgba.is_some() => K::COLOR,
            S::CONSTANT => K::CONSTANT,
            S::TYPE_PARAMETER => K::TYPE_PARAMETER,
            _ => K::VARIABLE,
        };
        CompletionItem {
            label: self.name.clone(),
            kind: Some(kind),
            detail: Some(self.detail.clone()),
            documentation: self
                .rgba
                .map(|v| Documentation::String(format!("#{v:08X}")))
                .or_else(|| {
                    (!self.doc.is_empty()).then(|| Documentation::String(self.doc.clone()))
                }),
            ..Default::default()
        }
    }

    #[allow(deprecated)] // lsp-types 0.94 的 DocumentSymbol 仍要求填写 deprecated 字段。
    pub fn outline(self, file: &File) -> DocumentSymbol {
        DocumentSymbol {
            name: self.name,
            detail: Some(self.detail),
            kind: self.kind,
            tags: None,
            deprecated: None,
            range: file.range(self.span),
            selection_range: file.range(self.selection),
            children: (!self.children.is_empty())
                .then(|| self.children.into_iter().map(|c| c.outline(file)).collect()),
        }
    }
}

pub(super) struct Text<'a> {
    pub base: usize,
    pub source: &'a str,
    pub docs: &'a [DocComment],
}

impl<'a> Text<'a> {
    pub fn cut(&self, span: &Span) -> &'a str {
        self.source
            .get(span.start.saturating_sub(self.base)..span.end.saturating_sub(self.base))
            .unwrap_or_default()
    }

    pub fn docs_before(&self, mut start: usize) -> String {
        let mut comments = vec![];
        let n = self.docs.partition_point(|d| d.span.end <= start);
        for d in self.docs[..n].iter().rev() {
            if d.span.start < self.base {
                break;
            }
            let gap = self.cut(&(d.span.end..start));
            if !gap.trim().is_empty() || gap.matches('\n').count() > 1 {
                break;
            }
            comments.push(d.text.as_str());
            start = d.span.start;
        }
        comments.reverse();
        comments.join("\n")
    }

    pub(super) fn function(&self, sig: &Signature, method: bool) -> Decl {
        let kind = if method {
            SymbolKind::METHOD
        } else {
            SymbolKind::FUNCTION
        };
        let mut d = Decl::new(&sig.name.text, self.cut(&sig.span), kind)
            .located(&sig.name, sig.span.clone());
        d.receiver = sig.params.first().is_some_and(|p| p.name.text == "self");
        d
    }

    pub fn declaration(&self, item: &Item) -> Option<Decl> {
        use ItemKind as I;
        use SymbolKind as K;
        let named = |name: &Name, kind, detail: String| {
            Decl::new(&name.text, detail, kind).located(name, item.span.clone())
        };
        let mut result = match &item.kind {
            I::Import { .. } | I::FromImport { .. } | I::Comptime(_) => return None,
            I::Module(name) => named(name, K::MODULE, format!("mod {}", name.text)),
            I::Global {
                name, ty, storage, ..
            } => {
                let (kind, keyword) = match storage {
                    Storage::Const => (K::CONSTANT, "const"),
                    Storage::Static => (K::VARIABLE, "static"),
                };
                named(
                    name,
                    kind,
                    format!("{keyword} {}: {}", name.text, self.cut(&ty.span)),
                )
            }
            I::Alias { name, .. } => named(name, K::CLASS, self.cut(&item.span).into()),
            I::Function(f) => self.function(&f.signature, false),
            I::Struct { header, fields } | I::Class { header, fields } => {
                let (word, kind) = if matches!(item.kind, I::Class { .. }) {
                    ("class", K::CLASS)
                } else {
                    ("struct", K::STRUCT)
                };
                let mut parent = named(
                    &header.name,
                    kind,
                    format!("{} {}", word, self.cut(&header.span)),
                );
                for field in fields {
                    let mut child = Decl::new(
                        &field.name.text,
                        format!("{}: {}", field.name.text, self.cut(&field.ty.span)),
                        K::FIELD,
                    )
                    .located(&field.name, field.span.clone());
                    child.public = field.public;
                    child.receiver = true;
                    parent.children.push(child);
                }
                parent
            }
            I::Enum { header, variants } => {
                let mut parent = named(
                    &header.name,
                    K::ENUM,
                    format!("enum {}", self.cut(&header.span)),
                );
                for v in variants {
                    parent.children.push(
                        Decl::new(&v.name.text, self.cut(&v.span), K::ENUM_MEMBER)
                            .located(&v.name, v.span.clone()),
                    );
                }
                parent
            }
            I::Trait {
                header,
                requirements,
            } => {
                let mut parent = named(
                    &header.name,
                    K::INTERFACE,
                    format!("trait {}", self.cut(&header.span)),
                );
                parent.children = requirements
                    .iter()
                    .map(|sig| self.function(sig, true))
                    .collect();
                parent
            }
            I::Impl {
                target, methods, ..
            } => {
                let title = self.cut(&(item.span.start..target.span.end));
                let mut parent = Decl::new(title, title, K::NAMESPACE);
                parent.selection = target.span.clone();
                parent.target = self
                    .cut(&target.span)
                    .split('[')
                    .next()
                    .map(|s| s.trim().to_owned());
                for method in methods {
                    let mut child = self.function(&method.function.signature, true);
                    child.public = method.public;
                    child.span = method.span.clone();
                    parent.children.push(child);
                }
                parent
            }
        };
        result.span = item.span.clone();
        result.public = item.public;
        result.doc = self.docs_before(item.span.start);
        for child in &mut result.children {
            child.doc = self.docs_before(child.span.start);
        }
        Some(result)
    }
}
