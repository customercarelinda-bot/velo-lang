//! Keep device functions out of the host call graph. A dispatch is a typed
//! host operation referencing an independently validated device entry.
use super::*;
use crate::body::Body;
use velo_ast::ExprKind as E;
use velo_gpu::Scalar;

// Device lane names have a conversion only at a GPU buffer boundary.
// Do not silently change the width or meaning of host scalar annotations.
pub(super) fn host_element(id: &str, element: &str) -> Option<Ty> {
    if id != "std.gpu.GpuBuffer" {
        return None;
    }
    match element {
        "f32" => Some(Ty::Float),
        "i32" => Some(Ty::Int),
        "u32" => Some(Ty::UInt),
        _ => None,
    }
}

impl World<'_> {
    pub(super) fn collect_kernel(&mut self, id: String, f: &Function, group: [u32; 3]) {
        let ir = match kernel::lower(f, group) {
            Ok(ir) => ir,
            Err(errors) => {
                self.out.diagnostics.extend(errors);
                return;
            }
        };
        let span = f.signature.name.span.clone();
        match velo_gpu::compile(&ir) {
            Ok(shader) => {
                self.out.kernels.insert(id, DeviceKernel { ir, shader, span });
            }
            Err(error) => self.error(&span, format!("GPU 着色器验证失败 / Shader validation failed: {error}"),
                "检查标量类型、工作组维度和屏障控制流 / Check scalar types, workgroup size and barrier uniformity"),
        }
    }
}

impl Body<'_, '_> {
    pub(super) fn gpu_dispatch(
        &mut self,
        id: &str,
        types: &[Type],
        args: &[Argument],
        span: &Span,
    ) -> Ty {
        if let Some(trace) = &mut self.w.trace {
            trace.deps.insert(id.to_owned());
        }
        let buffers = &self.w.out.kernels[id].ir.buffers;
        if !types.is_empty()
            || args.len() != buffers.len() + 1
            || args
                .iter()
                .any(|a| a.mode != Borrow::Value || a.name.is_some())
        {
            self.w.error(
                span,
                format!(
                    "内核需要工作组数量和 {} 个缓冲区 / Expected grid and {} buffers",
                    buffers.len(),
                    buffers.len()
                ),
                "按声明顺序传入位置参数 / Use kernel.dispatch((x, y, z), buffers...)",
            );
            return Ty::Error;
        }
        let params: Vec<_> = buffers
            .iter()
            .map(|b| {
                (
                    match b.ty.scalar {
                        Scalar::I32 => Ty::Int,
                        Scalar::U32 => Ty::UInt,
                        Scalar::F32 => Ty::Float,
                        Scalar::Bool => Ty::Error,
                    },
                    b.writable,
                )
            })
            .collect();
        let grid = &args[0].value;
        let ty = self.expr(grid, None);
        let integer = |t: &Ty| matches!(t, Ty::Int | Ty::UInt);
        let valid = if let Some([elem]) = ty.args("Vec") {
            integer(elem)
                && !matches!(&grid.kind, E::Vector(items) if !(1..=3).contains(&items.len()))
        } else {
            integer(&ty)
                || ty
                    .tuple_fields()
                    .is_some_and(|ts| (1..=3).contains(&ts.len()) && ts.iter().all(integer))
        };
        if !valid {
            self.w.error(&grid.span, "工作组数量必须为一至三个整数 / Invalid dispatch grid",
            "传入整数、元组或列表，例如 (64, 64, 1) / Pass an integer, tuple or list of workgroup counts");
        }
        let mut used = BTreeMap::new();
        for (arg, (ty, write)) in args[1..].iter().zip(params) {
            let value = &arg.value;
            self.expr(value, Some(&named("std.gpu.GpuBuffer", vec![ty])));
            if let E::Name(_) = &value.kind {
                if let Some(local) = self.root(value) {
                    if used
                        .insert(local, write)
                        .is_some_and(|prior| prior || write)
                    {
                        self.w.error(
                            &value.span,
                            "可写 GPU 缓冲区重复绑定 / Aliased writable GPU buffer",
                            "为输出分配独立缓冲区 / Use separate output storage",
                        );
                    }
                }
            }
        }
        self.plans
            .entry((span.start, span.end))
            .or_default()
            .dispatch = Some(id.to_owned());
        Ty::Unit
    }
}
