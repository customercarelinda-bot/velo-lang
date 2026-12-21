//! Launch the native program directly. A private loopback control channel
//! transports stopped snapshots independently of the program's own output.
use crate::{Message, Sender, source::Client};
use serde_json::Value;
use std::{
    env, fs,
    hash::{BuildHasher, RandomState},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Debuggee {
    child: Child,
    control: Option<TcpStream>,
    // Must outlive the process so Windows can release the executable.
    _scratch: Option<Scratch>,
}
impl Drop for Debuggee {
    fn drop(&mut self) {
        if let Some(c) = self.control.take() {
            let _ = c.shutdown(Shutdown::Both);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn nonce() -> String {
    let random = RandomState::new();
    format!(
        "{:016x}{:016x}",
        random.hash_one(0u64),
        random.hash_one(1u64)
    )
}

fn compile(input: &Path, args: &Value, client: &Client) -> Result<(PathBuf, Scratch), String> {
    let dir = env::temp_dir().join(format!("velo-dap-{}", nonce()));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let scratch = Scratch(dir);
    let exe = scratch
        .0
        .join(format!("program{}", env::consts::EXE_SUFFIX));
    let compiler = if let Some(path) = args["veloPath"].as_str().filter(|p| !p.is_empty()) {
        PathBuf::from(path)
    } else {
        let sibling = env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(format!("velo{}", env::consts::EXE_SUFFIX));
        if sibling.is_file() {
            sibling
        } else {
            PathBuf::from("velo")
        }
    };
    let build = Command::new(&compiler)
        .current_dir(&client.cwd)
        .args(["build", "-g", "-O0", "--color", "never"])
        .arg(input)
        .arg("-o")
        .arg(&exe)
        .output()
        .map_err(|e| {
            format!(
                "Cannot run {} ({e}). Set veloPath to the Velo compiler.",
                compiler.display()
            )
        })?;
    if !build.status.success() {
        return Err(format!(
            "Velo build failed\n{}{}",
            String::from_utf8_lossy(&build.stderr),
            String::from_utf8_lossy(&build.stdout)
        ));
    }
    Ok((exe, scratch))
}

fn relay(pipe: impl Read + Send + 'static, category: &'static str, tx: Sender) {
    thread::spawn(move || {
        let mut input = BufReader::new(pipe);
        let mut line = Vec::new();
        loop {
            line.clear();
            match input.by_ref().take(64 * 1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx
                        .send(Message::Output(
                            category,
                            String::from_utf8_lossy(&line).into_owned(),
                        ))
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Message::PipeClosed);
    });
}

// Only the launched process receives this token. Reject unrelated local
// connections before parsing any snapshot or sending debugger commands.
fn hello(stream: TcpStream, token: &str) -> io::Result<BufReader<TcpStream>> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut input = BufReader::new(stream);
    let mut line = String::new();
    input.by_ref().take(1024).read_line(&mut line)?;
    let hello: Value = serde_json::from_str(&line)?;
    if !line.ends_with('\n') || hello["event"] != "hello" || hello["token"] != token {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Bad debug handshake",
        ));
    }
    input.get_ref().set_read_timeout(None)?;
    Ok(input)
}

fn receive(mut input: BufReader<TcpStream>, tx: Sender) {
    thread::spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            if !matches!(input.by_ref().take(64*1024*1024).read_line(&mut line),Ok(n) if n>0) {
                break;
            }
            let message = match serde_json::from_str(&line) {
                Ok(stop) => Message::Stopped(stop),
                Err(e) => Message::Error(format!("Invalid debug snapshot ({e})")),
            };
            if tx.send(message).is_err() {
                break;
            }
        }
    });
}

impl Debuggee {
    pub fn launch(args: &Value, client: &mut Client, tx: &Sender) -> Result<Self, String> {
        let path = args["program"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Expected launch.program")?;
        if let Some(cwd) = args["cwd"].as_str() {
            client.cwd = client.path(cwd)?;
        }
        let file = client.path(path)?;
        if !file.exists() {
            return Err(format!("Missing program {}", file.display()));
        }
        let (exe, scratch) = if file.is_dir()
            || file
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("vl"))
        {
            let (exe, temp) = compile(&file, args, client)?;
            (exe, Some(temp))
        } else {
            (file, None)
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let token = nonce();
        let mut cmd = Command::new(&exe);
        if let Some(args) = args["args"].as_array() {
            for arg in args {
                cmd.arg(arg.as_str().ok_or("Expected string program arguments")?);
            }
        }
        if let Some(env) = args["env"].as_object() {
            for (key, value) in env {
                if value.is_null() {
                    cmd.env_remove(key);
                } else {
                    cmd.env(
                        key,
                        value.as_str().ok_or("Expected string environment values")?,
                    );
                }
            }
        }
        let stdin = if let Some(path) = args["stdinFile"].as_str() {
            Stdio::from(fs::File::open(client.path(path)?).map_err(|e| e.to_string())?)
        } else {
            Stdio::null()
        };
        let mut child = cmd
            .current_dir(&client.cwd)
            .env(
                "VELO_DEBUG_ADDR",
                listener
                    .local_addr()
                    .map_err(|e| e.to_string())?
                    .to_string(),
            )
            .env("VELO_DEBUG_TOKEN", &token)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start {} ({e})", exe.display()))?;
        relay(child.stdout.take().unwrap(), "stdout", tx.clone());
        relay(child.stderr.take().unwrap(), "stderr", tx.clone());
        let mut process = Self {
            child,
            control: None,
            _scratch: scratch,
        };
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Ok(input) = hello(stream, &token) {
                        process.control =
                            Some(input.get_ref().try_clone().map_err(|e| e.to_string())?);
                        receive(input, tx.clone());
                        return Ok(process);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => return Err(e.to_string()),
            }
            if process.exited()?.is_some() {
                break;
            }
        }
        Err("Debug runtime did not connect. Rebuild the executable with velo build -g -O0.".into())
    }
    pub fn id(&self) -> u32 {
        self.child.id()
    }
    pub fn exited(&mut self) -> Result<Option<i32>, String> {
        self.child
            .try_wait()
            .map(|s| s.map(|s| s.code().unwrap_or(-1)))
            .map_err(|e| e.to_string())
    }
    pub fn send(&mut self, command: Value) -> Result<(), String> {
        let stream = self.control.as_mut().ok_or("No debug connection")?;
        let mut bytes = serde_json::to_vec(&command).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        stream.write_all(&bytes).map_err(|e| e.to_string())
    }
}
