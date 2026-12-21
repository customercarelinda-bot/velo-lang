//! A shared handle owns the connection and its optional active transaction.
use super::*;
use std::sync::{Mutex, MutexGuard};
use velo_ext::db::LocalDb;

fn lock<'a>(db: i64) -> Result<MutexGuard<'a, LocalDb>, RtError> {
    get::<Mutex<LocalDb>>(db)?
        .lock()
        .map_err(|_| invalid("database lock poisoned"))
}

fn handle(db: LocalDb) -> Result<i64, RtError> {
    owned(Mutex::new(db))
}

std_exports! {
    fn velo_std_db_open(path) {
        handle(LocalDb::open(text(path)?).map_err(invalid)?)
    }
    fn velo_std_db_try_open(path) {
        io::fallible(LocalDb::open(text(path)?), true, handle)
    }
    fn velo_std_db_begin(db) {
        io::unit(lock(db)?.begin())
    }
    fn velo_std_db_commit(db) {
        io::unit(lock(db)?.commit())
    }
    fn velo_std_db_rollback(db) {
        io::unit(lock(db)?.rollback())
    }
    fn velo_std_db_put(db, table, key, value) {
        io::unit(lock(db)?.put(text(table)?, text(key)?, text(value)?))
    }
    fn velo_std_db_get(db, table, key) {
        io::fallible(lock(db)?.get(text(table)?, text(key)?), true, |row| {
            match row {
                Some(value) => some(string(value)?, true),
                None => none(),
            }
        })
    }
    fn velo_std_db_delete(db, table, key) {
        io::fallible(lock(db)?.delete(text(table)?, text(key)?), false, |found| Ok(i64::from(found)))
    }
    fn velo_std_db_query(db, table, field, op, value) {
        let keys = lock(db)?.query(text(table)?, text(field)?, text(op)?, text(value)?);
        io::fallible(keys, true, strings)
    }
    fn velo_std_db_close(db) {
        io::unit(lock(db)?.close())
    }
}
