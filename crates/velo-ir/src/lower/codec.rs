//! Specialize table row and std.game.net codecs. Walk the same layouts used
//! for ordinary field accesses and enum matches. The runtime receives only
//! scalar words, never record pointers, padding, vtables or ARC headers.
use super::*;
use velo_sema::packet::{scalar, schema};

const WRITE: &str = "velo_game_net_encode";
const READ: &str = "velo_game_net_decode";

impl Builder<'_, '_> {
    /// Arguments 0 and 1 are a borrowed Table and a row number. Replace the
    /// generic call by typed field reads, in declaration (not file) order.
    pub(super) fn decode_table_row(&mut self) -> Result<()> {
        let ty = &self.inst.result;
        let columns = velo_sema::table::columns(self.module.analysis, ty)
            .map_err(|message| error(&self.inst.span, message))?;
        let mut fields = Vec::with_capacity(columns.len());
        for column in &columns {
            let name = self.text(column.name);
            fields.push(self.rt(column.getter, vec![0, 1, name], Ret::I64));
            self.release(name, &Ty::String);
        }
        let result = self.construct(ty, &fields)?;
        for (column, value) in columns.iter().zip(fields) {
            self.release(value, column.ty);
        }
        self.end(Term::Return(result));
        Ok(())
    }

    fn word(&mut self, read: bool, x: Value, code: i64) -> Value {
        let kind = self.num(code);
        self.rt(if read { READ } else { WRITE }, vec![x, kind], Ret::I64)
    }
    pub(super) fn packet(&mut self, read: bool) -> Result<()> {
        let ty = self
            .inst
            .args
            .first()
            .ok_or_else(|| error(&self.inst.span, "missing packet type"))?
            .clone();
        let schema = self.num(
            schema(self.module.analysis, &ty).map_err(|reason| error(&self.inst.span, reason))?,
        );
        if read {
            self.word(true, 0, -1);
        }
        self.word(read, schema, -2);
        let object = self.visit_wire(&ty, (!read).then_some(0))?;
        let zero = self.num(0);
        let done = self.word(read, zero, -3);
        if !read {
            self.end(Term::Return(done));
            return Ok(());
        }
        // Invalid tags and truncated data are read as safe defaults and
        // discarded. No partially decoded value can reach user code.
        let result = self.inst.result.clone();
        let ok = self.fork();
        let err = self.fork();
        self.branch(done, &ok, &err);
        self.begin(&ok);
        let value = self.variant(&result, "Ok", &[object])?;
        self.release(object, &ty);
        self.end(Term::Return(value));
        self.begin(&err);
        self.release(object, &ty);
        let message = self.text("invalid packet data or incompatible message schema");
        let failure = self.variant(&result, "Err", &[message])?;
        self.release(message, &Ty::String);
        self.end(Term::Return(failure));
        Ok(())
    }
    fn visit_wire(&mut self, ty: &Ty, source: Option<Value>) -> Result<Value> {
        let read = source.is_none();
        let base = source.unwrap_or_else(|| self.num(0));
        if let Some(code) = scalar(ty) {
            return Ok(self.word(read, base, code));
        }
        let layout = &self.module.analysis.layouts[&ty.to_string()];
        if !layout.fields.is_empty() {
            let fields = layout.fields.clone();
            let offsets = self.layout(ty)?.offsets;
            let mut values = vec![];
            for (name, t) in &fields {
                if read {
                    values.push(self.visit_wire(t, None)?);
                } else {
                    let field = self.field(base, 16 + offsets[name] as i32, t)?;
                    self.visit_wire(t, Some(field))?;
                    self.release(field, t);
                }
            }
            if !read {
                return Ok(base);
            }
            let v = self.construct(ty, &values)?;
            for (&field, (_, t)) in values.iter().zip(&fields) {
                self.release(field, t);
            }
            return Ok(v);
        }
        let variants = layout.variants.clone();
        let count = variants.len();
        let source_tag = if read { base } else { self.load(base, 16) };
        let k = self.word(read, source_tag, 8 + count as i64);
        let tag = if read { k } else { source_tag };
        let exit = self.join(1);
        for (i, (name, payload)) in variants.iter().enumerate() {
            let skip = if i + 1 < count {
                let take = self.fork();
                let next = self.fork();
                let id = self.num(i as i64);
                let yes = self.binary(Bin::Eq, tag, id);
                self.branch(yes, &take, &next);
                self.begin(&take);
                Some(next)
            } else {
                None
            };
            let mut values = vec![];
            for (j, t) in payload.iter().enumerate() {
                let input = source.map(|v| self.load(v, 24 + 8 * j as i32));
                values.push(self.visit_wire(t, input)?);
            }
            let result = if read {
                let v = self.variant(ty, name, &values)?;
                for (&field, t) in values.iter().zip(payload) {
                    self.release(field, t);
                }
                v
            } else {
                base
            };
            self.jump(&exit, &[result]);
            if let Some(next) = skip {
                self.begin(&next);
            }
        }
        self.begin(&exit);
        Ok(exit.extra[0])
    }
}
