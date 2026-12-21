//! 模块名称使用点分的包内路径，根模块为空。每段路径都经过可见性检查。

use std::collections::BTreeMap;
use velo_ast::{Diagnostic, ItemKind, Module, Name, Span};

#[derive(Debug)]
struct Symbol {
    public: bool,
    is_module: bool,
    // 导入只引入一个局部名称，目标是已通过可见性检查的规范路径。
    imported: Option<String>,
}

#[derive(Debug, Default)]
pub struct Names {
    modules: Vec<(usize, String)>,
    symbols: BTreeMap<String, Symbol>,
}

fn join(owner: &str, local: &str) -> String {
    if owner.is_empty() {
        local.to_owned()
    } else {
        format!("{owner}.{local}")
    }
}

fn std_exports(path: &str) -> Option<&'static [&'static str]> {
    Some(match path {
        "std.core" => &["Eq", "Hash", "Send"],
        "std.option" => &["Option", "Some", "is_some"],
        "std.result" => &["Result", "Ok", "Err", "is_ok"],
        "std.error" => &["Error", "ErrorKind", "kind", "message"],
        "std.fmt" => &["Display", "format"],
        "std.text" => &["String", "byte_len", "chars"],
        "std.collections" => &["Vec", "Map", "Slice", "push", "Deque"],
        "std.iter" => &["Iterator", "next"],
        "std.math" => &["sqrt", "Xoshiro256"],
        "std.io" => &[
            "print",
            "read_line",
            "FastScanner",
            "FastWriter",
            "BufferedWriter",
            "BufferedReader",
        ],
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
        "std.excel" | "std.zip" => &[],
        "std.pdf" => &["PdfDoc"],
        "std.ffi" => &["DynLib", "CString", "CStr", "Ptr"],
        "std.json" => &["Json"],
        "std.str" | "std.os" | "std.cli" | "std.async" | "std.crypto" => &[],
        "std.path" => &["Path", "path", "join"],
        "std.fs" => &["read_text"],
        "std.env" => &["get"],
        "std.process" => &["args"],
        "std.time" => &["Instant", "now", "elapsed_ms"],
        "std.task" => &["Future", "Task", "sleep_ms"],
        "std.sync" => &["Mutex", "mutex", "Channel"],
        "std.net" => &["TcpStream", "connect", "TcpListener", "UdpSocket"],
        "std.test" => &["assert"],
        "std.simd" | "std.algo" | "std.wasm" | "std.prelude" | "std.game" => &[],
        p if p.starts_with("std.game.") && crate::stdlib::source(p).is_some() => &[],
        "std.mem" => &["Arena"],
        "std.gpu" => &["GpuDevice", "GpuBuffer", "Buffer"],
        _ => return None,
    })
}

fn unknown(span: Span, path: &str) -> Diagnostic {
    Diagnostic {
        span,
        message: format!("未定义的名称 {path} / Undefined name {path}").into(),
        help: "检查拼写、模块声明和导入路径 / Check spelling, module declarations and imports",
    }
}

// 只考虑一次插入、删除或替换，不为报错路径分配编辑距离矩阵。
fn one_edit_apart(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.chars(), b.chars());
    loop {
        let (left, right) = (a.as_str(), b.as_str());
        match (a.next(), b.next()) {
            (None, None) => return false,
            (x, y) if x == y => continue,
            _ => return a.as_str() == b.as_str() || a.as_str() == right || left == b.as_str(),
        }
    }
}

