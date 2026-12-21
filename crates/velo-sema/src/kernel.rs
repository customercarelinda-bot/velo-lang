//! Device functions are checked before any host ABI lowering. Only typed
//! scalar/vector values, explicit storage and structured control flow can
//! enter the device IR. There are no host calls or managed temporaries.
mod expr;
mod types;

use std::collections::BTreeMap;
use velo_ast::{
    self as ast, BinaryOp as Bin, Borrow, Diagnostic, ExprKind as E, Literal, Name, PatternKind,
    Span, StmtKind as S, Type, TypeKind, UnaryOp,
};
use velo_gpu::{
    Array, Block, Buffer, Builtin, Expr, ExprKind as K, Kernel, Local, Scalar, Shared, Stmt, Ty,
};

type Checked<T> = Result<T, Diagnostic>;
const VALUE_HELP: &str = "使用 f32、i32、u32、布尔条件或定宽向量 / Use f32, i32, u32, a boolean condition or a fixed-width vector";
const BUFFER_HELP: &str =
    "传入 Buffer[f32]、Buffer[i32] 或 Buffer[u32] / Pass Buffer[f32], Buffer[i32] or Buffer[u32]";
const HEAP_HELP: &str = "在宿主端分配数据，内核仅操作缓冲区或工作组数组 / Allocate on the host and use a GPU buffer or workgroup array";
const CONTROL_HELP: &str = "使用 if、while、loop、整数区间 for 或无值 return / Use if, while, loop, integer ranges or a bare return";

fn error(span: &Span, message: &'static str, help: &'static str) -> Diagnostic {
    Diagnostic {
        span: span.clone(),
        message: message.into(),
        help,
    }
}

#[derive(Clone, Copy)]
enum Binding {
    Local { slot: usize, mutable: bool },
    Array { id: Array, readonly: bool },
}

struct Checker {
    kernel: Kernel,
    scopes: Vec<BTreeMap<String, Binding>>,
    loops: usize,
    shared_bytes: u32,
    barriers: Vec<Span>,
    errors: Vec<Diagnostic>,
}

/// Limits guaranteed across the standard compute backends. Actual adapter
/// limits are checked again when the runtime creates the pipeline.
pub(super) fn lower(f: &ast::Function, workgroup: [u32; 3]) -> Result<Kernel, Vec<Diagnostic>> {
    let sig = &f.signature;
    let mut c = Checker {
        kernel: Kernel {
            name: sig.name.text.clone(),
            workgroup,
            buffers: Vec::new(),
            shared: Vec::new(),
            locals: Vec::new(),
            body: Vec::new(),
        },
        scopes: vec![BTreeMap::new()],
        loops: 0,
        shared_bytes: 0,
        barriers: Vec::new(),
        errors: Vec::new(),
    };
    if !velo_gpu::valid_workgroup(workgroup) {
        c.errors.push(error(&sig.name.span,
            "GPU 工作组维度超出限制 / Invalid GPU workgroup dimensions",
            "各维须为正整数，z ≤ 64，乘积 ≤ 256 / Use positive dimensions with z ≤ 64 and at most 256 invocations"));
    }
    if sig.is_async
        || !sig.generics.is_empty()
        || !sig.bounds.is_empty()
        || f.external.is_some()
        || f.test
        || sig.result.as_ref().is_some_and(|t| !types::is_unit(t))
    {
        c.errors.push(error(&sig.span,
            "GPU 内核签名无效 / Invalid GPU kernel signature",
            "使用同步非泛型函数并通过缓冲区返回结果 / Use a synchronous non-generic function returning Unit and write results to buffers"));
    }
    if let Some(extra) = sig.params.get(velo_gpu::MAX_STORAGE_BUFFERS) {
        c.errors.push(error(
            &extra.span,
            "超出 GPU 存储缓冲区上限 / Too many GPU storage buffers",
            "单个内核至多使用八个缓冲区 / Use at most eight storage buffers per kernel",
        ));
    }
    for p in &sig.params {
        if let Err(e) = c.parameter(p) {
            c.errors.push(e);
        }
    }
    c.kernel.body = c.statements(&f.body);
    if c.errors.is_empty() {
        for index in velo_gpu::divergent_barriers(&c.kernel) {
            c.errors.push(error(&c.barriers[index],
                "GPU 工作组屏障处于非一致控制流 / GPU barrier in non-uniform control flow",
                "确保工作组内所有线程以相同顺序到达屏障 / Ensure every invocation reaches each barrier in the same order"));
        }
    }
    if c.errors.is_empty() {
        Ok(c.kernel)
    } else {
        Err(c.errors)
    }
}

