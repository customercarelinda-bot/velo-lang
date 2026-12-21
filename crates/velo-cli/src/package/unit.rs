//! 一个 .vl 模块及它的头文件、配套实现共享同一命名空间。
//! 显式栈区分正在解析的路径和已经完成的路径，避免文件递归耗尽线程栈。
use super::*;
use crate::project::{Input, read_source};
use velo_ast::Include;
use velo_cli::includes::{companion, locate, needs_impl};

enum Edge {
    Enter(PathBuf, Include),
    Leave(PathBuf),
}

fn edges(work: &mut Vec<Edge>, path: &Path, unit: &mut Module) {
    work.extend(
        unit.includes
            .drain(..)
            .rev()
            .map(|inc| Edge::Enter(path.to_owned(), inc)),
    );
}

impl Package {
    fn append_part(
        &mut self,
        path: &Path,
        input: &Input,
        lang: Language,
        color: bool,
    ) -> Result<Module, String> {
        let text = read_source(path, lang, color)?;
        self.text.push('\n');
        let base = self.text.len();
        let mut parsed = input.parse(path, &text, base);
        let owner = self.modules.last().unwrap().1.clone();
        self.modules.push((base, owner));
        self.paths.push(path.to_owned());
        self.text.push_str(&text);
        self.ends.push(self.text.len());
        if !parsed.diagnostics.is_empty() {
            return Err(self.render(&parsed.diagnostics, lang, color));
        }
        parsed.module.apply_cfg(&input.cfg);
        Ok(parsed.module)
    }

    pub(super) fn unit(
        &mut self,
        mut module: Module,
        input: &Input,
        lang: Language,
        color: bool,
    ) -> Result<Module, String> {
        module.apply_cfg(&input.cfg);
        let entry = self.paths.last().unwrap().clone();
        let header_root = entry.extension().is_some_and(|e| e == "vlh");
        if !module.includes.is_empty() || header_root {
            let (dirs, root) = input.search_paths(&entry)?;
            let mut completed = BTreeSet::new();
            let mut trace = vec![];
            let mut work = vec![];
            let mut implementations = VecDeque::new();
            let canonical = entry
                .canonicalize()
                .map_err(|e| format!("{}: {e}", label(&entry)))?;
            let mut sources = BTreeSet::from([canonical.clone()]);
            if header_root {
                trace.push(canonical.clone());
                work.push(Edge::Leave(canonical.clone()));
                if needs_impl(&module) {
                    if let Some(path) = companion(&canonical, &entry, &dirs, &root) {
                        implementations.push_back(path);
                    }
                }
            }
            edges(&mut work, &entry, &mut module);
            loop {
                let path = match work.pop() {
                    Some(Edge::Leave(path)) => {
                        trace.pop();
                        completed.insert(path);
                        continue;
                    }
                    Some(Edge::Enter(parent, inc)) => {
                        let path = locate(&parent, &inc, &dirs)
                            .map_err(|d| self.render(&[d], lang, color))?;
                        if completed.contains(&path) {
                            continue;
                        }
                        if trace.contains(&path) {
                            let chain = trace
                                .iter()
                                .chain([&path])
                                .map(|p| label(p))
                                .collect::<Vec<_>>()
                                .join(" -> ");
                            let d = Diagnostic {
                                span: inc.span,
                                message: format!("循环包含 {chain} / Include cycle {chain}").into(),
                                help: "移除回到上游头文件的 include，或把共用声明提取到独立头文件 / Break the cycle or extract shared declarations",
                            };
                            return Err(self.render(&[d], lang, color));
                        }
                        trace.push(path.clone());
                        work.push(Edge::Leave(path.clone()));
                        path
                    }
                    // 配套实现可再次包含自己的头，必须先完成头文件 DFS 再读实现。
                    None => {
                        let Some(path) = implementations.pop_front() else {
                            break;
                        };
                        let path = path
                            .canonicalize()
                            .map_err(|e| format!("{}: {e}", label(&path)))?;
                        if !sources.insert(path.clone()) {
                            continue;
                        }
                        path
                    }
                };
                let mut part = self.append_part(&path, input, lang, color)?;
                if module.noarc {
                    part.apply_noarc();
                }
                if path.extension().is_some_and(|e| e == "vlh") && needs_impl(&part) {
                    if let Some(implementation) = companion(&path, &entry, &dirs, &root) {
                        implementations.push_back(implementation);
                    }
                }
                edges(&mut work, &path, &mut part);
                module.items.extend(part.items);
                module.macros.extend(part.macros);
                module.docs.extend(part.docs);
                module.std_modules.extend(part.std_modules);
                module.std_references.extend(part.std_references);
            }
        }
        module.span.end = self.text.len();
        if !module.macros.is_empty()
            || module.items.iter().any(|i| !i.attrs.derives.is_empty())
            || self.text[module.span.clone()].contains('!')
        {
            let mut next = self.text.len() + 1;
            let issues = velo_sema::macros::expand_at(&mut module, &mut next, &mut self.origins);
            if !issues.is_empty() {
                return Err(self.render(&issues, lang, color));
            }
            // 与接下来的 mod 完全隔离。ends 保存真实边界，填充字节不会显示在诊断中。
            if next > self.text.len() + 1 {
                self.text
                    .extend(std::iter::repeat_n(' ', next - self.text.len() - 1));
                module.span.end = self.text.len();
            }
        }
        if needs_impl(&module) {
            let issues = velo_sema::headers::link(&mut module);
            if !issues.is_empty() {
                return Err(self.render(&issues, lang, color));
            }
        }
        Ok(module)
    }
}
