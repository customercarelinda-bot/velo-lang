use crate::{Block, Borrow, Expr, Name, Path, Span, Type};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Module {
    /// 文件开头的 @noarc module，或加载器传递的父模块约束。
    pub noarc: bool,
    pub includes: Vec<crate::Include>,
    pub macros: Vec<crate::MacroDef>,
    /// 延迟裁剪时移除未启用代码对标准库的依赖。
    pub std_references: Vec<(Span, String)>,
    /// 显式 std.xxx 路径。保留在 AST 上，以便 CLI、LSP 和库调用方共享自动加载逻辑。
    pub std_modules: std::collections::BTreeSet<String>,
    pub items: Vec<Item>,
    /// 保留整个文件中的文档注释，即使其所在的声明需要语法恢复。
    pub docs: Vec<DocComment>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocComment {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub attrs: crate::Attributes,
    pub public: bool,
    pub kind: ItemKind,
    pub span: Span,
}

/// 泛型参数的名称与种类分离，保留原始名称供诊断和编辑器使用。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GenericParam {
    pub name: Name,
    pub is_const: bool,
}

impl std::ops::Deref for GenericParam {
    type Target = Name;

    fn deref(&self) -> &Name {
        &self.name
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ItemKind {
    /// 独立的模块级求值块，不定义可链接的全局符号。
    Comptime(Block),
    Module(Name),
    Import {
        path: Path,
        alias: Option<Name>,
    },
    FromImport {
        path: Path,
        names: Vec<Imported>,
    },
    Global {
        storage: Storage,
        name: Name,
        ty: Type,
        value: Expr,
    },
    Alias {
        name: Name,
        generics: Vec<GenericParam>,
        ty: Type,
    },
    Function(Function),
    Struct {
        header: TypeHeader,
        fields: Vec<Field>,
    },
    Class {
        header: TypeHeader,
        fields: Vec<Field>,
    },
    Enum {
        header: TypeHeader,
        variants: Vec<Variant>,
    },
    Trait {
        header: TypeHeader,
        requirements: Vec<Signature>,
    },
    Impl {
        generics: Vec<GenericParam>,
        trait_ty: Option<Type>,
        target: Type,
        bounds: Vec<Bound>,
        methods: Vec<Method>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Storage {
    Const,
    Static,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Imported {
    pub name: Name,
    pub alias: Option<Name>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypeHeader {
    pub name: Name,
    pub generics: Vec<GenericParam>,
    pub bounds: Vec<Bound>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Field {
    pub cfg: Vec<crate::Cfg>,
    pub public: bool,
    pub name: Name,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Variant {
    pub cfg: Vec<crate::Cfg>,
    pub name: Name,
    pub payload: Vec<Type>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Bound {
    pub parameter: Name,
    pub traits: Vec<Type>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Method {
    pub attrs: crate::Attributes,
    pub public: bool,
    pub function: Function,
    pub span: Span,
}

/// 保留在 Function.external 中的内部标识。只允许 std.simd 方法使用，
/// 在 SSA 降级时展开，无对应的外部 ABI 符号。
pub const SIMD_INTRINSIC: &str = "$simd";

/// Application C ABI declarations carry `$c:symbol` or `$c:library:symbol`.
/// Split the suffix at its last colon so Windows drive names are preserved.
pub const C_ABI_PREFIX: &str = "$c:";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Function {
    pub external: Option<String>,
    pub test: bool,
    pub signature: Signature,
    pub body: Block,
    pub span: Span,
}

impl Function {
    pub fn is_extern_c(&self) -> bool {
        self.external
            .as_deref()
            .is_some_and(|name| name.starts_with(C_ABI_PREFIX))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Signature {
    pub is_async: bool,
    pub name: Name,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    pub result: Option<Type>,
    pub bounds: Vec<Bound>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Param {
    pub mode: Borrow,
    /// move x: T 要求调用者转移所有权，阻止对聚合类型的默认借用推导。
    pub owned: bool,
    /// mut 的调用者可省略借用标记；旧式 ref var 仍检查显式借用。
    pub implicit_mut: bool,
    pub name: Name,
    /// 仅接收者 self 的类型由所属实现决定。
    pub ty: Option<Type>,
    pub default: Option<Expr>,
    pub span: Span,
}
