//! Shared by type checking and IR lowering. A message describes data only:
//! decoding must never manufacture a handle, a closure or a borrowed address.
use super::{Analysis, Diagnostic, Ty};
use sha2::{Digest, Sha256};

pub fn scalar(t: &Ty) -> Option<i64> {
    Some(match t {
        Ty::Int => 1,
        Ty::UInt => 2,
        Ty::Float => 3,
        Ty::Bool => 4,
        Ty::Char => 5,
        Ty::String => 6,
        _ => return None,
    })
}

/// Schema ID is a compatibility check, not authentication. Include names,
/// declaration order, nested field types and the actual enum discriminant order.
pub fn schema(a: &Analysis, t: &Ty) -> Result<i64, String> {
    let mut h = Sha256::new();
    visit(a, t, 0, &mut 4096, &mut h)?;
    Ok(i64::from_le_bytes(h.finalize()[..8].try_into().unwrap()))
}
fn visit(
    a: &Analysis,
    t: &Ty,
    depth: u8,
    budget: &mut usize,
    h: &mut Sha256,
) -> Result<(), String> {
    if depth > 32 || *budget == 0 {
        return Err("网络消息嵌套过深或过大 / recursive or oversized network message".into());
    }
    *budget -= 1;
    h.update(format!("{t}("));
    if scalar(t).is_none() {
        let key = t.to_string();
        let resource = key.starts_with("std.")
            && !matches!(
                key.as_str(),
                "std.game.Vec2" | "std.game.d3.Vec3" | "std.game.d3.Quat"
            );
        let l = a
            .layouts
            .get(&key)
            .filter(|l| {
                !resource
                    && !l.is_class
                    && l.destructor.is_none()
                    && l.borrowed_fields.is_empty()
                    && !l.repr_c
                    && (!l.fields.is_empty() || !l.variants.is_empty())
            })
            .ok_or_else(|| format!("不支持的网络字段类型 {t} / unsupported network field {t}"))?;
        for (name, field) in &l.fields {
            h.update(format!("{name}:"));
            visit(a, field, depth + 1, budget, h)?;
        }
        for (name, payload) in &l.variants {
            h.update(format!("|{name}:"));
            for field in payload {
                visit(a, field, depth + 1, budget, h)?;
            }
        }
    }
    h.update(b")");
    Ok(())
}

pub(super) fn validate(a: &mut Analysis) {
    for instance in a.instances.values() {
        if !matches!(
            instance.external.as_deref(),
            Some("velo_game_net_encode" | "velo_game_net_decode")
        ) {
            continue;
        }
        let Some(ty) = instance.args.first() else {
            continue;
        };
        let Err(message) = schema(a, ty) else {
            continue;
        };
        let span = a.codec_call_site(instance);
        a.diagnostics.push(Diagnostic{span,message:message.into(),help:"请使用标量、String、数据结构体或枚举 / Use scalar, String, data struct or enum fields"});
    }
}
