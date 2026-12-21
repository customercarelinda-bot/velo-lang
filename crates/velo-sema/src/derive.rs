//! Field-wise derives run after cfg pruning and before name resolution. Emit
//! ordinary methods so permissions, type checks, inlining and caching are shared.
//! Only identifiers validated by the parser enter the generated declarations.
use std::fmt::Write;
use velo_ast::*;

pub(super) fn expand(
    module: &mut Module,
    next: &mut usize,
    origins: &mut Vec<(Span, Span)>,
) -> Vec<Diagnostic> {
    let mut generated = Vec::new();
    let mut errors = Vec::new();
    for item in &module.items {
        let choices = &item.attrs.derives;
        if choices.is_empty() {
            continue;
        }
        let ItemKind::Struct { header, fields } = &item.kind else {
            continue;
        };
        let name = &header.name;
        let error = |msg: String| Diagnostic {
            span: name.span.clone(),
            message: msg.into(),
            help: "在具体数据结构体上使用 @derive / Derive on a concrete data struct",
        };
        if !header.generics.is_empty() || item.attrs.forward {
            errors.push(error(
                "@derive 需要具体结构体 / Derive requires a concrete struct definition".into(),
            ));
            continue;
        }
        let source = match render(&name.text, fields, choices) {
            Ok(source) => source,
            Err(message) => {
                errors.push(error(message));
                continue;
            }
        };
        let parsed = velo_parser::parse_at(&source, *next);
        if let Some(d) = parsed.diagnostics.first() {
            errors.push(error(format!("@derive {}: {}", name.text, d.message)));
            continue;
        }
        let end = *next + source.len();
        origins.push((*next..end, name.span.clone()));
        *next = end + 1;
        generated.extend(parsed.module.items);
        module.std_modules.extend(parsed.module.std_modules);
    }
    module.items.extend(generated);
    errors
}

fn parts(ty: &Type) -> (&str, &[Type]) {
    match &ty.kind {
        TypeKind::Named { path, args } => (path.last().map_or("", |n| n.text.as_str()), args),
        _ => ("", &[]),
    }
}

fn render(name: &str, fields: &[Field], choices: &[String]) -> Result<String, String> {
    let has = |choice: &str| choices.iter().any(|s| s == choice);
    let mut src = String::new();
    if has("Json") {
        writeln!(src,"impl std.json.ToJson for {name}:\n    fn to_json(ref self) -> std.json.Json:\n        var doc = std.json.object()").unwrap();
        for field in fields {
            let key = &field.name.text;
            writeln!(src, "        doc.put(\"{key}\", self.{key})").unwrap();
        }
        src.push_str("        return doc\n");
    }
    writeln!(src, "impl {name}:").unwrap();
    if has("Debug") {
        let values = fields
            .iter()
            .map(|f| {
                let k = &f.name.text;
                format!("{k}={{self.{k}}}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(src,"    pub fn debug(ref self) -> String:\n        return f\"{name}({values})\"\n    pub fn __str__(ref self) -> String:\n        return self.debug()").unwrap();
    }
    if has("Clone") {
        let values = fields
            .iter()
            .map(|f| {
                let k = &f.name.text;
                if parts(&f.ty).0 == "Vec" {
                    format!("[value for value in self.{k}]")
                } else {
                    format!("self.{k}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            src,
            "    pub fn clone(ref self) -> {name}:\n        return {name}({values})"
        )
        .unwrap();
    }
    if has("Eq") {
        writeln!(src, "    pub fn __eq__(ref self, other: {name}) -> Bool:").unwrap();
        for f in fields {
            let key = &f.name.text;
            if parts(&f.ty).0 == "Vec" {
                writeln!(src,"        if self.{key}.len() != other.{key}.len():\n            return false\n        for i in 0..self.{key}.len():\n            if self.{key}[i] != other.{key}[i]:\n                return false").unwrap();
            } else {
                writeln!(
                    src,
                    "        if self.{key} != other.{key}:\n            return false"
                )
                .unwrap();
            }
        }
        src.push_str("        return true\n");
    }
    if has("Json") {
        writeln!(src,"    pub fn from_json(doc: std.json.Json) -> Option[{name}]:\n        if doc.kind() != \"object\":\n            return none").unwrap();
        let mut values = Vec::new();
        for (index, f) in fields.iter().enumerate() {
            let value = format!("doc.get(\"{}\")?", f.name.text);
            let local = format!("field{index}");
            let (kind, args) = parts(&f.ty);
            if let ("Vec", [element]) = (kind, args) {
                let (ty, _) = parts(element);
                if ty.is_empty() {
                    return Err("Json: expected a named element type".into());
                }
                let expr = decode(element, &format!("list{index}.at(i)?"))?;
                writeln!(src,"        let list{index} = {value}\n        if list{index}.kind() != \"array\":\n            return none\n        let {local}: Vec[{ty}] = Vec.new()\n        for i in 0..list{index}.len():\n            {local}.push({expr})").unwrap();
            } else {
                writeln!(src, "        let {local} = {}", decode(&f.ty, &value)?).unwrap();
            }
            values.push(local);
        }
        writeln!(src, "        return Some({name}({}))", values.join(", ")).unwrap();
    }
    if has("Save") && has("Json") && fields.iter().any(|f| parts(&f.ty).0 == "Vec") {
        // The fixed game packet format excludes heap containers. A derived
        // vector record can instead use its checked JSON codec as the payload.
        writeln!(src, "    pub fn save(ref self, slot: String, key: String = \"\", directory: String = \"\") -> Result[Unit, String]:
        let encoded = std.json.dumps(self)
        return std.save.SaveFile.save(slot, encoded, key, directory)
    pub fn load(slot: String, key: String = \"\", directory: String = \"\") -> Result[{name}, String]:
        let encoded = std.save.SaveFile.load[String](slot, key, directory)?
        let doc = std.json.parse(encoded)?
        match {name}.from_json(doc):
            case Some(value):
                return Ok(value)
            case none:
                return Err(\"invalid {name} save\")").unwrap();
    } else if has("Save") {
        writeln!(src,"    pub fn save(ref self, slot: String, key: String = \"\", directory: String = \"\") -> Result[Unit, String]:\n        return std.save.SaveFile.save(slot, self, key, directory)\n    pub fn load(slot: String, key: String = \"\", directory: String = \"\") -> Result[{name}, String]:\n        return std.save.SaveFile.load[{name}](slot, key, directory)").unwrap();
    }
    Ok(src)
}

fn decode(ty: &Type, value: &str) -> Result<String, String> {
    let (kind, args) = parts(ty);
    let method = match kind {
        "Int" | "int" | "i64" | "i32" | "i16" | "i8" | "isize" => "as_int",
        "UInt" | "u64" | "u32" | "u16" | "u8" | "usize" => "as_uint",
        "String" | "str" => "as_string",
        "Float" | "float" | "f64" | "f32" => "as_float",
        "Bool" | "bool" => "as_bool",
        "Json" => return Ok(value.into()),
        "" => return Err("Json: expected a named data type".into()),
        _ if args.is_empty() => return Ok(format!("{kind}.from_json({value})?")),
        _ => return Err(format!("Json: unsupported field {kind}")),
    };
    Ok(format!("{value}.{method}()?"))
}
