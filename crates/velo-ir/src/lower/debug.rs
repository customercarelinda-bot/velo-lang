//! Materialize the visible SSA bindings immediately before a source statement.
//! The debugger never owns, retains or changes any Velo value.
use super::*;
use crate::{DebugField, DebugLocal, DebugPoint, DebugType};
use std::collections::BTreeMap;

fn describe(ty: &Ty) -> String {
    match ty {
        Ty::Int => "i64".into(),
        Ty::UInt => "u64".into(),
        Ty::Float => "f64".into(),
        Ty::String => "str".into(),
        Ty::Bool => "bool".into(),
        Ty::Char => "char".into(),
        Ty::Named(n, args) if matches!(n.as_str(), "Vec" | "Map" | "Array" | "Slice") => format!(
            "{n}[{}]",
            args.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        _ => ty.to_string(),
    }
}

fn layout_for(a: &Analysis, ty: &Ty, types: &mut BTreeMap<String, DebugType>) {
    let Ty::Named(_, params) = ty else { return };
    let key = describe(ty);
    if types.contains_key(&key) {
        return;
    }
    for t in params {
        layout_for(a, t, types);
    }
    let Some(layout) = record_layout(a, ty) else {
        return;
    };
    // Insert the type before following links, since classes can be recursive.
    if types.contains_key(&key) {
        return;
    }
    types.insert(
        key.clone(),
        DebugType {
            size: layout.size,
            fields: vec![],
        },
    );
    let def = &a.layouts[&ty.to_string()];
    let mut fields = Vec::new();
    for (index, (name, t)) in def.fields.iter().enumerate() {
        layout_for(a, t, types);
        let field_ty = def
            .c_fields
            .get(index)
            .map(|name| {
                if a.layouts
                    .get(name)
                    .is_some_and(|d| !d.c_variants.is_empty())
                {
                    "i32".to_string()
                } else {
                    name.clone()
                }
            })
            .unwrap_or_else(|| describe(t));
        fields.push(DebugField {
            name: name.clone(),
            ty: field_ty,
            offset: layout.offsets[name],
            inline: !def.borrowed_fields.contains(name)
                && (value_record(a, t) || is_fixed_value(t)),
        });
    }
    types.get_mut(&key).unwrap().fields = fields;
}

impl Builder<'_, '_> {
    pub(super) fn debug_point(&mut self, site: usize) {
        let Some(slots) = self.debug_slots else {
            return;
        };
        let locate = self.module.locate.unwrap();
        let mut point = DebugPoint {
            may_call: false,
            function: self.name.trim_end_matches(tuples::UNPACK).to_string(),
            location: locate(site),
            declaration: locate(self.inst.span.start),
            scopes: vec![0],
            locals: vec![],
            types: BTreeMap::new(),
        };
        let mut values = Vec::new();
        for scope in &self.env {
            if scope.source != 0 && !point.scopes.contains(&scope.source) {
                point.scopes.push(scope.source);
            }
            for v in &scope.vars {
                // Synthetic iterators and helper temporaries have no source declaration.
                let Some((index, local)) = self
                    .inst
                    .locals
                    .iter()
                    .enumerate()
                    .find(|(_, l)| l.name.span.start == v.key)
                else {
                    continue;
                };
                layout_for(self.module.analysis, &v.ty, &mut point.types);
                let ty = describe(&v.ty);
                values.push((
                    index as i32 * 8,
                    v.val,
                    v.cell,
                    point.types.contains_key(&ty),
                ));
                point.locals.push(DebugLocal {
                    name: local.name.text.clone(),
                    ty,
                    slot: index as u32,
                    scope: *point.scopes.last().unwrap(),
                    parameter: index < self.inst.params.len(),
                    declaration: locate(v.key),
                });
            }
        }
        for (offset, word, cell, is_record) in values {
            let mut val = if cell { self.load(word, 0) } else { word };
            if is_record {
                // Both stack and ARC records start with a 16-byte header.
                // Preserve the null sentinel of a moved binding.
                let zero = self.num(0);
                let live = self.binary(Bin::Ne, val, zero);
                let header = self.num(16);
                let delta = self.binary(Bin::Mul, live, header);
                val = self.binary(Bin::Add, val, delta);
            }
            self.store(slots, offset, val);
        }
        let bytes = serde_json::to_vec(&point).expect("serializable debug point");
        let len = bytes.len();
        let metadata = self.emit(Op::Data(bytes));
        let length = self.num(len as i64);
        self.emit(Op::Runtime(
            "velo_debug_point".into(),
            vec![metadata, length, slots],
            Ret::Void,
        ));
    }
}
