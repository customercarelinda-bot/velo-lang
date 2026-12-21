//! Keep the parsed, immutable header index in one ARC handle. The file and
//! packed game assets use the same reader, including random access for XLSX.
use super::*;
use velo_ext::table::{self, Table};

fn read(path: i64, sheet: Option<i64>) -> Result<Table, RtError> {
    let path = text(path)?;
    let input = velo_game::vpak::open(path)?;
    match sheet {
        Some(name) => table::read_sheet(input, text(name)?),
        None => table::read_csv(input),
    }
    .map_err(|message| invalid(format!("{path}: {message}")))
}

fn write(path: i64, sheet: Option<i64>, data: i64) -> Result<(), RtError> {
    let path = text(path)?;
    let rows = items(data)?
        .iter()
        .map(|&row| {
            items(row)?
                .iter()
                .copied()
                .map(text)
                .collect::<Result<Vec<_>, RtError>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    match sheet {
        Some(name) => table::write_sheet(path, text(name)?, &rows),
        None => table::write_csv(path, &rows),
    }
    .map_err(|message| invalid(format!("{path}: {message}")))
}

fn index(row: i64) -> Result<usize, RtError> {
    usize::try_from(row).map_err(|_| invalid(format!("invalid table row {row}")))
}

fn cell<'a>(data: i64, row: i64, name: i64) -> Result<&'a str, RtError> {
    get::<Table>(data)?
        .get(index(row)?, text(name)?)
        .map_err(invalid)
}

std_exports! {
    fn velo_std_csv_read(path) {
        owned(read(path, None)?)
    }
    fn velo_std_csv_try_read(path) {
        io::fallible(read(path, None), true, owned)
    }
    fn velo_std_csv_write(path, data) {
        write(path, None, data)?;
        Ok(0)
    }
    fn velo_std_csv_try_write(path, data) {
        io::unit(write(path, None, data))
    }
    fn velo_std_excel_read_sheet(path, name) {
        owned(read(path, Some(name))?)
    }
    fn velo_std_excel_try_read_sheet(path, name) {
        io::fallible(read(path, Some(name)), true, owned)
    }
    fn velo_std_excel_write_sheet(path, name, data) {
        write(path, Some(name), data)?;
        Ok(0)
    }
    fn velo_std_excel_try_write_sheet(path, name, data) {
        io::unit(write(path, Some(name), data))
    }
    fn velo_std_table_len(data) {
        Ok(get::<Table>(data)?.len() as i64)
    }
    fn velo_std_table_headers(data) {
        strings(get::<Table>(data)?.headers().to_vec())
    }
    fn velo_std_table_column(data, name) {
        strings(get::<Table>(data)?.column(text(name)?).map_err(invalid)?)
    }
    fn velo_std_table_row_values(data, row) {
        strings(get::<Table>(data)?.row(index(row)?).map_err(invalid)?)
    }
    fn velo_std_table_get(data, row, name) {
        string(cell(data, row, name)?)
    }
    fn velo_std_table_try_get(data, row, name) {
        io::fallible(cell(data, row, name), true, string)
    }
    fn velo_std_table_int_at(data, row, name) {
        get::<Table>(data)?.parse(index(row)?, text(name)?).map_err(invalid)
    }
    fn velo_std_table_uint_at(data, row, name) {
        Ok(get::<Table>(data)?.parse::<u64>(index(row)?, text(name)?).map_err(invalid)? as i64)
    }
    fn velo_std_table_float_at(data, row, name) {
        Ok(get::<Table>(data)?.parse::<f64>(index(row)?, text(name)?).map_err(invalid)?.to_bits() as i64)
    }
    fn velo_std_table_bool_at(data, row, name) {
        Ok(i64::from(get::<Table>(data)?.boolean(index(row)?, text(name)?).map_err(invalid)?))
    }
}
