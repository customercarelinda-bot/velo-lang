//! Pure Rust compiler for the typed Velo compute subset.
mod ir;
mod shader;
pub use ir::*;
pub use shader::{compile, divergent_barriers};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shader {
    pub wgsl: String,
    pub spirv: Vec<u32>,
}
