use super::*;
use std::{fs, path::Path};

fn formatted(input: &str) -> String {
    let once = format("fmt.vl", input, Language::English, false).unwrap();
    let twice = format("fmt.vl", &once, Language::English, false).unwrap();
    assert_eq!(once, twice);
    once
}

#[test]
fn matmul_spacing_is_distinct_from_decorators() {
    assert_eq!(
        formatted("@inline\nfn product():\n  return left@(right@third)"),
        "@inline\nfn product():\n    return left @ (right @ third)\n"
    );
}

#[test]
fn formats_scripts_without_inserting_a_synthetic_signature() {
    let input = "a,b=input_ints()\nnums=[a,b]\nnums|>filter(x=>x>0)|>sorted|>println\nname=input(prompt=\"?\")";
    let expected = "a, b = input_ints()\nnums = [a, b]\nnums |> filter(x => x > 0) |> sorted |> println\nname = input(prompt = \"?\")\n";
    assert_eq!(formatted(input), expected);
}

#[test]
fn formats_ownership_annotations_and_nested_regions() {
    let input = "@noarc  module\nfn  visit(move xs:Vec[Int], n:ref mut [ r ]Node)->ref[r]Node:\n  region  outer :\n    region inner :\n      let p:ref [ inner ] Node=ref n\n      print(f\"{p.x}\")\n  return ref n";
    let expected = "@noarc module\nfn visit(move xs: Vec[Int], n: ref mut[r] Node) -> ref[r] Node:\n    region outer:\n        region inner:\n            let p: ref[inner] Node = ref n\n            print(f\"{p.x}\")\n    return ref n\n";
    assert_eq!(formatted(input), expected);
}

#[test]
fn formats_header_declarations_includes_and_both_macro_forms() {
    let src = r#"include<math/core.vlh>
include"local.vlh"
@cfg(not(feature="debug"))
fn eval(x:Int)->Int
macro twice(x)=>x+x
macro log(x):
  print(f"{x}")
@inline
fn f(x:Int)->Int:
  log!(x)
  return twice!(x)
"#;
    let first = format("core.vlh", src, Language::English, false).unwrap();
    assert!(first.contains("include <math/core.vlh>\ninclude \"local.vlh\"\n\n@cfg(not(feature = \"debug\"))\nfn eval(x: Int) -> Int"));
    assert!(first.contains("macro twice(x) => x + x\n\nmacro log(x):\n    print(f\"{x}\")"));
    assert!(first.contains("@inline\nfn f(x: Int) -> Int:\n    log!(x)\n    return twice!(x)"));
    assert_eq!(
        first,
        format("core.vlh", &first, Language::English, false).unwrap()
    );
    assert!(format("core.vl", src, Language::English, false).is_err());
}

#[test]
fn normalizes_declarations_branches_and_continuations() {
    let input = "\nimport   std . io\n\nfrom  std.math import gcd,lcm\n@test\n\nfn  check( ) :\n  if(true) :\n    let x = [\n1,\n   2\n    ]\n  else:\n    return\n\n\n\nfn   main():\n\tcheck ()";
    let expected = r#"import std.io
from std.math import gcd, lcm

@test
fn check():
    if (true):
        let x = [
            1,
            2
        ]
    else:
        return

fn main():
    check()
"#;
    assert_eq!(formatted(input), expected);
}

#[test]
fn separates_unary_signs_slices_binaries_and_generic_calls() {
    let input = r#"impl [T] Sample [ T ]:
    fn read(ref self,index : Int)->T:
        return get [ T ] (self . values [ 1 : index+2 ] , - (index + - 1)) ?
    fn apply(ref self):
        let f:fn(Int)->Int=lambda(x:Int)=>x* - 2
        print ( [1,-1] [ : -1 ] |> map [ Int ] ( f ) )
"#;
    let expected = r#"impl[T] Sample[T]:
    fn read(ref self, index: Int) -> T:
        return get[T](self.values[1:index + 2], -(index + -1))?

    fn apply(ref self):
        let f: fn(Int) -> Int = lambda (x: Int) => x * -2
        print([1, -1][:-1] |> map[Int](f))
"#;
    assert_eq!(formatted(input), expected);
}

