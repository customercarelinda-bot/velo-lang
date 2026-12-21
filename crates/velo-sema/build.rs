//! 将标准库文件嵌入编译器，编译器安装位置不影响模块解析。
fn main() {
    let dir = std::path::Path::new("../../stdlib");
    println!("cargo:rerun-if-changed=../../stdlib");
    let mut files = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                pending.push(path)
            } else if path.is_file() && path.extension().is_some_and(|e| e == "vl") {
                files.push(path)
            }
        }
    }
    files.sort();
    let mut index = String::from("pub static SOURCES: &[(&str, &str)] = &[\n");
    // Use the host parser at compiler build time. Each entry in the image is
    // independently relocatable, so importing one module never decodes the rest.
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut image = b"VELO-VLIB\0v1\0".to_vec();
    let mut offsets =
        String::from("fn byte_range(name:&str)->Option<std::ops::Range<usize>> {match name {\n");
    let mut paths = std::collections::BTreeMap::new();
    for file in files {
        let relative = file
            .strip_prefix(dir)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let module = relative
            .strip_suffix("/mod.vl")
            .unwrap_or_else(|| relative.strip_suffix(".vl").unwrap())
            .replace('/', ".");
        let text = std::fs::read_to_string(&file).unwrap();
        let parsed = velo_parser::parse_at(&text, 0);
        assert!(
            parsed.diagnostics.is_empty(),
            "{relative}: {:?}",
            parsed.diagnostics
        );
        let start = image.len();
        bincode::serialize_into(&mut image, &parsed.module).unwrap();
        offsets.push_str(&format!(
            "\"std.{module}\"=>Some({start}..{}),\n",
            image.len()
        ));
        assert!(
            paths
                .insert(format!("std.{module}"), relative.clone())
                .is_none(),
            "duplicate std.{module}"
        );
        assert!(
            module
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        );
        index.push_str(&format!(r#"("std.{module}",include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../stdlib/{relative}"))),"#));
    }
    index.push_str("];\n");
    index.push_str(&offsets);
    index.push_str("_=>None, }}\n");
    std::fs::write(out.join("stdlib.vlib"), image).unwrap();
    // Share the exact on-disk filename with diagnostics, debugger, LSP and docs.
    index.push_str("pub fn relative_path(name: &str) -> Option<&'static str> { match name {\n");
    for (name, path) in paths {
        index.push_str(&format!("{name:?} => Some({path:?}),\n"));
    }
    index.push_str("_ => None, } }\n");
    std::fs::write(
        std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("stdlib.rs"),
        index,
    )
    .unwrap();
}
