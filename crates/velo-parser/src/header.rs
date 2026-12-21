//! 头文件项与条件树均按源文件独立解析。路径解析、声明配对和宏展开需要完整翻译单元。
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Decorators {
    pub attrs: Attributes,
    pub link: Option<String>,
    pub test: bool,
    pub external: Option<String>,
    pub intrinsic: bool,
}

impl Parser<'_> {
    fn predicate(&mut self) -> PResult<Cfg> {
        self.nested(|p| {
            if p.eat(K::Keyword("not")) {
                p.expect(K::LParen)?;
                let inner = p.predicate()?;
                p.expect(K::RParen)?;
                return Ok(Cfg::Not(Box::new(inner)));
            }
            let key = p.name()?;
            let ctor = match key.text.as_str() {
                "all" | "any" => {
                    p.expect(K::LParen)?;
                    let terms = p.list(K::RParen, false, Self::predicate)?;
                    return Ok(if key.text == "all" {Cfg::All(terms)} else {Cfg::Any(terms)});
                }
                "os" => Cfg::Os,
                "arch" => Cfg::Arch,
                "opt" => Cfg::Opt,
                "feature" => Cfg::Feature,
                _ => return Err(Diagnostic {
                    span: key.span,
                    message: "未知的条件编译项 / Unknown cfg predicate".into(),
                    help: "使用 os、arch、opt、feature、not、all 或 any / Use os, arch, opt, feature, not, all or any",
                }),
            };
            p.expect(K::Eq)?;
            if p.kind()!=K::String {
                return Err(p.error("条件值必须是字符串 / Expected a cfg string",
                    "给条件值加双引号，例如 os = \"windows\" / Quote the value, for example os = \"windows\""));
            }
            let token=p.bump();
            let value=token.value.unwrap_or_default();
            if value.is_empty() || value.chars().any(char::is_control) {
                return Err(Diagnostic {
                    span: token.span,
                    message: "条件编译值不能为空或包含控制字符 / Invalid cfg value".into(),
                    help: "填写非空条件值 / Specify a nonempty value",
                });
            }
            if key.text=="opt" && !matches!(value.as_str(),"O0"|"O1"|"O2"|"O3") {
                return Err(Diagnostic {
                    span: token.span,
                    message: "不支持的优化等级 / Unsupported optimization level".into(),
                    help: "使用 \"O0\"、\"O1\"、\"O2\" 或 \"O3\" / Use \"O0\", \"O1\", \"O2\" or \"O3\"",
                });
            }
            Ok(ctor(value))
        })
    }

    pub(super) fn decorators(&mut self) -> PResult<Decorators> {
        self.attributes(None)
    }

    fn workgroup(&mut self) -> PResult<[u32; 3]> {
        if !self.eat(K::LParen) {
            return Ok([64, 1, 1]);
        }
        let key = self.name()?;
        if key.text != "workgroup" {
            return Err(Diagnostic {
                span: key.span,
                message: "未知的内核属性 / Unknown kernel option".into(),
                help: "使用 @kernel(workgroup = [16, 16, 1]) / Specify the three workgroup dimensions",
            });
        }
        self.expect(K::Eq)?;
        self.expect(K::LBracket)?;
        let mut dims = [0; 3];
        for (index, dim) in dims.iter_mut().enumerate() {
            if index != 0 {
                self.expect(K::Comma)?;
            }
            let text = self.text().replace('_', "");
            let span = self.current().span.clone();
            self.expect(K::Integer)?;
            *dim = text.parse().map_err(|_| Diagnostic {
                span,
                message: "无效的工作组维度 / Invalid workgroup dimension".into(),
                help: "使用正十进制整数 / Use a positive decimal integer",
            })?;
        }
        self.eat(K::Comma);
        self.expect(K::RBracket)?;
        self.expect(K::RParen)?;
        Ok(dims)
    }

    pub(super) fn attributes(
        &mut self,
        mut branch: Option<&mut Option<bool>>,
    ) -> PResult<Decorators> {
        let mut d = Decorators::default();
        while self.eat(K::At) {
            let attribute = self.name()?;
            match attribute.text.as_str() {
                "derive" => {
                    self.expect(K::LParen)?;
                    loop {
                        let name = self.name()?;
                        if !matches!(
                            name.text.as_str(),
                            "Debug" | "Clone" | "Eq" | "Json" | "Save"
                        ) || d.attrs.derives.contains(&name.text)
                        {
                            return Err(Diagnostic {
                                span: name.span,
                                message: format!(
                                    "未知或重复的派生项 {} / Unknown or duplicate derive",
                                    name.text
                                )
                                .into(),
                                help: "可选 Debug, Clone, Eq, Json, Save / Select each derive at most once",
                            });
                        }
                        d.attrs.derives.push(name.text);
                        if !self.eat(K::Comma) || self.kind() == K::RParen {
                            break;
                        }
                    }
                    self.expect(K::RParen)?;
                    if matches!(self.kind(), K::Keyword("struct" | "pub")) {
                        break;
                    }
                }
                "soa" if !d.attrs.soa => {
                    d.attrs.soa = true;
                    if matches!(self.kind(), K::Keyword("struct" | "pub")) {
                        break;
                    }
                }
                "repr" if !d.attrs.repr_c => {
                    self.expect(K::LParen)?;
                    let name = self.name()?;
                    if name.text != "C" {
                        return Err(Diagnostic {
                            span: name.span,
                            message: "不支持此内存布局 / Unsupported representation".into(),
                            help: "结构体和无载荷枚举可使用 @repr(C) / Use @repr(C) on a struct or a fieldless enum".into(),
                        });
                    }
                    self.expect(K::RParen)?;
                    d.attrs.repr_c = true;
                    if matches!(self.kind(), K::Keyword("struct" | "enum" | "pub")) {
                        break;
                    }
                }
                "link" if d.link.is_none() => {
                    self.expect(K::LParen)?;
                    let library = self.current().clone();
                    if !self.eat(K::RawString) {
                        self.expect(K::String)?;
                    }
                    self.expect(K::RParen)?;
                    let name = library.value.unwrap_or_default();
                    if name.trim().is_empty() || name.chars().any(char::is_control) {
                        return Err(Diagnostic {
                            span: library.span,
                            message: "动态库名称无效 / Invalid library name".into(),
                            help:
                                "填写非空的系统库名或路径 / Supply a nonempty library name or path"
                                    .into(),
                        });
                    }
                    d.link = Some(name);
                    if self.contextual("extern") || self.kind() == K::Keyword("pub") {
                        break;
                    }
                }
                "kernel" if d.attrs.kernel.is_none() => {
                    d.attrs.kernel = Some(self.workgroup()?);
                    if matches!(self.kind(), K::Keyword("fn" | "pub")) {
                        break;
                    }
                }
                "cfg" => {
                    self.expect(K::LParen)?;
                    d.attrs.cfg.push(self.predicate()?);
                    self.expect(K::RParen)?;
                }
                "inline" if !d.attrs.inline => {
                    d.attrs.inline = true;
                    if self.eat(K::LParen) {
                        let arg = self.name()?;
                        d.attrs.hints.inline = match arg.text.as_str() {
                            "always" => InlinePolicy::Always,
                            "never" => InlinePolicy::Never,
                            _ => {
                                return Err(Diagnostic {
                                    span: arg.span,
                                    message: "无效的内联策略 / Invalid inline policy".into(),
                                    help: "使用 @inline、@inline(always) 或 @inline(never) / Choose an inline policy",
                                });
                            }
                        };
                        self.expect(K::RParen)?;
                    }
                }
                "cold" if !d.attrs.hints.cold => d.attrs.hints.cold = true,
                "noarc" if !d.attrs.hints.noarc => {
                    d.attrs.hints.noarc = true;
                    if matches!(self.kind(), K::Keyword("fn" | "pub" | "mod"))
                        || self.contextual("async")
                        || self.contextual("comptime")
                    {
                        break;
                    }
                }
                "likely" | "unlikely" if branch.as_deref().is_some_and(Option::is_none) => {
                    if let Some(value) = branch.as_deref_mut() {
                        *value = Some(attribute.text == "likely");
                    }
                }
                "comptime" if !d.attrs.comptime => d.attrs.comptime = true,
                "test" if !d.test => d.test = true,
                "intrinsic" if !d.intrinsic => d.intrinsic = true,
                "export" if d.attrs.export.is_none() => {
                    self.expect(K::LParen)?;
                    let symbol = self.current().clone();
                    self.expect(K::String)?;
                    self.expect(K::RParen)?;
                    let name = symbol.value.unwrap_or_default();
                    if name.is_empty() || name.chars().any(char::is_control) {
                        return Err(Diagnostic {
                            span: symbol.span,
                            message: "导出名称无效 / Invalid export name".into(),
                            help: "使用非空名称，例如 @export(\"add\") / Provide a nonempty export name",
                        });
                    }
                    d.attrs.export = Some(name);
                    d.attrs.hints.exported = true;
                    if matches!(self.kind(), K::Keyword("fn" | "pub")) {
                        break;
                    }
                }
                "extern" if d.external.is_none() => {
                    self.expect(K::LParen)?;
                    d.external = self.current().value.clone();
                    if d.external.as_deref().is_some_and(|n| n.starts_with('$')) {
                        return Err(self.error(
                            "内部符号保留给编译器 / Reserved internal symbol",
                            "应用层 C 接口请使用 extern \"C\" fn / Declare an extern \"C\" fn",
                        ));
                    }
                    self.expect(K::String)?;
                    self.expect(K::RParen)?;
                }
                _ => {
                    return Err(Diagnostic {
                        span: attribute.span,
                        message: "未知或重复的属性 / Unknown or duplicate attribute".into(),
                        help: "检查属性拼写、重复和位置，@likely 与 @unlikely 用于 if 或 while / Check names, repetition and placement",
                    });
                }
            }
            self.expect(K::Newline)?;
        }
        Ok(d)
    }

    pub(super) fn cfg_only(&mut self) -> PResult<Vec<Cfg>> {
        self.conditions(None)
    }

    pub(super) fn conditions(&mut self, branch: Option<&mut Option<bool>>) -> PResult<Vec<Cfg>> {
        let d = self.attributes(branch)?;
        self.condition_attrs(d)
    }

    pub(super) fn condition_attrs(&self, d: Decorators) -> PResult<Vec<Cfg>> {
        if d.attrs.inline
            || !d.attrs.derives.is_empty()
            || d.link.is_some()
            || d.attrs.repr_c
            || d.attrs.soa
            || d.attrs.kernel.is_some()
            || d.attrs.hints.cold
            || d.attrs.hints.noarc
            || d.attrs.hints.exported
            || d.attrs.comptime
            || d.test
            || d.intrinsic
            || d.external.is_some()
        {
            return Err(self.error(
                "此处仅支持 @cfg / Only @cfg is allowed here",
                "将函数属性移到函数声明之前 / Put function attributes on a function",
            ));
        }
        Ok(d.attrs.cfg)
    }

    pub(super) fn declaration_prefix(&mut self, attrs: &mut Attributes) -> PResult<bool> {
        let mut public = self.eat(K::Keyword("pub"));
        if self.eat_contextual("comptime") {
            if attrs.comptime {
                return Err(self.error(
                    "重复的 comptime / Duplicate comptime",
                    "选择 comptime fn 或 @comptime / Use comptime fn or @comptime",
                ));
            }
            attrs.comptime = true;
            public = public || self.eat(K::Keyword("pub"));
        }
        Ok(public)
    }

    pub(super) fn include(&mut self, start: usize, cfg: Vec<Cfg>) -> PResult<()> {
        let system = self.kind() == K::IncludePath;
        let path=match self.kind() {
            K::IncludePath=>self.text()[1..self.text().len()-1].to_owned(),
            K::String=>self.current().value.clone().unwrap_or_default(),
            _=>return Err(self.error("缺少头文件路径 / Expected a header path",
                "使用 include \"file.vlh\" 或 include <file.vlh> / Use a quoted path or an angle-bracket path")),
        };
        if !path.ends_with(".vlh") || path.chars().any(char::is_control) {
            return Err(self.error(
                "无效的头文件路径 / Invalid header path",
                "使用扩展名为 .vlh 的头文件 / Use a file ending in .vlh",
            ));
        }
        self.bump();
        self.expect(K::Newline)?;
        self.includes.push(Include {
            path,
            system,
            span: self.span_from(start),
            cfg,
        });
        Ok(())
    }

    pub(super) fn macro_def(&mut self, start: usize, cfg: Vec<Cfg>) -> PResult<()> {
        let name = self.name()?;
        self.expect(K::LParen)?;
        let params = self.list(K::RParen, true, Self::name)?;
        let mut names = BTreeSet::new();
        for param in &params {
            if !names.insert(&param.text) {
                return Err(Diagnostic {
                    span: param.span.clone(),
                    message: "重复的宏参数 / Duplicate macro parameter".into(),
                    help: "给每个宏参数不同的名称 / Use distinct macro parameter names",
                });
            }
        }
        let body = if self.eat(K::Eq) || self.eat(K::FatArrow) {
            let value = self.value_list()?;
            self.expect(K::Newline)?;
            MacroBody::Expr(value)
        } else {
            MacroBody::Block(self.block()?)
        };
        self.macros.push(MacroDef {
            name,
            params,
            body,
            span: self.span_from(start),
            cfg,
        });
        Ok(())
    }
}
