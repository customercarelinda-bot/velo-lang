//! Project the Stage 0 tree to the grammar in compiler/velo_self/include/ast.vlh.
//! Compare ordered child lists, not a bag of names. Names retain their token
//! positions, operators their spelling and operands, and expressions their full
//! UTF-8 byte ranges. Stage 0 retains declaration attributes and discards layout
//! tokens; the region tree stores attributes in flags and includes final DEDENTs.
use velo_ast::*;
use velo_lexer::{Token, TokenKind as K};

#[derive(Debug, Copy, Clone, PartialEq)]
#[repr(i64)]
enum Tag {
    Module = 1,
    Block,
    Function,
    Generic,
    Param,
    Type,
    Struct,
    Class,
    Enum,
    Trait,
    Impl,
    Alias,
    Import,
    Include,
    Macro,
    Field,
    Variant,
    Mod,
    Bound,
    Bind,
    Assign,
    Expression,
    Return,
    Yield,
    Raise,
    Defer,
    Break,
    Continue,
    If,
    Elif,
    Else,
    While,
    Loop,
    For,
    Match,
    Case,
    Try,
    Catch,
    Unsafe,
    Region,
    Comptime,
    Name = 50,
    Literal,
    Unary,
    Binary,
    Call,
    Arg,
    Member,
    Index,
    Slice,
    Tuple,
    List,
    Dict,
    Pair,
    Lambda,
    FString,
    Comprehension,
    Propagate,
    Group,
    MacroCall,
    Specialize,
}

struct Node {
    tag: Tag,
    span: Option<Span>,
    name: Option<Span>,
    op: Option<&'static str>,
    flags: Option<i64>,
    children: Vec<Node>,
}

fn node(tag: Tag) -> Node {
    Node {
        tag,
        span: None,
        name: None,
        op: None,
        flags: None,
        children: vec![],
    }
}

impl Node {
    fn at(mut self, span: &Span) -> Self {
        self.span = Some(span.clone());
        self
    }
    fn named(mut self, name: &Name) -> Self {
        self.name = Some(name.span.clone());
        self
    }
    fn op(mut self, op: &'static str) -> Self {
        self.op = Some(op);
        self
    }
    fn flags(mut self, flags: i64) -> Self {
        self.flags = Some(flags);
        self
    }
    fn push(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }
    fn extend(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(children);
        self
    }
}

fn mode(borrow: Borrow) -> i64 {
    match borrow {
        Borrow::Value => 0,
        Borrow::Ref => 1,
        Borrow::RefMut => 2,
    }
}

fn ty(t: &Type) -> Node {
    let n = node(Tag::Type);
    match &t.kind {
        TypeKind::Named { path, args } => {
            let n = if path[0].text.starts_with("$Tuple") {
                n
            } else {
                n.named(&path[0])
            };
            n.extend(args.iter().map(ty))
        }
        TypeKind::Const(value) => n.push(expr(value)),
        TypeKind::Borrow { mode: b, inner, .. } => ty(inner).flags(mode(*b)),
        TypeKind::Function { params, result } => n
            .op("fn")
            .extend(
                params
                    .iter()
                    .map(|p| ty(&p.ty).at(&p.span).flags(mode(p.mode))),
            )
            .push(ty(result)),
    }
    .at(&t.span)
}

fn generic(g: &GenericParam) -> Node {
    let n = node(Tag::Generic).named(&g.name).flags(g.is_const as i64);
    // usize is implicit in the Stage 0 AST. Its parser requires it verbatim.
    if g.is_const {
        n.push(node(Tag::Type).op("usize"))
    } else {
        n
    }
}

fn bound(b: &Bound) -> Node {
    node(Tag::Bound)
        .named(&b.parameter)
        .at(&b.span)
        .extend(b.traits.iter().map(ty))
}

fn header(tag: Tag, h: &TypeHeader) -> Node {
    node(tag)
        .named(&h.name)
        .extend(h.generics.iter().map(generic))
        .extend(h.bounds.iter().map(bound))
}

fn signature(s: &Signature) -> Node {
    node(Tag::Function)
        .named(&s.name)
        .extend(s.generics.iter().map(generic))
        .extend(s.params.iter().map(|p| {
            node(Tag::Param)
                .named(&p.name)
                .at(&p.span)
                .flags(if p.owned { 3 } else { mode(p.mode) })
                .extend(p.ty.iter().map(ty))
                .extend(p.default.iter().map(expr))
        }))
        .extend(s.result.iter().map(ty))
        .extend(s.bounds.iter().map(bound))
}

