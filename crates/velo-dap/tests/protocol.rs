//! End-to-end tests of the stdio adapter and native Velo program. No sibling
//! CLI installation is required when running just cargo test -p velo-dap.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use velo_ir::{OptLevel, SourcePoint};

struct Client {
    child: Child,
    packets: Receiver<Value>,
    seq: u32,
    events: Vec<Value>,
    source: PathBuf,
    dir: PathBuf,
}
impl Drop for Client {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Client {
    fn launch(tag: &str, source: &str, entry: bool) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("dap {tag} {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("例子.vl");
        fs::write(&path, source).unwrap();
        let ast = velo_parser::parse(source)
            .unwrap_or_else(|d| panic!("{}", d.render("例子.vl", source)));
        let analysis = velo_sema::analyze(&ast);
        let program = velo_ir::lower_debug(&analysis, "main", &|byte| {
            let prefix = &source[..byte];
            SourcePoint {
                path: path.to_string_lossy().into_owned(),
                line: prefix.matches('\n').count() as u32 + 1,
                column: prefix.rsplit('\n').next().unwrap().chars().count() as u32 + 1,
            }
        })
        .unwrap_or_else(|d| panic!("{}", d.render("例子.vl", source)));
        let exe = dir.join(format!("test{}", std::env::consts::EXE_SUFFIX));
        velo_codegen::build_aot(&program, OptLevel::O0, &exe).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_velo-dap"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = BufReader::new(child.stdout.take().unwrap());
        let (tx, packets) = mpsc::channel();
        thread::spawn(move || {
            let mut seq = 0;
            loop {
                let mut line = String::new();
                if input.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let n = line
                    .trim()
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .parse()
                    .unwrap();
                line.clear();
                input.read_line(&mut line).unwrap();
                assert_eq!(line, "\r\n");
                let mut bytes = vec![0; n];
                input.read_exact(&mut bytes).unwrap();
                let packet: Value = serde_json::from_slice(&bytes).unwrap();
                seq += 1;
                assert_eq!(packet["seq"], seq);
                if tx.send(packet).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            packets,
            seq: 0,
            events: Vec::new(),
            dir,
            source: path,
        };
        let caps = client.request(
            "initialize",
            json!({"adapterID":"velo","linesStartAt1":true}),
        );
        assert_eq!(caps["supportsConditionalBreakpoints"], true);
        client.event("initialized");
        client.request("launch", json!({"program":exe,"stopOnEntry":entry}));
        client
    }
    fn packet(&self) -> Value {
        self.packets
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|e| panic!("DAP {e:?}, events: {:?}", self.events))
    }
    fn call(&mut self, cmd: &str, args: Value) -> Value {
        self.seq += 1;
        let bytes = serde_json::to_vec(
            &json!({"type":"request","seq":self.seq,"command":cmd,"arguments":args}),
        )
        .unwrap();
        let stdin = self.child.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
        stdin.write_all(&bytes).unwrap();
        stdin.flush().unwrap();
        loop {
            let packet = self.packet();
            if packet["type"] == "response" {
                assert_eq!(packet["request_seq"], self.seq);
                assert_eq!(packet["command"], cmd);
                return packet;
            }
            self.events.push(packet);
        }
    }
    fn request(&mut self, cmd: &str, args: Value) -> Value {
        let res = self.call(cmd, args);
        assert_eq!(res["success"], true, "{res}");
        res["body"].clone()
    }
    fn event(&mut self, name: &str) -> Value {
        loop {
            if let Some(index) = self.events.iter().position(|e| e["event"] == name) {
                return self.events.remove(index)["body"].clone();
            }
            let packet = self.packet();
            if packet["event"] == "terminated" && name == "stopped" {
                panic!("Program exited prematurely. Events {:?}", self.events);
            }
            self.events.push(packet)
        }
    }
    fn stop(&mut self, reason: &str, line: u32) -> Value {
        let info = self.event("stopped");
        assert_eq!(info["reason"], reason, "{info}");
        assert_eq!(info["threadId"], 1);
        assert!(info["description"].is_null(), "{info}");
        let stack = self.request("stackTrace", json!({"threadId":1}));
        let frames = &stack["stackFrames"];
        assert_eq!(frames[0]["line"], line, "{frames}");
        assert_eq!(frames[0]["source"]["name"], "例子.vl");
        frames.clone()
    }
    fn vars(&mut self, id: &Value) -> Value {
        self.request("variables", json!({"variablesReference":id}))["variables"].clone()
    }
    fn locals(&mut self, frame: &Value) -> Value {
        let scope = self.request("scopes", json!({"frameId":frame["id"]}));
        self.vars(&scope["scopes"][0]["variablesReference"])
    }
}
fn get<'a>(vars: &'a Value, name: &str) -> &'a Value {
    vars.as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("Missing {name} in {vars}"))
}

