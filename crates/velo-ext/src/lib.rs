//! Native tools for media, data, networking, numerics and game AI.
//! The Velo word ABI lives in velo-rt.
#![forbid(unsafe_code)]

pub mod ai;
#[cfg(not(target_arch = "wasm32"))]
pub mod archive;
#[cfg(not(target_arch = "wasm32"))]
pub mod db;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod img;
#[cfg(not(target_arch = "wasm32"))]
pub mod num;
#[cfg(not(target_arch = "wasm32"))]
pub mod pdf;
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub mod save;
pub mod table;
