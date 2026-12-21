//! VeloPlay host and deterministic frame state.
pub mod audio;
pub mod canvas;
pub mod clock;
pub mod d3;
pub mod font;
pub mod fx;
pub mod geometry;
pub mod i18n;
pub mod input;
pub mod motion;
#[cfg(not(target_arch = "wasm32"))]
pub mod net;
pub mod physics;
pub mod scenes;
pub mod score;
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub mod session;
pub mod tilemap;
pub mod ui;
pub mod vpak;
#[cfg(not(target_arch = "wasm32"))]
pub mod window;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[path = "window/web.rs"]
pub mod window;

pub use glam::Vec2;

#[cfg(test)]
mod tests {
    use super::input::{EVENTS, KEYS, MOUSE, PAD};

    #[test]
    fn every_device_code_matches_the_bundled_module() {
        let module = include_str!("../../../stdlib/game/mod.vl");
        for (prefix, table) in [
            ("Key", KEYS),
            ("Mouse", MOUSE),
            ("Pad", PAD),
            ("EventKind", EVENTS),
        ] {
            for (name, code) in table {
                let declaration = format!("pub const {prefix}_{name}: Int = {code}");
                assert!(module.lines().any(|s| s == declaration), "{declaration}");
            }
            let start = format!("pub const {prefix}_");
            assert_eq!(
                module.lines().filter(|s| s.starts_with(&start)).count(),
                table.len()
            );
        }
    }
}
