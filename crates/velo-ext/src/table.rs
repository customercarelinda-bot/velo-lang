//! CSV and XLSX share a rectangular, text-preserving data model. Row zero is
//! the first data record. The file's first record supplies unique column names.
#[cfg(not(target_arch = "wasm32"))]
use calamine::{Data, DataRef, Reader, Xlsx};
#[cfg(not(target_arch = "wasm32"))]
use rust_xlsxwriter::{Format, Workbook};
use std::collections::HashMap;
use std::io::Read;
#[cfg(not(target_arch = "wasm32"))]
use std::io::{BufReader, Seek};
use std::path::Path;
use std::str::FromStr;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug)]
pub struct Table {
    headers: Vec<String>,
    columns: HashMap<String, usize>,
    rows: Vec<Vec<String>>,
}

fn index<S: AsRef<str>>(headers: &[S]) -> Result<HashMap<String, usize>> {
    let mut columns = HashMap::with_capacity(headers.len());
    for (position, name) in headers.iter().enumerate() {
        let name = name.as_ref();
        if name.is_empty() {
            return Err(format!("empty header in column {}", position + 1));
        }
        if columns.insert(name.to_owned(), position).is_some() {
            return Err(format!("duplicate column {name:?}"));
        }
    }
    Ok(columns)
}

impl Table {
    pub fn headers(&self) -> &[String] {
        &self.headers
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn record(&self, row: usize) -> Result<&[String]> {
        self.rows
            .get(row)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("table row {row} out of bounds ({} rows)", self.len()))
    }

    pub fn row(&self, row: usize) -> Result<Vec<String>> {
        let mut values = self.record(row)?.to_vec();
        values.resize_with(self.headers.len(), String::new);
        Ok(values)
    }

    fn position(&self, column: &str) -> Result<usize> {
        self.columns
            .get(column)
            .copied()
            .ok_or_else(|| format!("unknown table column {column:?}"))
    }

    pub fn column(&self, column: &str) -> Result<Vec<String>> {
        let i = self.position(column)?;
        Ok(self
            .rows
            .iter()
            .map(|r| r.get(i).cloned().unwrap_or_default())
            .collect())
    }

    pub fn get(&self, row: usize, column: &str) -> Result<&str> {
        let record = self.record(row)?;
        Ok(record
            .get(self.position(column)?)
            .map(String::as_str)
            .unwrap_or_default())
    }

    pub fn parse<T: FromStr>(&self, row: usize, column: &str) -> Result<T> {
        let cell = self.get(row, column)?;
        cell.trim().parse().map_err(|_| {
            format!(
                "record {}, column {column:?}: expected {}, found {cell:?}",
                row + 1,
                std::any::type_name::<T>()
            )
        })
    }

    pub fn boolean(&self, row: usize, column: &str) -> Result<bool> {
        let cell = self.get(row, column)?.trim();
        if cell == "1" || cell.eq_ignore_ascii_case("true") {
            Ok(true)
        } else if cell == "0" || cell.eq_ignore_ascii_case("false") {
            Ok(false)
        } else {
            Err(format!(
                "record {}, column {column:?}: expected bool, found {cell:?}",
                row + 1
            ))
        }
    }
}

#[path = "strict_csv.rs"]
mod strict_csv;

pub fn read_csv(input: impl Read) -> Result<Table> {
    let mut reader = strict_csv::reader(input)?;
    let headers = reader
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let columns = index(&headers)?;
    // The csv reader rejects ragged rows, invalid UTF-8 and I/O errors.
    let mut rows = Vec::new();
    let mut record = csv::StringRecord::new();
    while reader.read_record(&mut record).map_err(|e| e.to_string())? {
        rows.push(record.iter().map(str::to_owned).collect());
    }
    Ok(Table {
        headers,
        columns,
        rows,
    })
}

