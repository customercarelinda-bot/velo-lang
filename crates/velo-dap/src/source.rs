//! Map editor coordinates to one-based, absolute native runtime positions.
use crate::eval;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use url::Url;
use velo_ast::{Block, Expr, Function, ItemKind, StmtKind as S};

#[derive(Default)]
pub struct Client {
    zero_lines: bool,
    zero_columns: bool,
    uri: bool,
    pub cwd: PathBuf,
}

impl Client {
    pub fn new(args: &Value) -> Self {
        Self {
            zero_lines: args["linesStartAt1"] == false,
            zero_columns: args["columnsStartAt1"] == false,
            uri: args["pathFormat"] == "uri",
            cwd: std::env::current_dir().unwrap_or_default(),
        }
    }
    pub fn path(&self, raw: &str) -> Result<PathBuf, String> {
        let p = if raw.starts_with("file:") {
            Url::parse(raw)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .ok_or("Invalid file URI")?
        } else {
            self.cwd.join(raw)
        };
        Ok(p.canonicalize().unwrap_or(p))
    }
    pub fn source(&self, p: &Path) -> Value {
        let path = self
            .uri
            .then(|| Url::from_file_path(p).ok())
            .flatten()
            .map(|u| u.to_string())
            .unwrap_or_else(|| native(p));
        json!({"name":p.file_name().unwrap_or_default().to_string_lossy(),"path":path})
    }
    pub fn line(&self, n: u32) -> u32 {
        n.saturating_sub(u32::from(self.zero_lines))
    }
    pub fn column(&self, n: u32) -> u32 {
        n.saturating_sub(u32::from(self.zero_columns))
    }
}

pub fn native(p: &Path) -> String {
    let name = p.to_string_lossy();
    #[cfg(windows)]
    if let Some(normal) = name.strip_prefix(r"\\?\") {
        if let Some(unc) = normal.strip_prefix(r"UNC\") {
            return format!(r"\\{unc}");
        }
        return normal.into();
    }
    name.into_owned()
}

// Restrict line breakpoints to statements or the declaration of a function
// with an executable body. Declaration breakpoints bind to its first statement.
#[derive(Default)]
struct Lines {
    statements: BTreeSet<u32>,
    entries: BTreeMap<u32, u32>,
    starts: Vec<usize>,
}
impl Lines {
    fn parse(file: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut lines = Self::default();
        lines
            .starts
            .extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let source = if file.extension().is_some_and(|s| s == "vlh") {
            velo_parser::parse_header_at(text, 0)
        } else {
            velo_parser::parse_recovering(text)
        };
        for item in &source.module.items {
            if item.attrs.kernel.is_some() {
                continue;
            }
            match &item.kind {
                ItemKind::Function(f) => lines.function(f),
                ItemKind::Impl { methods, .. } => {
                    for m in methods {
                        lines.function(&m.function)
                    }
                }
                _ => {}
            }
        }
        Ok(lines)
    }
    fn line(&self, byte: usize) -> u32 {
        self.starts.partition_point(|&n| n <= byte) as u32 + 1
    }
    fn function(&mut self, f: &Function) {
        if let Some(s) = f
            .body
            .statements
            .iter()
            .find(|s| !matches!(s.kind, S::LocalFunction(_)))
        {
            self.entries.insert(
                self.line(f.signature.name.span.start),
                self.line(s.span.start),
            );
        }
        self.block(&f.body);
    }
    fn block(&mut self, b: &Block) {
        for s in &b.statements {
            if let S::LocalFunction(f) = &s.kind {
                self.function(f);
                continue;
            }
            self.statements.insert(self.line(s.span.start));
            match &s.kind {
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (_, block) in branches {
                        self.block(block);
                    }
                    if let Some(block) = otherwise {
                        self.block(block);
                    }
                }
                S::Match { arms, .. } => {
                    for arm in arms {
                        self.block(&arm.body);
                    }
                }
                S::Try { body, handlers } => {
                    self.block(body);
                    for h in handlers {
                        self.block(&h.body);
                    }
                }
                S::Region { body, .. }
                | S::For { body, .. }
                | S::While { body, .. }
                | S::Loop(body)
                | S::Unsafe(body)
                | S::Defer(body) => self.block(body),
                _ => {}
            }
        }
    }
}

pub struct Point {
    pub id: u32,
    pub condition: Option<Expr>,
}

#[derive(Default)]
pub struct Points {
    next: u32,
    files: BTreeMap<PathBuf, BTreeMap<u32, Vec<Point>>>,
}
impl Points {
    pub fn replace(&mut self, client: &Client, args: &Value) -> Result<Value, String> {
        let path = client.path(
            args["source"]["path"]
                .as_str()
                .ok_or("Expected source.path")?,
        )?;
        let source = client.source(&path);
        let lines = Lines::parse(&path);
        let mut result = Vec::new();
        let mut points = BTreeMap::<u32, Vec<Point>>::new();
        let reqs = args["breakpoints"]
            .as_array()
            .or_else(|| args["lines"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        for req in reqs {
            self.next += 1;
            let id = self.next;
            let raw = req["line"].as_u64().or_else(|| req.as_u64()).unwrap_or(0);
            let line = raw.saturating_add(u64::from(client.zero_lines));
            let resolve = || -> Result<(u32, Point), String> {
                let lines = lines.as_ref().map_err(Clone::clone)?;
                let n = u32::try_from(line).map_err(|_| "Invalid line")?;
                let n = lines.entries.get(&n).copied().unwrap_or(n);
                if !lines.statements.contains(&n) {
                    return Err("No Velo statement on this line".into());
                }
                let condition = req["condition"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(eval::parse)
                    .transpose()?;
                Ok((n, Point { id, condition }))
            };
            match resolve() {
                Ok((n, p)) => {
                    points.entry(n).or_default().push(p);
                    result.push(
                        json!({"id":id,"verified":true,"line":client.line(n),"source":source}),
                    );
                }
                Err(e) => result
                    .push(json!({"id":id,"verified":false,"message":e,"line":raw,"source":source})),
            }
        }
        self.files.insert(path, points);
        Ok(json!({"breakpoints":result}))
    }
    pub fn get(&self, path: &Path, line: u32) -> &[Point] {
        self.files
            .get(path)
            .and_then(|lines| lines.get(&line))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn locations(&self) -> Vec<Value> {
        self.files
            .iter()
            .flat_map(|(path, points)| {
                points
                    .keys()
                    .map(|line| json!({"path":native(path),"line":line}))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_based_uri_breakpoints_rebind_function_headers_and_clear() {
        let client =
            Client::new(&json!({"linesStartAt1":false,"columnsStartAt1":false,"pathFormat":"uri"}));
        let dir = std::env::temp_dir().join(format!("velo breakpoint {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let p = dir.join("源文件.vl");
        fs::write(&p, "fn main():\n    # comment\n    print(1)\n").unwrap();
        let source = client.source(&p);
        assert!(source["path"].as_str().unwrap().starts_with("file:"));
        let mut points = Points::default();
        let reply = points
            .replace(&client, &json!({"source":source,"lines":[0,1]}))
            .unwrap();
        assert_eq!(reply["breakpoints"][0]["verified"], true);
        assert_eq!(reply["breakpoints"][0]["line"], 2);
        assert_eq!(reply["breakpoints"][1]["verified"], false);
        assert_eq!(points.locations()[0]["line"], 3);
        assert_eq!(client.column(5), 4);
        points.replace(&client, &json!({"source":source})).unwrap();
        assert!(points.locations().is_empty());
        fs::remove_file(p).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
