//! Generate complete fixtures with the production writers before truncating them.
use fastrand::Rng;
use std::{fs, io, path::Path, process::Command};
use velo_ext::{archive, db::LocalDb, img::Image, save::SaveFile, table::read_csv};

fn rejected<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) {
    let Err(e) = result else {
        panic!("accepted {what}")
    };
    assert!(
        !e.to_string().trim().is_empty(),
        "missing diagnostic for {what}"
    );
}

fn cuts(len: usize) -> Vec<usize> {
    let mut rng = Rng::with_seed(0x4300_0001);
    let mut offsets = vec![0, 1];
    offsets.extend(len.saturating_sub(16)..len);
    offsets.extend((0..20).map(|_| rng.usize(..len)));
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}

#[test]
fn png_requires_a_complete_iend_even_after_the_last_scanline() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("image.png");
    let file = path.to_str().unwrap();
    let pixel = 0x2f78_9aff;
    Image::new(3, 5, pixel).unwrap().save(file).unwrap();
    assert_eq!(Image::open(file).unwrap().get_pixel(2, 4).unwrap(), pixel);
    let mut png = fs::read(file).unwrap();
    for n in cuts(png.len()) {
        fs::write(file, &png[..n]).unwrap();
        rejected(
            Image::open(file),
            &format!("PNG at {n}/{} bytes", png.len()),
        );
    }
    *png.last_mut().unwrap() ^= 1;
    fs::write(file, png).unwrap();
    rejected(Image::open(file), "PNG with invalid IEND CRC");
}

// Exercise the quote state across short reads, including escaped quotes and a split BOM.
struct Fragments<'a>(&'a [u8], usize);
impl io::Read for Fragments<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.1.min(buf.len());
        self.0.read(&mut buf[..n])
    }
}

#[test]
fn csv_rejects_missing_columns_and_broken_quoting_at_any_read_boundary() {
    let mut rng = Rng::with_seed(0x4300_0002);
    for input in [
        "id,name\n0",
        "id,\n0,key",
        "id,id\n0,1",
        "id,name\n0,\"unterminated",
        "id,name\n0,\"a\"\"",
        "id,name\n0,\"quoted\"junk",
        "id,name\n0,a\"b",
        "id,\"name",
    ] {
        for size in [1, 2, rng.usize(3..=12), input.len()] {
            rejected(read_csv(Fragments(input.as_bytes(), size)), input);
        }
    }
    let good = "\u{feff}\"id\",name\r\n0,\"a,\"\"雪\"\"\r\nb\"";
    for size in 1..=good.len() {
        let table = read_csv(Fragments(good.as_bytes(), size)).unwrap();
        assert_eq!(table.headers(), ["id", "name"]);
        assert_eq!(table.get(0, "name").unwrap(), "a,\"雪\"\r\nb");
    }
}

#[test]
fn zip_requires_complete_directory_and_an_existing_member() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let file = temp.path().join("data.zip");
    let dest = temp.path().join("out");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("data.txt"), "ok").unwrap();
    archive::compress(&source, &file).unwrap();
    assert_eq!(archive::read_entry(&file, "data.txt").unwrap(), "ok");
    rejected(archive::read_entry(&file, "missing"), "missing ZIP member");
    let data = fs::read(&file).unwrap();
    for n in cuts(data.len()) {
        fs::write(&file, &data[..n]).unwrap();
        let at = format!("ZIP at {n}/{} bytes", data.len());
        rejected(archive::read_bytes(&file, "data.txt"), &at);
        rejected(archive::extract(&file, &dest), &at);
        assert!(!dest.exists());
    }
}

#[test]
fn json_query_rejects_truncated_and_overdeep_values() {
    let temp = tempfile::tempdir().unwrap();
    let mut db = LocalDb::open(temp.path().join("rows.redb")).unwrap();
    let value = r#"{"hp":13,"scores":[0,1,2,3,4]}"#;
    db.put("save", "player", &format!(r#"{{"value":{value}}}"#))
        .unwrap();
    let query = |json| db.query("save", "value", "==", json);
    assert_eq!(query(value).unwrap(), ["player"]);
    for n in cuts(value.len()) {
        rejected(
            query(&value[..n]),
            &format!("JSON at {n}/{} bytes", value.len()),
        );
    }
    rejected(
        query(&format!("{}0{}", "[".repeat(256), "]".repeat(256))),
        "deep JSON",
    );
}

#[test]
fn json_save_with_missing_field_fails_typed_load() {
    // A well-formed outer save is insufficient. Exercise the generated JSON
    // decoder and the Velo Result path through the real runtime bridge.
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("missing.json"), r#"{"hp":100}"#).unwrap();
    fs::write(
        temp.path().join("save.vl"),
        r#"
import std.fs
import std.json
from std.save import SaveFile
from std.test import assert

@derive(Json, Save)
struct Progress:
    hp: Int
    scores: Vec[Int]

fn main():
    try:
        let missing = fs.read_text("missing.json")?
        SaveFile.save("missing", missing, directory: ".")?
        match Progress.load("missing", directory: "."):
            case Ok(_):
                assert(false)
            case Err(message):
                assert(message == "invalid Progress save")
        Progress(100, [1, 2]).save("valid", directory: ".")?
        let loaded = Progress.load("valid", directory: ".")?
        assert(loaded.hp == 100)
        println(loaded.scores[1])
    catch reason:
        print(reason)
        assert(false)
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_velo"))
        .current_dir(temp.path())
        .args(["run", "save.vl"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "2");
}

#[test]
fn torn_save_requires_a_verified_backup() {
    let temp = tempfile::tempdir().unwrap();
    for key in ["", "demo"] {
        let slot = if key.is_empty() { "plain" } else { "masked" };
        let save = SaveFile::new(slot, temp.path().to_str().unwrap()).unwrap();
        save.save("一代", key).unwrap();
        let path: &Path = save.path();
        let data = fs::read(path).unwrap();
        for n in cuts(data.len()) {
            fs::write(path, &data[..n]).unwrap();
            rejected(save.load(key), &format!("save at {n}/{} bytes", data.len()));
        }
        fs::write(path, data).unwrap();
        save.save("二代", key).unwrap();
        fs::write(path, b"VLS1").unwrap();
        assert_eq!(save.load(key).unwrap(), "一代");
        fs::write(path, b"VLS1").unwrap();
        fs::write(path.with_extension("sav.bak"), b"VLS1").unwrap();
        rejected(save.load(key), "two incomplete generations");
        rejected(save.rollback(key), "incomplete backup");
    }
}
