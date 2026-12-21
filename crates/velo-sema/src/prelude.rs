//! SPEC §9 的内建类型和公开签名。先解析模块可见性，再统一标准库类型名称。

use crate::{Ty, declarations::Sig, types::named};
use velo_ast::Borrow::{Ref, RefMut, Value};

/// Resolve otherwise unbound names identically in ordinary expressions and
/// hygienic macro bodies. New functions do not reserve local binding names.
pub(crate) fn fallback(raw: &str) -> Option<String> {
    match raw {
        "print" | "println" => Some("std.io.print".into()),
        _ if predefined(raw) => Some(raw.to_owned()),
        _ => velo_ast::implicit_module(raw)
            .map(|module| format!("{module}.{raw}"))
            .or_else(|| intrinsic(raw).map(str::to_owned)),
    }
}

/// Intrinsics depend on arity or on the concrete representation, so they
/// cannot be expressed as a single source-level generic declaration.
fn intrinsic(name: &str) -> Option<&'static str> {
    Some(match name {
        "len" => "$len",
        "abs" => "$abs",
        "sum" => "$sum",
        "min" => "$min",
        "max" => "$max",
        _ => return None,
    })
}

pub(crate) fn short(id: &str) -> &str {
    if id.starts_with("std.") {
        id.rsplit('.').next().unwrap_or(id)
    } else {
        id
    }
}

/// 运行时句柄保留完整限定名，避免用户的同名记录影响原生指针布局。
pub(crate) fn opaque(id: &str) -> bool {
    matches!(
        id,
        "std.io.FastScanner"
            | "std.gpu.GpuDevice"
            | "std.gpu.GpuBuffer"
            | "std.io.FastWriter"
            | "std.mem.Arena"
            | "std.io.BufferedWriter"
            | "std.io.BufferedReader"
            | "std.collections.Deque"
            | "std.math.Xoshiro256"
            | "std.json.Json"
            | "std.regex.Regex"
            | "std.img.Image"
            | "std.http.HttpListener"
            | "std.http.Exchange"
            | "std.http.Download"
            | "std.http.WebSocket"
            | "std.db.LocalDb"
            | "std.save.SaveFile"
            | "std.num.NumBuffer"
            | "std.ai.FSM"
            | "std.ai.QLearningAgent"
            | "std.ai.SeededRng"
            | "std.ai.PerlinNoise"
            | "std.ai.SimplexNoise"
            | "std.ai.WfcGenerator"
            | "std.csv.Table"
            | "std.pdf.PdfDoc"
            | "std.ffi.DynLib"
            | "std.ffi.CString"
            | "std.ffi.CStr"
            | "std.ffi.Ptr"
            | "std.sync.Channel"
            | "std.sync.Mutex"
            | "std.time.Instant"
            | "std.net.TcpStream"
            | "std.net.TcpListener"
            | "std.net.UdpSocket"
    )
}

/// 返回类型参数数量和是否为 trait。Iterator 还允许出现在返回类型中。
pub(crate) fn type_info(n: &str) -> Option<(usize, bool)> {
    Some(match n {
        "Display" | "Eq" | "Hash" | "Send" => (0, true),
        "Iterator" => (1, true),
        "Vec" | "Slice" | "Option" | "Future" | "Task" | "Mutex" | "Channel" | "Deque"
        | "GpuBuffer" => (1, false),
        "Map" | "Result" | "Array" | "FixedVec" => (2, false),
        "Error" | "ErrorKind" | "Instant" | "Path" | "TcpStream" | "TcpListener" | "UdpSocket"
        | "HttpListener" | "Exchange" | "Download" | "WebSocket" | "LocalDb" | "SaveFile"
        | "NumBuffer" | "FSM" | "QLearningAgent" | "SeededRng" | "PerlinNoise" | "SimplexNoise"
        | "WfcGenerator" | "Regex" | "Json" | "FastScanner" | "FastWriter" | "Arena"
        | "BufferedWriter" | "Image" | "Table" | "PdfDoc" | "BufferedReader" | "Xoshiro256"
        | "GpuDevice" | "DynLib" | "CString" | "CStr" | "Ptr" => (0, false),
        _ if Ty::primitive(n).is_some() => (0, false),
        _ => return None,
    })
}

