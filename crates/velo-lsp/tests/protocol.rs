//! 真正通过 Content-Length 帧与子进程通信，覆盖协议协商、异步通知及请求。
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use tower_lsp::lsp_types::Url;

struct Session {
    child: Child,
    messages: Receiver<Value>,
    pending: Vec<Value>,
    sequence: u32,
}

impl Session {
    fn new(options: Value) -> Self {
        Self::with_refresh(options, false)
    }

    fn with_refresh(options: Value, refresh: bool) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_velo-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let mut length = None;
                loop {
                    let mut header = String::new();
                    if output.read_line(&mut header).unwrap() == 0 {
                        return;
                    }
                    if header == "\r\n" {
                        break;
                    }
                    if let Some(value) = header.strip_prefix("Content-Length: ") {
                        length = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; length.expect("LSP header")];
                output.read_exact(&mut body).unwrap();
                if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut session = Self {
            child,
            messages,
            pending: vec![],
            sequence: 0,
        };
        let init = session.request(
            "initialize",
            json!({
                "processId":null,"rootUri":null,"locale":"en-US","initializationOptions":options,
                "capabilities":{
                    "workspace":{"inlayHint":{"refreshSupport":refresh}},
                    "textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}
                }
            }),
        );
        let caps = &init["capabilities"];
        assert_eq!(caps["positionEncoding"], "utf-16");
        assert_eq!(caps["textDocumentSync"]["change"], 2);
        assert_eq!(
            caps["completionProvider"]["triggerCharacters"],
            json!([".", "@", "\"", "<", "/", "\\"])
        );
        for key in [
            "hoverProvider",
            "documentFormattingProvider",
            "documentSymbolProvider",
            "definitionProvider",
            "declarationProvider",
            "implementationProvider",
            "inlayHintProvider",
        ] {
            assert_eq!(caps[key], true, "{init}");
        }
        session.notify("initialized", json!({}));
        session
    }

    fn send(&mut self, msg: Value) {
        let data = serde_json::to_vec(&msg).unwrap();
        let input = self.child.stdin.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n", data.len()).unwrap();
        input.write_all(&data).unwrap();
        input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}));
    }

    fn take(&mut self, predicate: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Some(index) = self.pending.iter().position(&predicate) {
                return self.pending.remove(index);
            }
            let message = self
                .messages
                .recv_timeout(Duration::from_secs(12))
                .unwrap_or_else(|e| {
                    panic!(
                        "waiting for response to {}: {e}, queued {:?}",
                        self.sequence, self.pending
                    )
                });
            assert_eq!(message["jsonrpc"], "2.0");
            self.pending.push(message);
        }
    }

    fn response(&mut self, method: &str, params: Value) -> Value {
        self.sequence += 1;
        let id = self.sequence;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        self.take(|message| message["id"] == id && message.get("method").is_none())
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let msg = self.response(method, params);
        assert!(msg.get("error").is_none(), "{method}: {msg}");
        msg["result"].clone()
    }

    fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({
                "textDocument":{"uri":uri,"languageId":"velo","version":1,"text":text}
            }),
        );
    }

    fn change(&mut self, uri: &str, version: i32, edits: Value) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument":{"uri":uri,"version":version},"contentChanges":edits
            }),
        );
    }

    fn diagnostics(&mut self, uri: &str, version: Option<i32>) -> Value {
        let msg = self.take(|m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri
        });
        assert_eq!(msg["params"]["version"], json!(version), "{msg}");
        msg["params"]["diagnostics"].clone()
    }

    fn at(&mut self, method: &str, uri: &str, line: u32, character: u32) -> Value {
        self.request(
            method,
            json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}}),
        )
    }

    fn finish(&mut self) {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        self.child.stdin.take();
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn incremental_edits_debounce_clear_and_close() {
    let uri = "untitled:edits.vl";
    let mut client = Session::new(json!({"debounceMs":120}));
    client.open(
        uri,
        "fn main():\r\n    let n: Int = \"💡\"\r\n    print(n)\r\n",
    );
    let first = client.diagnostics(uri, Some(1));
    assert_eq!(first[0]["severity"], 1, "{first}");
    assert_eq!(first[0]["range"]["start"]["character"], 17);
    assert_eq!(first[0]["range"]["end"]["character"], 21);
    assert!(first[0]["message"].as_str().unwrap().contains("Help:"));
    let replace = |left: u32, right: u32, text: &str| {
        json!({
            "range":{"start":{"line":1,"character":left},"end":{"line":1,"character":right}},"text":text
        })
    };
    client.change(uri, 2, json!([replace(17, 21, "")]));
    client.change(uri, 3, json!([replace(17, 17, "1"), replace(17, 18, "42")]));
    client.change(uri, 2, json!([{"text":"stale"}]));
    assert_eq!(client.diagnostics(uri, Some(3)), json!([]));
    let hover = client.at("textDocument/hover", uri, 2, 10);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("n: Int"),
        "{hover}"
    );
    client.change(
        uri,
        4,
        json!([{"text":"fn main():\n    var unused = 42\n"}]),
    );
    let warn = client.diagnostics(uri, Some(4));
    assert_eq!(warn[0]["severity"], 2, "{warn}");
    client.change(uri, 5, json!([{"text":"fn main():\n    let broken =\n"}]));
    let invalid = client.diagnostics(uri, Some(5));
    assert_eq!(invalid[0]["range"]["start"]["line"], 1, "{invalid}");
    client.change(uri, 6, json!([{"text":"fn main():\n    print(bad)"}]));
    client.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}));
    assert_eq!(client.diagnostics(uri, None), json!([]));
    assert!(
        client
            .messages
            .recv_timeout(Duration::from_millis(210))
            .is_err()
    );
    client.finish();
}