#[test]
fn formats_defaults_parallel_targets_and_local_functions() {
    let input = r#"fn f(mut xs:Vec[Int],first:Int=- 1)->(Int,Int):
    fn pair(n:Int=2):
        return (n,- n)
    var(a,b)=pair(n:first)
    a,b=b,a
    return a,b
"#;
    let expected = r#"fn f(mut xs: Vec[Int], first: Int = -1) -> (Int, Int):
    fn pair(n: Int = 2):
        return (n, -n)
    var (a, b) = pair(n: first)
    a, b = b, a
    return a, b
"#;
    assert_eq!(formatted(input), expected);
}

#[test]
fn formats_comprehensions_and_keeps_interpolated_values() {
    let input = r#"fn f():
    x=[[]for _ in 0 ..= n]
    y={k:f"{v+1}" for(k,v)in items if v>0}
    z=[- i for i in - 3 .. 4]
"#;
    let expected = r#"fn f():
    x = [[] for _ in 0..=n]
    y = {k: f"{v+1}" for (k, v) in items if v > 0}
    z = [-i for i in -3..4]
"#;
    assert_eq!(formatted(input), expected);
}

#[test]
fn preserves_trivia_and_literal_bytes() {
    let source = "### 文档\r\nfn first():\r\n  # body\r\n  print(r\"C:\\a#b\")# literal\r\n  # end\r\n### 中文\r\nfn second():\r\n  let message=\"\"\"line one  \r\n # two\r\n\"\"\"\r\n  print(f\"{{x}} {1+2}\")\r\n# EOF";
    assert_eq!(
        formatted(source),
        "### 文档\nfn first():\n    # body\n    print(r\"C:\\a#b\")  # literal\n    # end\n\n### 中文\nfn second():\n    let message = \"\"\"line one  \r\n # two\r\n\"\"\"\n    print(f\"{{x}} {1+2}\")\n# EOF\n"
    );
    assert_eq!(formatted("\n\n   # test\n\n\n"), "# test\n");
    assert_eq!(formatted("   \n\n"), "");
}

#[test]
fn preserves_nested_interpolation_and_continuation_comments() {
    let source = r#"@extern ( "print_opaque" )
pub fn emit(value : String)
### 说明
fn main( ):
    emit (
# first
f"outer {f"inner {2+3}"} # text" # last
  )
"#;
    let expected = r#"@extern("print_opaque")
pub fn emit(value: String)

### 说明
fn main():
    emit(
        # first
        f"outer {f"inner {2+3}"} # text"  # last
    )
"#;
    assert_eq!(formatted(source), expected);
}

#[test]
fn invalid_syntax_is_never_rewritten() {
    for source in [
        "fn f():\n    let = 0\n",
        "fn f():\n    a()\n  b()\n",
        "fn f():\n    if true:\n        a()\n      b()\n",
        "fn f():\n  print(1\n",
    ] {
        let diagnostic = format("invalid.vl", source, Language::English, false).unwrap_err();
        assert!(diagnostic.contains("invalid.vl:"), "{diagnostic}");
        assert!(diagnostic.contains('~'), "{diagnostic}");
    }
}

#[test]
fn repository_sources_round_trip() {
    fn visit(path: &Path) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(&path);
            } else if path.extension().is_some_and(|ext| ext == "vl") {
                let source = fs::read_to_string(&path).unwrap();
                let name = path.to_string_lossy();
                let output = format(&name, &source, Language::English, false).unwrap();
                let again = format(&name, &output, Language::English, false).unwrap();
                assert_eq!(output, again, "{name}");
                assert!(
                    spelling(&source, &lex(&source).tokens)
                        .eq(spelling(&output, &lex(&output).tokens)),
                    "{name}"
                );
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    visit(&root.join("examples"));
    visit(&root.join("stdlib"));
}
