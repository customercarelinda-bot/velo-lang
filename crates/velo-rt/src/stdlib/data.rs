//! UTF-8、正则、JSON 及字节编解码。字符串索引与 Velo 切片统一为 UTF-8 字节偏移。
//! 不可信输入的语法或编码错误使用 Velo 的 Result 返回，不能跨越 C ABI 展开。
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::sync::RwLock;

#[cfg(test)]
mod tests;

fn collect_text<'a>(iter: impl Iterator<Item = &'a str>) -> Result<i64, RtError> {
    strings(iter.map(str::to_owned).collect())
}

fn as_bytes(data: i64) -> Result<Result<Vec<u8>, String>, RtError> {
    Ok(items(data)?
        .iter()
        .copied()
        .enumerate()
        .map(|(index, n)| u8::try_from(n).map_err(|_| format!("invalid byte {n} at index {index}")))
        .collect())
}

fn optional_text(s: Option<&str>) -> Result<i64, RtError> {
    match s {
        Some(s) => some(string(s)?, true),
        None => none(),
    }
}

fn optional_scalar(value: Option<i64>) -> Result<i64, RtError> {
    match value {
        Some(value) => some(value, false),
        None => none(),
    }
}

pub(super) fn json(value: Json) -> Result<i64, RtError> {
    owned(RwLock::new(value))
}

fn optional_json(value: Option<Json>) -> Result<i64, RtError> {
    match value {
        Some(value) => some(json(value)?, true),
        None => none(),
    }
}

fn inspect<T>(doc: i64, read: impl FnOnce(&Json) -> T) -> Result<T, RtError> {
    let value = get::<RwLock<Json>>(doc)?
        .read()
        .map_err(|_| invalid("poisoned JSON lock"))?;
    Ok(read(&value))
}

// serde_json 默认拒绝嵌套 128 层的容器。手工造值遵循同一限制，
// 以保证生成的数据能重新解析，且快照复制与析构的栈深度受限。
fn fits(value: &Json, remaining: usize) -> bool {
    match value {
        Json::Object(m) => remaining > 0 && m.values().all(|item| fits(item, remaining - 1)),
        Json::Array(a) => remaining > 0 && a.iter().all(|item| fits(item, remaining - 1)),
        _ => true,
    }
}

// 插入或追加时取快照，不让父子之间产生引用环。先放掉读锁再获取写锁，
// 即使两个参数通过不同的别名指向同一对象，操作也不会自锁。
fn insert(doc: i64, key: Option<&str>, value: i64) -> Result<i64, RtError> {
    let snapshot = inspect(value, Json::clone)?;
    if !fits(&snapshot, 126) {
        return Err(invalid("JSON nesting limit exceeded"));
    }
    let mut target = get::<RwLock<Json>>(doc)?
        .write()
        .map_err(|_| invalid("poisoned JSON lock"))?;
    match (key, &mut *target) {
        (Some(name), Json::Object(map)) => {
            map.insert(name.to_owned(), snapshot);
        }
        (None, Json::Array(array)) => array.push(snapshot),
        _ => return Ok(0),
    }
    Ok(1)
}

