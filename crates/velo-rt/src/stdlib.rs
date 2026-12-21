//! 标准库的单字 ABI。每个入口同时生成导出函数、JIT 地址和参数个数。
//! 仅允许随编译器发布的 .vl 声明进入此边界，调用方借出实参并接管返回值。
use crate::{ErrorKind, RtError, VeloStr, VeloVec, Words};

macro_rules! std_exports {
    ($(fn $symbol:ident($($arg:ident),* $(,)?) $body:block)*) => {
        $(
            #[doc = "# Safety\nThe caller must follow the bundled Velo declaration, including argument types, borrowing and type tags."]
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $symbol($($arg:i64),*)->i64 {
                match crate::protect(||->Result<i64,crate::RtError> { $body }) {
                    Ok(x)=>x,
                    Err(e)=>unsafe{crate::velo_panic(e.message.as_ptr(),e.message.len())}
                }
            }
        )*
        pub(super) fn exports()->impl Iterator<Item=(&'static str,*const u8,usize)> {
            [$( (stringify!($symbol),$symbol as *const u8, <[&str]>::len(&[$(stringify!($arg)),*])) ),*].into_iter()
        }
    };
}
mod ai;
mod archive;
mod core;
mod data;
mod db;
mod foreign;
#[cfg(not(target_arch = "wasm32"))]
mod game;
#[cfg(not(target_arch = "wasm32"))]
pub use game::hot as game_hot;
mod gpu;
mod http;
mod img;
mod io;
mod num;
mod save;
pub(crate) use io::next_token_value;
mod math;
mod mem;
mod net;
mod pdf;
mod table;
mod wasm;
pub(crate) fn exports() -> impl Iterator<Item = (&'static str, *const u8, usize)> {
    let symbols = io::exports()
        .chain(archive::exports())
        .chain(http::exports())
        .chain(db::exports())
        .chain(save::exports())
        .chain(num::exports())
        .chain(ai::exports())
        .chain(img::exports())
        .chain(pdf::exports())
        .chain(table::exports())
        .chain(foreign::exports())
        .chain(gpu::exports())
        .chain(mem::exports())
        .chain(wasm::exports())
        .chain(net::exports())
        .chain(data::exports())
        .chain(core::exports())
        .chain(math::exports());
    #[cfg(not(target_arch = "wasm32"))]
    let symbols = symbols
        .chain(game::exports())
        .chain(game::drawing_exports());
    symbols
}
pub fn standard_arity(name: &str) -> Option<usize> {
    static INDEX: std::sync::OnceLock<std::collections::HashMap<&'static str, usize>> =
        std::sync::OnceLock::new();
    INDEX
        .get_or_init(|| exports().map(|(name, _, arity)| (name, arity)).collect())
        .get(name)
        .copied()
}

static ARGS: std::sync::OnceLock<Vec<std::ffi::OsString>> = std::sync::OnceLock::new();
pub fn set_program_args(args: Vec<String>) {
    let _ = ARGS.set(args.into_iter().map(Into::into).collect());
}
fn arguments() -> &'static [std::ffi::OsString] {
    ARGS.get_or_init(|| std::env::args_os().skip(1).collect())
}
fn invalid(s: impl Into<String>) -> RtError {
    RtError::new(ErrorKind::Invalid, s)
}
fn owned<T: 'static>(x: T) -> Result<i64, RtError> {
    crate::memory::owned(x).map(|p| p as i64)
}
// 以下私有适配器仅在 std_exports! 的 unsafe 边界内使用。借用不能离开本次调用。
fn get<'a, T>(x: i64) -> Result<&'a T, RtError> {
    unsafe { crate::get(x as *const T) }
}
fn get_mut<'a, T>(x: i64) -> Result<&'a mut T, RtError> {
    unsafe { crate::get_mut(x as *mut T) }
}
fn text<'a>(x: i64) -> Result<&'a str, RtError> {
    Ok(get::<VeloStr>(x)?.as_str())
}
fn string(s: impl Into<String>) -> Result<i64, RtError> {
    owned(VeloStr::from(s.into()))
}
fn retain(x: i64) -> i64 {
    unsafe {
        crate::velo_arc_retain(x as *mut u8);
    }
    x
}
fn release(x: i64) {
    unsafe {
        crate::velo_arc_release(x as *mut u8);
    }
}
fn is_ref(kind: i64) -> bool {
    matches!(kind, 5 | 6)
}
fn items<'a>(x: i64) -> Result<&'a [i64], RtError> {
    Ok(&get::<Words>(x)?.data)
}
fn words(values: Vec<i64>, refs: bool) -> Result<i64, RtError> {
    let mut v = Words {
        data: VeloVec::with_capacity(values.len()).into(),
        refs,
    };
    for x in values {
        v.data.try_push(x)?;
    }
    owned(v)
}
fn strings(values: Vec<String>) -> Result<i64, RtError> {
    let mut v = Words {
        data: VeloVec::with_capacity(values.len()).into(),
        refs: true,
    };
    for x in values {
        v.data.try_push(string(x)?)?;
    }
    owned(v)
}
// 与 sema::variants 的 BTreeMap 顺序一致。Some/none = 0/1，Err/Ok = 0/1。
fn tagged(tag: i64, value: Option<i64>, refs: bool) -> Result<i64, RtError> {
    let offset = 8u32.to_ne_bytes();
    unsafe {
        let p = crate::velo_record_new(
            if value.is_some() { 16 } else { 8 },
            offset.as_ptr(),
            usize::from(refs),
        );
        if p.is_null() {
            if let Some(x) = value.filter(|_| refs) {
                release(x);
            }
            return Err(invalid("failed to allocate enum"));
        }
        p.add(16).cast::<i64>().write(tag);
        if let Some(x) = value {
            p.add(24).cast::<i64>().write(x);
        }
        Ok(p as i64)
    }
}
fn none() -> Result<i64, RtError> {
    tagged(1, None, false)
}
fn some(x: i64, refs: bool) -> Result<i64, RtError> {
    tagged(0, Some(x), refs)
}
fn ok(x: i64, refs: bool) -> Result<i64, RtError> {
    tagged(1, Some(x), refs)
}
fn err(message: impl Into<String>) -> Result<i64, RtError> {
    tagged(0, Some(string(message)?), true)
}
