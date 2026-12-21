//! 名字与接口收集、常量求值、函数内约束求解及按需单态化。
//! 分析库模块使用 analyze；命令行加载一组源文件后使用 analyze_package。
mod bindings;
mod body;
mod calls;
mod comprehension;
mod constant;
mod coverage;
mod declarations;
mod derive;
mod dimensions;
mod execution;
mod ffi;
mod flow;
mod gpu;
pub mod headers;
mod incremental;
mod instances;
mod kernel;
mod local;
pub mod macros;
mod noarc;
mod operators;
mod ownership;
mod package;
pub mod packet;
mod patterns;
mod prelude;
mod prelude_calls;
pub mod stdlib;
pub mod table;
mod traits;
mod tuples;
mod types;

pub use constant::ConstValue;
use declarations::*;
pub use execution::{Builtin, executable_with_constants};
pub use incremental::{CheckStats, FunctionCache, analyze_from, analyze_incremental};
use package::Names;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub use types::Ty;
use types::*;
use velo_ast::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Placement {
    Value,
    Stack,
    Escapes,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Local {
    pub name: Name,
    pub ty: Ty,
    pub mutable: bool,
    pub placement: Placement,
}

/// 实参按源码顺序求值，随后依照此表传入 ABI 槽。隐式接收者占第零槽。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CallPlan {
    /// Qualified device entry. Only its dispatch is callable by the host.
    pub dispatch: Option<String>,
    /// 编译期已选定的运算符，接收者在源码中没有显式的成员访问节点。
    pub operator: bool,
    /// 与本表达式自身的调用分开，允许 print(make()) 先构造再格式化。
    pub display: Option<String>,
    /// 纯 comptime 实参在语义阶段折叠，后端无需生成函数调用。
    pub folded: Option<ConstValue>,
    pub slots: Vec<usize>,
    pub defaults: Vec<(usize, ConstValue)>,
    pub captures: Vec<usize>,
}

/// 已用具体实参重新检查过的函数体。类型表按表达式的完整字节区间索引。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Instance {
    /// Native ABI spelling of the parameters followed by the result.
    /// Velo's wider host slots do not record narrow integer or float widths.
    pub c_abi: Option<Vec<String>>,
    /// Parameter indices whose ownership is transferred to this invocation.
    pub owned_params: BTreeSet<usize>,
    pub borrowed_result: bool,
    /// Local declaration offsets. Value denotes an arena allocation.
    pub borrows: BTreeMap<usize, Borrow>,
    /// Each allocation site refers to a lexical region declaration.
    pub regions: BTreeMap<usize, usize>,
    /// Declaring module, independent of method names and type arguments.
    pub module: String,
    pub hints: Hints,
    pub inline: bool,
    pub external: Option<String>,
    pub test: bool,
    pub symbol: String,
    pub span: Span,
    pub receiver: bool,
    pub names: BTreeMap<usize, usize>,
    pub globals: BTreeMap<usize, String>,
    pub catches: BTreeMap<usize, Ty>,
    pub is_async: bool,
    pub is_generator: bool,
    pub args: Vec<Ty>,
    /// 源码类型形参（含方法 Self）到具体类型的映射。
    pub substitutions: BTreeMap<String, Ty>,
    pub params: Vec<(Borrow, Ty)>,
    pub result: Ty,
    pub body: Block,
    pub expressions: BTreeMap<(usize, usize), Ty>,
    pub locals: Vec<Local>,
    /// 可能被 move 转移的绑定，键为声明起点，供 SSA 合流传递所有权。
    pub transfers: BTreeSet<usize>,
    /// 直接调用按完整区间索引，链式调用可以具有相同起点。
    pub calls: BTreeMap<(usize, usize), String>,
    pub plans: BTreeMap<(usize, usize), CallPlan>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    /// Applies to Vec storage only. Standalone values retain their usual ABI.
    pub soa: bool,
    pub repr_c: bool,
    /// C widths in the same order as fields, empty outside of @repr(C).
    pub c_fields: Vec<String>,
    /// The declaration order determines C enum discriminants.
    pub c_variants: Vec<String>,
    pub borrowed_fields: BTreeSet<String>,
    /// 数值运算符的栈分配候选，若进入动态容器则保留原有对象 ABI。
    pub stack_candidate: bool,
    pub ty: Ty,
    pub is_class: bool,
    /// 具体类型的析构入口。与普通方法一样，泛型实参已代换。
    pub destructor: Option<String>,
    pub fields: Vec<(String, Ty)>,
    pub variants: BTreeMap<String, Vec<Ty>>,
}

