//! The compiler encodes and decodes typed values. Only strings cross this ABI.
use super::*;
use velo_ext::save::SaveFile;

fn file(slot: i64, directory: i64) -> Result<Result<SaveFile, String>, RtError> {
    Ok(SaveFile::new(text(slot)?.as_ref(), text(directory)?.as_ref()))
}

std_exports! {
    fn velo_std_save_write(slot, payload, key, directory) {
        let (payload, key) = (text(payload)?, text(key)?);
        io::unit(file(slot, directory)?
            .and_then(|save| save.save(payload.as_ref(), key.as_ref())))
    }
    fn velo_std_save_read(slot, key, directory) {
        let key = text(key)?;
        let result = file(slot, directory)?.and_then(|save| save.load(key.as_ref()));
        io::fallible(result, true, string)
    }
    fn velo_std_save_rollback(slot, key, directory) {
        let key = text(key)?;
        io::unit(file(slot, directory)?.and_then(|save| save.rollback(key.as_ref())))
    }
    fn velo_std_save_path(slot, directory) {
        let result = file(slot, directory)?
            .and_then(|save| save.path().to_str().map(str::to_owned).ok_or("non-UTF-8 save path".to_owned()));
        io::fallible(result, true, string)
    }
}
