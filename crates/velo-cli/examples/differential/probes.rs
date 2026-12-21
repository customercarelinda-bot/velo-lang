//! Instantiate library generics by typechecking ordinary calls. The caller
//! signatures use the closed parameter and result types, so no runtime values
//! or unsafe constructors are necessary. Stage 0 resolves the calls itself.
use std::collections::BTreeMap;
use velo_ast::{Borrow, Function, GenericParam, ItemKind, Module, Type};

type Bindings = BTreeMap<String, String>;

fn close(source: &str, ty: &Type, args: &Bindings) -> String {
    let mut spelling = source[ty.span.clone()].to_owned();
    for token in velo_lexer::lex(&spelling).tokens.into_iter().rev() {
        if let Some(actual) = args.get(&spelling[token.span.clone()]) {
            spelling.replace_range(token.span, actual);
        }
    }
    spelling
}

fn caller(
    source: &str,
    function: &Function,
    owner: Option<&Type>,
    generics: &[GenericParam],
    out: &mut String,
    expected: &mut Vec<usize>,
) {
    let sig = &function.signature;
    if function.external.is_some()
        || sig.is_async
        || (generics.is_empty() && sig.generics.is_empty())
    {
        return;
    }
    let mut types = Bindings::new();
    expected.push(sig.name.span.start);
    for param in generics.iter().chain(&sig.generics) {
        types.insert(
            param.name.text.clone(),
            if param.is_const { "4" } else { "Int" }.into(),
        );
    }
    let mut target = String::new();
    if let Some(ty) = owner {
        let ty = close(source, ty, &types);
        target = format!("{}.", ty.split('[').next().unwrap());
        types.insert("Self".into(), ty);
    }
    let mut params = vec![];
    let mut args = vec![];
    for (index, param) in sig.params.iter().enumerate() {
        let ty = param
            .ty
            .as_ref()
            .map(|ty| close(source, ty, &types))
            .unwrap_or_else(|| types["Self"].clone());
        let mode = match param.mode {
            Borrow::RefMut => "ref var ",
            Borrow::Ref => "ref ",
            // The checker infers self mutability from the method body.
            Borrow::Value if param.ty.is_none() => "mut ",
            Borrow::Value if param.owned => "move ",
            Borrow::Value => "",
        };
        params.push(format!("{mode}x{index}: {ty}"));
        if param.ty.is_none() {
            target = format!("x{index}.");
        } else {
            args.push(format!("{mode}x{index}"));
        }
    }
    let (result, ret) = match &sig.result {
        Some(ty) => (format!(" -> {}", close(source, ty, &types)), "return "),
        None => (String::new(), ""),
    };
    out.push_str(&format!(
        "\nfn __probe_{}({}){result}:\n    {ret}{target}{}({})\n",
        sig.name.span.start,
        params.join(", "),
        sig.name.text,
        args.join(", ")
    ));
}

pub fn instantiate(source: &str, module: &mut Module) -> Result<Vec<usize>, String> {
    let mut callers = String::new();
    let mut expected = vec![];
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => {
                caller(source, function, None, &[], &mut callers, &mut expected)
            }
            ItemKind::Impl {
                generics,
                target,
                methods,
                ..
            } => {
                for method in methods {
                    caller(
                        source,
                        &method.function,
                        Some(target),
                        generics,
                        &mut callers,
                        &mut expected,
                    );
                }
            }
            _ => {}
        }
    }
    if callers.is_empty() {
        return Ok(expected);
    }
    // Appending to the same module admits private helpers. Spans beyond EOF
    // are deliberately excluded by the host's source-bound lowering roots.
    let parsed = velo_parser::parse_at(&callers, source.len() + 1);
    if !parsed.diagnostics.is_empty() {
        return Err(format!(
            "generated callers: {:?}\n{}",
            parsed.diagnostics, callers
        ));
    }
    module.span.end = parsed.module.span.end;
    module.items.extend(parsed.module.items);
    Ok(expected)
}
