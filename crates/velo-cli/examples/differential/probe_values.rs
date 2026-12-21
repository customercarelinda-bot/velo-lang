//! Generate independent argument images for both IR interpreters. Never use
//! native field offsets or a host result to infer the guest layout.
use super::{Dump, Meta, Record, Val, Value, Word, bits, components, fixed, kind, substitute_int};
use std::collections::{BTreeMap, BTreeSet};

fn supported_layout(fields: &[(String, String)]) -> bool {
    let mut size = 0usize;
    for (_, ty) in fields {
        let width = match kind(ty) {
            Some(3) => 1,
            Some(4) => 4,
            Some(_) => 8,
            // Containers and closures are represented by one handle. Arrays,
            // packed fields and nested inline records need a different ABI.
            None if ty.starts_with("Vec[") || ty.starts_with("Map[") || ty.starts_with("fn(") => 8,
            None => return false,
        };
        size = size.next_multiple_of(width);
        if size % 8 != 0 {
            return false;
        }
        size += width;
    }
    true
}

fn specialize(ty: &str, args: &BTreeMap<&str, &str>) -> String {
    let mut out = ty.to_string();
    for token in velo_lexer::lex(ty).tokens.into_iter().rev() {
        if let Some(arg) = args.get(&ty[token.span.clone()]) {
            out.replace_range(token.span, arg)
        }
    }
    out
}

pub(super) fn register(
    guest: &mut Dump,
    tokens: &[&str],
    start: usize,
    name: &str,
    record: Record,
) {
    let Some("[") = tokens.get(start + 1).copied() else {
        if supported_layout(&record.fields) {
            guest.records.insert(name.to_owned(), record);
        }
        return;
    };
    let Some(end) = tokens[start + 2..].iter().position(|s| *s == "]") else {
        return;
    };
    let params = &tokens[start + 2..start + 2 + end];
    if params.contains(&"const") {
        return;
    }
    let formals: Vec<_> = params.iter().copied().filter(|s| *s != ",").collect();
    let mut candidates = BTreeSet::new();
    for ty in guest
        .meta
        .values()
        .flat_map(|m| m.values())
        .map(|m| m.ty.as_str())
    {
        if ty.split('[').next() == Some(name) {
            candidates.insert(ty.to_string());
            candidates.insert(substitute_int(ty));
        }
    }
    for ty in candidates {
        let Some(actuals) = ty
            .split_once('[')
            .and_then(|(_, s)| s.strip_suffix(']'))
            .and_then(components)
        else {
            continue;
        };
        if actuals.len() != formals.len() {
            continue;
        }
        let args: BTreeMap<_, _> = formals.iter().copied().zip(actuals).collect();
        let fields: Vec<_> = record
            .fields
            .iter()
            .map(|(field, t)| (field.clone(), specialize(t, &args)))
            .collect();
        if supported_layout(&fields) {
            guest.records.insert(
                ty,
                Record {
                    header: record.header,
                    fields,
                },
            );
        }
    }
}

fn scalar(k: i64, n: i64) -> Val {
    match k {
        0 | 1 => Word(n),
        2 => Word(bits((n as f64 - 2.) / 2.)),
        3 => Word(n % 2),
        4 => Word(65 + n),
        5 => Val::text(["", "abc", "Velo", "中文"][n as usize % 4].to_string()),
        _ => unreachable!(),
    }
}

fn sample(
    guest: &Dump,
    ty: &str,
    row: usize,
    n: i64,
    key: usize,
    depth: usize,
    budget: &mut usize,
) -> Option<Val> {
    if depth > 5 {
        return None;
    }
    *budget = budget.checked_sub(1)?;
    if let Some(v) = guest.enum_probe(ty, row, n) {
        return Some(v);
    }
    if let Some(info) = guest.records.get(ty) {
        let mut fields = vec![];
        for (i, (_, field)) in info.fields.iter().enumerate() {
            let x = n + i as i64 + 1;
            fields.push(match kind(field) {
                Some(2) => Word(bits(x as f64 * 0.25)),
                Some(5) => Val::text(format!("s{x}")),
                Some(k) => scalar(k, x),
                None => sample(guest, field, row, x, key * 512 + i + 256, depth + 1, budget)?,
            });
        }
        return info.build(&fields);
    }
    let vector = ty
        .strip_prefix("Vec[")
        .and_then(|s| s.strip_suffix(']'))
        .map(|s| (s, if depth > 0 { 32 + row } else { (row + 2) * 2 }));
    if let Some((inner, len)) = vector.or_else(|| fixed(ty)) {
        if len > *budget {
            return None;
        }
        let mut values = vec![];
        for i in 0..len {
            let x = (n + i as i64 * 11) % 31;
            values.push(match kind(inner) {
                // Record vectors can also contain offsets. Keep their inputs
                // bounded and nonnegative, including a repeated-value probe.
                Some(0 | 1) if depth > 0 => Word(if row % 2 == 0 {
                    n % 5
                } else {
                    (i as i64).min(n % 9)
                }),
                Some(0) => Word(x - 12),
                Some(2) => Word(bits(x as f64 * 0.125 - 0.5)),
                Some(5) => Val::text(format!("v{x}")),
                Some(k) => scalar(k, x),
                None if inner.starts_with("Vec[") => {
                    sample(guest, inner, row, x, key, depth + 1, budget)?
                }
                None => return None,
            });
        }
        *budget = budget.checked_sub(len)?;
        return Some(Val::memory(values));
    }
    Some(kind(ty).map_or(Val::Parameter(key), |k| scalar(k, n)))
}

pub(super) fn probes(
    params: &[Value],
    meta: &BTreeMap<Value, Meta>,
    guest: &Dump,
) -> Option<Vec<Vec<Val>>> {
    if params.is_empty() {
        return Some(vec![vec![]]);
    }
    let seeds = [0, 1, 2, 3, 5, 8, 12, 7];
    (0..seeds.len())
        .map(|row| {
            let mut budget = 65536;
            params
                .iter()
                .enumerate()
                .map(|(col, id)| {
                    sample(
                        guest,
                        &meta.get(id)?.ty,
                        row,
                        seeds[(row + col * 3) % seeds.len()],
                        col,
                        0,
                        &mut budget,
                    )
                })
                .collect()
        })
        .collect()
}
