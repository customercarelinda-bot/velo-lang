//! Embedded UTF-8 key/value tables, each backed by its own redb B-tree.
use redb::{Database, ReadableTable, TableDefinition, TableError, WriteTransaction};
use serde_json::{Number, Value};
use std::{cmp::Ordering, path::Path};

type Result<T> = std::result::Result<T, String>;
type Definition<'a> = TableDefinition<'a, &'static str, &'static str>;

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn definition(name: &str) -> Result<Definition<'_>> {
    // redb requires a nonempty name, even for read-only lookups.
    if name.is_empty() || name.len() > 1024 {
        return Err("table name must be 1..1024 UTF-8 bytes".into());
    }
    Ok(Definition::new(name))
}

pub struct LocalDb {
    // Drop an unfinished transaction before the underlying file.
    pending: Option<WriteTransaction>,
    database: Option<Database>,
}

impl LocalDb {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let db = Database::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            database: Some(db),
            pending: None,
        })
    }

    fn database(&self) -> Result<&Database> {
        self.database
            .as_ref()
            .ok_or_else(|| "database is closed".into())
    }

    pub fn begin(&mut self) -> Result<()> {
        // A second begin_write on this handle would wait for itself forever.
        if self.pending.is_some() {
            return Err("transaction already active".into());
        }
        self.pending = Some(self.database()?.begin_write().map_err(error)?);
        Ok(())
    }

    fn take_transaction(&mut self) -> Result<WriteTransaction> {
        self.pending
            .take()
            .ok_or_else(|| "no active transaction".into())
    }

    pub fn commit(&mut self) -> Result<()> {
        self.take_transaction()?.commit().map_err(error)
    }

    pub fn rollback(&mut self) -> Result<()> {
        self.take_transaction()?.abort().map_err(error)
    }

    pub fn close(&mut self) -> Result<()> {
        if self.pending.is_some() {
            self.rollback()?;
        }
        self.database = None;
        Ok(())
    }

    fn write<T>(&mut self, action: impl FnOnce(&WriteTransaction) -> Result<T>) -> Result<T> {
        if let Some(txn) = &self.pending {
            return action(txn);
        }
        let txn = self.database()?.begin_write().map_err(error)?;
        let result = action(&txn)?;
        txn.commit().map_err(error)?;
        Ok(result)
    }

    pub fn put(&mut self, name: &str, key: &str, value: &str) -> Result<()> {
        let def = definition(name)?;
        self.write(|txn| {
            let mut table = txn.open_table(def).map_err(error)?;
            table.insert(key, value).map_err(error)?;
            Ok(())
        })
    }

    pub fn delete(&mut self, name: &str, key: &str) -> Result<bool> {
        let def = definition(name)?;
        self.write(|txn| {
            let mut table = txn.open_table(def).map_err(error)?;
            Ok(table.remove(key).map_err(error)?.is_some())
        })
    }

    pub fn get(&self, name: &str, key: &str) -> Result<Option<String>> {
        let def = definition(name)?;
        if let Some(txn) = &self.pending {
            let table = txn.open_table(def).map_err(error)?;
            return Ok(table
                .get(key)
                .map_err(error)?
                .map(|row| row.value().to_owned()));
        }
        let txn = self.database()?.begin_read().map_err(error)?;
        match txn.open_table(def) {
            Ok(table) => Ok(table
                .get(key)
                .map_err(error)?
                .map(|row| row.value().to_owned())),
            Err(TableError::TableDoesNotExist(_)) => Ok(None),
            Err(e) => Err(error(e)),
        }
    }

    /// Scan a single transaction snapshot in key order. A leading slash
    /// selects JSON Pointer syntax, so literal field names can contain dots.
    pub fn query(&self, name: &str, field: &str, op: &str, json: &str) -> Result<Vec<String>> {
        let def = definition(name)?;
        if !matches!(op, "==" | "!=" | ">" | ">=" | "<" | "<=") {
            return Err(format!("unsupported comparison {op}"));
        }
        let target: Value = serde_json::from_str(json).map_err(error)?;
        let scan = |rows: redb::Range<'_, &str, &str>| -> Result<Vec<String>> {
            let mut keys = Vec::new();
            for row in rows {
                let (key, value) = row.map_err(error)?;
                let Ok(row) = serde_json::from_str::<Value>(value.value()) else {
                    continue;
                };
                let cell = if field.starts_with('/') {
                    row.pointer(field)
                } else {
                    row.get(field)
                };
                if cell.is_some_and(|v| compare(v, op, &target)) {
                    keys.push(key.value().to_owned());
                }
            }
            Ok(keys)
        };
        if let Some(txn) = &self.pending {
            let table = txn.open_table(def).map_err(error)?;
            return scan(table.iter().map_err(error)?);
        }
        let txn = self.database()?.begin_read().map_err(error)?;
        match txn.open_table(def) {
            Ok(table) => scan(table.iter().map_err(error)?),
            Err(TableError::TableDoesNotExist(_)) => Ok(Vec::new()),
            Err(e) => Err(error(e)),
        }
    }
}