fn function(f: &Function) -> Node {
    let n = signature(&f.signature);
    if f.body.statements.is_empty() {
        n
    } else {
        n.push(block(&f.body))
    }
}

fn item(i: &Item) -> Node {
    use ItemKind::*;
    match &i.kind {
        Comptime(b) => node(Tag::Comptime).op("comptime").push(block(b)),
        Module(n) => node(Tag::Mod).named(n),
        Import { path, .. } | FromImport { path, .. } => {
            node(Tag::Import).named(&path[0]).at(&i.span)
        }
        Global {
            storage,
            name,
            ty: t,
            value,
        } => node(Tag::Bind)
            .named(name)
            .flags(match storage {
                Storage::Const => 102,
                Storage::Static => 103,
            })
            .push(ty(t))
            .push(expr(value)),
        Alias {
            name,
            generics,
            ty: t,
        } => node(Tag::Alias)
            .named(name)
            .extend(generics.iter().map(generic))
            .push(ty(t)),
        Function(f) => function(f),
        Struct { header: h, fields } | Class { header: h, fields } => {
            let tag = if matches!(i.kind, Struct { .. }) {
                Tag::Struct
            } else {
                Tag::Class
            };
            header(tag, h).extend(
                fields
                    .iter()
                    .map(|f| node(Tag::Field).named(&f.name).push(ty(&f.ty))),
            )
        }
        Enum {
            header: h,
            variants,
        } => header(Tag::Enum, h).extend(variants.iter().map(|v| {
            node(Tag::Variant)
                .named(&v.name)
                .extend(v.payload.iter().map(ty))
        })),
        Trait {
            header: h,
            requirements,
        } => header(Tag::Trait, h).extend(requirements.iter().map(signature)),
        Impl {
            generics,
            trait_ty,
            target,
            bounds,
            methods,
        } => node(Tag::Impl)
            .extend(generics.iter().map(generic))
            .extend(trait_ty.iter().map(ty))
            .push(ty(target))
            .extend(bounds.iter().map(bound))
            .extend(methods.iter().map(|m| function(&m.function))),
    }
}

fn module_tree(module: &Module) -> Node {
    // The Rust loader groups import directives, macros and items separately.
    let mut entries: Vec<_> = module
        .items
        .iter()
        .map(|i| (i.span.start, item(i)))
        .collect();
    entries.extend(
        module
            .includes
            .iter()
            .map(|i| (i.span.start, node(Tag::Include).at(&i.span))),
    );
    entries.extend(module.macros.iter().map(|m| {
        (
            m.span.start,
            node(Tag::Macro)
                .named(&m.name)
                .extend(m.params.iter().map(|p| node(Tag::Param).named(p)))
                .push(match &m.body {
                    MacroBody::Expr(e) => expr(e),
                    MacroBody::Block(b) => block(b),
                }),
        )
    }));
    entries.sort_by_key(|(start, _)| *start);
    let mut n = node(Tag::Module);
    if module.noarc {
        n = n.push(node(Tag::Mod).op("module").flags(8))
    }
    n.extend(entries.into_iter().map(|(_, n)| n))
}

fn block(b: &Block) -> Node {
    node(Tag::Block)
        .at(&b.span)
        .op(":")
        .extend(b.statements.iter().map(stmt))
}

fn path_expr(path: &[Name]) -> Node {
    let first = &path[0];
    path[1..].iter().fold(
        node(Tag::Name).named(first).at(&first.span),
        |obj, field| {
            node(Tag::Member)
                .named(field)
                .at(&(first.span.start..field.span.end))
                .push(obj)
        },
    )
}

fn pattern(p: &Pattern) -> Node {
    match &p.kind {
        PatternKind::Binding(name) => node(Tag::Name).named(name),
        PatternKind::Wildcard => node(Tag::Name).op("_"),
        PatternKind::Literal(_) => node(Tag::Literal),
        PatternKind::Constructor { path, fields } if path[0].text.starts_with("$Tuple") => {
            node(Tag::Tuple).extend(fields.iter().map(pattern))
        }
        PatternKind::Constructor { path, fields } => {
            let obj = path_expr(path);
            if p.span.end > path.last().unwrap().span.end {
                node(Tag::Call)
                    .op("(")
                    .push(obj)
                    .extend(fields.iter().map(pattern))
            } else {
                obj
            }
        }
    }
    .at(&p.span)
}

