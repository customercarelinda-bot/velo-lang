use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use velo_db::VeloDb;
use velo_doc::{examples, generate};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "Velo 文档 & {}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn site(&self) -> PathBuf {
        self.0.join("target/doc")
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn values<'a>(source: &'a str, attribute: &str) -> Vec<&'a str> {
    source
        .split(&format!(" {attribute}=\""))
        .skip(1)
        .map(|s| s.split_once('"').unwrap().0)
        .collect()
}

fn inspect(dir: &Path) -> Vec<Value> {
    let mut pages = HashMap::new();
    let mut links = vec![];
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().unwrap() != "html" {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let source = fs::read_to_string(path).unwrap();
        assert!(!source.contains("http://") && !source.contains("https://"));
        let mut ids = HashSet::new();
        for id in values(&source, "id") {
            assert!(ids.insert(id.to_owned()), "duplicate fragment {id}");
        }
        for key in ["src", "href"] {
            for link in values(&source, key) {
                links.push((name.clone(), link.to_string()));
            }
        }
        pages.insert(name, ids);
    }
    let json = fs::read_to_string(dir.join("search_index.json")).unwrap();
    let index: Vec<Value> = serde_json::from_str(&json).unwrap();
    for result in &index {
        links.push((
            "index.html".to_owned(),
            result["url"].as_str().unwrap().to_string(),
        ));
    }
    for (from, link) in links {
        let (file, hash) = link.split_once('#').unwrap_or((&link, ""));
        let target = if file.is_empty() { &from } else { file };
        assert!(dir.join(target).is_file(), "missing {target} from {from}");
        if !hash.is_empty() {
            assert!(pages[target].contains(hash), "missing {link} from {from}");
        }
    }
    assert_eq!(
        pages.len(),
        1 + index.iter().filter(|v| v["kind"] == "module").count()
    );
    index
}

#[test]
fn complete_stdlib_is_offline_checked_and_fully_linked() {
    let project = Project::new();
    let db = VeloDb::new();
    let input = Path::new("../../stdlib");
    let report = generate(&db, input, &project.site(), true).unwrap();
    assert_eq!(report.modules, velo_sema::stdlib::SOURCES.len());
    assert!(report.items > 200);
    let index = inspect(&project.site());
    assert_eq!(index.len(), report.items + report.modules);
    let tests = examples(&db, input).unwrap();
    assert_eq!(tests.len(), report.tests);
    let test = tests.iter().find(|t| t.name == "std.math.gcd#1").unwrap();
    assert!(
        test.source
            .contains("fn main():\n    assert_eq(gcd(48, 18), 6)")
    );
    assert!(
        index
            .iter()
            .any(|v| v["name"] == "gcd" && v["docs"].as_str().unwrap().contains("assert_eq("))
    );
    assert!(index.iter().any(
        |v| v["name"] == "Vec[T].map" && v["signature"].as_str().unwrap().contains("transform")
    ));
    let html = fs::read_to_string(project.site().join("module-std.algo.html")).unwrap();
    assert!(html.contains("实现 · OrderedKey for Float"));
    assert!(html.contains("Trait · OrderedKey"));
    assert!(db.timings().queries["parse_file"].hits >= report.modules);
}

