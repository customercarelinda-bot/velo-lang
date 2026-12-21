//! Application-only dynamic C ABI. Library constructors and symbol calls are
//! unsafe operations at the Velo boundary. Keep modules pinned: a native
//! function may return a pointer into a module long after a local handle dies.
use super::*;
use libloading::Library;
use std::ffi::{CStr, CString, c_void};
use std::sync::{Arc, Mutex, OnceLock};

type Modules = Vec<(String, Arc<Library>)>;
fn modules() -> &'static Mutex<Modules> {
    static TABLE: OnceLock<Mutex<Modules>> = OnceLock::new();
    TABLE.get_or_init(Mutex::default)
}
fn open(name: &str) -> Result<Arc<Library>, RtError> {
    if name.is_empty() || name.contains('\0') {
        return Err(invalid("expected a nonempty library path without NUL"));
    }
    if let Some((_, lib)) = modules().lock().unwrap().iter().find(|(n, _)| n == name) {
        return Ok(lib.clone());
    }
    // Do not hold a lock while running native library constructors.
    #[cfg(windows)]
    let load = unsafe {
        // LOAD_LIBRARY_SEARCH_DEFAULT_DIRS excludes the current directory.
        libloading::os::windows::Library::load_with_flags(name, 0x1000).map(Library::from)
    };
    #[cfg(not(windows))]
    let load = unsafe { Library::new(name) };
    let lib = Arc::new(load.map_err(|e| invalid(format!("DynLib.open({name:?}): {e}")))?);
    let mut table = modules().lock().unwrap();
    if let Some((_, other)) = table.iter().find(|(n, _)| n == name) {
        return Ok(other.clone());
    }
    table.push((name.into(), lib.clone()));
    Ok(lib)
}

fn lookup(lib: &Library, name: &str) -> Option<i64> {
    if name.is_empty() || name.contains('\0') {
        return None;
    }
    // SAFETY: only retrieving an address. The caller supplies the actual ABI.
    unsafe {
        lib.get::<*const c_void>(name.as_bytes())
            .ok()
            .map(|p| *p as i64)
    }
    .filter(|p| *p != 0)
}
fn resolve(symbol: &str) -> Result<i64, RtError> {
    if let Some((module, name)) = symbol.rsplit_once(':') {
        let lib = open(module)?;
        return lookup(&lib, name)
            .ok_or_else(|| invalid(format!("missing C symbol {name} in {module}")));
    }
    let loaded = modules().lock().unwrap().clone();
    for (_, lib) in loaded.iter().rev() {
        if let Some(f) = lookup(lib, symbol) {
            return Ok(f);
        }
    }
    #[cfg(unix)]
    if let Some(f) = lookup(&libloading::os::unix::Library::this().into(), symbol) {
        return Ok(f);
    }
    #[cfg(windows)]
    let systems = ["ucrtbase.dll", "kernel32.dll"];
    #[cfg(target_os = "macos")]
    let systems = ["/usr/lib/libSystem.B.dylib"];
    #[cfg(not(any(windows, target_os = "macos")))]
    let systems = ["libc.so.6", "libm.so.6"];
    for name in systems {
        if let Ok(lib) = open(name) {
            if let Some(f) = lookup(&lib, symbol) {
                return Ok(f);
            }
        }
    }
    Err(invalid(format!(
        "unresolved C symbol {symbol}; use @link or DynLib.open before calling it"
    )))
}

/// The ARC handle carries an optional owner. Views of a CString share the
/// same allocation including its terminator. No raw pointer is an ARC handle.
struct Address {
    addr: usize,
    parent: Option<i64>,
    _storage: Option<CString>,
}
impl Drop for Address {
    fn drop(&mut self) {
        if let Some(p) = self.parent {
            release(p);
        }
    }
}
fn raw(addr: i64) -> Result<i64, RtError> {
    owned(Address {
        addr: addr as usize,
        parent: None,
        _storage: None,
    })
}
fn cstring(value: i64, borrow_only: bool) -> Result<i64, RtError> {
    let s = text(value)?;
    if s.ends_with('\0') {
        let view = CStr::from_bytes_with_nul(s.as_bytes()).map_err(|e| invalid(e.to_string()))?;
        return owned(Address {
            addr: view.as_ptr() as usize,
            parent: Some(retain(value)),
            _storage: None,
        });
    }
    if borrow_only {
        return Err(invalid("CStr.from_str requires one trailing NUL"));
    }
    let buf = CString::new(s).map_err(|e| invalid(e.to_string()))?;
    owned(Address {
        addr: buf.as_ptr() as usize,
        parent: None,
        _storage: Some(buf),
    })
}
fn view<'a>(ptr: &'a Address) -> Result<&'a CStr, RtError> {
    if ptr.addr == 0 {
        return Err(invalid("null C string pointer"));
    }
    // SAFETY: only constructed handles or a pointer explicitly validated by
    // the unsafe caller of CStr.from_ptr can reach this operation.
    Ok(unsafe { CStr::from_ptr(ptr.addr as *const _) })
}
std_exports! {
    fn velo_std_ffi_open(name) { owned(open(text(name)?)?) }
    fn velo_std_ffi_symbol(handle,key) {
        let name = text(key)?;
        let lib = get::<Arc<Library>>(handle)?;
        raw(lookup(lib,name).ok_or_else(||invalid(format!("missing C symbol {name}")))?)
    }
    fn velo_ffi_resolve(data,len) {
        // Compiler-owned immutable bytes, never an address provided by a Velo program.
        let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, len as usize) };
        resolve(std::str::from_utf8(bytes).map_err(|e|invalid(e.to_string()))?)
    }
    fn velo_std_ffi_addr(handle) { Ok(get::<Address>(handle)?.addr as i64) }
    fn velo_std_ffi_from_address(addr) { raw(addr) }
    fn velo_std_ffi_cstring(s) { cstring(s,false) }
    fn velo_std_ffi_borrow(s) { cstring(s,true) }
    fn velo_std_ffi_as_cstr(handle) { Ok(retain(handle)) }
    fn velo_std_ffi_as_ptr(handle) { Ok(retain(handle)) }
    fn velo_std_ffi_from_ptr(handle) {
        // Validate once and copy foreign memory so it cannot escape the unsafe
        // block. Views created from Velo strings use the zero-copy paths above.
        let buf = view(get(handle)?)?.to_owned();
        owned(Address { addr:buf.as_ptr() as usize, parent:None, _storage:Some(buf) })
    }
    fn velo_std_ffi_len(handle) { Ok(view(get(handle)?)?.to_bytes().len() as i64) }
    fn velo_std_ffi_string(handle) { string(view(get(handle)?)?.to_str().map_err(|e|invalid(e.to_string()))?) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminated_storage_outlives_the_source_and_rejects_embedded_nul() {
        let s = string("Velo\0").unwrap();
        let p = text(s).unwrap().as_ptr();
        let owner = cstring(s, true).unwrap();
        release(s);
        assert_eq!(get::<Address>(owner).unwrap().addr, p as usize);
        assert_eq!(view(get(owner).unwrap()).unwrap().to_bytes(), b"Velo");
        release(owner);
        let bad = string("a\0b").unwrap();
        assert!(cstring(bad, false).is_err());
        release(bad);
    }
    #[test]
    fn resolves_system_symbols_and_reports_missing_exports() {
        assert_ne!(resolve("strlen").unwrap(), 0);
        assert!(resolve("__velo_missing_symbol_24__").is_err());
        assert!(open("").is_err());
    }
}
