//! Browser host linked to a Velo program through the same word ABI as desktop.
#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use wasm_bindgen::prelude::*;
type RtError = String;
fn invalid(s: impl Into<String>) -> String {
    s.into()
}

#[wasm_bindgen]
extern "C" {
    // The game and the host have separate linear memories. The glue copies
    // only the requested string or vector, never a pointer into Rust.
    #[wasm_bindgen(catch,js_namespace=VeloHost)]
    fn bytes(ptr: i64, width: u32) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(catch,js_namespace=VeloHost)]
    fn store(data: &[u8], width: u32, owned: bool) -> Result<i64, JsValue>;
}
fn error(e: JsValue) -> String {
    format!("VeloPlay: {e:?}")
}
fn text(ptr: i64) -> Result<String, String> {
    String::from_utf8(bytes(ptr, 1).map_err(error)?).map_err(|e| e.to_string())
}
fn items(ptr: i64) -> Result<Vec<i64>, String> {
    Ok(bytes(ptr, 8)
        .map_err(error)?
        .chunks_exact(8)
        .map(|c| i64::from_le_bytes(c.try_into().unwrap()))
        .collect())
}
fn words(data: Vec<i64>, owned: bool) -> Result<i64, String> {
    store(bytemuck::cast_slice(&data), 8, owned).map_err(error)
}
fn string(data: impl AsRef<str>) -> Result<i64, String> {
    store(data.as_ref().as_bytes(), 1, false).map_err(error)
}

// Compile the actual game ABI adapters for wasm-bindgen as well as native.
// Keep the same names and i64 signatures, including floating-point bit patterns.
macro_rules! std_exports {
    ($(fn $name:ident($($arg:ident),*) $body:block)*)=>{
        $(#[wasm_bindgen::prelude::wasm_bindgen]
        pub fn $name($($arg:i64),*)->Result<i64,wasm_bindgen::JsValue>{
            let call=||$body;
            let result:Result<i64,String>=call();
            result.map_err(|s|wasm_bindgen::JsValue::from_str(&format!("{}: {s}",stringify!($name))))
        })*
    }
}
#[path = "../../velo-rt/src/stdlib"]
mod shared {
    use super::data as io;
    use super::*;
    pub mod game;
    pub mod save;
}
#[path = "web/audio.rs"]
mod audio;
#[path = "web/data.rs"]
mod data;

#[wasm_bindgen]
pub async fn prepare(
    canvas: web_sys::HtmlCanvasElement,
    assets: Vec<u8>,
    gl: bool,
) -> Result<String, JsValue> {
    std::panic::set_hook(Box::new(|e| {
        web_sys::console::error_1(&JsValue::from_str(&e.to_string()))
    }));
    velo_game::vpak::mount(assets)?;
    Ok(velo_game::window::prepare(canvas, gl).await?)
}
#[wasm_bindgen]
pub fn frame_rate() -> u32 {
    velo_game::window::fps()
}

// Same scalar math ABI as the native runtime, including f64::round ties.
mod math {
    fn bits(x: f64) -> i64 {
        x.to_bits() as i64
    }
    fn real(n: i64) -> f64 {
        f64::from_bits(n as u64)
    }
    std_exports! {
        fn velo_std_math_sin(x){Ok(bits(real(x).sin()))}
        fn velo_std_math_cos(x){Ok(bits(real(x).cos()))}
        fn velo_std_math_tan(x){Ok(bits(real(x).tan()))}
        fn velo_std_math_asin(x){Ok(bits(real(x).asin()))}
        fn velo_std_math_acos(x){Ok(bits(real(x).acos()))}
        fn velo_std_math_atan(x){Ok(bits(real(x).atan()))}
        fn velo_std_math_ln(x){Ok(bits(real(x).ln()))}
        fn velo_std_math_log2(x){Ok(bits(real(x).log2()))}
        fn velo_std_math_log10(x){Ok(bits(real(x).log10()))}
        fn velo_std_math_exp(x){Ok(bits(real(x).exp()))}
        fn velo_std_math_sqrt(x){Ok(bits(real(x).sqrt()))}
        fn velo_std_math_cbrt(x){Ok(bits(real(x).cbrt()))}
        fn velo_std_math_floor(x){Ok(bits(real(x).floor()))}
        fn velo_std_math_ceil(x){Ok(bits(real(x).ceil()))}
        fn velo_std_math_round(x){Ok(bits(real(x).round()))}
        fn velo_std_math_abs(x){Ok(bits(real(x).abs()))}
        fn velo_std_math_pow(x,y){Ok(bits(real(x).powf(real(y))))}
        fn velo_std_math_atan2(y,x){Ok(bits(real(y).atan2(real(x))))}
        fn velo_std_math_hypot(x,y){Ok(bits(real(x).hypot(real(y))))}
    }
}