#[test]
fn veloplay_decorator_and_game_members_over_stdio() {
    let mut client = Session::new(json!({}));
    let uri = "untitled:game.vl";
    client.open(uri, "@");
    let at = client.at("textDocument/completion", uri, 0, 1);
    assert_eq!(at[0]["label"], "@game");
    assert!(at[0]["insertText"].as_str().unwrap().starts_with("game("));
    for (version, receiver, expected) in
        [(2, "Color", "Gold"), (3, "sfx", "jump"), (4, "g", "circle")]
    {
        let code = format!("@game\nfn draw(g):\n    {receiver}.");
        client.change(uri, version, json!([{"text": code}]));
        let choices = client.at("textDocument/completion", uri, 2, 5 + receiver.len() as u32);
        assert!(
            choices
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["label"] == expected),
            "{choices}"
        );
    }
    client.finish();
}

#[test]
fn unsaved_text_has_docs_definitions_outline_and_completions() {
    let mut client = Session::new(json!({}));
    let uri = "untitled:editor.vl";
    let source = include_str!("../../../examples/editor.vl");
    client.open(uri, source);
    assert_eq!(client.diagnostics(uri, Some(1)), json!([]));
    let hover = client.at("textDocument/hover", uri, 14, 24);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("greatest common divisor"),
        "{hover}"
    );
    let jump = client.at("textDocument/definition", uri, 14, 24);
    assert_eq!(jump["uri"], uri, "{jump}");
    assert_eq!(jump["range"]["start"], json!({"line":9,"character":7}));
    let outline = client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":uri}}),
    );
    let pair = outline
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Pair")
        .unwrap();
    assert_eq!(pair["children"][0]["name"], "left", "{outline}");
    let partial = source.split("    let result").next().unwrap().to_owned() + "    pair.";
    client.change(uri, 2, json!([{"text":partial}]));
    let candidates = client.at("textDocument/completion", uri, 14, 9);
    for label in ["left", "right", "divisor"] {
        assert!(
            candidates
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["label"] == label),
            "{candidates}"
        );
    }
    client.change(uri, 3, json!([{"text":"fn main():\n    std.math."}]));
    let math = client.at("textDocument/completion", uri, 1, 13);
    assert!(
        math.as_array().unwrap().iter().any(|v| v["label"] == "gcd"),
        "{math}"
    );
    client.finish();
}

