//! Velo SSA to WebAssembly core modules and WASI components.
mod lower;
mod runtime;
mod web;
pub use lower::{lower, lower_typed};
use wasi_preview1_component_adapter_provider::{
    WASI_SNAPSHOT_PREVIEW1_ADAPTER_NAME, WASI_SNAPSHOT_PREVIEW1_COMMAND_ADAPTER,
};
pub use wasm_encoder::ValType;
pub use web::web_glue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wasi,
    Browser,
    Standalone,
    /// Browser with a frame continuation and VeloPlay host imports.
    Game,
}

/// Standard command adapter bundled as Wasm, without any host SDK dependency.
pub fn command_adapter() -> &'static [u8] {
    WASI_SNAPSHOT_PREVIEW1_COMMAND_ADAPTER
}

/// Reject native-only APIs at export, before publishing a broken web page.
pub fn validate_game_imports(wasm: &[u8], host: &str) -> Result<(), String> {
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        if let wasmparser::Payload::ImportSection(section) = payload.map_err(|e| e.to_string())? {
            for import in section {
                let import = import.map_err(|e| e.to_string())?;
                if import.module != "game"
                    || !host.contains(&format!("export function {}(", import.name))
                {
                    return Err(format!(
                        "Web 游戏运行时不支持此接口 / unsupported Web game import {}",
                        import.name
                    ));
                }
            }
        }
    }
    Ok(())
}

pub fn validate(bytes: &[u8], component: bool) -> Result<(), String> {
    if wasmparser::Parser::is_component(bytes) != component {
        return Err("wrong Wasm encoding (core module vs component)".into());
    }
    wasmparser::Validator::new()
        .validate_all(bytes)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Lift a Preview 1 command into a component exporting wasi:cli/run.
pub fn component(core: &[u8], adapter: &[u8]) -> Result<Vec<u8>, String> {
    validate(core, false)?;
    let result = wit_component::ComponentEncoder::default()
        .module(core)
        .and_then(|enc| enc.adapter(WASI_SNAPSHOT_PREVIEW1_ADAPTER_NAME, adapter))
        .and_then(|enc| enc.validate(true).encode())
        .map_err(|err| format!("WASI Preview 2: {err:#}"))?;
    validate(&result, true)?;
    Ok(result)
}
