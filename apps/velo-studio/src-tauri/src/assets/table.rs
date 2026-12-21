//! Read-only previews. Keep the grid small even for sparse workbooks and
//! bound actual decompressed bytes before allowing the XML parser to run.
use calamine::{Data, DataRef, Reader, Xlsx};
use serde::Serialize;
use std::io::{self, Cursor, Read};

const ROWS: usize = 100;
const COLS: usize = 24;
const CHARS: usize = 256;
const EXPANDED: u64 = 24 * 1024 * 1024;

#[derive(Default, Serialize)]
pub struct Grid {
    sheet: String,
    rows: Vec<Vec<String>>,
    truncated: bool,
}

impl Grid {
    fn set(&mut self, row: usize, col: usize, value: &str) {
        if row >= ROWS || col >= COLS {
            self.truncated = true;
            return;
        }
        if self.rows.len() <= row {
            self.rows.resize_with(row + 1, Vec::new);
        }
        let cells = &mut self.rows[row];
        if cells.len() <= col {
            cells.resize_with(col + 1, String::new);
        }
        let mut text: String = value.chars().take(CHARS).collect();
        if text.len() < value.len() {
            text.push('…');
            self.truncated = true;
        }
        cells[col] = text;
    }
}

fn csv(bytes: &[u8]) -> Result<Grid, String> {
    let mut grid = Grid::default();
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(bytes);
    for (r, record) in reader.records().take(ROWS + 1).enumerate() {
        let record = record.map_err(|e| format!("CSV 第 {} 行无法读取，{e}", r + 1))?;
        for (c, value) in record.iter().take(COLS + 1).enumerate() {
            grid.set(r, c, value);
        }
    }
    Ok(grid)
}

fn inspect_archive(bytes: &[u8]) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut left = EXPANDED;
    if zip.len() > 512 {
        return Err(io::Error::other("压缩包项目数超过 512"));
    }
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let size = entry.size();
        if size > left || io::copy(&mut entry.take(size + 1), &mut io::sink())? != size {
            return Err(io::Error::other("压缩包长度异常或展开后超过 24 MiB"));
        }
        left -= size;
    }
    Ok(())
}

fn excel(bytes: &[u8]) -> Result<Grid, String> {
    inspect_archive(bytes).map_err(|e| format!("无法读取 XLSX，{e}"))?;
    let reason = |e: calamine::XlsxError| format!("无法读取 XLSX，{e}");
    let mut book = Xlsx::new(Cursor::new(bytes)).map_err(reason)?;
    let sheet = book
        .sheet_names()
        .into_iter()
        .next()
        .ok_or("XLSX 中没有工作表")?;
    let mut cells = book.worksheet_cells_reader(&sheet).map_err(reason)?;
    let mut grid = Grid {
        sheet,
        ..Grid::default()
    };
    // Never use worksheet_range here. A single XFD1048576 cell can imply
    // billions of empty cells, unrelated to the compressed file size.
    while let Some(cell) = cells.next_cell().map_err(reason)? {
        let (r, c) = cell.get_position();
        if r >= 1_048_576 || c >= 16_384 {
            return Err("XLSX 单元格超出有效范围".into());
        }
        if r as usize >= ROWS {
            grid.truncated = true;
            break;
        }
        let (r, c) = (r as usize, c as usize);
        match cell.get_value() {
            DataRef::SharedString(value) => grid.set(r, c, value),
            DataRef::String(value) => grid.set(r, c, value),
            DataRef::Empty => (),
            value => grid.set(r, c, &Data::from(value.clone()).to_string()),
        }
    }
    Ok(grid)
}

pub fn parse(path: &str, bytes: &[u8]) -> Result<Grid, String> {
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "csv" => csv(bytes),
        "xlsx" => excel(bytes),
        _ => Err("仅支持 CSV 和 XLSX 表格".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn csv_quotes_unicode_and_limits() {
        let text = format!(
            "姓名,地址,表达式\r\n小林,\"苏州,中国\",=2+3\r\n{}\n{}",
            "枫".repeat(CHARS + 1),
            "a,b\n".repeat(ROWS)
        );
        let grid = parse("data.CSV", text.as_bytes()).unwrap();
        assert_eq!(grid.rows[1], ["小林", "苏州,中国", "=2+3"]);
        assert_eq!(grid.rows[2][0].chars().count(), CHARS + 1);
        assert!(grid.rows[2][0].ends_with('…'));
        assert_eq!(grid.rows.len(), ROWS);
        assert!(grid.truncated);
        assert!(parse("data.csv", &[255, 254, 255]).is_err());
    }

    #[test]
    fn first_sheet_is_sparse_and_uses_only_cached_values() -> io::Result<()> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="炮塔" r:id="one"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="one" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData>
               <row r="1"><c r="A1" t="inlineStr"><is><t>射程</t></is></c></row>
               <row r="2"><c r="B2"><f>2+3</f><v>42</v></c></row>
               <row r="1048576"><c r="XFD1048576"><v>9</v></c></row>
             </sheetData></worksheet>"#,
            ),
        ] {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(text.as_bytes())?;
        }
        let bytes = zip.finish()?.into_inner();
        let grid = parse("data.xlsx", &bytes).unwrap();
        assert_eq!(grid.sheet, "炮塔");
        assert_eq!(grid.rows, [vec!["射程"], vec!["", "42"]]);
        assert!(grid.truncated);
        assert!(parse("data.xlsx", &bytes[..bytes.len() / 2]).is_err());
        Ok(())
    }

    #[test]
    fn too_many_archive_entries_are_rejected_before_xml_parsing() -> io::Result<()> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..513 {
            zip.start_file(format!("xl/{i}.xml"), SimpleFileOptions::default())?;
        }
        assert!(
            inspect_archive(&zip.finish()?.into_inner())
                .unwrap_err()
                .to_string()
                .contains("512")
        );
        Ok(())
    }
}
