//! A Velo reference points to a record header. Only its naturally aligned
//! payload crosses the C boundary. C scalar widths never escape into SSA.
use super::*;

fn abi_type(a: &Analysis, ty: &Ty, spelling: &str) -> Option<CType> {
    if *ty == Ty::Unit {
        return Some(CType::Void);
    }
    if let Some(scalar) = c_scalar(a, spelling) {
        return Some(CType::Scalar(scalar));
    }
    if matches!(spelling, "std.ffi.Ptr" | "std.ffi.CString" | "std.ffi.CStr") {
        return Some(CType::Scalar(CScalar::U64));
    }
    let def = a.layouts.get(&ty.to_string()).filter(|d| d.repr_c)?;
    let layout = record_layout(a, ty)?;
    let mut fields = Vec::new();
    for ((name, t), width) in def.fields.iter().zip(&def.c_fields) {
        let at = layout.offsets[name];
        match abi_type(a, t, width)? {
            CType::Scalar(k) => fields.push((at, k)),
            CType::Record { fields: inner, .. } => {
                fields.extend(inner.into_iter().map(|(off, k)| (at + off, k)))
            }
            CType::Void => return None,
        }
    }
    Some(CType::Record {
        size: layout.size,
        fields,
    })
}

impl Builder<'_, '_> {
    pub(super) fn c_field(&self, owner: &Ty, field: &str) -> Option<CScalar> {
        let a = self.module.analysis;
        let def = a.layouts.get(&owner.to_string()).filter(|d| d.repr_c)?;
        let index = def.fields.iter().position(|(name, _)| name == field)?;
        c_scalar(a, def.c_fields.get(index)?)
    }
    pub(super) fn read_member(
        &mut self,
        base: Value,
        at: i32,
        ty: &Ty,
        kind: Option<CScalar>,
    ) -> Result<Value> {
        let Some(kind) = kind else {
            return self.field(base, at, ty);
        };
        let x = self.emit(Op::Foreign(Box::new(COp::Read(kind, at)), vec![base]));
        self.wrap_enum(x, ty)
    }
    pub(super) fn write_member(
        &mut self,
        base: Value,
        at: i32,
        x: Value,
        ty: &Ty,
        kind: Option<CScalar>,
    ) -> Result<()> {
        let Some(kind) = kind else {
            return self.set_field(base, at, x, ty);
        };
        let v = if matches!(ty, Ty::Named(..)) {
            self.load(x, 16)
        } else {
            x
        };
        self.emit(Op::Foreign(Box::new(COp::Write(kind, at)), vec![base, v]));
        Ok(())
    }
    fn wrap_enum(&mut self, x: Value, ty: &Ty) -> Result<Value> {
        let Some(def) = self
            .module
            .analysis
            .layouts
            .get(&ty.to_string())
            .filter(|d| !d.c_variants.is_empty())
        else {
            return Ok(x);
        };
        let count = self.num(def.c_variants.len() as i64);
        let valid = self.binary(Bin::Ult, x, count);
        self.guard(valid, "C returned an invalid enum discriminant");
        let p = self.record(8, &[]);
        self.store(p, 16, x);
        Ok(p)
    }

    pub(super) fn foreign(&mut self, name: &str) -> Result<()> {
        let inst = self.inst;
        let a = self.module.analysis;
        let invalid = || error(&inst.span, "invalid extern C signature");
        let types = inst
            .c_abi
            .as_ref()
            .filter(|v| v.len() == inst.params.len() + 1)
            .ok_or_else(invalid)?;
        let symbol = self.emit(Op::Data(name.as_bytes().to_vec()));
        let len = self.num(name.len() as i64);
        let address = self.rt("velo_ffi_resolve", vec![symbol, len], Ret::I64);
        let mut args = vec![address];
        let mut params = vec![];
        for (i, (mode, ty)) in inst.params.iter().enumerate() {
            let mut abi = abi_type(a, ty, &types[i]).ok_or_else(invalid)?;
            let mut x = i as Value;
            if matches!(abi, CType::Record { .. }) {
                if *mode == Borrow::RefMut {
                    x = self.load(x, 0);
                }
                x = self.offset(x, 16);
                if *mode != Borrow::Value {
                    abi = CType::Scalar(CScalar::U64);
                }
            } else if types[i].starts_with("std.ffi.") {
                x = self.rt("velo_std_ffi_addr", vec![x], Ret::I64);
            } else if matches!(ty, Ty::Named(..)) {
                x = self.load(x, 16);
            }
            args.push(x);
            params.push(abi);
        }
        let output = types.last().ok_or_else(invalid)?;
        let result = abi_type(a, &inst.result, output).ok_or_else(invalid)?;
        let aggregate = if let CType::Record { size, .. } = &result {
            let p = if stack_value(a, &inst.result) {
                inst.params.len() as Value
            } else {
                self.record(*size, &[])
            };
            args.push(self.offset(p, 16));
            Some(p)
        } else {
            None
        };
        let v = self.emit(Op::Foreign(Box::new(COp::Call { params, result }), args));
        let v = if let Some(p) = aggregate {
            p
        } else if output == "std.ffi.Ptr" {
            self.rt("velo_std_ffi_from_address", vec![v], Ret::I64)
        } else {
            self.wrap_enum(v, &inst.result)?
        };
        self.end(Term::Return(v));
        Ok(())
    }
}