impl Names {
    pub fn collect(
        module: &Module,
        modules: &[(usize, String)],
        diags: &mut Vec<Diagnostic>,
    ) -> Self {
        let mut names = Self {
            modules: modules.to_vec(),
            symbols: BTreeMap::new(),
        };
        // 先收集所有文件的声明，允许前向引用和兄弟模块间相互引用。
        for item in &module.items {
            let name = match &item.kind {
                ItemKind::Module(n)
                | ItemKind::Global { name: n, .. }
                | ItemKind::Alias { name: n, .. } => n,
                ItemKind::Function(f) => &f.signature.name,
                ItemKind::Struct { header, .. }
                | ItemKind::Class { header, .. }
                | ItemKind::Enum { header, .. }
                | ItemKind::Trait { header, .. } => &header.name,
                _ => continue,
            };
            names.bind(
                name,
                Symbol {
                    public: item.public,
                    is_module: matches!(item.kind, ItemKind::Module(_)),
                    imported: None,
                },
                diags,
            );
        }
        for item in &module.items {
            let (path, alias, selected) = match &item.kind {
                ItemKind::Import { path, alias } => (path, alias.as_ref(), None),
                ItemKind::FromImport { path, names } => (path, None, Some(names)),
                _ => continue,
            };
            let (Some(first), Some(last)) = (path.first(), path.last()) else {
                continue;
            };
            let at = first.span.start;
            let text = path
                .iter()
                .map(|n| n.text.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let target = match names.lookup(at, &text) {
                Ok((path, true)) => path,
                Ok(_) => {
                    diags.push(Diagnostic {
                        span: last.span.clone(),
                        message: "导入源必须是模块 / Expected a module in import path".into(),
                        help: "导入成员时使用 from 模块 import 名称 / Use 'from module import name' for members",
                    });
                    continue;
                }
                Err(mut d) => {
                    d.span = at..last.span.end;
                    diags.push(d);
                    continue;
                }
            };
            if let Some(selected) = selected {
                for member in selected {
                    let name = &member.name;
                    let result =
                        names.member(names.module_at(at), &target, &name.text, name.span.clone());
                    match result {
                        Ok((canonical, is_module)) => names.bind(
                            member.alias.as_ref().unwrap_or(name),
                            Symbol {
                                public: false,
                                is_module,
                                imported: Some(canonical),
                            },
                            diags,
                        ),
                        Err(d) => diags.push(d),
                    }
                }
            } else {
                names.bind(
                    alias.unwrap_or(last),
                    Symbol {
                        public: false,
                        is_module: true,
                        imported: Some(target),
                    },
                    diags,
                );
            }
        }
        names
    }

    fn bind(&mut self, name: &Name, symbol: Symbol, diags: &mut Vec<Diagnostic>) {
        let key = self.qualify(name.span.start, &name.text);
        if self.symbols.contains_key(&key)
            || (name.text == "std" && symbol.imported.as_deref() != Some("std"))
        {
            diags.push(Diagnostic {
                span: name.span.clone(),
                message: format!("重复的模块级名称 {key} / Duplicate module-level name {key}").into(),
                help: "重命名声明或使用 as 指定其他别名 / Rename the declaration or choose another import alias",
            });
        } else {
            self.symbols.insert(key, symbol);
        }
    }

    pub fn module_at(&self, at: usize) -> &str {
        let i = self.modules.partition_point(|(start, _)| *start <= at);
        if i == 0 { "" } else { &self.modules[i - 1].1 }
    }

    pub fn qualify(&self, at: usize, local: &str) -> String {
        join(self.module_at(at), local)
    }

    /// 规范路径上的每个声明均须公开。包根自身始终可见。
    pub fn public_path(&self, mut id: &str) -> bool {
        while !id.is_empty() {
            if id == "std" || std_exports(id).is_some() {
                return true;
            }
            if !self.symbols.get(id).is_some_and(|s| s.public) {
                return false;
            }
            id = id.rsplit_once('.').map_or("", |(parent, _)| parent);
        }
        true
    }

    pub fn is_module(&self, at: usize, path: &str) -> bool {
        matches!(self.lookup(at, path), Ok((_, true)))
    }

    fn missing_name(&self, scope: &str, local: &str, span: Span) -> Diagnostic {
        let mut error = unknown(span, local);
        // 预导入名称由调用方回退解析，无须遍历用户声明寻找拼写建议。
        if crate::prelude::predefined(local) {
            return error;
        }
        let prefix = join(scope, "");
        let nearby = self
            .symbols
            .range(prefix.clone()..)
            .map_while(|(key, _)| key.strip_prefix(&prefix))
            .filter(|name| !name.contains('.'));
        let mut candidates = nearby.chain(["print", "Some", "Ok", "Err"]);
        if let Some(name) = candidates.find(|s| one_edit_apart(s, local)) {
            error.message = format!(
                "未定义的名称 {local}，是否想使用 {name}？ / Undefined name {local}. Did you mean {name}?"
            ).into();
        }
        error
    }

    pub fn resolve(&self, at: usize, path: &str) -> Result<String, Diagnostic> {
        self.lookup(at, path).map(|(name, _)| name)
    }

    fn lookup(&self, at: usize, path: &str) -> Result<(String, bool), Diagnostic> {
        // 宏的自由名字跳过调用点的词法绑定，只在当前翻译单元的模块和预导入中查找。
        if let Some(raw) = path.strip_prefix(crate::macros::DEFINITION) {
            return self
                .lookup(at, raw)
                .or_else(|d| crate::prelude::fallback(raw).map(|id| (id, false)).ok_or(d));
        }
        let scope = self.module_at(at);
        let mut parts = path.split('.');
        let first = parts.next().unwrap_or_default();
        let span = at..at + first.len();
        let mut target = match first {
            "std" => ("std".to_owned(), true),
            "super" if scope.is_empty() => {
                return Err(Diagnostic {
                    span,
                    message: "根模块没有父模块 / Root module has no parent".into(),
                    help: "去掉 super 前缀 / Remove the super prefix",
                });
            }
            "super" => (
                scope
                    .rsplit_once('.')
                    .map_or("", |(parent, _)| parent)
                    .to_owned(),
                true,
            ),
            _ if self.symbols.contains_key(&join(scope, first)) => {
                self.member(scope, scope, first, span.clone())?
            }
            _ if crate::prelude::opaque(&join(scope, first)) => (join(scope, first), false),
            // 只有模块名可以从包根查找，不能隐式引入根作用域的函数或变量。
            _ if self.symbols.get(first).is_some_and(|s| s.is_module) => {
                self.member(scope, "", first, span.clone())?
            }
            _ => return Err(self.missing_name(scope, first, span)),
        };
        for part in parts {
            if !target.1 {
                return Err(unknown(span, path));
            }
            target = self.member(scope, &target.0, part, span.clone())?;
        }
        Ok(target)
    }

    fn member(
        &self,
        scope: &str,
        owner: &str,
        local: &str,
        span: Span,
    ) -> Result<(String, bool), Diagnostic> {
        let key = join(owner, local);
        if key == "std.gpu.Buffer" {
            return Ok(("std.gpu.GpuBuffer".into(), false));
        }
        if std_exports(&key).is_some() {
            return Ok((key, true));
        }
        if std_exports(owner).is_some_and(|members| members.contains(&local)) {
            return Ok((key, false));
        }
        // @game exposes selected types at the package root. Keep each type's
        // canonical name so explicit imports interoperate with @game.
        if owner == "std.game" && !self.symbols.contains_key(&key) {
            let child = match local {
                "PhysicsWorld" | "Body" | "SpatialGrid" | "Shape" | "Rect" | "Circle"
                | "Polygon" | "RayHit" => "std.game.physics",
                "TileMap" | "Grid" | "FlowField" => "std.game.tilemap",
                "ParticleEmitter" | "Tween" => "std.game.fx",
                "Camera3D" | "Mesh" | "Model" | "Vec3" | "Mat4" | "Quat" => "std.game.d3",
                "NetServer" | "NetClient" | "Packet" | "lerp_state" => "std.game.net",
                _ => "std.game.audio",
            };
            if self
                .symbols
                .get(&join(child, local))
                .is_some_and(|s| s.public)
            {
                return self.member(scope, child, local, span);
            }
        }
        let Some(symbol) = self.symbols.get(&key) else {
            return Err(unknown(span, &key));
        };
        // 模块可以用完整包路径引用自己和祖先，但不能越过私有的兄弟模块。
        let inside = symbol.is_module
            && symbol.imported.is_none()
            && (scope == key
                || scope
                    .strip_prefix(&key)
                    .is_some_and(|tail| tail.starts_with('.')));
        if scope != owner && !symbol.public && !inside {
            return Err(Diagnostic {
                span,
                message: format!("名称 {key} 对当前模块不可见 / {key} is private").into(),
                help: "使用公开路径或在定义处添加 pub / Use a public path or mark the declaration pub",
            });
        }
        Ok((symbol.imported.clone().unwrap_or(key), symbol.is_module))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(files: &[(&str, &str)]) -> (Names, Vec<Diagnostic>) {
        let mut modules = Vec::new();
        let mut source = String::new();
        for (name, text) in files {
            modules.push((source.len(), (*name).to_owned()));
            source.push_str(text);
            source.push('\n');
        }
        let module = velo_parser::parse(&source).unwrap();
        let mut diagnostics = vec![];
        let names = Names::collect(&module, &modules, &mut diagnostics);
        (names, diagnostics)
    }

    #[test]
    fn checks_duplicates_across_kinds_in_one_scope() {
        let (names, d) = collect(&[
            (
                "",
                "mod helper\nconst f: Int = 1\nfn f():\n    return\ntype f = Float\nimport std.math as f",
            ),
            ("helper", "fn f():\n    return"),
        ]);
        assert_eq!(d.len(), 3);
        let helper = names.modules[1].0;
        assert_eq!(names.resolve(0, "f").unwrap(), "f");
        assert_eq!(names.resolve(helper, "f").unwrap(), "helper.f");
        assert!(names.resolve(0, "helper.f").is_err());
    }

    #[test]
    fn std_imports_have_canonical_identity() {
        let (names, d) = collect(&[(
            "",
            "import std.math as m\nfrom std.text import byte_len as size\nfrom std.io import print",
        )]);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(names.resolve(0, "size").unwrap(), "std.text.byte_len");
        assert_eq!(names.resolve(0, "m.sqrt").unwrap(), "std.math.sqrt");
        assert_eq!(names.resolve(0, "print").unwrap(), "std.io.print");
        assert!(names.resolve(0, "m.sqrt.extra").is_err());
        assert!(names.resolve(0, "m.unknown").is_err());
    }

    #[test]
    fn import_validation_is_independent_of_use() {
        let (_, d) = collect(&[(
            "",
            "import std.missing\nimport std.io.print\nfrom std.io import unknown\nfrom super import x",
        )]);
        assert_eq!(d.len(), 4, "{d:?}");
    }

    #[test]
    fn spelling_suggestions_only_consider_visible_names() {
        let (names, d) = collect(&[
            ("", "mod helper\nconst COUNT: Int = 1"),
            ("helper", "const HIDDEN: Int = 2"),
        ]);
        assert!(d.is_empty(), "{d:?}");
        assert!(
            names
                .resolve(0, "prnt")
                .unwrap_err()
                .message
                .contains("print")
        );
        assert!(
            names
                .resolve(0, "COUNX")
                .unwrap_err()
                .message
                .contains("COUNT")
        );
        assert!(
            !names
                .resolve(0, "HIDEN")
                .unwrap_err()
                .message
                .contains("HIDDEN")
        );
    }

    #[test]
    fn checks_every_segment_and_does_not_reexport_imports() {
        let (names, d) = collect(&[
            ("", "mod m\nfrom m import Box as B\nimport m.api as api"),
            (
                "m",
                "pub mod api\nmod internal\nimport std.io as io\npub struct Box:\n    pub value: Int",
            ),
            ("m.api", "pub const KEY: Int = 42"),
            ("m.internal", "pub const KEY: Int = 1"),
        ]);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(names.resolve(0, "B").unwrap(), "m.Box");
        assert_eq!(names.resolve(0, "api.KEY").unwrap(), "m.api.KEY");
        assert_eq!(names.resolve(0, "m.api.KEY").unwrap(), "m.api.KEY");
        assert!(names.is_module(0, "api"));
        assert!(!names.is_module(0, "api.KEY"));
        assert!(names.public_path(""));
        assert!(!names.public_path("m.api.KEY"));
        assert!(names.resolve(0, "m.internal.KEY").is_err());
        assert!(names.resolve(0, "m.io.print").is_err());
        assert!(
            names
                .resolve(names.modules[2].0, "super.internal.KEY")
                .is_err()
        );
        assert_eq!(
            names.resolve(names.modules[1].0, "internal.KEY").unwrap(),
            "m.internal.KEY"
        );
    }

    #[test]
    fn super_is_relative_and_private_parent_values_stay_private() {
        let (names, d) = collect(&[
            ("", "mod a\npub const V: Int = 1"),
            (
                "a",
                "pub mod b\nfrom super import V as root_v\npub const V: Int = 2\nconst HIDDEN: Int = 3",
            ),
            ("a.b", "from super import V as parent_v"),
        ]);
        assert!(d.is_empty(), "{d:?}");
        let a = names.modules[1].0;
        let b = names.modules[2].0;
        assert_eq!(names.resolve(a, "root_v").unwrap(), "V");
        assert_eq!(names.resolve(b, "parent_v").unwrap(), "a.V");
        assert_eq!(names.resolve(b, "super.V").unwrap(), "a.V");
        assert!(names.resolve(b, "super.HIDDEN").is_err());
        assert!(names.resolve(b, "V").is_err());
        assert!(names.resolve(0, "super.V").is_err());
    }
}