fn stmt(s: &Stmt) -> Node {
    use StmtKind::*;
    match &s.kind {
        Region { name, body } => node(Tag::Region).named(name).push(block(body)),
        LocalFunction(f) => function(f),
        Multi {
            mutable,
            targets,
            value,
        } => node(Tag::Assign)
            .op("=")
            .flags(mutable.map_or(0, |x| 100 + x as i64))
            .push(node(Tag::Tuple).extend(targets.iter().map(expr)))
            .push(expr(value)),
        Binding {
            mutable,
            name,
            ty: t,
            value,
        } => node(Tag::Bind)
            .named(name)
            .flags(100 + *mutable as i64)
            .extend(t.iter().map(ty))
            .push(expr(value)),
        Assign { target, value } => node(Tag::Assign)
            .op("=")
            .flags(0)
            .push(expr(target))
            .push(expr(value)),
        Expr(e) if matches!(e.kind, ExprKind::Comptime(_)) => expr(e),
        Expr(e) => node(Tag::Expression).push(expr(e)),
        Return(v) => node(Tag::Return).op("return").extend(v.iter().map(expr)),
        Yield(e) => node(Tag::Yield).op("yield").push(expr(e)),
        Raise(e) => node(Tag::Raise).op("raise").push(expr(e)),
        Break => node(Tag::Break).op("break"),
        Continue => node(Tag::Continue).op("continue"),
        If {
            branches,
            otherwise,
        } => {
            let (cond, body) = &branches[0];
            node(Tag::If)
                .op("if")
                .push(expr(cond))
                .push(block(body))
                .extend(
                    branches[1..]
                        .iter()
                        .map(|(e, b)| node(Tag::Elif).op("elif").push(expr(e)).push(block(b))),
                )
                .extend(
                    otherwise
                        .iter()
                        .map(|b| node(Tag::Else).op("else").push(block(b))),
                )
        }
        Match { value, arms } => {
            node(Tag::Match)
                .op("match")
                .push(expr(value))
                .extend(arms.iter().map(|a| {
                    node(Tag::Case)
                        .op("case")
                        .at(&a.span)
                        .push(pattern(&a.pattern))
                        .extend(a.guard.iter().map(expr))
                        .push(block(&a.body))
                }))
        }
        While { condition, body } => node(Tag::While)
            .op("while")
            .push(expr(condition))
            .push(block(body)),
        For {
            pattern: p,
            iterable,
            body,
        } => node(Tag::For)
            .op("for")
            .push(pattern(p))
            .push(expr(iterable))
            .push(block(body)),
        Loop(b) => node(Tag::Loop).op("loop").push(block(b)),
        Defer(b) => node(Tag::Defer).op("defer").push(block(b)),
        Unsafe(b) => node(Tag::Unsafe).op("unsafe").push(block(b)),
        Try { body, handlers } => {
            node(Tag::Try)
                .op("try")
                .push(block(body))
                .extend(handlers.iter().map(|h| {
                    node(Tag::Catch)
                        .op("catch")
                        .at(&h.span)
                        .push(pattern(&h.pattern))
                        .push(block(&h.body))
                }))
        }
    }
}

fn operator(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        Is => "is",
        And => "and",
        Or => "or",
    }
}

fn argument(a: &Argument) -> Node {
    let mut n = expr(&a.value);
    if a.mode != Borrow::Value {
        n = node(Tag::Unary).push(n);
    }
    if let Some(name) = &a.name {
        n = node(Tag::Arg).named(name).push(n);
    }
    n.at(&a.span)
}

fn call(mut callee: Node, types: &[Type], args: &[Argument]) -> Node {
    if !types.is_empty() {
        callee = node(Tag::Specialize)
            .op("[")
            .push(callee)
            .extend(types.iter().map(ty))
    }
    node(Tag::Call)
        .op("(")
        .push(callee)
        .extend(args.iter().map(argument))
}

fn pair(k: &Expr, v: &Expr) -> Node {
    node(Tag::Pair)
        .op(":")
        .at(&(k.span.start..v.span.end))
        .push(expr(k))
        .push(expr(v))
}

