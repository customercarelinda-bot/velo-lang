//! VeloPlay audio. The synthesis core has no device dependency. Native playback
//! adds a control thread API, a bounded streaming decoder and the CPAL callback.
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub mod decode;
#[cfg(not(target_arch = "wasm32"))]
mod mixer;
#[cfg(not(target_arch = "wasm32"))]
mod output;
pub mod synth;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use mixer::soak::AudioProbe;
#[cfg(not(target_arch = "wasm32"))]
pub use mixer::{Audio, Bus, Listener, Play, Position};