#[test]
fn changes_in_an_open_module_invalidate_the_importer() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp-open-documents");
    let main = Url::from_file_path(dir.join("main.vl")).unwrap();
    let lib = Url::from_file_path(dir.join("data.vl")).unwrap();
    let mut client = Session::new(json!({"debounceMs":10}));
    client.open(lib.as_str(), "pub fn number() -> Int:\n    return 42\n");
    assert_eq!(client.diagnostics(lib.as_str(), Some(1)), json!([]));
    client.open(
        main.as_str(),
        "mod data\nfn main():\n    let n: Int = data.number()\n    print(n)\n",
    );
    assert_eq!(client.diagnostics(main.as_str(), Some(1)), json!([]));
    let target = client.at("textDocument/definition", main.as_str(), 2, 24);
    assert_eq!(target["uri"], lib.as_str(), "{target}");
    client.change(
        lib.as_str(),
        2,
        json!([{"text":"pub fn number() -> String:\n    return \"42\"\n"}]),
    );
    let err = client.diagnostics(main.as_str(), Some(1));
    assert!(
        err[0]["message"]
            .as_str()
            .unwrap()
            .contains("Type mismatch"),
        "{err}"
    );
    assert_eq!(err[0]["range"]["start"]["line"], 2);
    client.finish();
}

fn formatting(uri: &str) -> Value {
    json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}})
}

#[test]
fn formatting_uses_the_buffer_and_reports_an_invalid_formatter() {
    let uri = "untitled:format.vl";
    let mut client = Session::new(json!({}));
    client.open(uri, "fn main( ):\n  print(1+2)\n");
    let edits = client.request("textDocument/formatting", formatting(uri));
    assert_eq!(edits[0]["newText"], "fn main():\n    print(1 + 2)\n");
    assert_eq!(edits[0]["range"]["end"], json!({"line":2,"character":0}));
    client.change(uri, 2, json!([{"text":edits[0]["newText"]}]));
    assert_eq!(
        client.request("textDocument/formatting", formatting(uri)),
        json!([])
    );
    client.finish();
    let mut broken = Session::new(json!({"formatterPath":"no-such-velo-executable-451"}));
    broken.open(uri, "fn main():\n    print(1)\n");
    let failure = broken.response("textDocument/formatting", formatting(uri));
    assert!(
        failure["error"]["message"]
            .as_str()
            .unwrap()
            .contains("velo fmt"),
        "{failure}"
    );
    broken.finish();
}

#[test]
fn manifest_dependency_definition_is_resolved_without_creating_a_lock() {
    use std::fs;
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(base).unwrap();
    let base = base.canonicalize().unwrap();
    let dir = base.join(format!("lsp-project-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("local/src")).unwrap();
    fs::write(
        dir.join("velo.toml"),
        "[package]\nname='demo'\nversion='1'\n[dependencies]\nutils={path='local'}\n",
    )
    .unwrap();
    fs::write(
        dir.join("local/velo.toml"),
        "[package]\nname='utils'\nversion='1'\n",
    )
    .unwrap();
    let lib = dir.join("local/src/lib.vl");
    fs::write(
        &lib,
        "### Documentation from a local package\npub fn answer() -> Int:\n    return 42\n",
    )
    .unwrap();
    let file = dir.join("src/main.vl");
    fs::write(&file, "### old contents\n").unwrap();
    let uri = Url::from_file_path(&file).unwrap();
    let mut client = Session::new(json!({}));
    client.open(
        uri.as_str(),
        "from utils import answer\nfn main():\n    print(answer())\n",
    );
    assert_eq!(client.diagnostics(uri.as_str(), Some(1)), json!([]));
    let target = client.at("textDocument/definition", uri.as_str(), 2, 12);
    assert_eq!(target["uri"], Url::from_file_path(&lib).unwrap().as_str());
    assert_eq!(target["range"]["start"]["line"], 1);
    let hover = client.at("textDocument/hover", uri.as_str(), 2, 12);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Documentation from a local package")
    );
    client.finish();
    assert_eq!(fs::read_to_string(file).unwrap(), "### old contents\n");
    assert!(!dir.join("velo.lock").exists() && !dir.join(".velo").exists());
    assert_eq!(dir.canonicalize().unwrap().parent(), Some(base.as_path()));
    fs::remove_dir_all(dir).unwrap();
}

fn stage18(relative: &str) -> (Url, String) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/stage18")
        .join(relative)
        .canonicalize()
        .unwrap();
    (
        Url::from_file_path(&file).unwrap(),
        std::fs::read_to_string(file).unwrap(),
    )
}