fn expr(e: &Expr) -> Node {
    use ExprKind::*;
    match &e.kind {
        Comptime(b)=>node(Tag::Comptime).op("comptime").push(block(b)),
        Literal(_)=>node(Tag::Literal),
        Name(name)=>node(Tag::Name).named(name),
        Group(x)=>node(Tag::Group).op("(").push(expr(x)),
        Tuple(values)=>node(Tag::Tuple).extend(values.iter().map(expr)),
        Vector(values)=>node(Tag::List).op("[").extend(values.iter().map(expr)),
        Dictionary(values)=>node(Tag::Dict).op("{").extend(values.iter().map(|(k,v)|pair(k,v))),
        Range{start,end,inclusive}=>node(Tag::Binary).op(if *inclusive {"..="}else{".."})
            .push(expr(start)).push(expr(end)),
        Comprehension{key,value,pattern:p,iterable,filter}=>node(Tag::Comprehension)
            .op(if key.is_some(){"{"}else{"["})
            .push(if let Some(k)=key{pair(k,value)}else{expr(value)})
            .push(pattern(p)).push(expr(iterable)).extend(filter.as_deref().map(expr)),
        Interpolated(parts)=>node(Tag::FString).extend(parts.iter().map(|p|match p {
            StringPart::Text(_,span)=>node(Tag::Literal).at(span),
            StringPart::Expr(x)=>expr(x)
        })),
        Unary{op,operand}=>node(Tag::Unary).op(match op {
            UnaryOp::Plus=>"+", UnaryOp::Minus=>"-",UnaryOp::Not=>"not",UnaryOp::Move=>"move",
            UnaryOp::Ref|UnaryOp::RefMut=>"ref",UnaryOp::Await=>"await",UnaryOp::Spawn=>"spawn",
        }).push(expr(operand)),
        Binary{op,left,right}=>node(Tag::Binary).op(operator(*op)).push(expr(left)).push(expr(right)),
        Coalesce{left,right}=>node(Tag::Binary).op("??").push(expr(left)).push(expr(right)),
        Comparison{operands,operators}=>node(Tag::Binary).op("chain").push(expr(&operands[0])).extend(
            operators.iter().zip(&operands[1..]).map(|(op, rhs)| node(Tag::Binary).op(match op {
                CompareOp::Binary(b) => operator(*b),
                CompareOp::In => "in",
                CompareOp::NotIn => "not in",
            }).push(expr(rhs)))
        ),
        OptionalField{object,field}=>node(Tag::Member).op("?.").named(field).push(expr(object)),
        Member{object,field}=>node(Tag::Member).named(field).push(expr(object)),
        Call{callee,args,..} if matches!(&callee.kind, Name(name) if name.text.ends_with('!'))=>{
            // Stage 0 appends '!' to the macro callee. Stage 1 uses a distinct call tag.
            node(Tag::MacroCall).op("!").push(node(Tag::Name).at(&(callee.span.start..callee.span.end-1)))
                .extend(args.iter().map(argument))
        }
        Call{callee,type_args,args}=>call(expr(callee),type_args,args),
        Index{object,index}=>node(Tag::Index).op("[").push(expr(object)).push(expr(index)),
        Slice{object,start,end}=>node(Tag::Slice).op("[").flags(start.is_none() as i64).push(expr(object))
            .extend(start.as_deref().map(expr)).extend(end.as_deref().map(expr)),
        Propagate(x)=>node(Tag::Propagate).op("?").push(expr(x)),
        Lambda{moved,params,body}=>node(Tag::Lambda).op("lambda").flags(*moved as i64)
           .extend(params.iter().map(|p|node(Tag::Param).named(&p.name).at(&p.span).extend(p.ty.iter().map(ty))))
           .push(expr(body)),
        Pipe{input,stage}=>{
            let mut rhs=path_expr(&stage.path);
            // The Stage value represents both "|> f" and "|> f()".
            let after_path=stage.path.last().unwrap().span.end;
            if stage.span.end>after_path+usize::from(stage.propagate) {
                rhs=call(rhs,&stage.type_args,&stage.args)
            }
            if stage.propagate {rhs=node(Tag::Propagate).op("?").push(rhs)}
            node(Tag::Binary).op("|>").push(expr(input)).push(rhs.at(&stage.span))
        }
    }.at(&e.span)
}

