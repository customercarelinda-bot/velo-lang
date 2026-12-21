//! Single-session, stdio DAP adapter. The runtime cooperates at source
//! statements in native debug builds. It never reads debugger requests
//! from the program's stdin.
mod eval;
mod inspect;
mod process;
mod source;
mod wire;

use inspect::Stop;
use process::Debuggee;
use serde_json::{Value, json};
use source::{Client, Points};
use std::{io, sync::mpsc, thread, time::Duration};
use wire::Output;

type Sender = mpsc::SyncSender<Message>;
enum Message {
    Request(Value),
    Closed,
    Stopped(Stop),
    Error(String),
    Output(&'static str, String),
    PipeClosed,
}

#[derive(Default)]
enum State {
    #[default]
    New,
    Initialized,
    Configuring,
    Running,
    Paused(Stop),
    Ended,
}

#[derive(Default)]
struct Session {
    state: State,
    client: Client,
    configured: bool,
    entry: bool,
    process: Option<Debuggee>,
    pipes: usize,
    points: Points,
    next_reference: u32,
    events: Vec<(&'static str, Value)>,
}

impl Session {
    fn runtime(&mut self, message: Value) -> Result<(), String> {
        self.process
            .as_mut()
            .ok_or("No active debuggee")?
            .send(message)
    }
    fn run(&mut self, mode: &str) -> Result<(), String> {
        self.runtime(json!({"cmd":"run","mode":mode,"breakpoints":self.points.locations()}))?;
        self.state = State::Running;
        Ok(())
    }
    fn start(&mut self) -> Result<(), String> {
        if self.configured && matches!(self.state, State::Configuring) {
            self.run(if self.entry { "entry" } else { "continue" })?;
        }
        Ok(())
    }
    fn request(&mut self, req: &Value, tx: &Sender) -> Result<Value, String> {
        if req["type"] != "request" {
            return Err("Expected a DAP request".into());
        }
        let cmd = req["command"].as_str().ok_or("Expected command")?;
        let args = &req["arguments"];
        if cmd == "disconnect" || cmd == "terminate" {
            if self.process.is_some() {
                let _ = self.runtime(json!({"cmd":"terminate"}));
            }
            self.finish(None);
            return Ok(json!({}));
        }
        if matches!(self.state, State::New) {
            if cmd != "initialize" {
                return Err("Initialize the debugger first".into());
            }
            self.client = Client::new(args);
            self.state = State::Initialized;
            self.events.push(("initialized", json!({})));
            return Ok(json!({
                "supportsConfigurationDoneRequest":true,
                "supportsConditionalBreakpoints":true,
                "supportsEvaluateForHovers":true,
                "supportsTerminateRequest":true,
                "exceptionBreakpointFilters":[]
            }));
        }
        if matches!(self.state, State::Ended) {
            return Err("Debug session has ended".into());
        }
        if args["threadId"].as_u64().is_some_and(|t| t != 1) {
            return Err("Unknown thread".into());
        }
        match cmd {
            "launch" if matches!(self.state, State::Initialized) => {
                let process = Debuggee::launch(args, &mut self.client, tx)?;
                self.entry = args["stopOnEntry"] == true;
                self.pipes = 2;
                self.events.push(("process",json!({"name":args["program"],"systemProcessId":process.id(),"isLocalProcess":true,"startMethod":"launch"})));
                self.process = Some(process);
                self.state = State::Configuring;
                self.start()?;
            }
            "configurationDone" if !self.configured => {
                self.configured = true;
                self.start()?;
            }
            "setBreakpoints" => {
                let reply = self.points.replace(&self.client, args)?;
                if matches!(self.state, State::Running) {
                    self.runtime(
                        json!({"cmd":"breakpoints","breakpoints":self.points.locations()}),
                    )?;
                }
                return Ok(reply);
            }
            "setExceptionBreakpoints" => return Ok(json!({"breakpoints":[]})),
            "threads" => return Ok(json!({"threads":[{"id":1,"name":"Velo main"}]})),
            "stackTrace" | "scopes" | "variables" | "evaluate" => {
                let State::Paused(stop) = &self.state else {
                    return Err("The program is not stopped".into());
                };
                return stop.request(cmd, args, &self.client);
            }
            "next" | "stepIn" | "stepOut" | "continue" => {
                if !matches!(self.state, State::Paused(_)) {
                    return Err("Cannot resume a running program".into());
                }
                self.run(cmd)?;
                if cmd == "continue" {
                    return Ok(json!({"allThreadsContinued":true}));
                }
            }
            "pause" if matches!(self.state, State::Running) => {
                self.runtime(json!({"cmd":"pause"}))?
            }
            _ => {
                return Err(format!(
                    "Unsupported request or invalid debugger state: {cmd}"
                ));
            }
        }
        Ok(json!({}))
    }