#[derive(Debug)]
pub struct DeviceKernel {
    pub ir: velo_gpu::Kernel,
    pub shader: velo_gpu::Shader,
    pub span: Span,
}

#[derive(Debug, Default)]
pub struct Analysis {
    pub kernels: BTreeMap<String, DeviceKernel>,
    /// Qualified SSA symbol to public ABI name.
    pub exports: BTreeMap<String, String>,
    pub constants: BTreeMap<String, ConstValue>,
    pub instances: BTreeMap<String, Instance>,
    pub layouts: BTreeMap<String, Layout>,
    pub diagnostics: Vec<Diagnostic>,
}

/// 检查单文件源码。库和程序均可检查，无需定义入口函数。
pub fn analyze(module: &Module) -> Analysis {
    analyze_with_cfg(module, &CfgOptions::default())
}

/// 分析内存中的独立翻译单元。文件系统调用者应先按各文件的路径加载 include。
pub fn analyze_with_cfg(module: &Module, cfg: &CfgOptions) -> Analysis {
    let mut unit = module.clone();
    unit.apply_cfg(cfg);
    let mut origins = Vec::new();
    let mut next = unit.span.end + 1;
    let mut diagnostics:Vec<_>=unit.includes.iter().map(|inc|Diagnostic{
        span:inc.span.clone(),
        message:"尚未加载头文件 / Unresolved include".into(),
        help:"请从文件运行 velo check，或先在加载器中合并头文件 / Use velo check on a file or load headers before analysis",
    }).collect();
    diagnostics.extend(macros::expand_at(&mut unit, &mut next, &mut origins));
    if diagnostics.is_empty() {
        diagnostics.extend(headers::link(&mut unit));
    }
    let mut analysis = if diagnostics.is_empty() {
        analyze_package(&unit, &[(0, String::new())])
    } else {
        Analysis {
            diagnostics,
            ..Analysis::default()
        }
    };
    for d in &mut analysis.diagnostics {
        d.span = original_span(&origins, &d.span);
    }
    analysis
}

/// 宏生成区间可能嵌套，优先选择精确匹配，再选择起点相同的最短区间。
pub fn original_span(origins: &[(Span, Span)], span: &Span) -> Span {
    origins
        .iter()
        .filter(|(v, _)| v == span || v.contains(&span.start))
        .min_by_key(|(v, _)| (v != span, v.start != span.start, v.len()))
        .map_or_else(|| span.clone(), |(_, real)| real.clone())
}

/// 检查已加载的包。modules 按源码起始字节升序排列，根模块路径为空串。
/// 诊断使用合并前端的全局字节坐标。后端仅应使用没有诊断的结果。
pub fn analyze_package(module: &Module, modules: &[(usize, String)]) -> Analysis {
    analyze_using(module, modules, None)
}

fn analyze_using(
    module: &Module,
    modules: &[(usize, String)],
    queries: Option<&mut incremental::Queries>,
) -> Analysis {
    if !modules.iter().any(|(_, name)| name.starts_with("std."))
        && (!module.std_modules.is_empty()
            || module.items.iter().any(|i| !i.attrs.derives.is_empty())
            || module.items.iter().any(|i| {
                matches!(
                    i.kind,
                    ItemKind::Import { .. } | ItemKind::FromImport { .. }
                )
            }))
    {
        let mut package = module.clone();
        let mut paths = modules.to_vec();
        let diagnostics = stdlib::extend(&mut package, &mut paths, BTreeSet::new());
        if !diagnostics.is_empty() {
            return Analysis {
                diagnostics,
                ..Analysis::default()
            };
        }
        return analyze_loaded(&package, &paths, queries);
    }
    analyze_loaded(module, modules, queries)
}

