//! A table row is decoded using its concrete Velo layout. Never let text
//! values from a spreadsheet become raw pointers, handles or borrowed fields.
use super::{Analysis, Diagnostic, Instance, Ty};

/// The nongeneric three-argument getter uses the same runtime ABI directly.
pub fn is_decoder(f: &Instance) -> bool {
    f.module == "std.csv"
        && f.external.as_deref() == Some("velo_std_table_get")
        && f.params.len() == 2
        && f.args.len() == 1
}

pub struct Column<'a> {
    pub name: &'a str,
    pub ty: &'a Ty,
    pub getter: &'static str,
}

pub fn columns<'a>(a: &'a Analysis, ty: &Ty) -> Result<Vec<Column<'a>>, String> {
    let key = ty.to_string();
    let layout = a
        .layouts
        .get(&key)
        .filter(|l| {
            matches!(ty, Ty::Named(n, _) if !n.starts_with("std.") && !n.starts_with('$'))
                && !l.fields.is_empty()
                && !l.is_class
                && !l.repr_c
                && l.destructor.is_none()
                && l.borrowed_fields.is_empty()
                && l.variants.is_empty()
        })
        .ok_or_else(|| {
            format!("表格记录需要普通数据结构体，收到 {ty} / Expected a data struct for table row, got {ty}")
        })?;
    layout
        .fields
        .iter()
        .map(|(name, t)| {
            let getter = match t {
                Ty::String => "velo_std_table_get",
                Ty::Int => "velo_std_table_int_at",
                Ty::UInt => "velo_std_table_uint_at",
                Ty::Float => "velo_std_table_float_at",
                Ty::Bool => "velo_std_table_bool_at",
                _ => {
                    return Err(format!(
                        "表格字段 {ty}.{name} 不支持类型 {t} / Unsupported table field {ty}.{name} ({t})"
                    ));
                }
            };
            Ok(Column {
                name,
                ty: t,
                getter,
            })
        })
        .collect()
}

pub(super) fn validate(a: &mut Analysis) {
    for f in a.instances.values().filter(|f| is_decoder(f)) {
        if let Err(message) = columns(a, &f.result) {
            a.diagnostics.push(Diagnostic {
                span: a.codec_call_site(f),
                message: message.into(),
                help: "请使用 String、Int、UInt、Float 或 Bool 字段 / Use String, Int, UInt, Float or Bool fields",
            });
        }
    }
}