    fn stopped(&mut self, mut stop: Stop) -> Result<(), String> {
        if !matches!(self.state, State::Running) {
            return Ok(());
        }
        let top = stop
            .frames
            .first()
            .ok_or("Runtime returned an empty stack")?;
        let mut event = json!({"reason":stop.reason,"threadId":1,"allThreadsStopped":true});
        if stop.reason == "breakpoint" {
            let path = self.client.path(&top.path)?;
            let mut hits = Vec::new();
            for point in self.points.get(&path, top.line) {
                if let Some(expr) = &point.condition {
                    match eval::evaluate(expr, &top.variables).and_then(|v| v.condition()) {
                        Ok(false) => continue,
                        Ok(true) => {}
                        Err(e) => {
                            event["description"] =
                                json!(format!("Cannot evaluate breakpoint {}: {e}", point.id))
                        }
                    }
                }
                hits.push(point.id);
            }
            if hits.is_empty() {
                // A false condition must not consume a pending Next or StepOut.
                if !stop.step {
                    return self.runtime(json!({"cmd":"run","mode":"resume"}));
                }
                event["reason"] = json!("step");
            } else {
                event["hitBreakpointIds"] = json!(hits);
            }
        }
        stop.number(&mut self.next_reference);
        self.state = State::Paused(stop);
        self.events.push(("stopped", event));
        Ok(())
    }
    fn finish(&mut self, code: Option<i32>) {
        if matches!(self.state, State::Ended) {
            return;
        }
        self.process = None;
        self.state = State::Ended;
        if let Some(code) = code {
            self.events.push(("exited", json!({"exitCode":code})));
        }
        self.events.push(("terminated", json!({})));
    }
    fn poll(&mut self) -> Result<(), String> {
        if self.pipes == 0 {
            if let Some(p) = self.process.as_mut() {
                if let Some(code) = p.exited()? {
                    self.finish(Some(code));
                }
            }
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let mut out = Output::default();
    let mut session = Session::default();
    let (tx, rx) = mpsc::sync_channel(256);
    let input = tx.clone();
    thread::spawn(move || wire::input(input));
    loop {
        let result = match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(Message::Request(request)) => {
                let disconnect = request["command"] == "disconnect";
                out.respond(&request, session.request(&request, &tx))?;
                if disconnect {
                    for (name, body) in session.events.drain(..) {
                        out.event(name, body)?;
                    }
                    break;
                }
                Ok(())
            }
            Ok(Message::Output(category, output)) => {
                out.event("output", json!({"category":category,"output":output}))?;
                Ok(())
            }
            Ok(Message::PipeClosed) => {
                session.pipes = session.pipes.saturating_sub(1);
                Ok(())
            }
            Ok(Message::Stopped(stop)) => session.stopped(stop),
            Ok(Message::Error(e)) => Err(e),
            Ok(Message::Closed) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
        };
        if let Err(e) = result.and_then(|_| session.poll()) {
            out.event(
                "output",
                json!({"category":"stderr","output":format!("{e}\n")}),
            )?;
            session.finish(None);
        }
        for (name, body) in session.events.drain(..) {
            out.event(name, body)?;
        }
    }
    Ok(())
}