fn analyze_loaded(
    module: &Module,
    modules: &[(usize, String)],
    mut queries: Option<&mut incremental::Queries>,
) -> Analysis {
    // 只增不减。经由其他方法或 mut 参数的间接写也会传播到接收者。
    let mut receivers = BTreeSet::new();
    loop {
        let (result, writes) = analyze_pass(module, modules, &receivers, queries.as_deref_mut());
        let before = receivers.len();
        receivers.extend(writes);
        if receivers.len() == before {
            return result;
        }
    }
}

fn analyze_pass(
    module: &Module,
    modules: &[(usize, String)],
    receivers: &BTreeSet<usize>,
    mut queries: Option<&mut incremental::Queries>,
) -> (Analysis, BTreeSet<usize>) {
    let mut out = Analysis::default();
    let names = Names::collect(module, modules, &mut out.diagnostics);
    let mut world = World {
        trace: None,
        ctfe_reads: Default::default(),
        initializers: constant::definitions(module, &names),
        names,
        out,
        defs: BTreeMap::new(),
        globals: BTreeMap::new(),
        funcs: BTreeMap::new(),
        implementations: Vec::new(),
        pending: VecDeque::new(),
        scheduled: BTreeSet::new(),
        required_calls: BTreeMap::new(),
        receivers: receivers.clone(),
        writes: BTreeSet::new(),
        defaults: BTreeMap::new(),
        hints: local::Hints::default(),
    };
    world.collect(module);
    let mut uses = constant::Uses::new();
    world.out.constants = constant::evaluate(
        &world.initializers,
        &world.globals,
        &world.names,
        &world.funcs,
        &world.defs,
        &mut uses,
        &mut world.out.diagnostics,
    );
    world.validate_comptime_calls(uses);
    for item in &module.items {
        if let ItemKind::Comptime(block) = &item.kind {
            if let Err(d) =
                constant::block_value(&mut world, block, None, &Subst::new(), BTreeSet::new())
            {
                world.out.diagnostics.push(d);
            }
        }
    }
    for (sig, _) in world.funcs.clone().into_values() {
        world.defaults_for(&sig);
    }
    if let Some(q) = &mut queries {
        q.begin(&world, module);
    }
    world.instantiate(queries);
    let mut result = world.out;
    operators::protect_escaping_records(&mut result);
    packet::validate(&mut result);
    table::validate(&mut result);
    result.diagnostics.sort_by_key(|d| d.span.start);
    let mut seen = BTreeSet::new();
    result
        .diagnostics
        .retain(|d| seen.insert((d.span.start, d.span.end, d.message.clone())));
    (result, world.writes)
}

/// 保留已有的执行入口；语义失败时不会生成可执行的输出指令。
pub fn check(module: Module) -> Result<Vec<Builtin>, Diagnostic> {
    let analysis = analyze(&module);
    if let Some(error) = analysis.diagnostics.into_iter().next() {
        return Err(error);
    }
    executable_with_constants(&module, &analysis.constants)
}

struct World<'a> {
    trace: Option<incremental::Trace>,
    ctfe_reads: std::cell::RefCell<BTreeSet<String>>,
    hints: local::Hints,
    initializers: constant::Definitions<'a>,
    receivers: BTreeSet<usize>,
    writes: BTreeSet<usize>,
    defaults: BTreeMap<usize, ConstValue>,
    names: Names,
    out: Analysis,
    defs: BTreeMap<String, Def<'a>>,
    globals: BTreeMap<String, Ty>,
    funcs: BTreeMap<String, (Sig, &'a Function)>,
    implementations: Vec<Implementation>,
    pending: VecDeque<(String, Vec<Ty>, usize)>,
    scheduled: BTreeSet<String>,
    required_calls: BTreeMap<usize, Ty>,
}

fn path_text(path: &[Name]) -> String {
    path.iter()
        .map(|n| n.text.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

impl World<'_> {
    fn error(
        &mut self,
        span: &Span,
        message: impl Into<std::borrow::Cow<'static, str>>,
        help: &'static str,
    ) {
        self.out.diagnostics.push(Diagnostic {
            span: span.clone(),
            message: message.into(),
            help,
        });
    }

    fn duplicate(&mut self, name: &Name) {
        self.error(
            &name.span,
            format!(
                "重复定义 {} / Duplicate definition of {}",
                name.text, name.text
            ),
            "在同一作用域中使用不同的名称 / Use distinct names in the same scope",
        );
    }
}

#[cfg(test)]
mod tests;
