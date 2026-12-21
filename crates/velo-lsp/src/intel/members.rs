//! 对模块成员、静态成员和接收者成员分别查询，保留模块可见性。
use super::*;
use std::sync::LazyLock;
use velo_sema::stdlib;

// 编辑中的 std. 路径不一定触发标准库加载。使用编译器内嵌的同一份源码，
// 只为尚未加载的补全候选保留独立目录，不把临时字节范围用于定义跳转。
pub(super) static STANDARD: LazyLock<BTreeMap<&'static str, Vec<Decl>>> = LazyLock::new(|| {
    stdlib::SOURCES
        .iter()
        .map(|&(name, source)| {
            let m = velo_parser::parse_recovering(source).module;
            let view = Text {
                base: 0,
                source,
                docs: &m.docs,
            };
            let mut decls = vec![];
            for mut d in m.items.iter().filter_map(|i| view.declaration(i)) {
                d.selection = 0..0;
                for child in &mut d.children {
                    child.selection = 0..0
                }
                decls.push(d);
            }
            (name, decls)
        })
        .collect()
});

// A blank file has no import graph yet. Share the parser's prelude filter
// and the cached source declarations, never exposing internal helpers.
pub(super) static PRELUDE: LazyLock<BTreeMap<String, Decl>> = LazyLock::new(|| {
    let mut names = BTreeMap::new();
    for (&module, entries) in STANDARD.iter() {
        for d in entries {
            if d.public && velo_ast::implicit_module(&d.name) == Some(module) {
                names.insert(d.name.clone(), d.clone());
            }
        }
    }
    for (name, signature) in [
        ("print", "fn print(...values)"),
        ("println", "fn println(...values)"),
        ("len", "fn len(value) -> Int"),
        ("sum", "fn sum(items)"),
        ("min", "fn min(items) / min(a, b, ...)"),
        ("max", "fn max(items) / max(a, b, ...)"),
        ("abs", "fn abs(value)"),
    ] {
        names.insert(
            name.into(),
            Decl::new(name, signature, SymbolKind::FUNCTION),
        );
    }
    names
});

fn builtin_exports(module: &str) -> Vec<Decl> {
    use SymbolKind as K;
    let mut out = vec![];
    let types: &[&str] = match module {
        "std.io" => &[
            "FastScanner",
            "FastWriter",
            "BufferedReader",
            "BufferedWriter",
        ],
        "std.mem" => &["Arena"],
        "std.gpu" => &["GpuDevice", "GpuBuffer", "Buffer"],
        "std.ffi" => &["DynLib", "CStr", "CString", "Ptr"],
        "std.collections" => &["Vec", "Map", "Slice", "Deque"],
        "std.net" => &["TcpStream", "TcpListener", "UdpSocket"],
        "std.sync" => &["Channel", "Mutex"],
        "std.math" => &["Xoshiro256"],
        "std.regex" => &["Regex"],
        "std.img" => &["Image"],
        "std.http" => &["HttpListener", "Exchange", "Download", "WebSocket"],
        "std.db" => &["LocalDb"],
        "std.save" => &["SaveFile"],
        "std.num" => &["NumBuffer"],
        "std.ai" => &[
            "FSM",
            "QLearningAgent",
            "SeededRng",
            "PerlinNoise",
            "SimplexNoise",
            "WfcGenerator",
        ],
        "std.csv" => &["Table"],
        "std.pdf" => &["PdfDoc"],
        "std.json" => &["Json"],
        "std.time" => &["Instant"],
        _ => &[],
    };
    for name in types {
        out.push(Decl::new(name, format!("type {name}"), K::CLASS))
    }
    let function = match module {
        "std.io" => Some(("print", "fn print[T](value: T) where T: Display")),
        "std.fmt" => Some((
            "format",
            "fn format[T](ref value: T) -> String where T: Display",
        )),
        "std.test" => Some(("assert", "fn assert(value: Bool)")),
        "std.collections" => Some(("push", "fn push[T](ref var items: Vec[T], value: T)")),
        _ => None,
    };
    if let Some((name, sig)) = function {
        out.push(Decl::new(name, sig, K::FUNCTION))
    }
    out
}

fn builtin_methods(name: &str, receiver: bool, args: &[Ty]) -> Vec<Decl> {
    let ty = |i: usize, fallback: &str| {
        args.get(i)
            .map(ToString::to_string)
            .unwrap_or_else(|| fallback.into())
    };
    let mut out = vec![];
    let mut method = |name: &str, sig: String| out.push(Decl::new(name, sig, SymbolKind::METHOD));
    if receiver && matches!(name, "Vec" | "Map" | "Slice") {
        method("len", "fn len(ref self) -> Int".into());
    }
    match (name, receiver) {
        ("Vec", true) => {
            let t = ty(0, "T");
            method("push", format!("fn push(ref var self, value: {t})"));
            method("pop", format!("fn pop(ref var self) -> Option[{t}]"));
        }
        ("Map", true) => {
            let (k, v) = (ty(0, "K"), ty(1, "V"));
            method(
                "insert",
                format!("fn insert(ref var self, key: {k}, value: {v})"),
            );
            method("get", format!("fn get(ref self, key: {k}) -> Option[{v}]"));
        }
        ("Vec", false) => method("new", "fn new[T]() -> Vec[T]".into()),
        ("Map", false) => method("new", "fn new[K, V]() -> Map[K, V]".into()),
        _ => {}
    }
    out
}

