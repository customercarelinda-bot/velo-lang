//! Windows execution and accounting. A suspended launch closes the race in
//! which a tool could start grandchildren before assignment to our job.
use super::Outcome;
use std::{
    io::{self, Read, Write},
    mem::size_of_val,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::{ChildExt, CommandExt},
    },
    process::{Child, Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread, WaitForSingleObject},
    },
};

const MAX_OUTPUT: usize = 4 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(12);
type Emit<'a> = dyn Fn(&str, bool) + 'a;

pub(super) enum Input {
    Closed,
    Live(Receiver<String>),
    Batch(String),
}

fn feed(mut stdin: impl Write, input: Input, finished: &AtomicBool) -> io::Result<()> {
    match input {
        Input::Closed => (),
        Input::Batch(text) => stdin.write_all(text.as_bytes())?,
        Input::Live(rx) => {
            while !finished.load(Ordering::Acquire) {
                match rx.recv_timeout(POLL) {
                    Ok(text) => stdin.write_all(text.as_bytes())?,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Capture(Mutex<Vec<u8>>);

impl Capture {
    fn read(&self, mut pipe: impl Read, overflow: &AtomicBool) -> io::Result<()> {
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = match pipe.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let mut buffer = self.0.lock().unwrap();
            let allowed = n.min(MAX_OUTPUT - buffer.len());
            buffer.extend_from_slice(&chunk[..allowed]);
            if allowed < n {
                overflow.store(true, Ordering::Release);
                // Keep draining until the main thread terminates the job.
            }
        }
    }

    // Split only at complete UTF-8 boundaries, even across small pipe writes.
    fn emit(&self, sent: &mut usize, done: bool, emit: &Emit<'_>, stderr: bool) {
        let buffer = self.0.lock().unwrap();
        let pending = &buffer[*sent..];
        if pending.is_empty() {
            return;
        }
        let mut n = pending.len();
        if !done {
            let mut offset = 0;
            while let Err(e) = std::str::from_utf8(&pending[offset..]) {
                offset += e.valid_up_to();
                match e.error_len() {
                    Some(bad) => offset += bad,
                    None => {
                        n = offset;
                        break;
                    }
                }
            }
        }
        if n != 0 {
            let text = String::from_utf8_lossy(&pending[..n]).into_owned();
            *sent += n;
            drop(buffer);
            emit(&text, stderr);
        }
    }

    fn into_text(self) -> String {
        let bytes = self.0.into_inner().unwrap();
        String::from_utf8(bytes)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
    }
}

fn win_error(action: &str) -> String {
    format!("{action}，{}", io::Error::last_os_error())
}

fn spawn(mut cmd: Command, pipe: bool) -> Result<(OwnedHandle, Child), String> {
    // SAFETY: the new job is private, non-inheritable and closed by OwnedHandle.
    let raw_job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw_job.is_null() {
        return Err(win_error("无法创建进程组"));
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw_job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the class, buffer type and size agree. Job lives through this call.
    if unsafe {
        SetInformationJobObject(
            raw_job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(win_error("无法设置进程组退出策略"));
    }
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .stdin(if pipe { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 {}，{e}", cmd.get_program().to_string_lossy()))?;
    // SAFETY: both handles belong to live objects in this scope.
    if unsafe { AssignProcessToJobObject(raw_job, child.as_raw_handle()) } == 0 {
        let msg = win_error("无法将程序加入进程组");
        let _ = child.kill();
        let _ = child.wait();
        return Err(msg);
    }
    Ok((job, child))
}

fn peak_kb(child: &Child) -> Result<u64, String> {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let bytes = size_of_val(&counters) as u32;
    counters.cb = bytes;
    // SAFETY: Child retains its process HANDLE after wait; the high water mark
    // is still available even for programs that finish before our first poll.
    if unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut counters, bytes) } == 0 {
        return Err(win_error("读取峰值工作集失败"));
    }
    Ok((counters.PeakWorkingSetSize as u64).div_ceil(1024))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum End {
    Exited,
    Timeout,
    Cancelled,
    OutputLimit,
}

pub(super) fn run(
    cmd: Command,
    cancelled: &AtomicBool,
    input: &mut Input,
    timeout: Option<Duration>,
    emit: &Emit<'_>,
) -> Result<Outcome, String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("任务已停止。".into());
    }
    let (job, mut child) = spawn(cmd, !matches!(input, Input::Closed))?;
    let input = std::mem::replace(input, Input::Closed);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let stdin = child.stdin.take();
    let overflow = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    let out = Capture::default();
    let err = Capture::default();
    let (mut pos, mut err_pos) = (0, 0);

    let (mut end, elapsed, code) = thread::scope(|scope| -> Result<_, String> {
        // Drop this guard before waiting on any pipe, even on errors. Otherwise
        // a grandchild retaining a writer could keep the pipe open indefinitely.
        let job = job;
        let read_out = scope.spawn(|| out.read(stdout, &overflow));
        let read_err = scope.spawn(|| err.read(stderr, &overflow));
        let writer = stdin.map(|pipe| scope.spawn(|| feed(pipe, input, &finished)));

        let mut watch = || -> Result<_, String> {
            let start = Instant::now();
            // SAFETY: main_thread_handle borrows the suspended thread from Child.
            if unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) } == u32::MAX {
                return Err(win_error("无法启动主线程"));
            }
            let end = loop {
                if cancelled.load(Ordering::Acquire) {
                    break End::Cancelled;
                }
                if overflow.load(Ordering::Acquire) {
                    break End::OutputLimit;
                }
                let remaining = timeout
                    .map(|t| t.saturating_sub(start.elapsed()))
                    .unwrap_or(POLL);
                // Wait on the process, not a fixed sleep. Exit wakes this thread
                // immediately and a small positive remainder rounds up to 1 ms.
                let wait = remaining.min(POLL).as_micros().div_ceil(1000) as u32;
                // SAFETY: the Child remains live and owns the handle.
                match unsafe { WaitForSingleObject(child.as_raw_handle(), wait) } {
                    WAIT_OBJECT_0 if cancelled.load(Ordering::Acquire) => break End::Cancelled,
                    WAIT_OBJECT_0 if timeout.is_some_and(|t| start.elapsed() > t) => {
                        break End::Timeout;
                    }
                    WAIT_OBJECT_0 => break End::Exited,
                    WAIT_TIMEOUT if timeout.is_some_and(|t| start.elapsed() >= t) => {
                        break End::Timeout;
                    }
                    WAIT_TIMEOUT => {
                        out.emit(&mut pos, false, emit, false);
                        err.emit(&mut err_pos, false, emit, true);
                    }
                    _ => return Err(win_error("等待程序退出失败")),
                }
            };
            Ok((end, start.elapsed().as_secs_f64() * 1000.0))
        };
        let result = watch();
        finished.store(true, Ordering::Release);
        drop(job);
        let status = child.wait().map_err(|e| e.to_string())?;
        let (end, elapsed) = result?;
        for reader in [read_out, read_err] {
            reader
                .join()
                .map_err(|_| "控制台线程异常")?
                .map_err(|e| e.to_string())?;
        }
        // Programs are free to exit before consuming all provided input.
        if let Some(writer) = writer
            && let Err(e) = writer.join().map_err(|_| "标准输入线程异常")?
            && e.kind() != io::ErrorKind::BrokenPipe
            && end == End::Exited
        {
            return Err(format!("输入失败，{e}"));
        }
        Ok((end, elapsed, status.code().unwrap_or(-1)))
    })?;

    if end == End::Exited && overflow.load(Ordering::Acquire) {
        end = End::OutputLimit;
    }
    out.emit(&mut pos, true, emit, false);
    err.emit(&mut err_pos, true, emit, true);
    let mut result = Outcome {
        code,
        elapsed,
        peak: peak_kb(&child)?,
        timed_out: end == End::Timeout,
        stdout: out.into_text(),
        stderr: err.into_text(),
        ..Outcome::default()
    };
    let (code, message) = match end {
        End::Exited => return Ok(result),
        End::Timeout => (124, "\n程序超过运行时限，已终止。\n"),
        End::Cancelled => (130, "\n程序已停止。\n"),
        End::OutputLimit => (125, "\n单路输出超过 4 MiB，已终止。\n"),
    };
    result.code = code;
    result.stderr.push_str(message);
    emit(message, true);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn program(mode: &str) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "runner::process::tests::stop_an_active_program",
            "--nocapture",
        ])
        .env("VELO_STUDIO_PROCESS_TEST", mode);
        cmd
    }

    // The test binary doubles as a console program. No shell, interpreter,
    // pre-installed compiler or external sample project is required.
    #[test]
    fn stop_an_active_program() {
        match std::env::var("VELO_STUDIO_PROCESS_TEST").as_deref() {
            Ok("io") => {
                print!("请输入：");
                io::stdout().flush().unwrap();
                let mut input = String::new();
                io::stdin().read_to_string(&mut input).unwrap();
                println!("收到 {input}");
                eprintln!("标准错误");
                std::process::exit(17);
            }
            Ok("flood") => {
                io::stdout().write_all(&vec![b'x'; MAX_OUTPUT + 1]).unwrap();
            }
            Ok("tree") => {
                let mut child = program("sleep").spawn().unwrap();
                child.wait().unwrap();
            }
            Ok("sleep") => thread::sleep(Duration::from_secs(8)),
            _ => {
                // Cancel only when stdout proves the process has started.
                let cancel = AtomicBool::new(false);
                let (_tx, rx) = std::sync::mpsc::channel();
                let result = run(
                    program("io"),
                    &cancel,
                    &mut Input::Live(rx),
                    Some(Duration::from_secs(5)),
                    &|s, _| {
                        if s.contains("请输入") {
                            cancel.store(true, Ordering::Release);
                        }
                    },
                )
                .unwrap();
                assert_eq!(result.code, 130);
                assert!(!result.timed_out);
            }
        }
    }

    #[test]
    fn console_handles_multibyte_boundaries() {
        let capture = Capture::default();
        let mut sent = 0;
        let text = RefCell::new(String::new());
        let utf8 = "x你好📍".as_bytes();
        for &byte in utf8 {
            capture.0.lock().unwrap().push(byte);
            capture.emit(
                &mut sent,
                false,
                &|s, _| text.borrow_mut().push_str(s),
                false,
            );
        }
        assert_eq!(text.into_inner().as_bytes(), utf8);
    }

    #[test]
    fn piped_io_exit_status_and_peak_working_set() {
        let printed = RefCell::new(String::new());
        let result = run(
            program("io"),
            &AtomicBool::new(false),
            &mut Input::Batch("样例".into()),
            Some(Duration::from_secs(5)),
            &|s, err| {
                if !err {
                    printed.borrow_mut().push_str(s)
                }
            },
        )
        .unwrap();
        assert_eq!(result.code, 17);
        assert!(result.peak > 0 && result.elapsed > 0.0);
        assert!(result.stdout.contains("收到 样例"));
        assert!(result.stderr.contains("标准错误"));
        assert_eq!(printed.into_inner(), result.stdout);
    }

    #[test]
    fn interactive_program_prints_prompt_before_eof() {
        let (tx, rx) = std::sync::mpsc::channel();
        let sender = RefCell::new(Some(tx));
        let result = run(
            program("io"),
            &AtomicBool::new(false),
            &mut Input::Live(rx),
            Some(Duration::from_secs(5)),
            &|text, _| {
                if text.contains("请输入") {
                    sender
                        .borrow_mut()
                        .take()
                        .unwrap()
                        .send("42".into())
                        .unwrap();
                }
            },
        )
        .unwrap();
        assert_eq!(result.code, 17);
        assert!(result.stdout.contains("收到 42"));
    }

    #[test]
    fn timeout_kills_descendants_which_inherit_output() {
        let start = Instant::now();
        let result = run(
            program("tree"),
            &AtomicBool::new(false),
            &mut Input::Closed,
            Some(Duration::from_millis(300)),
            &|_, _| {},
        )
        .unwrap();
        assert!(result.timed_out && result.code == 124);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn cap_output_without_deadlocking_pipe_writers() {
        let result = run(
            program("flood"),
            &AtomicBool::new(false),
            &mut Input::Closed,
            Some(Duration::from_secs(5)),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(result.code, 125);
        assert_eq!(result.stdout.len(), MAX_OUTPUT);
    }
}