fn validate(rows: &[Vec<&str>]) -> Result<()> {
    let Some((header, records)) = rows.split_first() else {
        return Ok(());
    };
    if header.is_empty() {
        return Err("table must have at least one column".to_owned());
    }
    index(header)?;
    for (i, row) in records.iter().enumerate() {
        if row.len() != header.len() {
            return Err(format!(
                "record {}: expected {} cells, found {}",
                i + 1,
                header.len(),
                row.len()
            ));
        }
    }
    Ok(())
}

pub fn write_csv(path: impl AsRef<Path>, rows: &[Vec<&str>]) -> Result<()> {
    validate(rows)?;
    let mut out = csv::Writer::from_path(path).map_err(|e| e.to_string())?;
    for row in rows {
        out.write_record(row).map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read_sheet(input: impl Read + Seek, name: &str) -> Result<Table> {
    let mut book = Xlsx::new(BufReader::new(input)).map_err(|e| e.to_string())?;
    // Avoid materializing the entire rectangular span of a sparse worksheet.
    // A stray cell at XFD1048576 would allocate billions of empty values.
    let mut reader = book
        .worksheet_cells_reader(name)
        .map_err(|e| e.to_string())?;
    let mut headers = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut origin = None;
    while let Some(cell) = reader.next_cell().map_err(|e| e.to_string())? {
        let (r, c) = cell.get_position();
        if r >= 1_048_576 || c >= 16_384 {
            return Err("invalid XLSX cell position".to_owned());
        }
        let blank = matches!(cell.get_value(), DataRef::Empty);
        if blank && origin.is_none() {
            continue;
        }
        let (top, left) = *origin.get_or_insert((r, c));
        if r < top || c < left {
            return Err("XLSX cell outside the header range".to_owned());
        }
        let row = (r - top) as usize;
        let col = (c - left) as usize;
        let values = if row == 0 {
            &mut headers
        } else {
            if col >= headers.len() {
                if blank {
                    continue;
                }
                return Err(format!("missing header in XLSX column {}", c + 1));
            }
            if rows.len() < row {
                rows.resize_with(row, Vec::new);
            }
            &mut rows[row - 1]
        };
        if blank {
            continue;
        }
        if values.len() <= col {
            values.resize_with(col + 1, String::new);
        }
        values[col] = match cell.get_value() {
            DataRef::String(s) => s.clone(),
            DataRef::SharedString(s) => (*s).to_owned(),
            v => Data::from(v.clone()).to_string(),
        };
    }
    let columns = index(&headers)?;
    Ok(Table {
        headers,
        columns,
        rows,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn workbook(name: &str, rows: &[Vec<&str>]) -> Result<Workbook> {
    validate(rows)?;
    if rows.len() > 1_048_576 || rows.first().is_some_and(|h| h.len() > 16_384) {
        return Err("table exceeds the XLSX worksheet dimensions".to_owned());
    }
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet.set_name(name).map_err(|e| e.to_string())?;
    // The default format (index 0) would omit a blank cell from the XML.
    let blank = Format::new().set_num_format("@");
    // Explicit text keeps leading zeroes and never treats input as a formula.
    for (r, row) in rows.iter().enumerate() {
        // Excel normally discards empty strings. Mark empty rows explicitly
        // so trailing empty records survive a save/read cycle too.
        if row.iter().all(|cell| cell.is_empty()) {
            sheet
                .write_blank(r as u32, 0, &blank)
                .map_err(|e| e.to_string())?;
            continue;
        }
        for (c, &value) in row.iter().enumerate() {
            sheet
                .write_string(r as u32, c as u16, value)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(book)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_sheet(path: impl AsRef<Path>, name: &str, rows: &[Vec<&str>]) -> Result<()> {
    workbook(name, rows)?.save(path).map_err(|e| e.to_string())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn csv_accepts_bom_quotes_crlf_and_column_reordering() {
        let t = read_csv("\u{feff}name,k\r\n\"a,\r\n\"\"b\"\"\",007\r\n".as_bytes()).unwrap();
        assert_eq!(t.headers(), ["name", "k"]);
        assert_eq!(t.len(), 1);
        assert_eq!(t.get(0, "name").unwrap(), "a,\r\n\"b\"");
        assert_eq!(t.column("k").unwrap(), ["007"]);
        assert_eq!(t.parse::<u64>(0, "k").unwrap(), 7);
    }

    #[test]
    fn csv_rejects_invalid_records_and_ambiguous_headers() {
        assert!(read_csv(&b"c,c\n1,2\n"[..]).is_err());
        assert!(read_csv(&b"c,\n1,2\n"[..]).is_err());
        assert!(read_csv(&b"c,d\n1\n"[..]).is_err());
        assert!(read_csv(&b"c\n\xff\n"[..]).is_err());
        assert!(read_csv(&b""[..]).unwrap().is_empty());
        let t = read_csv(&b"a,b\n"[..]).unwrap();
        assert_eq!(t.headers(), ["a", "b"]);
        assert!(t.is_empty());
        assert!(t.column("a").unwrap().is_empty());
        assert!(t.column("absent").is_err());
        assert!(t.row(0).is_err());
    }

    #[test]
    fn conversions_validate_bounds_and_report_the_offending_field() {
        let t = read_csv(&b"hp,active\n -10 ,TRUE\n18446744073709551615,false\nbad,maybe\n"[..])
            .unwrap();
        assert_eq!(t.parse::<i64>(0, "hp").unwrap(), -10);
        assert_eq!(t.parse::<u64>(1, "hp").unwrap(), u64::MAX);
        assert!(t.parse::<i64>(1, "hp").is_err());
        assert!(t.parse::<u64>(0, "hp").is_err());
        assert!(t.boolean(0, "active").unwrap());
        assert!(!t.boolean(1, "active").unwrap());
        assert!(t.boolean(2, "active").is_err());
        let why = t.parse::<f64>(2, "hp").unwrap_err();
        assert!(why.contains("record 3") && why.contains("hp"));
    }

    #[test]
    fn xlsx_writer_preserves_wholly_empty_last_record() {
        let rows = [vec!["code", "note"], vec!["001", ""], vec!["", ""]];
        let mut book = workbook("空值", &rows).unwrap();
        let bytes = book.save_to_buffer().unwrap();
        let t = read_sheet(Cursor::new(bytes), "空值").unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t.row(0).unwrap(), ["001", ""]);
        assert_eq!(t.row(1).unwrap(), ["", ""]);
    }

    #[test]
    fn xlsx_reads_typed_cells_gaps_and_a_nondefault_sheet() {
        let mut book = Workbook::new();
        book.add_worksheet().set_name("Unused").unwrap();
        let sheet = book.add_worksheet();
        sheet.set_name("技能").unwrap();
        for (i, key) in ["tag", "power", "boss", "note"].iter().enumerate() {
            sheet.write_string(0, i as u16, *key).unwrap();
        }
        sheet.write_string(1, 0, "冰").unwrap();
        sheet.write_number(1, 1, 1.75).unwrap();
        sheet.write_boolean(1, 2, true).unwrap();
        sheet.write_string(2, 3, "last").unwrap();
        let bytes = book.save_to_buffer().unwrap();
        let t = read_sheet(Cursor::new(&bytes), "技能").unwrap();
        assert_eq!(t.get(0, "tag").unwrap(), "冰");
        assert_eq!(t.parse::<f64>(0, "power").unwrap(), 1.75);
        assert!(t.boolean(0, "boss").unwrap());
        assert_eq!(t.column("note").unwrap(), ["", "last"]);
        assert_eq!(t.get(1, "boss").unwrap(), "");
        assert!(read_sheet(Cursor::new(&bytes), "missing").is_err());
        assert!(read_sheet(Cursor::new(&bytes[..32]), "技能").is_err());
    }
}