impl Checker {
    fn parameter(&mut self, p: &ast::Param) -> Checked<()> {
        if p.owned || p.default.is_some() {
            return Err(error(
                &p.span,
                "GPU 参数不能移动或使用默认值 / GPU buffers cannot be moved or have defaults",
                BUFFER_HELP,
            ));
        }
        let ty = p.ty.as_ref().and_then(types::buffer).ok_or_else(|| {
            error(
                &p.span,
                "GPU 参数必须是标量存储缓冲区 / Expected a scalar GPU buffer parameter",
                BUFFER_HELP,
            )
        })?;
        let id = Array::Buffer(self.kernel.buffers.len());
        self.bind(
            &p.name,
            Binding::Array {
                id,
                readonly: p.mode == Borrow::Ref,
            },
        )?;
        self.kernel.buffers.push(Buffer {
            name: p.name.text.clone(),
            ty,
            writable: p.mode == Borrow::RefMut,
        });
        Ok(())
    }

    fn bind(&mut self, name: &Name, binding: Binding) -> Checked<()> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(&name.text) {
            return Err(error(
                &name.span,
                "GPU 绑定重名 / Duplicate GPU binding",
                "更改名称或在内层作用域中声明 / Rename it or declare it in a nested scope",
            ));
        }
        scope.insert(name.text.clone(), binding);
        Ok(())
    }

    fn lookup(&self, name: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn local(&mut self, name: &Name, ty: Ty, mutable: bool) -> Checked<usize> {
        let slot = self.kernel.locals.len();
        self.bind(name, Binding::Local { slot, mutable })?;
        self.kernel.locals.push(Local {
            name: name.text.clone(),
            ty,
        });
        Ok(slot)
    }

    fn array_ty(&self, id: Array) -> Ty {
        match id {
            Array::Buffer(i) => self.kernel.buffers[i].ty,
            Array::Shared(i) => self.kernel.shared[i].ty,
        }
    }

    fn statements(&mut self, b: &ast::Block) -> Block {
        let mut ir = Vec::new();
        for stmt in &b.statements {
            match self.statement(stmt) {
                Ok(Some(s)) => ir.push(s),
                Ok(None) => {}
                Err(e) => self.errors.push(e),
            }
        }
        ir
    }

    fn nested(&mut self, b: &ast::Block) -> Block {
        self.scopes.push(BTreeMap::new());
        let ir = self.statements(b);
        self.scopes.pop();
        ir
    }

    fn loop_body(&mut self, b: &ast::Block) -> Block {
        self.loops += 1;
        let ir = self.nested(b);
        self.loops -= 1;
        ir
    }

    fn statement(&mut self, stmt: &ast::Stmt) -> Checked<Option<Stmt>> {
        let out = match &stmt.kind {
            S::Binding {
                name,
                mutable,
                ty,
                value,
            } => return self.declare(name, *mutable, ty.as_ref(), value),
            S::Assign { target, value } => match &target.kind {
                E::Name(name) => match self.lookup(&name.text) {
                    None => return self.declare(name, false, None, value),
                    Some(Binding::Local {
                        slot,
                        mutable: true,
                    }) => {
                        let rhs = self.expect(value, self.kernel.locals[slot].ty)?;
                        Stmt::Set(slot, rhs)
                    }
                    _ => {
                        return Err(error(
                            &target.span,
                            "不能改写 GPU 只读绑定 / Immutable GPU binding",
                            "用 var 声明可变局部量，数组只允许按索引赋值 / Use var for mutable locals or index the array",
                        ));
                    }
                },
                E::Index { object, index } => {
                    let Some(Binding::Array { id, readonly }) = self.binding(object) else {
                        return Err(error(
                            &object.span,
                            "GPU 写入目标必须为缓冲区或共享数组 / GPU store requires a buffer or shared array",
                            BUFFER_HELP,
                        ));
                    };
                    if readonly {
                        return Err(error(
                            &target.span,
                            "禁止写入只读 GPU 缓冲区 / Cannot write to a read-only GPU buffer",
                            "将输出参数声明为 mut / Declare the output buffer as mut",
                        ));
                    }
                    let idx = self.index(id, index)?;
                    let rhs = self.expect(value, self.array_ty(id))?;
                    if let Array::Buffer(i) = id {
                        self.kernel.buffers[i].writable = true;
                    }
                    Stmt::Write(id, idx, rhs)
                }
                _ => {
                    return Err(error(
                        &target.span,
                        "GPU 赋值目标无效 / Invalid GPU assignment target",
                        "赋值给可变局部量或数组元素 / Assign to a mutable local or an array element",
                    ));
                }
            },
            S::Expr(e) => {
                if let E::Call {
                    callee,
                    type_args,
                    args,
                } = &e.kind
                {
                    if self.intrinsic(callee) == Some("barrier") {
                        if !args.is_empty() || !type_args.is_empty() {
                            return Err(error(
                                &e.span,
                                "工作组屏障不接受参数 / GPU barrier takes no arguments",
                                "使用 gpu.barrier() / Use gpu.barrier()",
                            ));
                        }
                        self.barriers.push(e.span.clone());
                        return Ok(Some(Stmt::Barrier));
                    }
                }
                self.expr(e, None)?;
                return Err(error(
                    &e.span,
                    "内核表达式的值未使用 / Unused GPU expression",
                    "将结果绑定到局部量或写入缓冲区 / Bind the result or write it to a buffer",
                ));
            }
            S::If {
                branches,
                otherwise,
            } => {
                // Preserve source order for diagnostics and barrier provenance.
                let mut arms = Vec::new();
                for (test, body) in branches {
                    let condition = self.expect(test, Ty::scalar(Scalar::Bool))?;
                    arms.push((condition, self.nested(body)));
                }
                let mut reject = otherwise
                    .as_ref()
                    .map(|b| self.nested(b))
                    .unwrap_or_default();
                for (condition, accept) in arms.into_iter().rev() {
                    reject = vec![Stmt::If {
                        condition,
                        accept,
                        reject,
                    }];
                }
                return Ok(reject.pop());
            }
            S::While { condition, body } => Stmt::While {
                condition: self.expect(condition, Ty::scalar(Scalar::Bool))?,
                body: self.loop_body(body),
            },
            S::Loop(body) => Stmt::While {
                condition: Expr {
                    ty: Ty::scalar(Scalar::Bool),
                    kind: K::Bool(true),
                },
                body: self.loop_body(body),
            },
            S::For {
                pattern,
                iterable,
                body,
            } => {
                let E::Range {
                    start,
                    end,
                    inclusive,
                } = &iterable.kind
                else {
                    return Err(error(
                        &iterable.span,
                        "内核只允许遍历整数区间 / GPU loop requires an integer range",
                        CONTROL_HELP,
                    ));
                };
                let name = match &pattern.kind {
                    PatternKind::Binding(n) => n.clone(),
                    PatternKind::Wildcard => Name {
                        text: "_".into(),
                        span: pattern.span.clone(),
                    },
                    _ => {
                        return Err(error(
                            &pattern.span,
                            "内核循环变量必须是名称 / GPU loop index must be a name",
                            CONTROL_HELP,
                        ));
                    }
                };
                let (start, end) = self.pair(start, end, None)?;
                if !types::integer(start.ty) || start.ty != end.ty {
                    return Err(error(
                        &iterable.span,
                        "GPU 区间边界类型不匹配 / GPU range bounds must be matching integers",
                        VALUE_HELP,
                    ));
                }
                self.scopes.push(BTreeMap::new());
                let index = self.local(&name, start.ty, false)?;
                self.loops += 1;
                let body = self.statements(body);
                self.loops -= 1;
                self.scopes.pop();
                Stmt::For {
                    index,
                    start,
                    end,
                    inclusive: *inclusive,
                    body,
                }
            }
            S::Break | S::Continue if self.loops == 0 => {
                return Err(error(
                    &stmt.span,
                    "内核循环控制语句位于循环外 / GPU loop control outside a loop",
                    CONTROL_HELP,
                ));
            }
            S::Break => Stmt::Break,
            S::Continue => Stmt::Continue,
            S::Return(None) => Stmt::Return,
            S::Return(Some(e)) => {
                return Err(error(
                    &e.span,
                    "GPU 内核不能返回值 / GPU kernel cannot return a value",
                    "通过输出缓冲区返回结果 / Write the result to an output buffer",
                ));
            }
            S::Region { .. } => {
                return Err(error(
                    &stmt.span,
                    "内核中禁止动态分配 / Dynamic allocation is forbidden in a GPU kernel",
                    HEAP_HELP,
                ));
            }
            _ => {
                return Err(error(
                    &stmt.span,
                    "GPU 安全子集不支持该语句 / Unsupported statement in the GPU subset",
                    CONTROL_HELP,
                ));
            }
        };
        Ok(Some(out))
    }

    fn declare(
        &mut self,
        name: &Name,
        mutable: bool,
        annotation: Option<&Type>,
        value: &ast::Expr,
    ) -> Checked<Option<Stmt>> {
        if let E::Call {
            callee,
            type_args,
            args,
        } = &value.kind
        {
            if self.intrinsic(callee) == Some("shared") {
                let invalid = || {
                    error(
                        &value.span,
                        "无效的工作组共享数组 / Invalid GPU workgroup array",
                        "在内核外层使用 let tile = gpu.shared[f32](256) / Declare a fixed array at kernel scope with gpu.shared[f32](256)",
                    )
                };
                let ([ty], [n]) = (type_args.as_slice(), args.as_slice()) else {
                    return Err(invalid());
                };
                if self.scopes.len() != 1
                    || annotation.is_some()
                    || n.mode != Borrow::Value
                    || n.name.is_some()
                {
                    return Err(invalid());
                }
                let ty = types::value(ty)?;
                let len = types::const_size(&n.value)
                    .filter(|n| *n > 0)
                    .ok_or_else(invalid)?;
                if ty.scalar == Scalar::Bool {
                    return Err(invalid());
                }
                let end =
                    velo_gpu::shared_array_end(self.shared_bytes, ty, len).ok_or_else(|| {
                        error(
                            &value.span,
                            "工作组共享内存超出 16 KiB / GPU workgroup storage exceeds 16 KiB",
                            "减小共享数组尺寸 / Reduce the shared array size",
                        )
                    })?;
                let id = Array::Shared(self.kernel.shared.len());
                self.bind(
                    name,
                    Binding::Array {
                        id,
                        readonly: false,
                    },
                )?;
                self.kernel.shared.push(Shared {
                    name: name.text.clone(),
                    ty,
                    len,
                });
                self.shared_bytes = end;
                return Ok(None);
            }
        }
        let rhs = match annotation {
            Some(t) => self.expect(value, types::value(t)?)?,
            None => self.expr(value, None)?,
        };
        let slot = self.local(name, rhs.ty, mutable)?;
        Ok(Some(Stmt::Set(slot, rhs)))
    }
}
