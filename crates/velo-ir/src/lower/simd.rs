//! 标准库签名经普通方法解析和单态化后，直接在调用点生成向量 IR。
//! packed 值的地址仅指向本栈帧或调用方提供的返回槽，不向运行时注册任何 SIMD 符号。
use super::*;
use velo_sema::CallPlan;

impl Builder<'_, '_> {
    pub(super) fn simd(
        &mut self,
        f: &Instance,
        actual: &[&Expr],
        plan: &CallPlan,
        at: &Span,
    ) -> Result<Value> {
        let signature = f.symbol.split('[').next().unwrap_or_default();
        let (owner, name) = signature
            .rsplit_once('.')
            .ok_or_else(|| error(at, "SIMD symbol"))?;
        let ty = Ty::Named(owner.to_string(), vec![]);
        let kind = simd_kind(&ty).ok_or_else(|| error(at, "SIMD type"))?;
        let op = match name {
            "load" | "load_aligned" => SimdOp::Load,
            "store" | "store_aligned" => SimdOp::Store,
            "splat" => SimdOp::Splat,
            "__add__" => SimdOp::Add,
            "__sub__" => SimdOp::Sub,
            "__mul__" => SimdOp::Mul,
            "__div__" => SimdOp::Div,
            "fma" => SimdOp::Fma,
            "reduce_sum" => SimdOp::ReduceSum,
            _ => return Err(error(at, "SIMD operation")),
        };

        // 保持源码求值顺序。简单下标没有副作用，可以借用 Vec，其他表达式必须
        // 先让 eval 持有该容器，再求下标，在获得内部数据指针前完成所有函数调用。
        let mut operands = vec![0; f.params.len()];
        for (pos, e) in actual.iter().enumerate() {
            let slot = plan.slots.get(pos).copied().unwrap_or(pos);
            let t = &f.params[slot].1;
            if let E::Name(n) = &e.kind {
                if self.inst.names.contains_key(&n.span.start)
                    && actual[pos + 1..]
                        .iter()
                        .all(|e| matches!(e.kind, E::Literal(_) | E::Name(_)))
                {
                    operands[slot] = self.read(self.key(n)?);
                    continue;
                }
            }
            operands[slot] = if array(t).is_some() {
                self.sequence_base(e)?
            } else {
                self.eval(e)?
            };
        }
        for (slot, value) in &plan.defaults {
            operands[*slot] = self.const_value(value, &f.params[*slot].1)?;
        }

        if matches!(op, SimdOp::Load | SimdOp::Store) {
            let slot = usize::from(op == SimdOp::Store);
            let t = &f.params[slot].1;
            let buf = operands[slot];
            let index = operands[slot + 1];
            let addr =
                self.simd_address(&ty, kind, t, buf, index, name.ends_with("_aligned"), at)?;
            if op == SimdOp::Store {
                self.emit(Op::Simd(kind, op, vec![addr, operands[0]]));
                return Ok(self.num(0));
            }
            operands = vec![addr];
        }

        if op == SimdOp::ReduceSum {
            return Ok(self.emit(Op::Simd(kind, op, operands)));
        }

        let dst = self.stack_slot(&ty)?;
        operands.insert(0, dst);
        self.emit(Op::Simd(kind, op, operands));
        Ok(dst)
    }

    #[allow(clippy::too_many_arguments)]
    fn simd_address(
        &mut self,
        ty: &Ty,
        kind: SimdKind,
        t: &Ty,
        buf: Value,
        index: Value,
        aligned: bool,
        at: &Span,
    ) -> Result<Value> {
        let scalar = ty
            .simd_scalar()
            .ok_or_else(|| error(at, "SIMD scalar type"))?;
        let vec = args(t, "Vec");
        let element = vec
            .and_then(|args| args.first())
            .or_else(|| array(t).map(|(t, _)| t));
        if element != Some(&scalar) {
            return Err(error(at, "SIMD buffer element type"));
        }
        let length = self.collection_len(buf, t)?;
        let width = self.num(kind.lanes() as i64);
        let zero = self.num(0);
        // 避免 index + lanes 溢出；长度不足时 last 为负数，任何下标均不合法。
        let last = self.binary(Bin::Sub, length, width);
        let nonnegative = self.binary(Bin::Ge, index, zero);
        let within = self.binary(Bin::Le, index, last);
        let valid = self.binary(Bin::And, nonnegative, within);
        self.guard(valid, "SIMD access out of bounds");
        if aligned {
            // 偏移量相对第 0 项以向量宽度对齐。宿主缓冲区的物理对齐由后端处理。
            let mask = self.num(kind.lanes() as i64 - 1);
            let rem = self.binary(Bin::And, index, mask);
            let ok = self.binary(Bin::Eq, rem, zero);
            self.guard(ok, "SIMD offset is not lane-aligned");
        }
        let base = if vec.is_some() {
            self.rt("velo_words_data", vec![buf], Ret::I64)
        } else {
            buf
        };
        self.fixed_at(base, index, &scalar)
    }
}