fn number_order(a: &Number, b: &Number) -> Option<Ordering> {
    // Preserve integers beyond 2^53, including mixed signed/unsigned queries.
    let int = |n: &Number| {
        n.as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))
    };
    let mixed = |n: i128, f: f64| {
        n.cmp(&(f as i128)).then_with(|| {
            if f.fract() == 0.0 {
                Ordering::Equal
            } else if f > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        })
    };
    Some(match (int(a), int(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(a), None) => mixed(a, b.as_f64()?),
        (None, Some(b)) => mixed(b, a.as_f64()?).reverse(),
        (None, None) => return a.as_f64()?.partial_cmp(&b.as_f64()?),
    })
}

fn compare(a: &Value, op: &str, b: &Value) -> bool {
    let order = match (a, b) {
        (Value::Number(a), Value::Number(b)) => number_order(a, b),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        _ => return (op == "==" && a == b) || (op == "!=" && a != b),
    };
    match op {
        "==" => order == Some(Ordering::Equal),
        "!=" => order != Some(Ordering::Equal),
        "<" => order.is_some_and(Ordering::is_lt),
        ">" => order.is_some_and(Ordering::is_gt),
        "<=" => order.is_some_and(Ordering::is_le),
        ">=" => order.is_some_and(Ordering::is_ge),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transactions_cross_tables_and_unfinished_writes_do_not_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.db");
        let mut db = LocalDb::open(&path).unwrap();
        assert_eq!(db.get("missing", "x").unwrap(), None);
        assert!(db.put("", "x", "invalid").is_err());
        assert!(db.commit().is_err());
        db.begin().unwrap();
        assert!(db.begin().is_err());
        db.put("a", "x", "").unwrap();
        db.put("b", "x", "二").unwrap();
        db.commit().unwrap();
        db.begin().unwrap();
        assert!(db.delete("a", "x").unwrap());
        assert!(!db.delete("a", "x").unwrap());
        db.put("b", "x", "changed").unwrap();
        assert_eq!(db.get("b", "x").unwrap().as_deref(), Some("changed"));
        db.rollback().unwrap();
        assert_eq!(db.get("a", "x").unwrap().as_deref(), Some(""));
        assert_eq!(db.get("b", "x").unwrap().as_deref(), Some("二"));
        db.begin().unwrap();
        db.delete("a", "x").unwrap();
        db.close().unwrap();
        assert!(db.begin().is_err());
        let mut reopened = LocalDb::open(&path).unwrap();
        assert_eq!(reopened.get("a", "x").unwrap().as_deref(), Some(""));
        reopened.begin().unwrap();
        reopened.delete("b", "x").unwrap();
        drop(reopened);
        let db = LocalDb::open(&path).unwrap();
        assert_eq!(db.get("b", "x").unwrap().as_deref(), Some("二"));
    }

    #[test]
    fn queries_use_typed_values_and_json_pointers_in_key_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = LocalDb::open(dir.path().join("game.db")).unwrap();
        db.begin().unwrap();
        for (key, value) in [
            ("d", r#"{"stats":{"n":"10"},"active":false}"#),
            ("c", r#"{"stats":{"n":9007199254740993},"active":true}"#),
            ("b", r#"{"stats":{"n":9007199254740992},"active":true}"#),
            ("a", r#"{"stats":{"n":-3.0}}"#),
            ("z", "not JSON"),
        ] {
            db.put("users", key, value).unwrap();
        }
        let keys =
            |db: &LocalDb, op: &str, val: &str| db.query("users", "/stats/n", op, val).unwrap();
        assert_eq!(keys(&db, ">", "9007199254740992"), ["c"]);
        db.commit().unwrap();
        assert_eq!(keys(&db, "==", "-3"), ["a"]);
        assert_eq!(keys(&db, "<=", "-2.5"), ["a"]);
        assert_eq!(keys(&db, ">=", "0"), ["b", "c"]);
        assert_eq!(
            db.query("users", "active", "!=", "false").unwrap(),
            ["b", "c"]
        );
        assert!(db.query("users", "active", "??", "true").is_err());
        assert!(db.query("missing", "a", "==", "1").unwrap().is_empty());
    }
}
