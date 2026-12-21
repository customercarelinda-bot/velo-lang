use super::io::{fallible, unit};
use super::*;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use velo_ext::pdf::{self, PdfDoc};

fn doc<'a>(handle: i64) -> Result<MutexGuard<'a, PdfDoc>, RtError> {
    get::<Mutex<PdfDoc>>(handle)?
        .lock()
        .map_err(|_| invalid("PDF writer is poisoned"))
}

std_exports! {
    fn velo_std_pdf_extract_text(path) {
        fallible(pdf::extract_text(Path::new(text(path)?)), true, string)
    }
    fn velo_std_pdf_page_count(path) {
        fallible(pdf::page_count(Path::new(text(path)?)), false, |n| Ok(n as i64))
    }
    fn velo_std_pdf_new() {
        owned(Mutex::new(PdfDoc::default()))
    }
    fn velo_std_pdf_add_page(handle, width, height) {
        doc(handle)?.add_page(width, height);
        Ok(retain(handle))
    }
    fn velo_std_pdf_draw_text(handle, value, x, y, size) {
        doc(handle)?.draw_text(text(value)?, x, y, size);
        Ok(retain(handle))
    }
    fn velo_std_pdf_save(handle, path) {
        unit(doc(handle)?.save(Path::new(text(path)?)))
    }
}
