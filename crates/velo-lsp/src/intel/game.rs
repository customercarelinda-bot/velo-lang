//! Source-level VeloPlay names. The parser lowers e.g. Color.Red to
//! std.game.Color_Red and removes purely syntactic imports before analysis.
use super::*;
use std::sync::LazyLock;
use velo_lexer::TokenKind as K;

pub(super) fn module(path: &str) -> bool {
    path == "std.game" || path.starts_with("std.game.")
}

// These four namespaces have no type or module declaration at their use site.
const VIRTUAL: [&str; 4] = ["time", "input", "audio", "sfx"];
const GUIDE: &str =
    "在文件顶层声明一次。可定义 init、update、fixed_update、draw、on_event，无需 fn main()。使用 velo run --hot-reload 时可定义 on_reload() 刷新关卡配置。";

pub(super) fn entry() -> Decl {
    let mut d = Decl::new(
        "@game",
        "@game(title: \"VeloPlay\", width: 800, height: 600, fps: 0, vsync: true, resizable: true)",
        SymbolKind::FUNCTION,
    );
    d.doc = GUIDE.to_owned();
    d
}

pub(super) fn namespaces() -> impl Iterator<Item = Decl> {
    VIRTUAL
        .map(|name| Decl::new(name, format!("VeloPlay · {name}"), SymbolKind::MODULE))
        .into_iter()
}

pub(super) fn namespace_imports(source: &str, imports: &mut BTreeMap<String, String>) {
    if !source.starts_with("from") {
        return;
    }
    let tokens = velo_lexer::lex(source).tokens;
    let Some(start) = tokens.iter().position(|t| t.kind == K::Keyword("import")) else {
        return;
    };
    for member in tokens[start + 1..].split(|t| t.kind == K::Comma) {
        let mut words = member
            .iter()
            .filter(|t| t.kind == K::Ident)
            .map(|t| &source[t.span.clone()]);
        if let Some(name) = words.next().filter(|name| VIRTUAL.contains(name)) {
            let alias = words.next_back().unwrap_or(name);
            imports.insert(alias.to_owned(), join("std.game", name));
        }
    }
}

// Reuse the parser's implicit import list and the embedded stdlib sources.
// The package root re-exports the public audio API and selected gameplay names.
static OWNERS: LazyLock<BTreeMap<String, &'static str>> = LazyLock::new(|| {
    let parsed = velo_parser::parse_recovering("@game\n");
    let mut names = std::collections::BTreeSet::new();
    for item in parsed.module.items {
        if let ItemKind::FromImport { names: items, .. } = item.kind {
            names.extend(items.into_iter().map(|i| i.name.text));
        }
    }
    let mut owners = BTreeMap::new();
    for (&owner, entries) in members::STANDARD
        .iter()
        .filter(|(path, _)| path.starts_with("std.game."))
    {
        for entry in entries {
            if entry.public
                && entry.target.is_none()
                && (owner == "std.game.audio" || names.contains(&entry.name))
            {
                owners.insert(entry.name.clone(), owner);
            }
        }
    }
    owners
});

pub(super) fn owner(name: &str) -> Option<&'static str> {
    OWNERS.get(name).copied()
}

impl Query<'_> {
    pub(super) fn game_reexports(&self) -> Vec<Decl> {
        members::STANDARD
            .keys()
            .copied()
            .filter(|path| path.starts_with("std.game."))
            .flat_map(|path| {
                self.lookup(path)
                    .into_iter()
                    .filter(move |d| d.public && d.target.is_none() && owner(&d.name) == Some(path))
            })
            .collect()
    }

    pub(super) fn game_members(&self, raw: &str, path: &str) -> Option<Vec<Decl>> {
        // Only simple names or aliases participate in the parser's namespace
        // lowering. Qualified imports such as std.game.audio expose real exports.
        if raw.contains('.') || self.current.iter().any(|d| d.name == raw) {
            return None;
        }
        let name = match self.imports.get(raw) {
            Some(import) if module(import) => import.rsplit('.').next()?,
            Some(_) => return None,
            None => raw,
        };
        let owner = match name {
            "time" | "input" | "Key" | "Mouse" | "Pad" | "EventKind" | "Color" | "Blend"
            | "Filter" | "Shader" | "Align" => "std.game",
            "audio" | "sfx" | "Wave" => "std.game.audio",
            _ => return None,
        };
        let prefix = format!("{name}_");
        let mut result = Vec::new();
        for mut entry in self.lookup(owner).into_iter().filter(|d| d.public) {
            if path == "std.game.audio" {
                // Keep the real module exports as well as the short forms.
                result.push(entry.clone());
            }
            let Some(short) = entry.name.strip_prefix(&prefix) else {
                continue;
            };
            let qualified = format!("{raw}.{short}");
            entry.detail = entry.detail.replacen(&entry.name, &qualified, 1);
            if name == "Color" && entry.kind == SymbolKind::CONSTANT {
                if let Some(velo_sema::ConstValue::Int(value)) =
                    self.s.analysis.constants.get(&join(owner, &entry.name))
                {
                    entry.detail.push_str(&format!(" = 0x{value:08X}"));
                    entry.rgba = u32::try_from(*value).ok();
                }
            }
            if matches!(
                (name, short),
                ("time", "scale") | ("audio", "master_volume" | "music_volume" | "sfx_volume")
            ) {
                entry.detail = format!("{qualified}: Float");
                entry.kind = SymbolKind::PROPERTY;
            }
            entry.name = short.into();
            result.push(entry);
        }
        Some(result)
    }
}

pub(super) fn directive(q: &Query<'_>) -> Option<Vec<CompletionItem>> {
    if q.s.file().uri.path().ends_with(".vlh") {
        return None;
    }
    let prefix = q.before_word();
    if prefix.rsplit('\n').next()? == "@" {
        let insert = if q.input().source[q.word.end - q.s.file().base..]
            .trim_start()
            .starts_with('(')
        {
            "game"
        } else {
            "game(title: \"VeloPlay\", width: 960, height: 540, fps: 60, vsync: true, resizable: true)"
        };
        return Some(vec![CompletionItem {
            label: "@game".into(),
            filter_text: Some("game".into()),
            insert_text: Some(insert.into()),
            kind: Some(CompletionItemKind::KEYWORD),
            detail: Some("VeloPlay · 自动创建窗口并调度游戏回调".into()),
            documentation: Some(Documentation::String(GUIDE.into())),
            ..Default::default()
        }]);
    }
    let (_, args) = prefix.rsplit_once("@game")?;
    let args = args.trim_start().strip_prefix('(')?;
    if !(args.trim_end().ends_with(',') || args.trim().is_empty()) {
        return None;
    }
    let tokens = velo_lexer::lex(args).tokens;
    if tokens.iter().any(|t| t.kind == K::RParen) {
        return None;
    }
    let mut options = Vec::new();
    for (name, default) in [
        ("title", "\"VeloPlay\""),
        ("width", "800"),
        ("height", "600"),
        ("fps", "0"),
        ("vsync", "true"),
        ("resizable", "true"),
    ] {
        if !tokens
            .iter()
            .any(|t| t.kind == K::Ident && &args[t.span.clone()] == name)
        {
            options.push(CompletionItem {
                label: name.into(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail: Some(format!("@game · {name}: {default}")),
                insert_text: Some(format!("{name}: {default}")),
                ..Default::default()
            });
        }
    }
    Some(options)
}
