//! Opt-in high scores. An unavailable profile or disabled browser storage
//! should never interrupt the frame loop.
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static SCORES: RefCell<HashMap<String, i64>> = RefCell::new(HashMap::new());
}

pub fn best_score(key: &str, candidate: i64) -> Result<i64, &'static str> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("score key must be 1-64 ASCII letters, digits, _ or -");
    }
    SCORES.with_borrow_mut(|scores| {
        let best = scores
            .entry(key.to_owned())
            .or_insert_with(|| storage(key, None).unwrap_or(0).max(0));
        if candidate > *best {
            *best = storage(key, Some(candidate)).unwrap_or(candidate);
        }
        Ok(*best)
    })
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn storage(key: &str, candidate: Option<i64>) -> Option<i64> {
    let store = web_sys::window()?.local_storage().ok()??;
    let name = format!("VeloPlay.score.{key}");
    let old = store
        .get_item(&name)
        .ok()?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if let Some(n) = candidate.filter(|&n| n > old) {
        store.set_item(&name, &n.to_string()).ok()?;
        return Some(n);
    }
    Some(old)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn storage(key: &str, candidate: Option<i64>) -> Option<i64> {
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())?;
    file_score(&root.join("VeloPlay/scores"), key, candidate)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn file_score(dir: &std::path::Path, key: &str, candidate: Option<i64>) -> Option<i64> {
    use std::fs;
    let path = dir.join(format!("score-{key}.txt"));
    let old = fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if let Some(n) = candidate.filter(|&n| n > old) {
        fs::create_dir_all(dir).ok()?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, n.to_string()).ok()?;
        fs::rename(temp, path).ok()?;
        return Some(n);
    }
    Some(old)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn records_survive_reload_and_do_not_decrease() {
        let dir = std::env::temp_dir().join(format!("velo-records-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (n, expected) in [
            (None, 0),
            (Some(18), 18),
            (Some(7), 18),
            (Some(22), 22),
            (None, 22),
        ] {
            assert_eq!(file_score(&dir, "sling", n), Some(expected));
        }
        assert_eq!(file_score(&dir, "other", None), Some(0));
        std::fs::remove_file(dir.join("score-sling.txt")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn score_names_are_not_paths() {
        for key in ["", "../game", "game:1", "x\\test", &"x".repeat(65)] {
            assert!(best_score(key, 1).is_err());
        }
    }
}
