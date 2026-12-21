//! The active game-thread catalog is replaced only after a complete read.
#[path = "../../velo-ext/src/strict_csv.rs"]
mod strict_csv;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Catalog {
    messages: BTreeMap<String, String>,
    error: String,
}

impl Catalog {
    pub fn load(&mut self, path: &str) -> bool {
        let read = || {
            let bytes = crate::vpak::read_limited(path, 8 << 20)
                .or_else(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound && path.starts_with("locales/") {
                        crate::vpak::read_limited(format!("assets/{path}"), 8 << 20)
                    } else {
                        Err(e)
                    }
                })
                .map_err(|e| e.to_string())?;
            parse(&bytes)
        };
        match read() {
            Ok(messages) => {
                self.messages = messages;
                self.error.clear();
                true
            }
            Err(e) => {
                self.error = format!("{path}: {e}");
                false
            }
        }
    }

    pub fn translate<'a>(&'a self, key: &'a str) -> &'a str {
        self.messages.get(key).map_or(key, String::as_str)
    }

    pub fn error(&self) -> &str {
        &self.error
    }
}

fn parse(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut messages = BTreeMap::new();
    let mut reader = strict_csv::reader(bytes)?;
    if !reader
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .eq(["key", "value"])
    {
        return Err("expected CSV header key,value".into());
    }
    for (index, row) in reader.records().enumerate() {
        let row = row.map_err(|e| e.to_string())?;
        let key = row[0].trim();
        if key.is_empty() || messages.insert(key.to_owned(), row[1].to_owned()).is_some() {
            return Err(format!("empty or duplicate key in record {}", index + 2));
        }
    }
    if messages.is_empty() {
        return Err("empty translation table".into());
    }
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multilingual_csv_is_strict() {
        let table = parse("\u{feff}key,value\r\nstart,\"你好, 玩家\nGo!\"\r\n".as_bytes()).unwrap();
        assert_eq!(table["start"], "你好, 玩家\nGo!");
        for bad in [
            "key,value",
            "key,value\na\n",
            "key,value\nx,1\nx,2",
            "key,value\n,1",
            "key,value\nx,\"unfinished",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