#[test]
fn headers_navigate_both_ways_and_complete_unfinished_paths() {
    let (main, source) = stage18("src/main.vl");
    let (header, declarations) = stage18("include/geometry.vlh");
    let (module, implementation) = stage18("src/geometry.vl");
    let mut client = Session::new(json!({"debounceMs": 0}));
    client.open(main.as_str(), &source);
    assert_eq!(client.diagnostics(main.as_str(), Some(1)), json!([]));
    let calls = [
        ("textDocument/declaration", &header, 4),
        ("textDocument/implementation", &module, 6),
    ];
    for (query, file, line) in calls {
        let jump = client.at(query, main.as_str(), 17, 20);
        assert_eq!(jump["uri"], file.as_str(), "{jump}");
        assert_eq!(jump["range"]["start"], json!({"line":line,"character":3}));
    }
    client.open(header.as_str(), &declarations);
    assert_eq!(client.diagnostics(header.as_str(), Some(1)), json!([]));
    let to_body = client.at("textDocument/implementation", header.as_str(), 4, 5);
    assert_eq!(to_body["uri"], module.as_str(), "{to_body}");
    client.open(module.as_str(), &implementation);
    assert_eq!(client.diagnostics(module.as_str(), Some(1)), json!([]));
    let to_decl = client.at("textDocument/declaration", module.as_str(), 6, 5);
    assert_eq!(to_decl["uri"], header.as_str(), "{to_decl}");
    for (version, text, closer) in [
        (2, "include <geo", ">"),
        (3, "include \"../include/geo", "\""),
    ] {
        client.change(main.as_str(), version, json!([{"text":text}]));
        let end = text.len() as u32;
        let items = client.at("textDocument/completion", main.as_str(), 0, end);
        let edit = &items[0]["textEdit"];
        assert_eq!(edit["newText"], format!("geometry.vlh{closer}"), "{items}");
        assert_eq!(edit["range"]["start"]["character"], end - 3);
        assert_eq!(edit["range"]["end"]["character"], end);
    }
    client.finish();
}