pub(crate) fn predefined(raw: &str) -> bool {
    match raw {
        "Some" | "Ok" | "Err" | "print" | "divmod" => true,
        "GpuDevice" | "GpuBuffer" | "ErrorKind" | "Instant" | "Path" | "Mutex" | "TcpStream"
        | "HttpListener" | "Exchange" | "Download" | "WebSocket" | "LocalDb" | "SaveFile"
        | "NumBuffer" | "FSM" | "QLearningAgent" | "SeededRng" | "PerlinNoise" | "SimplexNoise"
        | "WfcGenerator" | "Channel" | "Deque" | "TcpListener" | "UdpSocket" | "Regex" | "Json"
        | "FastScanner" | "Image" | "Table" | "PdfDoc" | "BufferedWriter" | "BufferedReader"
        | "Xoshiro256" | "Arena" | "FastWriter" | "DynLib" | "CString" | "CStr" | "Ptr" => false,
        _ => type_info(raw).is_some(),
    }
}

fn param(name: &str) -> Ty {
    Ty::Param(name.into())
}

fn scalar(name: &str) -> Ty {
    named(name, vec![])
}

fn option(inner: Ty) -> Ty {
    named("Option", vec![inner])
}

fn fallible(inner: Ty) -> Ty {
    named("Result", vec![inner, scalar("Error")])
}

