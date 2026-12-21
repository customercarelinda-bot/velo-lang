//! 从包根的 mod 声明加载文件。字节区间在合并的语法树中全局唯一，
//! 输出诊断时再还原文件名与文件内字节位置。

#[path = "package/unit.rs"]
mod unit;
use crate::project::label;
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use velo_ast::{Diagnostic, ItemKind, Language, Module, Name, Span};

#[derive(Debug)]
pub struct Package {
    pub module: Module,
    pub modules: Vec<(usize, String)>,
    paths: Vec<PathBuf>,
    local_count: usize,
    text: String,
    origins: Vec<(Span, Span)>,
    ends: Vec<usize>,
}

impl Package {
    // 宏展开在当前模块后保留独立坐标，诊断与运行时栈帧仍指向真实源码。
    fn original(&self, span: &Span) -> Span {
        velo_sema::original_span(&self.origins, span)
    }

    pub fn local_files(&self) -> &[PathBuf] {
        &self.paths[..self.local_count]
    }

    /// Restore original coordinates after merging headers and expanding macros.
    pub fn debug_locations(&self) -> impl Fn(usize) -> velo_ir::SourcePoint + '_ {
        let starts: Vec<_> = std::iter::once(0)
            .chain(self.text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let paths: Vec<_> = self
            .paths
            .iter()
            .map(|p| {
                p.canonicalize()
                    .map(|full| label(&full))
                    .unwrap_or_else(|_| label(p))
            })
            .collect();
        move |offset| {
            let at = self.original(&(offset..offset)).start;
            let file = self
                .modules
                .partition_point(|(start, _)| *start <= at)
                .saturating_sub(1);
            let first = starts.partition_point(|&s| s < self.modules[file].0);
            let index = starts.partition_point(|&s| s <= at).saturating_sub(1);
            let column = self
                .text
                .get(starts[index]..at)
                .map_or(1, |s| s.chars().count() + 1);
            velo_ir::SourcePoint {
                path: paths[file].clone(),
                line: (index.saturating_sub(first) + 1) as u32,
                column: column as u32,
            }
        }
    }

    pub fn local_source(&self, at: usize) -> Option<&Path> {
        let at = self.original(&(at..at)).start;
        let i = self.modules.partition_point(|(start, _)| *start <= at) - 1;
        self.local_files().get(i).map(PathBuf::as_path)
    }

    /// 将合并后 AST 的字节位置还原成原始文件中的 1 起始行号和 Unicode 列号。
    /// 按文件构建一次行索引，避免为每个泛型实例从源码开头重复扫描。
    pub fn source_map(
        &self,
        analysis: &velo_sema::Analysis,
        program: &velo_ir::Program,
    ) -> velo_codegen::SourceMap {
        let starts: Vec<_> = std::iter::once(0)
            .chain(self.text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        program
            .functions
            .keys()
            .filter_map(|symbol| {
                // 闭包偏移相对最外层语义实例。前文长度变化时符号保持稳定。
                let (name, at) = match analysis.instances.get(symbol) {
                    Some(instance) => (symbol.clone(), instance.span.start),
                    None => {
                        let (parent, start) = symbol.rsplit_once("$lambda")?;
                        let root = parent.split("$lambda").next()?.trim_end_matches("$unpack");
                        let base = analysis.instances.get(root)?.span.start;
                        (
                            format!("{parent}::<lambda>"),
                            base.wrapping_add(start.parse::<usize>().ok()?),
                        )
                    }
                };
                let at = self.original(&(at..at)).start;
                let file = self.modules.partition_point(|(start, _)| *start <= at) - 1;
                let first = starts.partition_point(|&start| start < self.modules[file].0);
                let index = starts.partition_point(|&start| start <= at) - 1;
                let column = self.text.get(starts[index]..at)?.chars().count() + 1;
                Some((
                    symbol.clone(),
                    velo_rt::Frame {
                        function: name,
                        file: label(&self.paths[file]),
                        line: (index - first + 1) as u32,
                        column: column as u32,
                    },
                ))
            })
            .collect()
    }

    fn source(&self, file: usize) -> &str {
        &self.text[self.modules[file].0..self.ends[file]]
    }

    fn report(
        &self,
        file: usize,
        errors: &[Diagnostic],
        language: Language,
        color: bool,
    ) -> String {
        Diagnostic::render_all(
            errors,
            &label(&self.paths[file]),
            self.source(file),
            language,
            color,
        )
    }

    pub fn render(&self, diagnostics: &[Diagnostic], language: Language, color: bool) -> String {
        let mut by_file = vec![Vec::new(); self.modules.len()];
        for error in diagnostics {
            let span = self.original(&error.span);
            let file = self
                .modules
                .partition_point(|(start, _)| *start <= span.start)
                - 1;
            let base = self.modules[file].0;
            let mut local = error.clone();
            local.span = span.start - base..span.end.saturating_sub(base);
            by_file[file].push(local);
        }
        by_file
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_empty())
            .map(|(index, group)| self.report(index, group, language, color))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct Pending {
    owner: usize,
    name: Name,
    path: PathBuf,
    library: bool,
    noarc: bool,
}

fn children<'a>(
    owner: usize,
    module: &'a Module,
    base: &'a Path,
) -> impl Iterator<Item = Pending> + 'a {
    module.items.iter().filter_map(move |item| {
        if let ItemKind::Module(name) = &item.kind {
            Some(Pending {
                owner,
                name: name.clone(),
                path: base.join(&name.text).with_extension("vl"),
                library: false,
                noarc: item.attrs.hints.noarc,
            })
        } else {
            None
        }
    })
}