impl Query<'_> {
    pub(super) fn lookup(&self, module: &str) -> Vec<Decl> {
        if module == self.s.file().name {
            self.current.clone()
        } else if self.s.files.iter().any(|f| f.name == module) {
            self.s
                .files
                .iter()
                .filter(|f| f.name == module)
                .flat_map(|file| declarations(self.s, file))
                .collect()
        } else if module.starts_with("std.") {
            STANDARD.get(module).cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    pub(super) fn exports(&self, module: &str) -> Vec<Decl> {
        let mut entries: Vec<_> = self
            .lookup(module)
            .into_iter()
            .filter(|d| d.target.is_none() && (d.public || module == self.s.file().name))
            .collect();
        // Offer one path component at a time (std. -> game, std.game. -> d3).
        for &(full, _) in stdlib::SOURCES {
            if let Some((_, name)) = full
                .rsplit_once('.')
                .filter(|&(parent, _)| parent == module)
            {
                entries.push(Decl::new(name, full, SymbolKind::MODULE));
            }
        }
        if module == "std.game" {
            entries.extend(self.game_reexports());
        }
        for b in builtin_exports(module) {
            if !entries.iter().any(|d| d.name == b.name) {
                entries.push(b)
            }
        }
        entries
    }

    pub(super) fn imported(&self, path: &str) -> Option<Decl> {
        let (module, name) = path.rsplit_once('.').unwrap_or(("", path));
        if let Some(d) = self.exports(module).into_iter().find(|d| d.name == name) {
            return Some(d);
        }
        self.s
            .files
            .iter()
            .find(|f| f.name == path)
            .map(|_| Decl::new(name, format!("mod {path}"), SymbolKind::MODULE))
    }

    fn type_members(&self, path: &str, receiver: bool, ty: Option<&Ty>) -> Vec<Decl> {
        let (prefix, short) = path.rsplit_once('.').unwrap_or(("", path));
        let module = match short {
            "Vec" | "Slice" | "Map" if prefix.is_empty() => "std.collections",
            "String" if prefix.is_empty() => "std.str",
            "Task" if prefix.is_empty() => "std.async",
            _ if prefix == "std.game" => game::owner(short).unwrap_or(prefix),
            _ => prefix,
        };
        let args = match ty {
            Some(Ty::Named(_, args)) => args.as_slice(),
            _ => &[],
        };
        let mut entries = builtin_methods(short, receiver, args);
        let layout = ty.and_then(|t| self.s.analysis.layouts.get(&t.to_string()));
        for d in self.lookup(module) {
            let target = d.target.as_deref().unwrap_or(&d.name);
            if target != path && target != short {
                continue;
            }
            for mut member in d.children {
                if member.receiver != receiver || (!member.public && module != self.s.file().name) {
                    continue;
                }
                if member.kind == SymbolKind::FIELD
                    && !layout.is_some_and(|l| l.borrowed_fields.contains(&member.name))
                {
                    if let Some((_, t)) =
                        layout.and_then(|l| l.fields.iter().find(|(name, _)| name == &member.name))
                    {
                        member.detail = format!("{}: {t}", member.name);
                    }
                }
                entries.push(member);
            }
        }
        entries
    }

    pub(super) fn members(&self, prefix: &str) -> Vec<Decl> {
        let end = self.s.file().base + prefix.len();
        let word = &prefix[prefix.trim_end_matches(ident).len()..];
        if let Some(local) = self.scope.vars.get(word) {
            // region 不是可传递的一等值，补全时通常没有对应的表达式类型。
            if !local.children.is_empty()
                && !prefix.trim_end_matches(ident).trim_end().ends_with('.')
            {
                return local.children.clone();
            }
        }
        // 通过表达式的末端查找类型，兼容构造调用、索引和链式选择。
        if let Some(ty) = self.scope.expression(end) {
            let path = match ty {
                Ty::Named(name, _) => name.clone(),
                _ => ty.to_string(),
            };
            return self.type_members(&path, true, Some(ty));
        }
        if let Some(d) = self.scope.vars.get(word) {
            if let Some((_, raw)) = d.detail.split_once(": ") {
                let name = raw.split('[').next().unwrap_or(raw);
                return self.type_members(&self.expand(name), true, None);
            }
            return vec![];
        }
        // 模块路径与静态访问不会作为值表达式进入类型表。
        let mut prefix = prefix;
        if prefix.ends_with(']') {
            let mut depth = 0;
            for (i, ch) in prefix.char_indices().rev() {
                match ch {
                    ']' => depth += 1,
                    '[' if depth == 1 => {
                        prefix = prefix[..i].trim_end();
                        break;
                    }
                    '[' => depth -= 1,
                    _ => {}
                }
            }
        }
        let raw = path_suffix(prefix);
        if raw.is_empty() {
            return Vec::new();
        }
        if raw == "scan"
            && !self.imports.contains_key("scan")
            && !self.current.iter().any(|d| d.name == "scan")
        {
            return self.type_members("std.prelude.DefaultScanner", true, None);
        }
        let path = if raw == "Self" {
            let Some(owner) = self.scope.owner.as_ref() else {
                return vec![];
            };
            self.expand(owner.split('[').next().unwrap_or(owner))
        } else {
            self.expand(&raw)
        };
        if let Some(entries) = self.game_members(&raw, &path) {
            return entries;
        }
        if path == "std"
            || stdlib::source(&path).is_some()
            || self.s.files.iter().any(|f| f.name == path)
        {
            return self.exports(&path);
        }
        self.type_members(&path, false, None)
    }
}
