//! 定长数组的基址指向首元素。尺寸、行跨度和返回槽全部由单态化类型决定。
use super::*;

impl Builder<'_, '_> {
    pub(super) fn stack_slot(&mut self, t: &Ty) -> Result<Value> {
        let size = if is_fixed_value(t) {
            self.fixed_size(t)?
        } else {
            self.layout(t)?.size + 16
        };
        let align = simd_kind(t).map_or(8, |kind| kind.bytes());
        Ok(if self.allocating_region {
            self.region_storage(size.max(8), align)
        } else {
            self.emit(Op::Stack {
                size: size.max(8),
                align,
            })
        })
    }
    fn fixed_size(&self, t: &Ty) -> Result<u32> {
        fixed_bytes(t)
            .ok_or_else(|| error(&self.inst.span, format!("invalid fixed array shape {t}")))
    }
    pub(super) fn offset(&mut self, base: Value, offset: i32) -> Value {
        if offset == 0 {
            return base;
        }
        let delta = self.num(i64::from(offset));
        self.binary(Bin::Add, base, delta)
    }
    pub(super) fn fixed_at(&mut self, base: Value, index: Value, elem: &Ty) -> Result<Value> {
        let stride = self.num(self.fixed_size(elem)? as i64);
        let offset = self.binary(Bin::Mul, index, stride);
        Ok(self.binary(Bin::Add, base, offset))
    }
    pub(super) fn copy_stack(&mut self, dst: Value, src: Value, t: &Ty) -> Result<()> {
        if let Some(kind) = simd_kind(t) {
            self.emit(Op::Simd(kind, SimdOp::Copy, vec![dst, src]));
            return Ok(());
        }
        if !is_array(t) {
            return self.record_copy(dst, 16, src, 16, t);
        }
        let size = self.fixed_size(t)?;
        if size <= 64 {
            for at in (0..size as i32).step_by(8) {
                let v = self.load(src, at);
                self.store(dst, at, v);
            }
            return Ok(());
        }
        self.counted((size / 8) as usize, |b, i| {
            let from = b.fixed_at(src, i, &Ty::Int)?;
            let to = b.fixed_at(dst, i, &Ty::Int)?;
            let v = b.load(from, 0);
            b.store(to, 0, v);
            Ok(())
        })
    }
    pub(super) fn store_element(&mut self, dst: Value, v: Value, elem: &Ty) -> Result<()> {
        if is_array(elem) {
            self.copy_stack(dst, v, elem)
        } else {
            self.store(dst, 0, v);
            Ok(())
        }
    }
    pub(super) fn fixed_literal(&mut self, t: &Ty, items: &[Expr], repeat: bool) -> Result<Value> {
        let (elem, n) = array(t).ok_or_else(|| error(&self.inst.span, "array shape"))?;
        let dst = self.stack_slot(t)?;
        if repeat {
            let v = self.eval(&items[0])?;
            self.counted(n, |b, i| {
                let to = b.fixed_at(dst, i, elem)?;
                b.store_element(to, v, elem)
            })?;
        } else {
            if items.len() != n {
                return Err(error(&self.inst.span, "array literal length"));
            }
            let stride = self.fixed_size(elem)?;
            for (i, item) in items.iter().enumerate() {
                let v = self.eval(item)?;
                let to = self.offset(dst, (i as u32 * stride) as i32);
                self.store_element(to, v, elem)?;
            }
        }
        Ok(dst)
    }
    /// 连续下标和字段访问借用原始对象，不能先物化一份行副本。
    /// 调用方在最后一次 load/store 之后才清理临时接收者。
    pub(super) fn sequence_base(&mut self, e: &Expr) -> Result<Value> {
        if is_array(&self.type_of(e)?) && !self.is_operator(&e.span) {
            match &e.kind {
                E::Group(g) => return self.sequence_base(g),
                E::Member { object, field } if !self.inst.globals.contains_key(&e.span.start) => {
                    let (base, offset) = self.place(object)?;
                    let at = offset + self.field_at(&self.type_of(object)?, field)?;
                    return Ok(self.offset(base, at));
                }
                E::Index { object, index } if is_array(&self.type_of(object)?) => {
                    let base = self.sequence_base(object)?;
                    let i = self.eval(index)?;
                    self.check_index(base, i, &self.type_of(object)?)?;
                    return self.fixed_at(base, i, &self.type_of(e)?);
                }
                _ => {}
            }
        }
        self.eval(e)
    }
}
