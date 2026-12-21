//! 预编译头保存未裁剪的条件树，使用者按本次编译的目标和开关裁剪副本。
use crate::{Block, Expr, ItemKind, Module, Name, Span, StmtKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InlinePolicy {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hints {
    pub inline: InlinePolicy,
    pub cold: bool,
    /// 从函数、方法或所属模块继承的静态所有权检查约束。
    pub noarc: bool,
    /// Callable from outside the program even with no local callers.
    pub exported: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attributes {
    pub derives: Vec<String>,
    /// A C-compatible record or a fieldless C enum, preserving declaration order.
    pub repr_c: bool,
    /// Vectors of this value struct store one dense column per leaf field.
    pub soa: bool,
    /// GPU entry point and its workgroup dimensions, before name resolution.
    pub kernel: Option<[u32; 3]>,
    pub export: Option<String>,
    pub hints: Hints,
    pub cfg: Vec<Cfg>,
    pub forward: bool,
    pub inline: bool,
    pub comptime: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Include {
    pub path: String,
    pub system: bool,
    pub span: Span,
    pub cfg: Vec<Cfg>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroDef {
    pub name: Name,
    pub params: Vec<Name>,
    pub body: MacroBody,
    pub span: Span,
    pub cfg: Vec<Cfg>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MacroBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cfg {
    Os(String),
    Arch(String),
    Opt(String),
    Feature(String),
    Not(Box<Cfg>),
    All(Vec<Cfg>),
    Any(Vec<Cfg>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CfgOptions {
    pub os: String,
    pub arch: String,
    pub opt: String,
    pub features: BTreeSet<String>,
}

impl Default for CfgOptions {
    fn default() -> Self {
        Self {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            opt: "O0".into(),
            features: BTreeSet::new(),
        }
    }
}

impl Cfg {
    pub fn matches(&self, options: &CfgOptions) -> bool {
        match self {
            Self::Os(name) => *name == options.os,
            Self::Arch(name) => {
                *name == options.arch || (name == "arm64" && options.arch == "aarch64")
            }
            Self::Opt(level) => *level == options.opt,
            Self::Feature(name) => options.features.contains(name),
            Self::Not(cond) => !cond.matches(options),
            Self::All(conds) => conds.iter().all(|c| c.matches(options)),
            Self::Any(conds) => conds.iter().any(|c| c.matches(options)),
        }
    }
}

struct Prune<'a> {
    options: &'a CfgOptions,
    removed: Vec<Span>,
}

impl Prune<'_> {
    fn enabled(&mut self, predicates: &mut Vec<Cfg>, span: &Span) -> bool {
        if predicates.iter().all(|cond| cond.matches(self.options)) {
            predicates.clear();
            true
        } else {
            self.removed.push(span.clone());
            false
        }
    }

    fn block(&mut self, block: &mut Block) {
        use StmtKind::*;
        block.statements.retain_mut(|stmt| {
            if !self.enabled(&mut stmt.cfg, &stmt.span) {
                return false;
            }
            match &mut stmt.kind {
                LocalFunction(f) => self.block(&mut f.body),
                Binding { value, .. }
                | Assign { value, .. }
                | Return(Some(value))
                | Expr(value) => {
                    if let crate::ExprKind::Comptime(body) = &mut value.kind {
                        self.block(body);
                    }
                }
                While { body, .. }
                | For { body, .. }
                | Region { body, .. }
                | Loop(body)
                | Defer(body)
                | Unsafe(body) => {
                    self.block(body);
                }
                If {
                    branches,
                    otherwise,
                } => {
                    for (_, body) in branches {
                        self.block(body);
                    }
                    if let Some(body) = otherwise {
                        self.block(body);
                    }
                }
                Match { arms, .. } => {
                    for arm in arms {
                        self.block(&mut arm.body);
                    }
                }
                Try { body, handlers } => {
                    self.block(body);
                    for handler in handlers {
                        self.block(&mut handler.body);
                    }
                }
                _ => {}
            }
            true
        });
    }
}

impl Module {
    /// 文件指令和父模块的 `@noarc mod` 均在合并各文件之前应用。
    /// 保留子模块的标记，使加载器可以沿模块声明继续传播。
    pub fn apply_noarc(&mut self) {
        self.noarc = true;
        for item in &mut self.items {
            match &mut item.kind {
                ItemKind::Function(_) | ItemKind::Module(_) => item.attrs.hints.noarc = true,
                ItemKind::Impl { methods, .. } => {
                    for method in methods {
                        method.attrs.hints.noarc = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// 按当前编译条件选出活动声明和语句。应在展开 include、加载标准库和名称解析之前调用。
    pub fn apply_cfg(&mut self, options: &CfgOptions) {
        let mut prune = Prune {
            options,
            removed: Vec::new(),
        };
        self.includes
            .retain_mut(|i| prune.enabled(&mut i.cfg, &i.span));
        self.macros.retain_mut(|m| {
            if !prune.enabled(&mut m.cfg, &m.span) {
                return false;
            }
            if let MacroBody::Block(body) = &mut m.body {
                prune.block(body);
            }
            true
        });
        self.items.retain_mut(|item| {
            if !prune.enabled(&mut item.attrs.cfg, &item.span) {
                return false;
            }
            match &mut item.kind {
                ItemKind::Function(f) => {
                    prune.block(&mut f.body);
                    // Only a synthesized script entry has a zero-width name.
                    // Its statements may surround ordinary declarations, so
                    // never mark the entire synthetic span as removed.
                    if f.signature.name.text == "main" && f.signature.name.span.is_empty() {
                        let statements = &f.body.statements;
                        let (Some(first), Some(last)) = (statements.first(), statements.last())
                        else {
                            return false;
                        };
                        let start = first.span.start;
                        f.signature.name.span = start..start;
                        f.signature.span = start..start;
                        f.body.span = start..last.span.end;
                        f.span = f.body.span.clone();
                        item.span = f.span.clone();
                    }
                }
                ItemKind::Comptime(body) => prune.block(body),
                ItemKind::Global { value, .. } => {
                    if let crate::ExprKind::Comptime(body) = &mut value.kind {
                        prune.block(body);
                    }
                }
                ItemKind::Impl { methods, .. } => methods.retain_mut(|m| {
                    if !prune.enabled(&mut m.attrs.cfg, &m.span) {
                        return false;
                    }
                    prune.block(&mut m.function.body);
                    true
                }),
                ItemKind::Struct { fields, .. } | ItemKind::Class { fields, .. } => {
                    fields.retain_mut(|field| prune.enabled(&mut field.cfg, &field.span));
                }
                ItemKind::Enum { variants, .. } => {
                    variants.retain_mut(|v| prune.enabled(&mut v.cfg, &v.span));
                }
                _ => {}
            }
            true
        });
        if !prune.removed.is_empty() {
            // 未选中的父节点不再递归，故这些区间两两不交。
            prune.removed.sort_by_key(|s| s.start);
            let active = |span: &Span| {
                let i = prune.removed.partition_point(|d| d.end <= span.start);
                !prune
                    .removed
                    .get(i)
                    .is_some_and(|d| d.contains(&span.start))
            };
            self.docs.retain(|d| active(&d.span));
            self.std_references.retain(|(span, _)| active(span));
            self.std_modules = self.std_references.iter().map(|(_, n)| n.clone()).collect();
        }
    }
}
