use base64::{Engine, engine::general_purpose::STANDARD};

/// The external script embeds the module to work on file:// as well as HTTP.
/// The HTML only contains a percent-encoded sibling filename, never user code.
pub fn web_glue(browser: &[u8], script_name: &str) -> Result<(String, String), String> {
    super::validate(browser, false)?;
    // Export indices refer to the function section because the browser ABI
    // has no imports. Only numeric type tags enter the script, never names.
    use wasmparser::{ExternalKind, Payload, ValType};
    let mut signatures = Vec::new();
    let mut functions = Vec::new();
    let mut arguments = Vec::new();
    for item in wasmparser::Parser::new(0).parse_all(browser) {
        match item.map_err(|e| e.to_string())? {
            Payload::ImportSection(s) if s.count() != 0 => {
                return Err("web preview requires an import-free browser module".into());
            }
            Payload::TypeSection(s) => {
                for ty in s.into_iter_err_on_gc_types() {
                    let ty = ty.map_err(|e| e.to_string())?;
                    let params: Vec<_> = ty
                        .params()
                        .iter()
                        .map(|p| match p {
                            ValType::I64 => "i64",
                            ValType::F64 => "f64",
                            ValType::I32 => "i32",
                            _ => "other",
                        })
                        .collect();
                    signatures.push(params);
                }
            }
            Payload::FunctionSection(s) => {
                for f in s {
                    functions.push(f.map_err(|e| e.to_string())? as usize);
                }
            }
            Payload::ExportSection(s) => {
                for export in s {
                    let export = export.map_err(|e| e.to_string())?;
                    if export.kind == ExternalKind::Func {
                        arguments.push(signatures[functions[export.index as usize]].clone());
                    }
                }
            }
            _ => {}
        }
    }
    let mut url = String::new();
    for byte in script_name.bytes() {
        if byte.is_ascii_alphanumeric() || b"._-".contains(&byte) {
            url.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(&mut url, "%{byte:02X}").unwrap();
        }
    }
    let html = include_str!("preview.html").replace("VELO_SCRIPT", &url);
    let js = include_str!("preview.js")
        .replace("VELO_ARGUMENTS", &format!("{arguments:?}"))
        .replace("VELO_MODULE", &STANDARD.encode(browser));
    Ok((html, js))
}