pub fn load(
    root: &Path,
    source: String,
    module: Module,
    input: &crate::project::Input,
    language: Language,
    color: bool,
) -> Result<Package, String> {
    let mut package = Package {
        module: Module::default(),
        ends: vec![source.len()],
        origins: vec![],
        modules: vec![(0, String::new())],
        paths: vec![root.to_owned()],
        text: source,
        local_count: 1,
    };
    package.module = package.unit(module, input, language, color)?;
    let mut visited = BTreeSet::from([root.canonicalize().unwrap_or_else(|_| root.to_owned())]);
    let pending = children(0, &package.module, root.parent().unwrap_or(Path::new(""))).collect();
    package.load_tree(pending, &mut visited, input, language, color)?;
    package.local_count = package.modules.len();

    // 等所有本地文件都已解析，才能知道子模块是否导入了项目自己的库。
    let mut libraries = VecDeque::new();
    for (alias, path) in input.libraries(root, &package.module)? {
        let root_end = package
            .modules
            .iter()
            .find(|(_, n)| !n.is_empty())
            .map_or(usize::MAX, |m| m.0);
        let name = crate::manifest::declare_library(&mut package.module, root_end, alias);
        libraries.push_back(Pending {
            owner: 0,
            name,
            path,
            library: true,
            noarc: false,
        });
    }
    package.load_tree(libraries, &mut visited, input, language, color)?;
    let first = package.modules.len();
    let errors = input
        .db
        .load_stdlib(&mut package.module, &mut package.modules, BTreeSet::new());
    for (start, name) in &package.modules[first..] {
        package.text.push('\n');
        debug_assert_eq!(package.text.len(), *start);
        package
            .paths
            .push(PathBuf::from("stdlib").join(velo_sema::stdlib::relative_path(name).unwrap()));
        package
            .text
            .push_str(velo_sema::stdlib::source(name).unwrap());
        package.ends.push(package.text.len());
    }
    if !errors.is_empty() {
        return Err(package.render(&errors, language, color));
    }
    Ok(package)
}

impl Package {
    fn load_tree(
        &mut self,
        mut pending: VecDeque<Pending>,
        visited: &mut BTreeSet<PathBuf>,
        input: &crate::project::Input,
        language: Language,
        color: bool,
    ) -> Result<(), String> {
        let mut declared = BTreeSet::new();
        while let Some(Pending {
            owner,
            name,
            path,
            library,
            noarc,
        }) = pending.pop_front()
        {
            let qualified = if owner == 0 {
                name.text.clone()
            } else {
                format!("{}.{}", self.modules[owner].1, name.text)
            };
            // 重复的 mod 声明由统一的模块符号表诊断。
            if !declared.insert(qualified.clone()) {
                continue;
            }
            let display = label(&path);
            let failure = |err: std::io::Error| {
                let error = Diagnostic {
                span: name.span.clone(),
                message: format!(
                    "无法读取子模块 {display}（{err}） / Cannot read submodule {display} ({err})"
                )
                .into(),
                help: "检查模块名和相应的 .vl 文件 / Check the module name and its .vl file",
            };
                self.render(&[error], language, color)
            };
            let canonical = path.canonicalize().map_err(failure)?;
            if !visited.insert(canonical) {
                return Err(self.render(
                    &[Diagnostic {
                        span: name.span,
                        message: "模块文件重复加载或形成循环 / Duplicate or cyclic module file"
                            .into(),
                        help: "同一文件只声明为一个模块 / Declare each file as a single module",
                    }],
                    language,
                    color,
                ));
            }
            let text =
                crate::decode_source(&display, fs::read(&path).map_err(failure)?, language, color)?;
            // 分文件解析，避免字符串或括号跨文件闭合，并保留唯一的全局字节范围。
            self.text.push('\n');
            let mut parsed = input.parse(&path, &text, self.text.len());
            // 依赖入口和直接子模块同级。普通子模块则在以父模块命名的目录中。
            let base = if library {
                path.parent().unwrap_or(Path::new("")).to_owned()
            } else {
                path.with_extension("")
            };
            let index = self.modules.len();
            self.modules.push((self.text.len(), qualified));
            self.paths.push(path);
            self.text.push_str(&text);
            self.ends.push(self.text.len());
            if !parsed.diagnostics.is_empty() {
                return Err(self.render(&parsed.diagnostics, language, color));
            }
            if noarc {
                // 对当前翻译单元的副本应用父模块标记，不改动由内容寻址的 AST。
                parsed.module.apply_noarc();
            }
            let unit = self.unit(parsed.module, input, language, color)?;
            pending.extend(children(index, &unit, &base));
            self.module.items.extend(unit.items);
            self.module.docs.extend(unit.docs);
            self.module.std_modules.extend(unit.std_modules);
            self.module.std_references.extend(unit.std_references);
            self.module.span.end = self.text.len();
        }
        Ok(())
    }
}
