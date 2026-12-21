//! An async call builds a one-shot closure. The body runs only on await or
//! after submission to the existing native task pool. The record owns each
//! capture even if the future is discarded without ever entering its body.
use super::*;

// The standard nullary closure ABI starts with a code pointer at byte 16.
// Keep the transfer check in the record because Future[T] erases its inputs.
const SEND: i32 = 24;
const CAPTURES: i32 = 32;

pub(super) fn lower<'a>(module: &mut Module<'a>, inst: &'a Instance, name: &str) -> Result<()> {
    if inst.hints.noarc || inst.borrowed_result || inst.external.is_some() {
        return Err(error(
            &inst.span,
            "async requires an owned result and an ARC function body",
        ));
    }
    if stack_value(module.analysis, &inst.result) {
        return Err(error(
            &inst.span,
            "async result cannot use the stack return ABI",
        ));
    }
    let mut refs = vec![];
    for (index, (mode, ty)) in inst.params.iter().enumerate() {
        if *mode != Borrow::Value || stack_value(module.analysis, ty) {
            return Err(error(
                &inst.span,
                "future cannot capture a borrow or stack address",
            ));
        }
        if managed(ty) {
            refs.push((CAPTURES - 16) as u32 + 8 * index as u32);
        }
    }

    let resume = format!("{name}$async");
    let future = Ty::Named("Future".into(), vec![inst.result.clone()]);
    let mut make = Builder::new(module, inst, name.into(), future, inst.params.len());
    let env = make.record((CAPTURES - 16) as u32 + 8 * inst.params.len() as u32, &refs);
    let code = make.emit(Op::FuncAddr(resume.clone()));
    make.store(env, 16, code);
    let mut flag = make.num(1);
    for (i, (_, ty)) in inst.params.iter().enumerate() {
        let arg = i as Value;
        if args(ty, "Future").is_some() {
            // The inner future may itself close over unshareable inputs.
            let nested = make.load(arg, SEND);
            flag = make.binary(Bin::And, flag, nested);
        } else if args(ty, "Task").is_none()
            && !threads::shareable(make.module.analysis, ty, &mut BTreeSet::new())
        {
            // A Task is a synchronized single-consumer handle whose worker
            // already passed the spawn check. For mutable containers, require
            // sole ownership and independently shareable children. A unique
            // outer Vec alone says nothing about nested mutable aliases.
            let elements = args(ty, "Vec").or_else(|| args(ty, "Map"));
            if elements.is_some_and(|items| {
                items
                    .iter()
                    .all(|t| threads::shareable(make.module.analysis, t, &mut BTreeSet::new()))
            }) {
                let owners = make.rt("velo_arc_strong_count", vec![arg], Ret::I64);
                let one = make.num(1);
                let exclusive = make.binary(Bin::Eq, owners, one);
                flag = make.binary(Bin::And, flag, exclusive);
            } else {
                flag = make.num(0);
            }
        }
        if !inst.owned_params.contains(&i) {
            make.retain(arg, ty);
        }
        make.store(env, CAPTURES + i as i32 * 8, arg);
    }
    make.store(env, SEND, flag);
    make.end(Term::Return(env));
    make.finish();

    let mut body = Builder::new(module, inst, resume, inst.result.clone(), 1);
    body.fun.hints = inst.hints;
    for (i, (_, ty)) in inst.params.iter().enumerate() {
        let at = CAPTURES + i as i32 * 8;
        let arg = body.load(0, at);
        // Transfer the record's single strong reference into the normal
        // lexical cleanup path. A later record release sees a null slot.
        if managed(ty) {
            let empty = body.num(0);
            body.store(0, at, empty);
        }
        body.bind(inst.locals[i].name.span.start, arg, ty.clone(), false);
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
    pub(super) fn await_value(&mut self, operand: &Expr, result: &Ty) -> Result<Value> {
        if stack_value(self.module.analysis, result) {
            return Err(error(&operand.span, "cannot await a stack result"));
        }
        let ty = self.type_of(operand)?;
        let handle = self.eval(operand)?;
        if args(&ty, "Task").is_some() {
            let kind = self.num(if self.managed(result) { 6 } else { 7 });
            Ok(self.rt("velo_std_join", vec![handle, kind], Ret::I64))
        } else {
            // Synchronous nesting keeps the caller suspended on its own
            // stack. Awaiting a previously spawned job joins the pool above.
            let entry = self.load(handle, 16);
            Ok(self.emit(Op::Indirect(entry, vec![handle])))
        }
    }

    pub(super) fn spawn_future(&mut self, operand: &Expr) -> Result<Value> {
        if self.noarc() {
            return Err(error(&operand.span, "spawning a shared task requires ARC"));
        }
        let ty = self.type_of(operand)?;
        let Some([result]) = args(&ty, "Future") else {
            return Err(error(&operand.span, "expected a future"));
        };
        if stack_value(self.module.analysis, result) {
            return Err(error(&operand.span, "cannot spawn a stack result"));
        }
        let handle = self.eval(operand)?;
        let allowed = self.load(handle, SEND);
        self.guard(allowed, "future captures cannot be shared across threads");
        let kind = self.num(if self.managed(result) { 6 } else { 7 });
        Ok(self.rt("velo_std_spawn", vec![handle, kind], Ret::I64))
    }
}