#[test]
fn conditional_breakpoint_scopes_variables_steps_and_exit() {
    let src = r#"struct Pair:
    key: Int
    score: Float
fn add(x: Int) -> Int:
    let y = x + 5
    return y
fn main():
    let p = Pair(7, 1.25)
    let xs = [10, 20, 30]
    let m = {"foo": 2}
    let label = "你好"
    var i = 0
    while i < 3:
        let y = add(i)
        i = i + 1
    print(i)
"#;
    let mut c = Client::launch("conditions", src, false);
    let src = json!({"path":c.source});
    let thread = json!({"threadId":1});
    let points = c.request(
        "setBreakpoints",
        json!({"source":src,"breakpoints":[
        {"line":14,"condition":"i == 1 and p.key == 7 and xs.len() == 3 and m[\"foo\"] == 2"},
        {"line":99},{"line":15,"condition":"print(1)"}]}),
    );
    assert_eq!(points["breakpoints"][0]["verified"], true, "{points}");
    assert_eq!(points["breakpoints"][1]["verified"], false);
    assert_eq!(points["breakpoints"][2]["verified"], false);
    assert_eq!(c.call("next", thread.clone())["success"], false);
    c.request("configurationDone", json!({}));
    let frames = c.stop("breakpoint", 14);
    assert_eq!(frames.as_array().unwrap().len(), 1);
    let vars = c.locals(&frames[0]);
    assert_eq!(get(&vars, "i")["value"], "1");
    assert_eq!(get(&vars, "label")["value"], "\"你好\"");
    let fields = c.vars(&get(&vars, "p")["variablesReference"]);
    assert_eq!(get(&fields, "key")["value"], "7");
    assert_eq!(get(&fields, "score")["value"], "1.25");
    let xs = get(&vars, "xs");
    assert!(xs["value"].as_str().unwrap().contains("len=3"));
    let xs_ref = &xs["variablesReference"];
    let page = c.request(
        "variables",
        json!({"variablesReference":xs_ref,"start":1,"count":1,"filter":"indexed"}),
    );
    assert_eq!(page["variables"][0]["value"], "20");
    let m = get(&vars, "m");
    assert!(m["value"].as_str().unwrap().contains("len=1"));
    assert_eq!(
        get(&c.vars(&m["variablesReference"]), "\"foo\"")["value"],
        "2"
    );
    let watch = c.request("evaluate", json!({"expression":"p.score + xs[2]"}));
    assert_eq!(watch["result"], "31.25");
    c.request("stepIn", thread.clone());
    let frames = c.stop("step", 5);
    assert_eq!(frames.as_array().unwrap().len(), 2);
    assert_eq!(frames[0]["name"], "add");
    assert_eq!(frames[1]["name"], "main");
    assert_eq!(frames[1]["line"], 14);
    assert_eq!(get(&c.locals(&frames[1]), "i")["value"], "1");
    assert_eq!(get(&c.locals(&frames[0]), "x")["value"], "1");
    assert_eq!(
        c.call("variables", json!({"variablesReference":xs_ref}))["success"],
        false
    );
    c.request("next", thread.clone());
    let frames = c.stop("step", 6);
    assert_eq!(get(&c.locals(&frames[0]), "y")["value"], "6");
    c.request("stepOut", thread.clone());
    c.stop("step", 15);
    c.request("next", thread.clone());
    c.stop("step", 13);
    c.request("next", thread.clone());
    c.stop("step", 14); // A false condition must not suppress stepping.
    c.request("next", thread.clone());
    c.stop("step", 15);
    c.request("setBreakpoints", json!({"source":src,"breakpoints":[]}));
    c.request("continue", thread);
    assert_eq!(c.event("exited")["exitCode"], 0);
    assert_eq!(c.event("output")["output"].as_str().unwrap().trim(), "3");
    c.event("terminated");
    c.request("disconnect", json!({}));
}

#[test]
fn pause_while_running_then_terminate() {
    let mut c = Client::launch(
        "pause",
        "fn main():\n    var i = 0\n    loop:\n        i = i + 1\n",
        true,
    );
    c.request("configurationDone", json!({}));
    c.stop("entry", 2);
    c.request("continue", json!({"threadId":1}));
    c.request("pause", json!({"threadId":1}));
    assert_eq!(c.event("stopped")["reason"], "pause");
    c.request("terminate", json!({}));
    c.event("terminated");
    c.request("disconnect", json!({}));
}