#[test]
fn semantic_previews_follow_unsaved_edits_and_requested_range() {
    let (file, source) = stage18("src/main.vl");
    let uri = file.as_str();
    let mut client = Session::new(json!({"debounceMs": 0}));
    client.open(uri, &source);
    assert_eq!(client.diagnostics(uri, Some(1)), json!([]));
    let hints = |client: &mut Session, start: u32, end: u32| {
        client.request(
            "textDocument/inlayHint",
            json!({
                "textDocument":{"uri":uri},
                "range":{"start":{"line":start,"character":0},"end":{"line":end,"character":0}}
            }),
        )
    };
    let results = hints(&mut client, 0, 19);
    let entries = results.as_array().unwrap();
    for (line, label) in [
        (2, " = 3"),
        (13, ": Point"),
        (14, ": Batch[Int, 3]"),
        (16, " = 9"),
        (17, ": Int"),
    ] {
        assert!(
            entries
                .iter()
                .any(|h| h["position"]["line"] == line && h["label"] == label),
            "{results}"
        );
    }
    assert!(entries.iter().all(|h| h.get("textEdits").is_none()));
    let point = client.at("textDocument/hover", uri, 13, 10);
    for text in ["sizeof(Point) = 16", "alignof(Point) = 8"] {
        assert!(
            point["contents"]["value"].as_str().unwrap().contains(text),
            "{point}"
        );
    }
    let inline = client.at("textDocument/hover", uri, 6, 4);
    assert!(
        inline["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("@inline(always)"),
        "{inline}"
    );
    client.change(
        uri,
        2,
        json!([{
            "range":{"start":{"line":16,"character":22},"end":{"line":16,"character":23}},
            "text":"7"
        }]),
    );
    assert_eq!(client.diagnostics(uri, Some(2)), json!([]));
    let results = hints(&mut client, 16, 17);
    assert_eq!(results.as_array().unwrap().len(), 1, "{results}");
    assert_eq!(results[0]["label"], " = 49");
    client.finish();
    assert_eq!(stage18("src/main.vl").1, source);
}

#[test]
fn unsaved_header_edit_refreshes_hints_in_the_importer() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp-hints-refresh");
    let main = Url::from_file_path(dir.join("main.vl")).unwrap();
    let header = Url::from_file_path(dir.join("values.vlh")).unwrap();
    let mut client = Session::with_refresh(json!({"debounceMs": 25}), true);
    client.open(header.as_str(), "const N: Int = 5\n");
    assert_eq!(client.diagnostics(header.as_str(), Some(1)), json!([]));
    client.open(main.as_str(), "include \"values.vlh\"\nfn main():\n    let result = comptime:\n        return N * N\n    print(result)\n");
    assert_eq!(client.diagnostics(main.as_str(), Some(1)), json!([]));
    let hint = |c: &mut Session| {
        c.request(
            "textDocument/inlayHint",
            json!({
                "textDocument":{"uri":main},
                "range":{"start":{"line":3,"character":0},"end":{"line":4,"character":0}}
            }),
        )[0]["label"]
            .clone()
    };
    assert_eq!(hint(&mut client), " = 25");
    client.change(header.as_str(), 2, json!([{"text":"const N: Int = 7\n"}]));
    let refresh = client.take(|m| m["method"] == "workspace/inlayHint/refresh");
    client.send(json!({"jsonrpc":"2.0","id":refresh["id"],"result":null}));
    assert_eq!(hint(&mut client), " = 49");
    client.finish();
}

#[test]
fn watched_header_and_manifest_changes_update_existing_documents() {
    use std::fs;
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(base).unwrap();
    let dir = base
        .canonicalize()
        .unwrap()
        .join(format!("lsp-watch-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("a")).unwrap();
    fs::create_dir(dir.join("b")).unwrap();
    let manifest = dir.join("velo.toml");
    let config = |search: &str| {
        fs::write(&manifest, format!("[package]\nname='watch'\nversion='1'\nentry='main.vl'\n[build]\ninclude_dirs=['{search}']\n")).unwrap();
    };
    let url = |path: &Path| Url::from_file_path(path).unwrap();
    config("a");
    let first = dir.join("a/value.vlh");
    let second = dir.join("b/value.vlh");
    fs::write(&first, "const N: Int = 12\n").unwrap();
    fs::write(&second, "const N: Int = 99\n").unwrap();
    let main = url(&dir.join("main.vl"));
    let mut client = Session::new(json!({"debounceMs":0}));
    client.open(
        main.as_str(),
        "include <value.vlh>\nfn main():\n    let k: Int = N\n    print(k)\n",
    );
    assert_eq!(client.diagnostics(main.as_str(), Some(1)), json!([]));
    let definition =
        |c: &mut Session| c.at("textDocument/definition", main.as_str(), 0, 11)["uri"].clone();
    assert_eq!(definition(&mut client), url(&first).as_str());
    let notify = |c: &mut Session, path: &Path| {
        let event = json!({"uri":url(path),"type":2});
        c.notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes":[event,event]}),
        );
        c.diagnostics(main.as_str(), Some(1))
    };
    fs::write(&first, "const N: Bool = true\n").unwrap();
    let errors = notify(&mut client, &first);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("Type mismatch"),
        "{errors}"
    );
    config("b");
    assert_eq!(notify(&mut client, &manifest), json!([]));
    assert_eq!(definition(&mut client), url(&second).as_str());
    client.finish();
    fs::remove_file(first).unwrap();
    fs::remove_file(second).unwrap();
    fs::remove_file(manifest).unwrap();
    fs::remove_dir(dir.join("a")).unwrap();
    fs::remove_dir(dir.join("b")).unwrap();
    fs::remove_dir(dir).unwrap();
}
