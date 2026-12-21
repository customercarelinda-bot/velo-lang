//! Cooperative native source debugger. Only the thread entering the program
//! owns the connection. The adapter can request execution changes, never a
//! memory address. All live reads happen synchronously on the debuggee thread.
mod values;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    env,
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{
        OnceLock,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::Duration,
};

fn canonical(path: &str) -> String {
    if cfg!(windows) {
        path.trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .to_lowercase()
    } else {
        path.to_owned()
    }
}

struct Site {
    line: u64,
    file: String,
    meta: Value,
}

#[derive(Default)]
struct Plan {
    mode: String,
    depth: usize,
    pause: bool,
    breakpoints: HashSet<(String, u64)>,
}
impl Plan {
    fn update(&mut self, msg: &Value, depth: usize) -> bool {
        if let Some(points) = msg["breakpoints"].as_array() {
            self.breakpoints = points
                .iter()
                .filter_map(|p| Some((canonical(p["path"].as_str()?), p["line"].as_u64()?)))
                .collect();
        }
        match msg["cmd"].as_str() {
            Some("run") => {
                let mode = msg["mode"].as_str().unwrap_or("continue");
                if mode != "resume" {
                    self.mode = mode.to_owned();
                    self.depth = depth;
                }
                self.pause = false;
                true
            }
            Some("pause") => {
                self.pause = true;
                false
            }
            Some("terminate") => std::process::exit(0),
            _ => false,
        }
    }

    fn step(&self, depth: usize) -> Option<&'static str> {
        match self.mode.as_str() {
            "entry" => Some("entry"),
            "stepIn" => Some("step"),
            "next" if depth <= self.depth => Some("step"),
            "stepOut" if depth < self.depth => Some("step"),
            _ => None,
        }
    }
}

struct Session {
    output: TcpStream,
    commands: Receiver<Value>,
    frames: Vec<Value>,
    sites: HashMap<usize, Site>,
    plan: Plan,
}
impl Session {
    fn connect() -> Option<Self> {
        let addr = env::var("VELO_DEBUG_ADDR")
            .ok()?
            .parse::<SocketAddr>()
            .ok()?;
        let token = env::var("VELO_DEBUG_TOKEN").ok()?;
        if !addr.ip().is_loopback() || token.is_empty() {
            return None;
        }
        let output = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).ok()?;
        output.set_nodelay(true).ok()?;
        let mut input = BufReader::new(output.try_clone().ok()?);
        let (tx, commands) = mpsc::sync_channel(32);
        thread::Builder::new()
            .name("velo-debug-control".into())
            .spawn(move || {
                loop {
                    let mut line = String::new();
                    if input
                        .by_ref()
                        .take(1024 * 1024)
                        .read_line(&mut line)
                        .is_err()
                        || !line.ends_with('\n')
                    {
                        break;
                    }
                    let Ok(msg) = serde_json::from_str(&line) else {
                        break;
                    };
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        let mut s = Self {
            output,
            commands,
            frames: vec![],
            sites: HashMap::new(),
            plan: Plan::default(),
        };
        writeln!(s.output, "{}", json!({"event":"hello","token":token})).ok()?;
        s.wait().ok()?;
        Some(s)
    }

    fn wait(&mut self) -> io::Result<()> {
        loop {
            let msg = self
                .commands
                .recv()
                .map_err(|_| io::ErrorKind::UnexpectedEof)?;
            if self.plan.update(&msg, self.frames.len()) {
                return Ok(());
            }
        }
    }

    // SAFETY: metadata and the shadow area are emitted together by lower_debug.
    unsafe fn point(&mut self, bytes: &[u8], slots: *const i64) -> io::Result<()> {
        let depth = self.frames.len();
        loop {
            match self.commands.try_recv() {
                Ok(msg) => {
                    self.plan.update(&msg, depth);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(io::ErrorKind::UnexpectedEof.into()),
            }
        }
        let key = bytes.as_ptr() as usize;
        let site = match self.sites.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let meta: Value = serde_json::from_slice(bytes)?;
                let loc = &meta["location"];
                e.insert(Site {
                    file: canonical(loc["path"].as_str().unwrap_or_default()),
                    line: loc["line"].as_u64().unwrap_or_default(),
                    meta,
                })
            }
        };
        let Some(frame) = self.frames.last_mut() else {
            return Ok(());
        };
        let step = self.plan.step(depth);
        let reason = if self.plan.pause {
            Some("pause")
        } else if self
            .plan
            .breakpoints
            .iter()
            .any(|(file, line)| *line == site.line && *file == site.file)
        {
            Some("breakpoint")
        } else {
            step
        };
        // A caller can transfer or destroy an object as it enters a callee.
        // Preserve owned display data at potential calls, never stack pointers.
        if reason.is_some() || site.meta["may_call"] == true {
            *frame = unsafe { values::snapshot(&site.meta, slots) };
        }
        let Some(reason) = reason else { return Ok(()) };
        self.plan.pause = false;
        let frames: Vec<_> = self.frames.iter().rev().filter(|f| !f.is_null()).collect();
        let event =
            json!({"event":"stopped","reason":reason,"step":step.is_some(),"frames":frames});
        serde_json::to_writer(&mut self.output, &event)?;
        self.output.write_all(b"\n")?;
        self.wait()
    }
}

thread_local! { static DEBUG:RefCell<Option<Session>>=RefCell::new(Session::connect()); }

fn with_session(f: impl FnOnce(&mut Session) -> io::Result<()>) {
    static OWNER: OnceLock<Option<thread::ThreadId>> = OnceLock::new();
    let owner =
        OWNER.get_or_init(|| env::var_os("VELO_DEBUG_ADDR").map(|_| thread::current().id()));
    if owner.is_none() || *owner != Some(thread::current().id()) {
        return;
    }
    // A disconnected client should not change the program's Velo error state.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = DEBUG.try_with(|state| {
            let mut guard = state.borrow_mut();
            if let Some(s) = guard.as_mut() {
                if f(s).is_err() {
                    *guard = None;
                }
            }
        });
    }));
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_debug_enter() {
    with_session(|s| {
        s.frames.push(Value::Null);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_debug_exit() {
    with_session(|s| {
        s.frames.pop();
        Ok(())
    });
}

/// # Safety
/// The metadata must be immutable for the duration of this process and must
/// describe the initialized words and live, readable values at this statement.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_debug_point(meta: *const u8, len: usize, slots: *const i64) {
    with_session(|s| unsafe { s.point(std::slice::from_raw_parts(meta, len), slots) });
}