struct Arena<'a> {
    source: &'a str,
    tokens: &'a [Token],
    doc: &'a [i64],
    visited: Vec<bool>,
}

impl Arena<'_> {
    fn record(&self, id: usize) -> Result<&[i64], String> {
        if id == 0 || id % 8 != 0 || id / 8 >= self.visited.len() {
            return Err(format!("invalid AST arena offset {id}"));
        }
        Ok(&self.doc[id..id + 8])
    }

    fn check(&mut self, id: usize, n: &Node) -> Result<usize, String> {
        let [tag, first, end, pivot, mut child, _, flags, tail] =
            <[i64; 8]>::try_from(self.record(id)?).unwrap();
        if std::mem::replace(&mut self.visited[id / 8], true) {
            return Err(format!("shared or cyclic AST node at {id}"));
        }
        let (first, end, pivot) = (first as usize, end as usize, pivot as usize);
        let root = n.tag == Tag::Module;
        if !root {
            if first > pivot || pivot >= end || end >= self.tokens.len() {
                return Err(format!(
                    "invalid range for {:?} #{id}: {first}..{end}, pivot {pivot}",
                    n.tag
                ));
            }
            let head = &self.tokens[pivot].span;
            let text = &self.source[head.clone()];
            let last = self.tokens[first..end]
                .iter()
                .rev()
                .find(|t| !matches!(t.kind, K::Newline | K::Indent | K::Dedent | K::DocComment))
                .ok_or_else(|| format!("empty AST node #{id}"))?;
            let span = self.tokens[first].span.start..last.span.end;
            if n.tag as i64 != tag
                || n.name.as_ref().is_some_and(|p| p != head)
                || n.op.is_some_and(|op| op != text)
                || n.flags.is_some_and(|f| f != flags)
                || n.span.as_ref().is_some_and(|s| s != &span)
            {
                let line = self.source[..head.start].lines().count().max(1);
                return Err(format!(
                    "line {line}, node #{id}: expected {:?} ({}) span {:?} name {:?} op {:?} flags {:?}, got tag {tag} {span:?} pivot {head:?} {text:?} flags {flags}",
                    n.tag, n.tag as i64, n.span, n.name, n.op, n.flags
                ));
            }
        } else if tag != Tag::Module as i64 {
            return Err(format!("bad module tag {tag}"));
        }

        let mut count = 1;
        let mut prev = 0;
        let mut index = 0;
        let mut cursor = first;
        while child != 0 {
            let sub = self.record(child as usize)?;
            // A driver may concatenate the included files after this source's EOF.
            // Each is also checked as an independent translation unit.
            if root && sub[3] >= self.tokens.len() as i64 - 1 {
                break;
            }
            if sub[1] < (cursor as i64) || sub[2] > end as i64 {
                return Err(format!(
                    "overlapping or out-of-range child #{child} of {:?} #{id}: {sub:?}",
                    n.tag
                ));
            }
            cursor = sub[2] as usize;
            let next = sub[5];
            let expected = n.children.get(index).ok_or_else(|| {
                format!(
                    "extra child {index} (#{child} tag {}) in {:?} #{id}",
                    sub[0], n.tag
                )
            })?;
            count += self.check(child as usize, expected)?;
            index += 1;
            prev = child;
            child = next;
        }
        if let Some(missing) = n.children.get(index) {
            return Err(format!(
                "missing child {index} {:?} {:?} in {:?} #{id}",
                missing.tag, missing.span, n.tag
            ));
        }
        if child == 0 && prev != tail {
            return Err(format!("broken AST tail #{tail} in {:?} #{id}", n.tag));
        }
        Ok(count)
    }
}

pub fn compare(
    module: &Module,
    tokens: &[Token],
    doc: &[i64],
    source: &str,
) -> Result<usize, String> {
    if tokens.is_empty() || doc.len() < 16 || doc.len() % 8 != 0 {
        return Err("truncated AST arena".into());
    }
    let mut arena = Arena {
        source,
        tokens,
        doc,
        visited: vec![false; doc.len() / 8],
    };
    let count = arena.check(doc[7] as usize, &module_tree(module))?;
    for (index, record) in doc.chunks_exact(8).enumerate().skip(1) {
        if !arena.visited[index] && record[3] < (tokens.len() as i64 - 1) {
            return Err(format!("unreachable AST node #{} {record:?}", index * 8));
        }
    }
    Ok(count)
}
