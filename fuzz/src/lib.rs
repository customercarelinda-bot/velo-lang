//! Shared deterministic program generation and bounded compiler execution.
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub mod differential;
pub mod programs;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}
pub fn run(cmd: &mut Command, dir: &Path, timeout: Duration) -> Result<Run> {
    let stdout = dir.join("stdout");
    let stderr = dir.join("stderr");
    let mut child = cmd
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(fs::File::create(&stdout)?)
        .stderr(fs::File::create(&stderr)?)
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            child.wait()?;
            return Err(format!("timeout after {} ms: {cmd:?}", timeout.as_millis()).into());
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let stderr = String::from_utf8_lossy(&fs::read(stderr)?).into_owned();
    Ok(Run {
        code: status.code(),
        stdout: fs::read(stdout)?,
        stderr,
    })
}
