//! Keep parsed tables and mutable machines in the host. Keys are guest ARC
//! handles. The guest calls release_host exactly once, on last ownership.
use super::*;
use std::{cell::RefCell, collections::HashMap};
use velo_ext::{
    ai::Fsm,
    table::{Table, read_csv},
};

type Word = Result<i64, String>;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn handle() -> Result<i64, JsValue>;
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn retain(ptr: i64) -> Result<i64, JsValue>;
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn result(ok: i64, value: i64, owned: i64) -> Result<i64, JsValue>;
}

pub(crate) fn fallible<T>(
    value: Result<T, String>,
    owned: bool,
    encode: impl FnOnce(T) -> Word,
) -> Word {
    match value {
        Ok(value) => result(1, encode(value)?, i64::from(owned)),
        Err(message) => result(0, string(message)?, 1),
    }
    .map_err(error)
}

pub(crate) fn unit(value: Result<(), String>) -> Word {
    fallible(value, false, |()| Ok(0))
}

enum Object {
    Csv(Table),
    Machine(Fsm),
}

thread_local! {
    static OBJECTS: RefCell<HashMap<i64, Object>> = RefCell::new(HashMap::new());
}

fn own(object: Object) -> Word {
    let id = handle().map_err(error)?;
    if OBJECTS
        .with_borrow_mut(|map| map.insert(id, object))
        .is_some()
    {
        return Err("host handle reused before release".into());
    }
    Ok(id)
}

fn machine(id: i64, f: impl FnOnce(&mut Fsm) -> Word) -> Word {
    OBJECTS.with_borrow_mut(|map| match map.get_mut(&id) {
        Some(Object::Machine(m)) => f(m),
        _ => Err("invalid FSM handle".into()),
    })
}

fn table(id: i64, f: impl FnOnce(&Table) -> Word) -> Word {
    OBJECTS.with_borrow(|map| match map.get(&id) {
        Some(Object::Csv(t)) => f(t),
        _ => Err("invalid CSV handle".into()),
    })
}

fn read(path: i64) -> Result<Object, String> {
    let path = text(path)?;
    velo_game::vpak::open(&path)
        .map_err(|e| e.to_string())
        .and_then(read_csv)
        .map(Object::Csv)
        .map_err(|e| format!("{path}: {e}"))
}

fn index(row: i64) -> Result<usize, String> {
    usize::try_from(row).map_err(|_| format!("invalid table row {row}"))
}

fn strings(items: &[String]) -> Word {
    words(items.iter().map(string).collect::<Result<_, _>>()?, true)
}

std_exports! {
    fn velo_game_release_host(id) {
        OBJECTS.with_borrow_mut(|map| map.remove(&id))
            .map(|_| 0).ok_or_else(|| "invalid or already released host object".into())
    }
    fn velo_std_ai_fsm_new(initial) {
        own(Object::Machine(Fsm::new(&text(initial)?)))
    }
    fn velo_std_ai_fsm_on(id, source, event, target) {
        machine(id, |m| {
            m.on(&text(source)?, &text(event)?, &text(target)?);
            retain(id).map_err(error)
        })
    }
    fn velo_std_ai_fsm_state(id) {
        machine(id, |m| string(m.state()))
    }
    fn velo_std_ai_fsm_send(id, event) {
        machine(id, |m| string(m.send(&text(event)?)))
    }
    fn velo_std_csv_read(path) {
        own(read(path)?)
    }
    fn velo_std_csv_try_read(path) {
        fallible(read(path), true, own)
    }
    fn velo_std_table_len(id) {
        table(id, |t| Ok(t.len() as i64))
    }
    fn velo_std_table_headers(id) {
        table(id, |t| strings(t.headers()))
    }
    fn velo_std_table_column(id, name) {
        table(id, |t| strings(&t.column(&text(name)?)?))
    }
    fn velo_std_table_row_values(id, row) {
        table(id, |t| strings(&t.row(index(row)?)?))
    }
    fn velo_std_table_get(id, row, name) {
        table(id, |t| string(t.get(index(row)?, &text(name)?)?))
    }
    fn velo_std_table_try_get(id, row, name) {
        table(id, |t| {
            let column = text(name)?;
            fallible(index(row).and_then(|r| t.get(r, &column)), true, string)
        })
    }
    fn velo_std_table_int_at(id, row, name) {
        table(id, |t| t.parse(index(row)?, &text(name)?))
    }
    fn velo_std_table_uint_at(id, row, name) {
        table(id, |t| Ok(t.parse::<u64>(index(row)?, &text(name)?)? as i64))
    }
    fn velo_std_table_float_at(id, row, name) {
        table(id, |t| Ok(t.parse::<f64>(index(row)?, &text(name)?)?.to_bits() as i64))
    }
    fn velo_std_table_bool_at(id, row, name) {
        table(id, |t| Ok(i64::from(t.boolean(index(row)?, &text(name)?)?)))
    }
}
