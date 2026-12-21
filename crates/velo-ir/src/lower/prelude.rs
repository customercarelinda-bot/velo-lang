//! Concrete scalar operations and reductions. Loop parameters carry the
//! cursor and running result without allocating a second collection.
use super::*;

impl Builder<'_, '_> {
    pub(super) fn prelude_call(
        &mut self,
        id: &str,
        inputs: &[ast::Argument],
        t: &Ty,
        span: &Span,
    ) -> Result<Value> {
        if id == "$print" {
            // Evaluate all arguments before writing, even if one has side effects.
            let line = self.text("");
            self.temps.push(line);
            for (i, arg) in inputs.iter().enumerate() {
                let (value, ty) = self.display(&arg.value)?;
                if i != 0 {
                    let space = self.text(" ");
                    self.rt("velo_str_push_str", vec![line, space], Ret::I32);
                    self.destroy(space);
                }
                let piece = if ty == Ty::String {
                    value
                } else {
                    let code =
                        self.num(expr::display_kind(&ty).ok_or_else(|| error(span, "Display"))?);
                    self.rt("velo_format_word", vec![value, code], Ret::I64)
                };
                self.rt("velo_str_push_str", vec![line, piece], Ret::I32);
                if ty != Ty::String {
                    self.destroy(piece);
                }
            }
            let kind = self.num(5);
            self.rt("velo_print_word", vec![line, kind], Ret::I32);
            return Ok(self.num(0));
        }
        let e = &inputs[0].value;
        let ty = self.type_of(e)?;
        if id == "$len" {
            let seq = self.sequence_base(e)?;
            return if ty == Ty::String {
                Ok(self.rt("velo_std_str_char_len", vec![seq], Ret::I64))
            } else {
                self.collection_len(seq, &ty)
            };
        }
        if id == "$abs" {
            let x = self.eval(e)?;
            if t == &Ty::Float {
                return Ok(self.rt("velo_std_math_abs", vec![x], Ret::I64));
            }
            if t == &Ty::UInt {
                return Ok(x);
            }
            let zero = self.num(0);
            let neg = self.binary(Bin::Lt, x, zero);
            let yes = self.fork();
            let no = self.fork();
            let done = self.join(1);
            self.branch(neg, &yes, &no);
            self.begin(&yes);
            let v = self.binary(Bin::Sub, zero, x);
            self.jump(&done, &[v]);
            self.begin(&no);
            self.jump(&done, &[x]);
            self.begin(&done);
            return Ok(done.extra[0]);
        }
        if id == "$pow" {
            let x = self.eval(e)?;
            let y = self.eval(&inputs[1].value)?;
            return Ok(self.rt("velo_std_math_pow", vec![x, y], Ret::I64));
        }
        if inputs.len() > 1 {
            let mut result = self.eval(e)?;
            for other in &inputs[1..] {
                let x = self.eval(&other.value)?;
                result = self.extreme(id, t, result, x);
            }
            return Ok(self.retain(result, t));
        }
        let seq = self.sequence_base(e)?;
        let n = self.collection_len(seq, &ty)?;
        let zero = self.num(0);
        let one = self.num(1);
        let (start, initial) = if id == "$sum" {
            (zero, zero)
        } else {
            let nonempty = self.binary(Bin::Gt, n, zero);
            self.guard(nonempty, "min/max of empty sequence");
            let first = self.index(seq, zero, &ty, t)?;
            // seq is live throughout the reduction. Borrow its words until exit.
            self.release(first, t);
            (one, first)
        };
        let head = self.join(2);
        self.jump(&head, &[start, initial]);
        self.begin(&head);
        let i = head.extra[0];
        let accum = head.extra[1];
        let test = self.binary(Bin::Lt, i, n);
        let body = self.fork();
        let end = self.fork();
        self.branch(test, &body, &end);
        self.begin(&body);
        let x = self.index(seq, i, &ty, t)?;
        self.release(x, t);
        let updated = if id == "$sum" {
            let add = match t {
                Ty::Float => Bin::FAdd,
                Ty::UInt => Bin::UAdd,
                _ => Bin::Add,
            };
            self.binary(add, accum, x)
        } else {
            self.extreme(id, t, accum, x)
        };
        let next = self.binary(Bin::Add, i, one);
        self.jump(&head, &[next, updated]);
        self.begin(&end);
        Ok(self.retain(accum, t))
    }

    fn extreme(&mut self, id: &str, ty: &Ty, old: Value, new: Value) -> Value {
        let (a, b) = if id == "$min" { (new, old) } else { (old, new) };
        let test = match ty {
            Ty::Float => self.binary(Bin::FLt, a, b),
            Ty::UInt => self.binary(Bin::Ult, a, b),
            Ty::String => {
                let ord = self.rt("velo_str_compare", vec![a, b], Ret::I64);
                let zero = self.num(0);
                self.binary(Bin::Lt, ord, zero)
            }
            _ => self.binary(Bin::Lt, a, b),
        };
        let yes = self.fork();
        let no = self.fork();
        let done = self.join(1);
        self.branch(test, &yes, &no);
        self.begin(&yes);
        self.jump(&done, &[new]);
        self.begin(&no);
        self.jump(&done, &[old]);
        self.begin(&done);
        done.extra[0]
    }
}
