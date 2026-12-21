//! A bounded, owned display tree. Only types described by the compiler may
//! dereference a word, and no address is ever read from an adapter message.
use crate::{Dictionary, VeloStr, Words, word::Key};
use serde_json::{Value, json};
use std::collections::HashSet;

const LIMIT: usize = 128;
const MAX_TEXT: usize = 2048;

fn text(s: &str) -> String {
    if s.len() <= MAX_TEXT {
        return json!(s).to_string();
    }
    let mut end = MAX_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1
    }
    json!(format!("{}…", &s[..end])).to_string()
}
fn parameters<'a>(ty: &'a str, base: &str) -> Option<&'a str> {
    ty.strip_prefix(base)?.strip_prefix('[')?.strip_suffix(']')
}
fn pair(types: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (i, c) in types.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => return Some((&types[..i], types[i + 1..].trim())),
            _ => {}
        }
    }
    None
}
fn scalar(t: &str, word: i64) -> Option<String> {
    Some(match t {
        "i64" | "i32" | "i16" | "i8" => word.to_string(),
        "u64" | "u32" | "u16" | "u8" => (word as u64).to_string(),
        "bool" => (word != 0).to_string(),
        "char" => format!(
            "{:?}",
            char::from_u32(word as u32).unwrap_or(char::REPLACEMENT_CHARACTER)
        ),
        "f64" | "f32" => format!("{:?}", f64::from_bits(word as u64)),
        "Unit" => "()".into(),
        _ => return None,
    })
}

struct Display<'a> {
    types: &'a Value,
    remaining: usize,
}

impl Display<'_> {
    // The shadow words for record locals already point past the header.
    // Container values and non-inline record fields contain the original handle.
    unsafe fn variable(
        &mut self,
        name: &str,
        ty: &str,
        word: i64,
        direct: bool,
        depth: usize,
    ) -> Value {
        let mut children = Vec::new();
        let mut len = None;
        self.remaining = self.remaining.saturating_sub(1);
        let display = if let Some(value) = scalar(ty, word) {
            value
        } else if word == 0 {
            "<moved>".into()
        } else if depth >= 6 || self.remaining == 0 {
            "…".into()
        } else if ty == "str" {
            let s = unsafe { &*(word as *const VeloStr) }.as_str();
            len = Some(s.chars().count());
            text(s)
        } else if let Some(elem) = parameters(ty, "Vec") {
            let data = &unsafe { &*(word as *const Words) }.data;
            len = Some(data.len());
            for (i, &v) in data.iter().take(LIMIT).enumerate() {
                if self.remaining == 0 {
                    break;
                }
                children
                    .push(unsafe { self.variable(&format!("[{i}]"), elem, v, false, depth + 1) });
            }
            format!("{ty} (len={})", data.len())
        } else if let Some((kt, vt)) = parameters(ty, "Map").and_then(pair) {
            let data = &unsafe { &*(word as *const Dictionary) }.data;
            len = Some(data.len());
            for (k, &v) in data.iter().take(LIMIT) {
                if self.remaining == 0 {
                    break;
                }
                let label = match k {
                    Key::Text(s) => text(s.as_str()),
                    Key::Word(w) => scalar(kt, *w).unwrap_or_else(|| w.to_string()),
                };
                children.push(unsafe { self.variable(&label, vt, v, false, depth + 1) });
            }
            children.sort_by(|l, r| l["name"].as_str().cmp(&r["name"].as_str()));
            format!("{ty} (len={})", data.len())
        } else if let Some(fields) = self.types[ty]["fields"].as_array() {
            let base = unsafe { (word as *const u8).add(if direct { 0 } else { 16 }) };
            for f in fields.iter().take(LIMIT) {
                if self.remaining == 0 {
                    break;
                }
                let ft = f["ty"].as_str().unwrap_or_default();
                let field = f["name"].as_str().unwrap_or_default();
                let p = unsafe { base.add(f["offset"].as_u64().unwrap() as usize) };
                let inline = f["inline"] == true;
                let val = unsafe {
                    match ft {
                        "bool" | "u8" => i64::from(*p),
                        "i8" => i64::from(*p as i8),
                        "i16" => i64::from(p.cast::<i16>().read_unaligned()),
                        "u16" => i64::from(p.cast::<u16>().read_unaligned()),
                        "i32" => i64::from(p.cast::<i32>().read_unaligned()),
                        "char" | "u32" => i64::from(p.cast::<u32>().read_unaligned()),
                        "f32" => f64::from(p.cast::<f32>().read_unaligned()).to_bits() as i64,
                        _ if inline => p as i64,
                        _ => p.cast::<i64>().read_unaligned(),
                    }
                };
                children.push(unsafe { self.variable(field, ft, val, inline, depth + 1) });
            }
            let preview = children
                .iter()
                .take(5)
                .map(|c| {
                    format!(
                        "{}: {}",
                        c["name"].as_str().unwrap(),
                        c["value"].as_str().unwrap()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{ty} {{ {} }}",
                preview.chars().take(256).collect::<String>()
            )
        } else {
            ty.to_string()
        };
        let mut result = json!({"name":name,"type":ty,"value":display,"children":children});
        if let Some(n) = len {
            result["len"] = json!(n);
        }
        result
    }
}

// SAFETY: only invoked synchronously at the matching compiled safe point.
pub(super) unsafe fn snapshot(meta: &Value, slots: *const i64) -> Value {
    let mut d = Display {
        types: &meta["types"],
        remaining: 1024,
    };
    let mut vars = Vec::new();
    let mut seen = HashSet::new();
    if let Some(locals) = meta["locals"].as_array() {
        for v in locals.iter().rev() {
            let name = v["name"].as_str().unwrap();
            if !seen.insert(name) {
                continue;
            }
            let ty = v["ty"].as_str().unwrap();
            let slot = v["slot"].as_u64().unwrap() as usize;
            vars.push(unsafe { d.variable(name, ty, *slots.add(slot), true, 0) });
        }
    }
    vars.reverse();
    let location = &meta["location"];
    json!({"name":meta["function"],"path":location["path"],"line":location["line"],"column":location["column"],"variables":vars})
}
