//! 模块项、签名、泛型约束和类型。
use super::*;

impl Parser<'_> {
    // include、macro 和 comptime 等仍可作脚本变量，只有声明位置才是关键字。
    fn starts_item(&self) -> bool {
        match self.kind() {
            K::Keyword(
                "pub" | "fn" | "import" | "from" | "mod" | "const" | "static" | "type" | "struct"
                | "class" | "enum" | "trait" | "impl",
            ) => true,
            K::Ident => match self.text() {
                "async" => self.peek(1) == K::Keyword("fn"),
                "comptime" => matches!(self.peek(1), K::Keyword("fn" | "pub") | K::Colon),
                "extern" => self.peek(1) == K::String,
                "include" => matches!(self.peek(1), K::IncludePath | K::String),
                "macro" => self.peek(1) == K::Ident,
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn item(&mut self, script: &mut Vec<Stmt>) -> PResult<Option<Item>> {
        let start = self.current().span.start;
        let mut likely = None;
        let decorators = self.attributes((!self.header).then_some(&mut likely))?;
        if !self.header && (likely.is_some() || !self.starts_item()) {
            let cfg = self.condition_attrs(decorators)?;
            script.push(self.statement_body(start, cfg, likely)?);
            return Ok(None);
        }
        let header::Decorators {
            mut attrs,
            link,
            external,
            test,
            intrinsic,
        } = decorators;
        if intrinsic {
            return Err(self.error(
                "内建属性仅限向量方法 / Intrinsic is reserved for SIMD methods",
                "在普通函数声明上移除 @intrinsic / Remove @intrinsic from ordinary functions",
            ));
        }
        if self.starts_comptime_block()
            && attrs.derives.is_empty()
            && !test
            && !attrs.repr_c
            && !attrs.soa
            && link.is_none()
            && external.is_none()
            && !attrs.comptime
            && !attrs.inline
            && !attrs.hints.cold
            && !attrs.hints.noarc
            && !attrs.hints.exported
            && attrs.kernel.is_none()
        {
            self.bump();
            let kind = ItemKind::Comptime(self.block()?);
            return Ok(Some(Item {
                attrs,
                public: false,
                kind,
                span: self.span_from(start),
            }));
        }
        let public = self.declaration_prefix(&mut attrs)?;
        if !attrs.derives.is_empty() && self.kind() != K::Keyword("struct") {
            return Err(self.error(
                "@derive 仅适用于结构体 / Expected struct after @derive",
                "请将 @derive 放在 struct 前 / Put @derive before a struct",
            ));
        }
        if attrs.soa && (self.kind() != K::Keyword("struct") || attrs.repr_c) {
            return Err(self.error(
                "无效的分列存储声明 / Invalid @soa target",
                "仅用于非 C 布局的值结构体 / Use @soa on a value struct without @repr(C)",
            ));
        }
        if attrs.repr_c && !matches!(self.kind(), K::Keyword("struct" | "enum")) {
            return Err(self.error(
                "不支持此声明的 C 布局 / Invalid @repr(C) target",
                "请标记结构体或无载荷枚举 / Use a struct or a fieldless enum",
            ));
        }
        let extern_c = self.eat_contextual("extern");
        if extern_c {
            let abi = self.current().clone();
            self.expect(K::String)?;
            if abi.value.as_deref() != Some("C") {
                return Err(Diagnostic {
                    span: abi.span,
                    message: "不支持此外部 ABI / Unsupported external ABI".into(),
                    help: "使用 extern \"C\" fn / Use extern \"C\" fn".into(),
                });
            }
            if self.kind() != K::Keyword("fn")
                || test
                || external.is_some()
                || attrs.comptime
                || attrs.inline
                || attrs.hints.cold
                || attrs.hints.noarc
                || attrs.export.is_some()
                || attrs.kernel.is_some()
            {
                return Err(self.error(
                    "C 声明必须是独立同步函数 / Invalid C declaration",
                    "仅声明 extern \"C\" fn 的签名 / Declare a synchronous extern \"C\" fn signature",
                ));
            }
        } else if link.is_some() {
            return Err(self.error(
                "@link 需要外部 C 函数 / Expected a C declaration after @link",
                "请将 @link 放在 extern \"C\" fn 前 / Use @link before extern \"C\" fn",
            ));
        }
        let is_function = self.kind() == K::Keyword("fn")
            || (self.contextual("async") && self.peek(1) == K::Keyword("fn"));
        if attrs.kernel.is_some()
            && (self.kind() != K::Keyword("fn")
                || test
                || attrs.comptime
                || attrs.export.is_some()
                || external.is_some()
                || attrs.inline
                || attrs.hints.cold)
        {
            return Err(self.error(
                "内核要求独立的同步函数 / Invalid kernel declaration",
                "使用 @kernel 修饰同步顶层函数 / Apply @kernel to a synchronous top-level function",
            ));
        }
        if attrs.hints.noarc && !is_function && self.kind() != K::Keyword("mod") {
            return Err(self.error(
                "@noarc 需要函数或模块声明 / Expected a function or module after @noarc",
                "将 @noarc 放在 fn 或 mod 前，文件级指令写作 @noarc module / Use @noarc before fn or mod, or @noarc module at file start",
            ));
        }
        if attrs.hints.exported
            && (external.is_some() || test || attrs.comptime || self.kind() != K::Keyword("fn"))
        {
            return Err(self.error(
                "导出要求同步函数 / Expected a synchronous export",
                "将 @export 用于普通函数 / Use @export on a regular function",
            ));
        }
        if (test || external.is_some() || attrs.inline || attrs.hints.cold || attrs.comptime)
            && !is_function
        {
            return Err(self.error(
                "函数属性后缺少声明 / Expected a function after attribute",
                "在下一行声明 fn / Declare fn on the following line",
            ));
        }
        if external.is_some()
            && (test
                || attrs.inline
                || attrs.hints.cold
                || attrs.comptime
                || self.kind() != K::Keyword("fn"))
        {
            return Err(self.error("外部函数属性冲突 / Conflicting external function attributes",
                "仅在同步外部函数签名上使用 @extern / Use @extern on a synchronous external function signature"));
        }
        if !public && self.eat_contextual("include") {
            self.include(start, attrs.cfg)?;
            return Ok(None);
        }
        if self.eat_contextual("macro") {
            self.macro_def(start, attrs.cfg)?;
            return Ok(None);
        }
        let kind = match self.kind() {
            K::Keyword("import") if !public => {
                self.bump();
                let path = self.path()?;
                let alias = self.alias()?;
                self.expect(K::Newline)?;
                ItemKind::Import { path, alias }
            }
            K::Keyword("from") if !public => {
                self.bump();
                let path = self.path()?;
                self.expect(K::Keyword("import"))?;
                let names = self.list(K::Newline, false, |p| {
                    let name = p.member_name()?;
                    let alias = p.alias()?;
                    Ok(Imported { span: p.span_from(name.span.start), name, alias })
                })?;
                ItemKind::FromImport { path, names }
            }
            K::Keyword("mod") => {
                self.bump();
                let name = self.name()?;
                self.expect(K::Newline)?;
                ItemKind::Module(name)
            }
            K::Keyword("const" | "static") => {
                let storage = if self.bump().kind == K::Keyword("const") { Storage::Const } else { Storage::Static };
                let name = self.name()?;
                self.expect(K::Colon)?;
                let ty = self.ty()?;
                self.expect(K::Eq)?;
                let value = if self.starts_comptime_block() {
                    self.comptime_expr()?
                } else {
                    let value = self.expr()?;
                    self.expect(K::Newline)?;
                    value
                };
                ItemKind::Global { storage, name, ty, value }
            }
            K::Keyword("type") => {
                self.bump();
                let name = self.name()?;
                let generics = self.generics()?;
                self.expect(K::Eq)?;
                let ty = self.ty()?;
                self.expect(K::Newline)?;
                ItemKind::Alias { name, generics, ty }
            }
            K::Keyword("fn") if external.is_some() || extern_c => {
                let signature = self.signature(false)?;
                let external = if extern_c {
                    let symbol = &signature.name.text;
                    Some(match link {
                        Some(lib) => format!("{C_ABI_PREFIX}{lib}:{symbol}"),
                        None => format!("{C_ABI_PREFIX}{symbol}"),
                    })
                } else {
                    external
                };
                let end = self.current().span.start;
                self.expect(K::Newline)?;
                ItemKind::Function(Function {
                    signature,
                    external,
                    test: false,
                    body: Block { statements: Vec::new(), span: end..end },
                    span: start..end,
                })
            }
            _ if is_function => {
                let mut f = self.function(false, Some(&mut attrs))?;
                f.test = test;
                ItemKind::Function(f)
            }
            K::Keyword("struct" | "class" | "enum" | "trait") => {
                let keyword = self.bump().kind;
                let name = self.name()?;
                let generics = self.generics()?;
                let bounds = self.bounds()?;
                let header = TypeHeader {
                    span: self.span_from(name.span.start),
                    name,
                    generics,
                    bounds,
                };
                attrs.forward = self.header && self.eat(K::Newline);
                match keyword {
                    K::Keyword("struct") => ItemKind::Struct {
                        header,
                        fields: self.type_body(attrs.forward, Self::field)?,
                    },
                    K::Keyword("class") => ItemKind::Class {
                        header,
                        fields: self.type_body(attrs.forward, Self::field)?,
                    },
                    K::Keyword("enum") => ItemKind::Enum {
                        header,
                        variants: self.type_body(attrs.forward, Self::variant)?,
                    },
                    _ => ItemKind::Trait {
                        header,
                        requirements: self.type_body(attrs.forward, Self::requirement)?,
                    },
                }
            }
            K::Keyword("impl") if !public => {
                self.bump();
                let generics = self.generics()?;
                let first = self.named_type()?;
                let (trait_ty, target) = if self.eat(K::Keyword("for")) {
                    (Some(first), self.named_type()?)
                } else { (None, first) };
                let bounds = self.bounds()?;
                let methods = self.suite(Self::method)?;
                ItemKind::Impl { generics, trait_ty, target, bounds, methods }
            }
            _ => return Err(self.error("此处需要模块声明 / Expected a module item",
                "检查顶层缩进和可见性，将执行语句放进函数 / Check indentation and visibility, and put executable statements inside a function")),
        };
        Ok(Some(Item {
            attrs,
            public,
            kind,
            span: self.span_from(start),
        }))
    }

    fn type_body<T>(
        &mut self,
        forward: bool,
        member: fn(&mut Self) -> PResult<T>,
    ) -> PResult<Vec<T>> {
        if forward {
            Ok(Vec::new())
        } else {
            self.suite(member)
        }
    }

    fn alias(&mut self) -> PResult<Option<Name>> {
        self.eat_contextual("as").then(|| self.name()).transpose()
    }

    fn eat_mut_modifier(&mut self) -> bool {
        // mut: Int、mut(x) 和 mut[i] 中 mut 都是普通名称。
        matches!(
            self.peek(1),
            K::Ident | K::Keyword("self" | "Self" | "super" | "fn")
        ) && self.eat_contextual("mut")
    }

    pub(super) fn borrow(&mut self) -> Borrow {
        if self.eat_mut_modifier() {
            Borrow::RefMut
        } else if !self.eat(K::Keyword("ref")) {
            Borrow::Value
        } else if self.eat(K::Keyword("var")) || self.eat_mut_modifier() {
            Borrow::RefMut
        } else {
            Borrow::Ref
        }
    }

    pub(super) fn ty(&mut self) -> PResult<Type> {
        self.nested(|p| {
            let start = p.current().span.start;
            if p.eat(K::Keyword("ref")) {
                let mode = if p.eat_mut_modifier()
                    || (matches!(p.peek(1), K::LBracket | K::LParen) && p.eat_contextual("mut"))
                    || p.eat(K::Keyword("var"))
                {
                    Borrow::RefMut
                } else {
                    Borrow::Ref
                };
                let region = if p.eat(K::LBracket) {
                    let label = p.name()?;
                    p.expect(K::RBracket)?;
                    Some(label)
                } else {
                    None
                };
                let inner = Box::new(p.ty()?);
                return Ok(Type {
                    kind: TypeKind::Borrow {
                        mode,
                        region,
                        inner,
                    },
                    span: p.span_from(start),
                });
            }
            if p.eat(K::LParen) {
                let first = p.ty()?;
                p.expect(K::Comma)?;
                let mut args = vec![first, p.ty()?];
                while p.eat(K::Comma) {
                    args.push(p.ty()?);
                }
                p.expect(K::RParen)?;
                return Ok(p.tuple_type(start, args));
            }
            if !p.eat(K::Keyword("fn")) {
                return p.named_type();
            }
            p.expect(K::LParen)?;
            let params = p.list(K::RParen, true, |p| {
                let start = p.current().span.start;
                // 未标记区域时保留旧式 fn(ref T) 的模式与类型表示。
                let mut mode = if p.eat_mut_modifier() {
                    Borrow::RefMut
                } else {
                    Borrow::Value
                };
                let mut ty = p.ty()?;
                if let TypeKind::Borrow { mode: explicit, .. } = &ty.kind {
                    mode = *explicit;
                    if let TypeKind::Borrow {
                        region: None,
                        inner,
                        ..
                    } = ty.kind
                    {
                        ty = *inner;
                    }
                }
                Ok(ParamType {
                    mode,
                    ty,
                    span: p.span_from(start),
                })
            })?;
            p.expect(K::Arrow)?;
            let result = Box::new(p.ty()?);
            Ok(Type {
                kind: TypeKind::Function { params, result },
                span: p.span_from(start),
            })
        })
    }

    fn tuple_type(&self, start: usize, args: Vec<Type>) -> Type {
        let span = self.span_from(start);
        let path = Self::tuple_path(args.len(), span.clone());
        Type {
            kind: TypeKind::Named { path, args },
            span,
        }
    }

    fn result_type(&mut self) -> PResult<Type> {
        let first = self.ty()?;
        if self.kind() != K::Comma {
            return Ok(first);
        }
        let start = first.span.start;
        let mut args = vec![first];
        while self.eat(K::Comma) {
            args.push(self.ty()?);
        }
        Ok(self.tuple_type(start, args))
    }

    fn named_type(&mut self) -> PResult<Type> {
        let start = self.current().span.start;
        let path = match self.kind() {
            K::Keyword("Self") => vec![self.take_name()],
            K::Ident | K::Keyword("super") => self.path()?,
            _ => {
                return Err(self.error(
                    "缺少类型名称 / Expected a type",
                    "填写类型，例如 Int 或 Vec[T] / Provide a type such as Int or Vec[T]",
                ));
            }
        };
        let args = if self.kind() == K::LBracket {
            self.type_args()?
        } else {
            Vec::new()
        };
        Ok(Type {
            kind: TypeKind::Named { path, args },
            span: self.span_from(start),
        })
    }

    // 在类型解析前判定顶层算术或调用。嵌套的维度表达式只解析一次，
    // 避免在形如 Array[T, f[g[2]()]()] 中反复回滚和重新解析。
    fn const_argument(&self) -> bool {
        if matches!(self.kind(), K::Integer | K::Minus | K::Plus) {
            return true;
        }
        if !matches!(self.kind(), K::Ident | K::LParen) {
            return false;
        }
        let grouped = self.kind() == K::LParen;
        let mut nested = 0;
        for (i, token) in self.tokens[self.pos..].iter().enumerate() {
            match token.kind {
                K::LParen if nested == 0 && i > 0 => return true,
                K::LBracket | K::LParen => nested += 1,
                K::RBracket | K::RParen if nested == 0 => break,
                K::RBracket | K::RParen => nested -= 1,
                K::Comma if nested == 0 => break,
                K::Comma if grouped && nested == 1 => return false,
                K::Plus | K::Minus | K::Star | K::Slash | K::Percent if nested == 0 => return true,
                _ => (),
            }
        }
        grouped
    }

    pub(super) fn type_args(&mut self) -> PResult<Vec<Type>> {
        self.expect(K::LBracket)?;
        self.list(K::RBracket, false, |p| {
            if !p.const_argument() {
                return p.ty();
            }
            let e = p.expr()?;
            Ok(Type {
                span: e.span.clone(),
                kind: TypeKind::Const(Box::new(e)),
            })
        })
    }

    fn generics(&mut self) -> PResult<Vec<GenericParam>> {
        if self.eat(K::LBracket) {
            self.list(K::RBracket, false, |p| {
                let is_const = p.eat(K::Keyword("const"));
                let name = p.name()?;
                if is_const {
                    p.expect(K::Colon)?;
                    if p.kind() != K::Ident || p.text() != "usize" {
                        return Err(p.error(
                            "常量泛型必须为 usize / Const generic must be usize",
                            "写作 const N: usize / Use const N: usize",
                        ));
                    }
                    p.bump();
                }
                Ok(GenericParam { name, is_const })
            })
        } else {
            Ok(Vec::new())
        }
    }

    fn bounds(&mut self) -> PResult<Vec<Bound>> {
        let mut bounds = Vec::new();
        if self.eat_contextual("where") {
            loop {
                let parameter = self.name()?;
                self.expect(K::Colon)?;
                let mut traits = vec![self.named_type()?];
                while self.eat(K::Plus) {
                    traits.push(self.named_type()?);
                }
                bounds.push(Bound {
                    span: self.span_from(parameter.span.start),
                    parameter,
                    traits,
                });
                if !self.eat(K::Comma) {
                    break;
                }
            }
        }
        Ok(bounds)
    }

    fn signature(&mut self, method: bool) -> PResult<Signature> {
        let start = self.current().span.start;
        let is_async = self.eat_contextual("async");
        self.expect(K::Keyword("fn"))?;
        let name = self.member_name()?;
        let generics = self.generics()?;
        self.expect(K::LParen)?;
        let inferred = if self.game_entry && !method && self.depth == 0 {
            game::callback_type(&name.text)
        } else {
            None
        };
        let mut first = true;
        let params = self.list(K::RParen, true, |p| {
            let start = p.current().span.start;
            let owned = p.eat(K::Keyword("move"));
            let is_mut = p.contextual("mut");
            let mut mode =
                if first && method && p.peek(1) == K::Keyword("self") && p.eat(K::Keyword("var")) {
                    Borrow::RefMut
                } else {
                    p.borrow()
                };
            let (name, ty) = if first && method && p.kind() == K::Keyword("self") {
                (p.take_name(), None)
            } else {
                let name = p.name()?;
                let ty = if let Some(t) = inferred.filter(|_| first && p.kind() != K::Colon) {
                    game::inferred_type(t, name.span.end)
                } else {
                    p.expect(K::Colon)?;
                    p.ty()?
                };
                (name, Some(ty))
            };
            let mut implicit_mut = is_mut && mode == Borrow::RefMut;
            if let Some(Type { kind: TypeKind::Borrow { mode: explicit, .. }, span }) = &ty {
                if mode != Borrow::Value {
                    return Err(Diagnostic {
                        span: span.clone(),
                        message: "参数借用标记重复 / Duplicate borrow annotation".into(),
                        help: "将借用标记放在参数名或类型之前 / Specify one borrow mode before the name or the type",
                    });
                }
                mode = *explicit;
                implicit_mut = mode == Borrow::RefMut;
            }
            if owned && mode != Borrow::Value {
                return Err(Diagnostic {
                    span: p.span_from(start),
                    message: "参数不能同时接收所有权和借用 / Conflicting ownership and borrow modes".into(),
                    help: "选择 move x: T、ref x: T 或 mut x: T / Choose one parameter mode",
                });
            }
            let default = if ty.is_some() && p.eat(K::Eq) {
                Some(p.expr()?)
            } else {
                None
            };
            first = false;
            Ok(Param {
                mode,
                owned,
                implicit_mut,
                name,
                ty,
                default,
                span: p.span_from(start),
            })
        })?;
        let result = self.eat(K::Arrow).then(|| self.result_type()).transpose()?;
        let bounds = self.bounds()?;
        Ok(Signature {
            is_async,
            name,
            generics,
            params,
            result,
            bounds,
            span: self.span_from(start),
        })
    }

    pub(super) fn function(
        &mut self,
        method: bool,
        attrs: Option<&mut Attributes>,
    ) -> PResult<Function> {
        let signature = self.signature(method)?;
        // 仅顶层函数和 impl 方法可前向声明，局部函数必须带有函数体。
        let body = if let Some(attrs) = attrs.filter(|_| self.header && self.kind() == K::Newline) {
            attrs.forward = true;
            let end = self.bump().span.start;
            Block {
                statements: vec![],
                span: end..end,
            }
        } else {
            self.block()?
        };
        Ok(Function {
            external: None,
            test: false,
            span: signature.span.start..body.span.end,
            signature,
            body,
        })
    }

    fn method(&mut self) -> PResult<Method> {
        let start = self.current().span.start;
        let header::Decorators {
            mut attrs,
            link,
            external,
            test,
            intrinsic,
        } = self.decorators()?;
        if test
            || link.is_some()
            || !attrs.derives.is_empty()
            || attrs.repr_c
            || attrs.soa
            || external.is_some()
            || attrs.export.is_some()
            || attrs.kernel.is_some()
        {
            return Err(self.error(
                "方法不支持此属性 / Invalid method attribute",
                "仅在顶层函数上使用这些属性 / Use these attributes on a top-level function",
            ));
        }
        let public = self.declaration_prefix(&mut attrs)?;
        let function = if intrinsic {
            if attrs.inline || attrs.comptime || attrs.hints.cold || self.kind() != K::Keyword("fn")
            {
                return Err(self.error(
                    "内建方法属性冲突 / Invalid intrinsic attributes",
                    "仅声明同步内建方法签名 / Declare a synchronous intrinsic signature",
                ));
            }
            let signature = self.signature(true)?;
            let end = self.current().span.start;
            self.expect(K::Newline)?;
            Function {
                signature,
                external: Some(SIMD_INTRINSIC.into()),
                test: false,
                body: Block {
                    statements: vec![],
                    span: end..end,
                },
                span: start..end,
            }
        } else {
            self.function(true, Some(&mut attrs))?
        };
        Ok(Method {
            attrs,
            public,
            function,
            span: self.span_from(start),
        })
    }

    fn requirement(&mut self) -> PResult<Signature> {
        let sig = self.signature(true)?;
        self.expect(K::Newline)?;
        Ok(sig)
    }

    fn field(&mut self) -> PResult<Field> {
        let start = self.current().span.start;
        let cfg = self.cfg_only()?;
        let public = self.eat(K::Keyword("pub"));
        let name = self.name()?;
        self.expect(K::Colon)?;
        let ty = self.ty()?;
        self.expect(K::Newline)?;
        Ok(Field {
            cfg,
            public,
            name,
            ty,
            span: self.span_from(start),
        })
    }

    fn variant(&mut self) -> PResult<Variant> {
        let start = self.current().span.start;
        let cfg = self.cfg_only()?;
        let name = self.name()?;
        let payload = if self.eat(K::LParen) {
            self.list(K::RParen, false, Self::ty)?
        } else {
            Vec::new()
        };
        self.expect(K::Newline)?;
        Ok(Variant {
            cfg,
            span: self.span_from(start),
            name,
            payload,
        })
    }
}
