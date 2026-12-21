use super::io::{fallible, unit};
use super::*;
use std::path::Path;
use velo_ext::archive;

fn bytes(bytes: Vec<u8>) -> Result<i64, RtError> {
    let mut data = VeloVec::try_with_capacity(bytes.len())?;
    for b in bytes {
        data.try_push(i64::from(b))?;
    }
    owned(Words {
        data: data.into(),
        refs: false,
    })
}

std_exports! {
    fn velo_std_zip_compress(dir, output) {
        unit(archive::compress(Path::new(text(dir)?), Path::new(text(output)?)))
    }
    fn velo_std_zip_extract(path, dest) {
        unit(archive::extract(Path::new(text(path)?), Path::new(text(dest)?)))
    }
    fn velo_std_zip_read_entry(path, name) {
        fallible(archive::read_entry(Path::new(text(path)?), text(name)?), true, string)
    }
    fn velo_std_zip_read_bytes(path, name) {
        fallible(archive::read_bytes(Path::new(text(path)?), text(name)?), true, bytes)
    }
}