#[test]
fn header_relationships_identifiers_and_escaped_content() {
    let project = Project::new();
    project.write("velo.toml", "[package]\nname='demo'\nversion='0.1.0'\n");
    project.write(
        "include/shape.vlh",
        "### 倒角\nstruct Shape\nfn double(x: Int) -> Int\nmacro twice(x) = x + x\n",
    );
    project.write(
        "src/shape.vl",
        r#"### The `Area` requirement.
pub trait Area:
    fn area(self) -> Int

### <script>not code</script> & "quotes"
pub struct Shape:
    ### Visible side.
    pub side: Int
    secret: Int

impl Area for Shape:
    fn area(self) -> Int:
        return self.side * self.side

### Private implementation.
fn secret_impl():
    print(0)

pub fn double(x: Int) -> Int:
    return x + x
"#,
    );
    project.write("target/ignore.vl", "bad syntax");
    project.write("vendor/velo.toml", "");
    project.write("vendor/hidden.vl", "bad syntax");
    let db = VeloDb::new();
    let report = generate(&db, &project.0, &project.site(), false).unwrap();
    assert_eq!(report.modules, 2);
    let index = inspect(&project.site());
    assert!(
        index
            .iter()
            .any(|v| v["name"] == "twice" && v["kind"] == "macro")
    );
    assert!(
        index
            .iter()
            .any(|v| v["name"] == "Shape.side" && v["docs"] == "Visible side.")
    );
    let body = fs::read_to_string(project.site().join("module-demo.shape.html")).unwrap();
    assert!(!body.contains("secret") && !body.contains("Private implementation"));
    assert!(body.contains("&lt;script&gt;not code&lt;/script&gt; &amp; &quot;quotes&quot;"));
    assert!(body.contains("module-demo.include.shape-vlh.html#fn-double"));
    assert!(body.contains("area") && body.contains("Area for Shape"));
    let script = fs::read_to_string(project.site().join("search_index.js")).unwrap();
    assert!(!script.contains("</script>"));
    generate(&db, &project.0, &project.site(), false).unwrap();
    assert_eq!(index, inspect(&project.site()));
    assert!(db.timings().queries["header_interface"].hits >= 1);
}

#[test]
fn marked_fences_preserve_indent_and_driver_and_ignore_ordinary_code() {
    let p = Project::new();
    p.write(
        "main.vl",
        &r#"### ```vl
### print(42)
### ```
### @test
### ```velo
### from std.test import assert_eq
### if true:
###     assert_eq(2, 2)
### ```
### ```velo
### @test
### fn first():
###     print("hello")
### @test
### fn second():
###     print(2)
### ```
### ```velo @test
### fn main():
###     print("完整")
### ```
pub fn hello():
    print(1)
"#
        .replace('\n', "\r\n"),
    );
    let db = VeloDb::new();
    let cases = examples(&db, &p.0).unwrap();
    assert_eq!(cases.len(), 3);
    assert_eq!(cases[0].line, 6);
    assert_eq!(cases[0].name, "main.hello#1");
    assert!(
        cases[0]
            .source
            .contains("\n    if true:\n        assert_eq")
    );
    assert!(
        cases[1]
            .source
            .ends_with("fn main():\n    first()\n    second()\n")
    );
    assert_eq!(cases[2].source, "fn main():\n    print(\"完整\")\n");
    for case in cases {
        let file = db.set_source("test.vl", &case.source);
        assert!(db.parse_file(&file).diagnostics.is_empty());
    }
}

#[test]
fn script_examples_with_declarations_keep_module_scope() {
    let project = Project::new();
    project.write(
        "main.vl",
        "### ```velo @test\n### const N: Int = 2\n### println(N)\n### ```\npub fn demo():\n    return\n",
    );
    let db = VeloDb::new();
    let cases = examples(&db, &project.0).unwrap();
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].source, "const N: Int = 2\nprintln(N)\n");
}

#[test]
fn ordinary_multiline_strings_do_not_turn_examples_into_tests() {
    let p = Project::new();
    p.write(
        "show.vl",
        r#"### ```velo
### print("""first
### @test
### last""")
### ```
pub fn example():
    print(0)
"#,
    );
    assert!(examples(&VeloDb::new(), &p.0).unwrap().is_empty());
}

#[test]
fn diagnostics_have_real_locations_for_malformed_tests_and_source() {
    let p = Project::new();
    let db = VeloDb::new();
    for code in [
        "### ```velo @test\n### print(1)\npub fn f():\n    print(1)\n",
        "pub fn broken( ->\n",
    ] {
        p.write("bad.vl", code);
        let error = generate(&db, &p.0, &p.site(), false).unwrap_err();
        assert!(
            error.contains("bad.vl:1:") && error.contains('~') && error.contains("建议"),
            "{error}"
        );
        assert!(!p.site().exists());
    }
}

#[test]
fn implicit_stdlib_is_searchable_but_does_not_add_project_tests() {
    let p = Project::new();
    p.write("main.vl", "fn main():\n    print(0)\n");
    let db = VeloDb::new();
    let site = generate(&db, &p.0, &p.site(), true).unwrap();
    assert_eq!(site.modules, 1 + velo_sema::stdlib::SOURCES.len());
    assert!(examples(&db, &p.0).unwrap().is_empty());
    assert!(inspect(&p.site()).iter().any(|v| v["module"] == "std.io"));
}