/// 预导入和显式导入共用同一签名及符号，避免生成两份相同实例。
pub(crate) fn function(id: &str) -> Option<Sig> {
    use Ty::{Bool, Char, Int, String, UInt, Unit};
    let id = match id {
        "str" => {
            let mut sig = function("std.fmt.format")?;
            sig.inputs[0].0 = Value;
            return Some(sig);
        }
        "print" => "std.io.print",
        "divmod" => "$divmod",
        "Some" => "std.option.Some",
        "Ok" => "std.result.Ok",
        "Err" => "std.result.Err",
        "std.collections.Vec.new" => "Vec.new",
        "std.collections.Map.new" => "Map.new",
        id => id,
    };
    let t = || param("T");
    let result = || named("Result", vec![t(), param("E")]);
    let vector = || named("Vec", vec![t()]);
    let signature = |generics: &[&str], inputs, result| Sig {
        inline: false,
        hints: Default::default(),
        comptime: false,
        params: Default::default(),
        id: id.into(),
        generics: generics.iter().map(|s| (*s).into()).collect(),
        outer: 0,
        inputs,
        result,
        is_async: id == "std.task.sleep_ms",
        receiver: false,
        bounds: vec![],
        owner: None,
        public: true,
        span: 0..0,
    };
    let mut sig = match id {
        "$divmod" => signature(
            &[],
            vec![(Value, Int), (Value, Int)],
            Ty::tuple(vec![Int, Int]),
        ),
        "std.option.Some" => signature(&["T"], vec![(Value, t())], option(t())),
        "std.option.is_some" => signature(&["T"], vec![(Ref, option(t()))], Bool),
        "std.result.Ok" => signature(&["T", "E"], vec![(Value, t())], result()),
        "std.result.Err" => signature(&["T", "E"], vec![(Value, param("E"))], result()),
        "std.result.is_ok" => signature(&["T", "E"], vec![(Ref, result())], Bool),
        "std.error.kind" => signature(&[], vec![(Ref, scalar("Error"))], scalar("ErrorKind")),
        "std.error.message" => signature(&[], vec![(Ref, scalar("Error"))], String),
        "std.fmt.format" => signature(&["T"], vec![(Ref, t())], String),
        "std.text.byte_len" => signature(&[], vec![(Ref, String)], Int),
        "std.text.chars" => signature(&[], vec![(Value, String)], named("Iterator", vec![Char])),
        "Vec.new" => signature(&["T"], vec![], vector()),
        "Map.new" => signature(
            &["K", "V"],
            vec![],
            named("Map", vec![param("K"), param("V")]),
        ),
        "std.collections.push" => signature(&["T"], vec![(RefMut, vector()), (Value, t())], Unit),
        "std.iter.next" => signature(&["I", "T"], vec![(RefMut, param("I"))], option(t())),
        "std.io.print" => signature(&["T"], vec![(Value, t())], Unit),
        "std.path.path" => signature(&[], vec![(Value, String)], scalar("Path")),
        "std.path.join" => signature(
            &[],
            vec![(Value, scalar("Path")), (Value, String)],
            scalar("Path"),
        ),
        "std.env.get" => signature(&[], vec![(Value, String)], fallible(option(String))),
        "std.process.args" => signature(&[], vec![], fallible(named("Vec", vec![String]))),
        "std.task.sleep_ms" => signature(&[], vec![(Value, UInt)], Unit),
        "std.test.assert" => signature(&[], vec![(Value, Bool)], Unit),
        _ => return None,
    };
    sig.bounds = match id {
        "std.fmt.format" | "std.io.print" => vec![(t(), scalar("Display"))],
        "std.iter.next" => vec![(param("I"), named("Iterator", vec![t()]))],
        "Map.new" => vec![(param("K"), scalar("Eq")), (param("K"), scalar("Hash"))],
        _ => vec![],
    };
    Some(sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_preimported_names_are_visible_by_default() {
        for name in [
            "i64", "u64", "f64", "bool", "char", "str", "Error", "String", "Task", "Iterator",
            "Eq", "Map",
        ] {
            assert!(predefined(name));
            assert!(type_info(name).is_some());
        }
        for name in ["Path", "Instant", "Mutex", "ErrorKind", "TcpStream"] {
            assert!(!predefined(name));
            assert!(type_info(name).is_some());
        }
        assert_eq!(type_info("Iterator"), Some((1, true)));
        assert_eq!(type_info("Map"), Some((2, false)));
        assert_eq!(type_info("Unknown"), None);
        assert_eq!(short("std.io.print"), "print");
        assert_eq!(short("other.io.print"), "other.io.print");
    }

    #[test]
    fn constructor_and_display_bounds_have_canonical_ids() {
        for id in [
            "std.io.print",
            "std.option.Some",
            "std.result.Ok",
            "std.result.Err",
        ] {
            assert_eq!(function(short(id)).unwrap().id, id);
        }
        assert_eq!(
            function("print").unwrap().bounds,
            [(param("T"), scalar("Display"))]
        );
        // 外部绑定及其类型参数检查来自 .vl 声明，不能再被旧的预置签名覆盖。
        assert!(function("std.sync.mutex").is_none());
        assert!(function("custom.print").is_none());
        assert!(function("format").is_none());
    }

    #[test]
    fn collection_and_iterator_constraints_preserve_borrows() {
        let push = function("std.collections.push").unwrap();
        assert_eq!(
            push.inputs[0],
            (RefMut, function("Vec.new").unwrap().result)
        );
        let next = function("std.iter.next").unwrap();
        assert_eq!(next.inputs, [(RefMut, param("I"))]);
        assert_eq!(
            next.bounds,
            [(param("I"), named("Iterator", vec![param("T")]))]
        );
        assert_eq!(next.result, option(param("T")));
        let map = function("Map.new").unwrap();
        assert_eq!(
            map.bounds,
            [(param("K"), scalar("Eq")), (param("K"), scalar("Hash"))]
        );
    }

    #[test]
    fn async_completion_is_wrapped_exactly_once() {
        let ast = velo_parser::parse("import std.net\nimport std.io\n").unwrap();
        let a = crate::analyze(&ast);
        assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
        assert_eq!(
            a.instances["std.net.connect"].result,
            named("Result", vec![scalar("std.net.TcpStream"), Ty::String])
        );
        assert_eq!(
            function("std.task.sleep_ms").unwrap().output(),
            named("Future", vec![Ty::Unit])
        );
        assert_eq!(
            a.instances["std.io.read_line"].result,
            named("Result", vec![option(Ty::String), Ty::String])
        );
    }
}
