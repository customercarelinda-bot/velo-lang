//! Direct translation of typed Velo device IR to a single Naga compute entry.
//! Both writers consume the same validated module. Shader source is never an
//! input to compilation, and compilation does not require a GPU or a driver.
mod control;
mod expr;
mod uniform;

pub use uniform::divergent_barriers;

use crate::{Array, Builtin, Kernel, Scalar, Shader, Ty};
use naga::{
    AddressSpace, ArraySize, Binding, BuiltIn, EntryPoint, Expression as E, Function,
    FunctionArgument, GlobalVariable, Handle, LocalVariable, Module, ResourceBinding, ShaderStage,
    Span, Statement as S, StorageAccess, Type, TypeInner, VectorSize,
    back::{spv, wgsl},
    valid::{Capabilities, ValidationFlags, Validator},
};
use std::num::NonZeroU32;

type Value = Handle<E>;
type Result<T> = std::result::Result<T, String>;
const SITE: Span = Span::UNDEFINED;

pub fn compile(kernel: &Kernel) -> Result<Shader> {
    if !crate::valid_workgroup(kernel.workgroup) {
        return Err(format!(
            "invalid GPU workgroup dimensions {:?}",
            kernel.workgroup
        ));
    }
    if kernel.buffers.len() > crate::MAX_STORAGE_BUFFERS {
        return Err("too many GPU storage buffers (maximum 8)".into());
    }
    let mut names = std::collections::BTreeSet::new();
    for buffer in &kernel.buffers {
        if buffer.name.is_empty() || !names.insert(&buffer.name) {
            return Err(format!("empty or duplicate GPU binding {:?}", buffer.name));
        }
        if buffer.ty.lanes != 1 || buffer.ty.scalar == Scalar::Bool {
            return Err(format!(
                "invalid GPU storage buffer type for {}",
                buffer.name
            ));
        }
    }
    let mut used = 0;
    for shared in &kernel.shared {
        used = crate::shared_array_end(used, shared.ty, shared.len).ok_or_else(|| {
            format!(
                "invalid workgroup array {} or total storage exceeds 16 KiB",
                shared.name
            )
        })?;
    }
    let module = Builder::default().lower(kernel)?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| format!("Naga validation of {}: {e:?}", kernel.name))?;
    // Naga validates the barrier operation itself. Velo also checks that
    // every invocation in a workgroup can reach it in the same iteration.
    if let Some(index) = divergent_barriers(kernel).first() {
        return Err(format!(
            "non-uniform workgroup barrier #{index} in {}",
            kernel.name
        ));
    }
    let wgsl = wgsl::write_string(&module, &info, wgsl::WriterFlags::EXPLICIT_TYPES)
        .map_err(|e| format!("WGSL for {}: {e}", kernel.name))?;
    // A standalone artifact cannot assume hardware robust buffer access.
    let bounds = naga::proc::BoundsCheckPolicy::ReadZeroSkipWrite;
    let options = spv::Options {
        flags: spv::WriterFlags::empty(),
        bounds_check_policies: naga::proc::BoundsCheckPolicies {
            index: bounds,
            buffer: bounds,
            ..Default::default()
        },
        ..Default::default()
    };
    let spirv = spv::write_vec(&module, &info, &options, None)
        .map_err(|e| format!("SPIR-V for {}: {e}", kernel.name))?;
    Ok(Shader { wgsl, spirv })
}

fn scalar(kind: Scalar) -> naga::Scalar {
    match kind {
        Scalar::F32 => naga::Scalar::F32,
        Scalar::I32 => naga::Scalar::I32,
        Scalar::U32 => naga::Scalar::U32,
        Scalar::Bool => naga::Scalar::BOOL,
    }
}

fn lanes(n: u8) -> Result<VectorSize> {
    match n {
        2 => Ok(VectorSize::Bi),
        3 => Ok(VectorSize::Tri),
        4 => Ok(VectorSize::Quad),
        _ => Err(format!("invalid GPU vector width {n}")),
    }
}

#[derive(Default)]
struct Builder {
    module: Module,
    function: Function,
    buffers: Vec<Value>,
    shared: Vec<Value>,
    locals: Vec<Value>,
    builtins: Vec<(Builtin, Value)>,
}