std_exports! {
    fn velo_std_str_split(s, separator) {
        collect_text(text(s)?.split(text(separator)?))
    }
    fn velo_std_str_words(s) {
        collect_text(text(s)?.split_whitespace())
    }
    fn velo_std_str_lines(s) {
        collect_text(text(s)?.lines())
    }
    fn velo_std_str_join(parts, separator) {
        let parts = items(parts)?.iter().copied().map(text).collect::<Result<Vec<_>, _>>()?;
        string(parts.join(text(separator)?))
    }
    fn velo_std_str_trim(s) {
        string(text(s)?.trim())
    }
    fn velo_std_str_trim_start(s) {
        string(text(s)?.trim_start())
    }
    fn velo_std_str_trim_end(s) {
        string(text(s)?.trim_end())
    }
    fn velo_std_str_find(s, part) {
        Ok(text(s)?.find(text(part)?).map_or(-1, |i| i as i64))
    }
    fn velo_std_str_rfind(s, part) {
        Ok(text(s)?.rfind(text(part)?).map_or(-1, |i| i as i64))
    }
    fn velo_std_str_count(s, part) {
        Ok(text(s)?.matches(text(part)?).count() as i64)
    }
    fn velo_std_str_starts_with(s, prefix) {
        Ok(i64::from(text(s)?.starts_with(text(prefix)?)))
    }
    fn velo_std_str_ends_with(s, suffix) {
        Ok(i64::from(text(s)?.ends_with(text(suffix)?)))
    }
    fn velo_std_str_replace(s, part, replacement) {
        string(text(s)?.replace(text(part)?, text(replacement)?))
    }
    fn velo_std_str_lower(s) {
        string(text(s)?.to_lowercase())
    }
    fn velo_std_str_upper(s) {
        string(text(s)?.to_uppercase())
    }
    fn velo_std_str_char_len(s) {
        Ok(text(s)?.chars().count() as i64)
    }
    fn velo_std_str_chars(s) {
        words(text(s)?.chars().map(|c| c as i64).collect(), false)
    }
    fn velo_std_text_chars(s) {
        let input = text(s)?;
        let mut data = VeloVec::try_with_capacity(input.chars().count())?;
        for ch in input.chars() {
            data.try_push(ch as i64)?;
        }
        owned(crate::WordIterator::new(Words { data: data.into(), refs: false }))
    }
    fn velo_std_str_bytes(s) {
        words(text(s)?.bytes().map(i64::from).collect(), false)
    }
    fn velo_std_str_parse_int(s) {
        match text(s)?.trim().parse::<i64>() {
            Ok(value) => ok(value, false),
            Err(cause) => err(format!("invalid integer: {cause}")),
        }
    }
    fn velo_std_str_parse_float(s) {
        match text(s)?.trim().parse::<f64>() {
            Ok(value) if value.is_finite() => ok(value.to_bits() as i64, false),
            Ok(_) => err("expected a finite floating-point number"),
            Err(cause) => err(format!("invalid floating-point number: {cause}")),
        }
    }
    fn velo_std_str_from_utf8(data) {
        match as_bytes(data)? {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(s) => ok(string(s)?, true),
                Err(e) => err(e.to_string()),
            },
            Err(e) => err(e),
        }
    }

    fn velo_std_regex_compile(source) {
        match Regex::new(text(source)?) {
            Ok(re) => ok(owned(re)?, true),
            Err(e) => err(e.to_string()),
        }
    }
    fn velo_std_regex_escape(literal) {
        string(regex::escape(text(literal)?))
    }
    fn velo_std_regex_match(re, s) {
        Ok(i64::from(get::<Regex>(re)?.is_match(text(s)?)))
    }
    fn velo_std_regex_find(re, s) {
        optional_text(get::<Regex>(re)?.find(text(s)?).map(|m| m.as_str()))
    }
    fn velo_std_regex_all(re, s) {
        collect_text(get::<Regex>(re)?.find_iter(text(s)?).map(|m| m.as_str()))
    }
    fn velo_std_regex_split(re, s) {
        collect_text(get::<Regex>(re)?.split(text(s)?))
    }
    fn velo_std_regex_replace(re, s, replacement) {
        string(get::<Regex>(re)?.replace_all(text(s)?, text(replacement)?).into_owned())
    }
    fn velo_std_regex_group(re, s, index) {
        let Ok(index) = usize::try_from(index) else { return none() };
        let captures = get::<Regex>(re)?.captures(text(s)?);
        optional_text(captures.and_then(|c| c.get(index)).map(|m| m.as_str()))
    }

    fn velo_std_sha256(s) {
        string(format!("{:x}", Sha256::digest(text(s)?.as_bytes())))
    }
    fn velo_std_sha256_bytes(data) {
        match as_bytes(data)? {
            Ok(bytes) => ok(string(format!("{:x}", Sha256::digest(bytes)))?, true),
            Err(e) => err(e),
        }
    }
    fn velo_std_base64_encode(s) {
        string(STANDARD.encode(text(s)?.as_bytes()))
    }
    fn velo_std_base64_encode_bytes(data) {
        match as_bytes(data)? {
            Ok(bytes) => ok(string(STANDARD.encode(bytes))?, true),
            Err(e) => err(e),
        }
    }
    fn velo_std_base64_decode_bytes(s) {
        match STANDARD.decode(text(s)?) {
            Ok(bytes) => ok(words(bytes.into_iter().map(i64::from).collect(), false)?, true),
            Err(e) => err(e.to_string()),
        }
    }

    fn velo_std_json_parse(source) {
        match serde_json::from_str(text(source)?) {
            Ok(doc) => ok(json(doc)?, true),
            Err(e) => err(e.to_string()),
        }
    }
    fn velo_std_json_compact(doc) {
        string(inspect(doc, Json::to_string)?)
    }
    fn velo_std_json_pretty(doc) {
        string(inspect(doc, |value| format!("{value:#}"))?)
    }
    fn velo_std_json_null() {
        json(Json::Null)
    }
    fn velo_std_json_object() {
        json(Json::Object(Default::default()))
    }
    fn velo_std_json_array() {
        json(Json::Array(Vec::new()))
    }
    fn velo_std_json_string(s) {
        json(Json::from(text(s)?))
    }
    fn velo_std_json_int(value) {
        json(Json::from(value))
    }
    fn velo_std_json_uint(value) {
        json(Json::from(value as u64))
    }
    fn velo_std_json_float(value) {
        json(Json::from(f64::from_bits(value as u64)))
    }
    fn velo_std_json_bool(value) {
        json(Json::Bool(value != 0))
    }
    fn velo_std_json_kind(doc) {
        string(inspect(doc, |value| match value {
            Json::Null => "null",
            Json::Bool(_) => "bool",
            Json::Number(_) => "number",
            Json::String(_) => "string",
            Json::Array(_) => "array",
            Json::Object(_) => "object",
        })?)
    }
    fn velo_std_json_len(doc) {
        Ok(inspect(doc, |value| match value {
            Json::Array(a) => a.len() as i64,
            Json::Object(m) => m.len() as i64,
            Json::String(s) => s.len() as i64,
            _ => 0,
        })?)
    }
    fn velo_std_json_get(doc, key) {
        let name = text(key)?;
        optional_json(inspect(doc, |value| value.get(name).cloned())?)
    }
    fn velo_std_json_at(doc, index) {
        let Ok(index) = usize::try_from(index) else { return none() };
        optional_json(inspect(doc, |value| value.get(index).cloned())?)
    }
    fn velo_std_json_keys(doc) {
        strings(inspect(doc, |value| value.as_object().map(|m|m.keys().cloned().collect()).unwrap_or_default())?)
    }
    fn velo_std_json_read_string(doc) {
        inspect(doc, |value| optional_text(value.as_str()))?
    }
    fn velo_std_json_read_int(doc) {
        optional_scalar(inspect(doc, Json::as_i64)?)
    }
    fn velo_std_json_read_uint(doc) {
        optional_scalar(inspect(doc, Json::as_u64)?.map(|n|n as i64))
    }
    fn velo_std_json_read_float(doc) {
        optional_scalar(inspect(doc, Json::as_f64)?.map(|n|n.to_bits() as i64))
    }
    fn velo_std_json_read_bool(doc) {
        optional_scalar(inspect(doc, Json::as_bool)?.map(i64::from))
    }
    fn velo_std_json_put(target, key, value) {
        insert(target, Some(text(key)?), value)
    }
    fn velo_std_json_push(target, value) {
        insert(target, None, value)
    }
}
