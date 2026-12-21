//! localStorage.setItem replaces one generation atomically. Both platforms
//! use the same VLS1 bytes, slot checks, key checks and recovery policy.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

fn window() -> Result<web_sys::Window> {
    web_sys::window().ok_or_else(|| "browser window unavailable".into())
}

pub(super) fn directory(name: &str) -> Result<PathBuf> {
    // localStorage already scopes data to an origin. Distinguish games
    // hosted in separate folders, treating /game/ and /game/index.html alike.
    let path = window()?
        .location()
        .pathname()
        .map_err(|_| "missing game path")?;
    let root = path.strip_suffix("index.html").unwrap_or(&path);
    Ok(PathBuf::from(format!(
        "VeloPlay/v1/{}-{root}/{}-{name}",
        root.len(),
        name.len()
    )))
}

fn storage() -> Result<web_sys::Storage> {
    window()?
        .local_storage()
        .map_err(|e| format!("cannot access localStorage: {e:?}"))?
        .ok_or_else(|| "localStorage unavailable".into())
}

pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    storage()?
        .set_item(&path.to_string_lossy(), &STANDARD.encode(bytes))
        .map_err(|e| format!("cannot write save to localStorage: {e:?}"))
}

pub(super) fn read(path: &Path, key: &str) -> Result<Option<Snapshot>> {
    let Some(raw) = storage()?
        .get_item(&path.to_string_lossy())
        .map_err(|e| format!("cannot read save from localStorage: {e:?}"))?
    else {
        return Ok(None);
    };
    if raw.len() > (MAX_PAYLOAD + HEADER + 32).div_ceil(3) * 4 {
        return Ok(None);
    }
    let Ok(bytes) = STANDARD.decode(raw) else {
        return Ok(None);
    };
    unpack(bytes, key)
}
