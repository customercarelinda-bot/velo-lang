//! 早期运行时 ABI 示例使用的常量输出接口。CLI 直接将 Analysis 交给 velo-ir。

use crate::ConstValue;
use std::collections::BTreeMap;
use velo_ast::{Borrow, Diagnostic, ExprKind, ItemKind, Literal, Module, StmtKind, Storage};

#[derive(Debug, PartialEq, Eq)]
pub enum Builtin {
    Print(String),
}

fn printable(value: &ConstValue) -> Option<String> {
    Some(match value {
        ConstValue::Int(x) => x.to_string(),
        ConstValue::UInt(x) => x.to_string(),
        ConstValue::Float(x) => x.to_string(),
        ConstValue::Char(x) => x.to_string(),
        ConstValue::Bool(x) => x.to_string(),
        ConstValue::String(x) => x.clone(),
        ConstValue::Unit | ConstValue::None | ConstValue::Struct(..) | ConstValue::Array(..) => {
            return None;
        }
    })
}

/// 使用同一次语义分析产生的常量表。先检查整个模块，再向调用方交付输出指令。
pub fn executable_with_constants(
    module: &Module,
    constants: &BTreeMap<String, ConstValue>,
) -> Result<Vec<Builtin>, Diagnostic> {
    let unsupported = |span| Diagnostic {
        span,
        message: "暂不支持执行此语法 / Execution of this construct is not implemented".into(),
        help: "此示例只接受常量输出，可用 velo run 执行原生程序 / This example accepts constant output only. Use 'velo run' for native execution",
    };
    let mut entry = None;
    for item in &module.items {
        match &item.kind {
            ItemKind::Global {
                storage: Storage::Const,
                name,
                ..
            } if constants.contains_key(&name.text) => {}
            ItemKind::Function(f) if entry.is_none() => entry = Some(f),
            _ => return Err(unsupported(item.span.clone())),
        }
    }
    let missing = |span| Diagnostic {
        span,
        message: "找不到程序入口 / Missing program entry point".into(),
        help: "添加无参函数 fn main(): / Add a function named 'fn main():'",
    };
    let entry = entry.ok_or_else(|| missing(0..0))?;
    let sig = &entry.signature;
    if sig.name.text != "main" {
        return Err(missing(sig.name.span.clone()));
    }
    if sig.is_async
        || !sig.params.is_empty()
        || !sig.generics.is_empty()
        || sig.result.is_some()
        || !sig.bounds.is_empty()
    {
        return Err(unsupported(sig.span.clone()));
    }

    entry
        .body
        .statements
        .iter()
        .map(|stmt| {
            let StmtKind::Expr(expr) = &stmt.kind else {
                return Err(unsupported(stmt.span.clone()));
            };
            let ExprKind::Call {
                callee,
                type_args,
                args,
            } = &expr.kind
            else {
                return Err(unsupported(expr.span.clone()));
            };
            let ExprKind::Name(name) = &callee.kind else {
                return Err(unsupported(callee.span.clone()));
            };
            if name.text != "print" {
                return Err(Diagnostic {
                    span: name.span.clone(),
                    message: "未定义的函数 / Undefined function".into(),
                    help: "使用 print 输出字符串或常量 / Use print to display a string or constant",
                });
            }
            let [arg] = args.as_slice() else {
                return Err(unsupported(expr.span.clone()));
            };
            if !type_args.is_empty() || arg.mode != Borrow::Value {
                return Err(unsupported(expr.span.clone()));
            }
            match &arg.value.kind {
                ExprKind::Literal(Literal::String(value)) => Some(value.clone()),
                ExprKind::Name(name) => constants.get(&name.text).and_then(printable),
                _ => None,
            }
            .map(Builtin::Print)
            .ok_or_else(|| unsupported(arg.span.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Result<Vec<Builtin>, Diagnostic> {
        crate::check(velo_parser::parse(source).unwrap())
    }

    #[test]
    fn prints_folded_values_in_source_order() {
        let source = r#"const A: Int = -2
const B: UInt = 0xffff_ffff_ffff_ffff
const C: Float = 5.0 / 2.0
const D: Bool = A < 0
const E: Char = '好'
fn main():
    print("start")
    print(A)
    print(B)
    print(C)
    print(D)
    print(E)
    print(F)
const F: String = f"{E}{A}""#;
        let expected = [
            "start",
            "-2",
            "18446744073709551615",
            "2.5",
            "true",
            "好",
            "好-2",
        ];
        assert_eq!(
            run(source).unwrap(),
            expected.map(|s| Builtin::Print(s.into()))
        );
    }

    #[test]
    fn rejects_runtime_computation_and_static_storage_before_output() {
        for source in [
            "const A: Int = 1\nfn main():\n    print(A)\n    print(A + 1)",
            "static A: Int = 1\nfn main():\n    print(A)",
            "fn main():\n    print(42)",
        ] {
            assert!(
                run(source)
                    .unwrap_err()
                    .message
                    .contains("Execution of this construct")
            );
        }
    }

    #[test]
    fn broken_constants_prevent_all_output() {
        let error = run("fn main():\n    print(\"never\")\nconst BAD: Int = 1 / 0").unwrap_err();
        assert!(error.message.contains("Division by zero"));
    }

    #[test]
    fn constants_do_not_replace_the_program_entry() {
        for source in [
            "const A: Int = 1",
            "const A: Int = 1\nfn helper():\n    print(A)",
        ] {
            assert!(
                run(source)
                    .unwrap_err()
                    .message
                    .contains("Missing program entry point")
            );
        }
    }
}
