//! API boundaries come from the AST, not line matching. Keep the source spelling
//! of default arguments, decorators, generic constraints, and imports in examples.
use crate::example::Part;
use std::collections::BTreeSet;
use velo_ast::{ItemKind as K, Module, Span, Storage, Type, TypeKind};

pub(crate) struct Page {
    pub name: String,
    pub url: String,
    pub file: String,
    pub stdlib: bool,
    pub header: bool,
    pub description: Vec<Part>,
    pub items: Vec<Entry>,
}

pub(crate) struct Entry {
    pub kind: &'static str,
    pub name: String,
    pub signature: String,
    pub id: String,
    pub start: usize,
    pub line: usize,
    pub docs: Vec<Part>,
    pub owner: Option<String>,
    pub trait_name: Option<String>,
    pub target: Option<String>,
}

impl Entry {
    pub fn qualified(&self) -> String {
        if let Some(owner) = &self.owner {
            format!("{owner}.{}", self.name)
        } else {
            self.name.clone()
        }
    }

    pub fn is_type(&self) -> bool {
        matches!(self.kind, "struct" | "class" | "enum" | "trait" | "type")
    }
}

fn type_name(ty: &Type) -> &str {
    match &ty.kind {
        TypeKind::Named { path, .. } => path.last().map(|s| s.text.as_str()).unwrap_or(""),
        _ => "",
    }
}

fn signature(src: &str) -> String {
    src.trim()
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n")
}

impl Page {
    pub fn extract(
        name: String,
        file: String,
        stdlib: bool,
        header: bool,
        ast: &Module,
        src: &str,
    ) -> Self {
        let mut page = Self {
            name,
            file,
            stdlib,
            header,
            url: String::new(),
            items: Vec::new(),
            description: Vec::new(),
        };
        let lines = src.match_indices('\n').map(|(n, _)| n).collect::<Vec<_>>();
        let entry = |kind, name: &str, span: Span, owner: Option<&str>| {
            let start = span.start;
            Entry {
                kind,
                name: name.to_owned(),
                signature: signature(&src[span]),
                id: String::new(),
                docs: Vec::new(),
                owner: owner.map(str::to_owned),
                line: 1 + lines.partition_point(|offset| *offset < start),
                start,
                target: None,
                trait_name: None,
            }
        };
        let mut hidden = BTreeSet::new();
        for item in &ast.items {
            if !item.public && !header {
                match &item.kind {
                    K::Struct { header, .. }
                    | K::Class { header, .. }
                    | K::Trait { header, .. }
                    | K::Enum { header, .. } => {
                        hidden.insert(header.name.text.as_str());
                    }
                    _ => {}
                }
            }
        }
        let out = &mut page.items;
        for item in &ast.items {
            let start = item.span.start;
            let visible = item.public || header;
            match &item.kind {
                K::Impl {
                    target,
                    trait_ty,
                    bounds,
                    methods,
                    ..
                } => {
                    if hidden.contains(type_name(target))
                        || trait_ty
                            .as_ref()
                            .is_some_and(|t| hidden.contains(type_name(t)))
                    {
                        continue;
                    }
                    if !header && trait_ty.is_none() && !methods.iter().any(|m| m.public) {
                        continue;
                    }
                    let end = bounds.last().map_or(target.span.end, |b| b.span.end);
                    let owner = signature(&src[target.span.clone()]);
                    let name = if let Some(trait_ty) = trait_ty {
                        format!("{} for {owner}", signature(&src[trait_ty.span.clone()]))
                    } else {
                        owner.clone()
                    };
                    let mut implementation = entry("impl", &name, start..end, None);
                    implementation.trait_name = trait_ty.as_ref().map(|t| type_name(t).to_owned());
                    implementation.target = Some(type_name(target).to_owned());
                    out.push(implementation);
                    for method in methods
                        .iter()
                        .filter(|m| header || m.public || trait_ty.is_some())
                    {
                        let sig = &method.function.signature;
                        out.push(entry(
                            "method",
                            &sig.name.text,
                            method.span.start..sig.span.end,
                            Some(&owner),
                        ));
                    }
                }
                _ if !visible => {}
                K::Function(f) => {
                    out.push(entry(
                        "fn",
                        &f.signature.name.text,
                        start..f.signature.span.end,
                        None,
                    ));
                }
                K::Global {
                    name,
                    storage,
                    ty,
                    value,
                } => {
                    let (kind, end) = if *storage == Storage::Const {
                        let value_src = &src[value.span.clone()];
                        let inline = value_src.len() < 160 && !value_src.contains(['\n', '\r']);
                        ("const", if inline { value.span.end } else { ty.span.end })
                    } else {
                        ("static", ty.span.end)
                    };
                    out.push(entry(kind, &name.text, start..end, None));
                }
                K::Alias { name, ty, .. } => {
                    out.push(entry("type", &name.text, start..ty.span.end, None))
                }
                K::Struct { header, fields } | K::Class { header, fields } => {
                    let kind = if matches!(item.kind, K::Struct { .. }) {
                        "struct"
                    } else {
                        "class"
                    };
                    let owner = &header.name.text;
                    out.push(entry(kind, owner, start..header.span.end, None));
                    for field in fields.iter().filter(|f| f.public || page.header) {
                        out.push(entry(
                            "field",
                            &field.name.text,
                            field.span.clone(),
                            Some(owner),
                        ));
                    }
                }
                K::Trait {
                    header,
                    requirements,
                } => {
                    let owner = &header.name.text;
                    out.push(entry("trait", owner, start..header.span.end, None));
                    for sig in requirements {
                        out.push(entry(
                            "requirement",
                            &sig.name.text,
                            sig.span.clone(),
                            Some(owner),
                        ));
                    }
                }
                K::Enum { header, variants } => {
                    let owner = &header.name.text;
                    out.push(entry("enum", owner, start..header.span.end, None));
                    for variant in variants {
                        out.push(entry(
                            "variant",
                            &variant.name.text,
                            variant.span.clone(),
                            Some(owner),
                        ));
                    }
                }
                K::Import { .. } | K::FromImport { .. } | K::Module(_) | K::Comptime(_) => {}
            }
        }
        if header {
            for m in &ast.macros {
                let mut item = entry("macro", &m.name.text, m.span.start..m.name.span.end, None);
                let params = m
                    .params
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                item.signature.push_str(&format!("({params})"));
                out.push(item);
            }
        }
        out.sort_by_key(|item| item.start);
        let mut ids = BTreeSet::new();
        for item in out {
            let key = item
                .qualified()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
                        c
                    } else {
                        '-'
                    }
                })
                .collect::<String>();
            let base = format!("{}-{key}", item.kind);
            item.id = base.clone();
            let mut ordinal = 1;
            while !ids.insert(item.id.clone()) {
                ordinal += 1;
                item.id = format!("{base}-{ordinal}");
            }
        }
        page
    }
}