impl Builder {
    fn lower(mut self, kernel: &Kernel) -> Result<Module> {
        for (index, b) in kernel.buffers.iter().enumerate() {
            let binding = ResourceBinding {
                group: 0,
                binding: index.try_into().map_err(|_| "too many buffer bindings")?,
            };
            let mut access = StorageAccess::LOAD;
            if b.writable {
                access |= StorageAccess::STORE;
            }
            let address = self.array(
                &b.name,
                b.ty,
                ArraySize::Dynamic,
                AddressSpace::Storage { access },
                Some(binding),
            )?;
            self.buffers.push(address);
        }
        for a in &kernel.shared {
            let len = NonZeroU32::new(a.len).ok_or("empty workgroup array")?;
            let address = self.array(
                &a.name,
                a.ty,
                ArraySize::Constant(len),
                AddressSpace::WorkGroup,
                None,
            )?;
            self.shared.push(address);
        }
        for local in &kernel.locals {
            let ty = self.ty(local.ty)?;
            let var = self.function.local_variables.append(
                LocalVariable {
                    name: Some(local.name.clone()),
                    ty,
                    init: None,
                },
                SITE,
            );
            let address = self
                .function
                .expressions
                .append(E::LocalVariable(var), SITE);
            self.locals.push(address);
        }
        self.function.body = self.statements(&kernel.body)?;
        self.module.entry_points.push(EntryPoint {
            name: "main".into(),
            stage: ShaderStage::Compute,
            early_depth_test: None,
            workgroup_size: kernel.workgroup,
            workgroup_size_overrides: None,
            function: self.function,
        });
        Ok(self.module)
    }

    fn ty(&mut self, ty: Ty) -> Result<Handle<Type>> {
        let scalar = scalar(ty.scalar);
        let inner = if ty.lanes == 1 {
            TypeInner::Scalar(scalar)
        } else {
            TypeInner::Vector {
                size: lanes(ty.lanes)?,
                scalar,
            }
        };
        Ok(self.module.types.insert(Type { name: None, inner }, SITE))
    }

    fn array(
        &mut self,
        name: &str,
        element: Ty,
        size: ArraySize,
        space: AddressSpace,
        binding: Option<ResourceBinding>,
    ) -> Result<Value> {
        let base = self.ty(element)?;
        // vec3 occupies three lanes but the next element must start at a
        // four-lane boundary. Local boolean vectors need no external layout.
        let stride =
            u32::from(scalar(element.scalar).width) * u32::from(element.lanes.next_power_of_two());
        if let ArraySize::Constant(len) = size {
            stride
                .checked_mul(len.get())
                .ok_or("workgroup allocation overflow")?;
        }
        let ty = self.module.types.insert(
            Type {
                name: None,
                inner: TypeInner::Array { base, size, stride },
            },
            SITE,
        );
        let var = self.module.global_variables.append(
            GlobalVariable {
                name: Some(name.into()),
                space,
                binding,
                ty,
                init: None,
            },
            SITE,
        );
        Ok(self
            .function
            .expressions
            .append(E::GlobalVariable(var), SITE))
    }

    fn builtin(&mut self, kind: Builtin) -> Result<Value> {
        if let Some((_, v)) = self.builtins.iter().find(|(b, _)| *b == kind) {
            return Ok(*v);
        }
        let (name, builtin) = match kind {
            Builtin::GlobalId => ("global_id", BuiltIn::GlobalInvocationId),
            Builtin::LocalId => ("local_id", BuiltIn::LocalInvocationId),
            Builtin::WorkgroupId => ("group_id", BuiltIn::WorkGroupId),
            Builtin::NumWorkgroups => ("num_groups", BuiltIn::NumWorkGroups),
            Builtin::LocalIndex => ("local_index", BuiltIn::LocalInvocationIndex),
        };
        let ty = self.ty(Ty {
            scalar: Scalar::U32,
            lanes: if kind == Builtin::LocalIndex { 1 } else { 3 },
        })?;
        let i = self.function.arguments.len() as u32;
        self.function.arguments.push(FunctionArgument {
            name: Some(name.into()),
            ty,
            binding: Some(Binding::BuiltIn(builtin)),
        });
        let value = self
            .function
            .expressions
            .append(E::FunctionArgument(i), SITE);
        self.builtins.push((kind, value));
        Ok(value)
    }
    fn local(&self, i: usize) -> Result<Value> {
        self.locals
            .get(i)
            .copied()
            .ok_or_else(|| format!("unknown GPU local #{i}"))
    }
    fn base(&self, a: Array) -> Result<Value> {
        match a {
            Array::Buffer(i) => self.buffers.get(i),
            Array::Shared(i) => self.shared.get(i),
        }
        .copied()
        .ok_or_else(|| format!("unknown GPU array {a:?}"))
    }

    // An expression evaluated before a store or barrier must not be
    // re-evaluated afterwards. Naga's Emit gives it a precise evaluation
    // point in the current structured block. Address handles, entry arguments
    // and literals are implicitly in scope and must not appear in Emit.
    fn emit(&mut self, block: &mut naga::Block, e: E) -> Value {
        let arena = &mut self.function.expressions;
        let from = arena.len();
        let result = arena.append(e, SITE);
        block.push(S::Emit(arena.range_from(from)), SITE);
        result
    }
}
