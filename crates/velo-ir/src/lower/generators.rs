//! Stackful iterators use a private native activation, resumed at a
//! rendezvous. Cancellation takes the ordinary lexical cleanup path.
use super::*;

pub(super) fn lower<'a>(module: &mut Module<'a>, inst: &'a Instance, name: &str) -> Result<()> {
    let Some([item]) = args(&inst.result, "Iterator") else {
        return Err(error(&inst.span, "generator must return Iterator[T]"));
    };
    if inst.hints.noarc
        || stack_value(module.analysis, item)
        || inst
            .params
            .iter()
            .any(|(mode, t)| *mode != Borrow::Value || stack_value(module.analysis, t))
    {
        return Err(error(
            &inst.span,
            "a suspended generator requires owned, non-stack arguments and elements, with ARC enabled",
        ));
    }
    let entry = format!("{name}$resume");
    let mut make = Builder::new(
        module,
        inst,
        name.to_owned(),
        inst.result.clone(),
        inst.params.len(),
    );
    let refs = inst
        .params
        .iter()
        .enumerate()
        .filter_map(|(i, (_, t))| managed(t).then_some(i as u32 * 8))
        .collect::<Vec<_>>();
    let captures = make.record(inst.params.len() as u32 * 8, &refs);
    for (i, (_, t)) in inst.params.iter().enumerate() {
        let word = if inst.owned_params.contains(&i) {
            i as Value
        } else {
            make.duplicate(i as Value, t)?
        };
        make.store(captures, 16 + i as i32 * 8, word);
    }
    let addr = make.emit(Op::FuncAddr(entry.clone()));
    let managed_item = make.num(i64::from(managed(item)));
    let cursor = make.rt(
        "velo_generator_new",
        vec![addr, captures, managed_item],
        Ret::I64,
    );
    make.end(Term::Return(cursor));
    make.finish();

    // env (0) owns captured arguments until the first next() request.
    // The rendezvous handle (1) is valid only inside this activation.
    let mut body = Builder::new(module, inst, entry, Ty::Unit, 2);
    for (i, (_, ty)) in inst.params.iter().enumerate() {
        let offset = 16 + i as i32 * 8;
        let val = body.load(0, offset);
        if managed(ty) {
            let zero = body.num(0);
            body.store(0, offset, zero);
        }
        let key = inst.locals[i].name.span.start;
        body.env[0].vars.push(Var {
            key,
            val,
            ty: ty.clone(),
            own: true,
            cell: false,
            mutable: inst.transfers.contains(&key),
        });
    }
    body.statements(&inst.body)?;
    if body.live {
        let zero = body.num(0);
        body.exit(zero)?;
    }
    body.finish();
    Ok(())
}

impl Builder<'_, '_> {
    pub(super) fn suspend(&mut self, expr: &Expr) -> Result<()> {
        let word = self.owned_expr(expr)?;
        let resume = self.rt("velo_generator_yield", vec![1, word], Ret::I32);
        let more = self.fork();
        let cancelled = self.fork();
        self.branch(resume, &more, &cancelled);
        self.begin(&cancelled);
        let zero = self.num(0);
        self.exit(zero)?;
        self.begin(&more);
        Ok(())
    }
}
