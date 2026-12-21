//! Framed stdio only. No local port or shell is exposed to the WebView.
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Child, Stdio},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct Services {
    lsp: Mutex<Option<Child>>,
    dap: Mutex<Option<Child>>,
}
impl Services {
    fn slot(&self, name: &str) -> Result<&Mutex<Option<Child>>, String> {
        match name {
            "lsp" => Ok(&self.lsp),
            "dap" => Ok(&self.dap),
            _ => Err("未知的协议".into()),
        }
    }
    pub fn shutdown(&self) {
        for slot in [&self.lsp, &self.dap] {
            if let Some(mut proc) = slot.lock().unwrap().take() {
                drop(proc.stdin.take());
                if proc.try_wait().ok().flatten().is_none() {
                    let _ = proc.kill();
                }
                let _ = proc.wait();
            }
        }
    }
}
fn receive(r: &mut impl BufRead) -> io::Result<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let n = length
        .filter(|v| *v <= 32 * 1024 * 1024)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
#[tauri::command]
pub async fn rpc_send(
    app: AppHandle,
    state: tauri::State<'_, Services>,
    service: String,
    message: Value,
) -> Result<(), String> {
    let mut slot = state.slot(&service)?.lock().unwrap();
    let fresh = message["command"] == "initialize" || message["method"] == "initialize";
    if fresh {
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let mut proc = crate::tool(&app, &format!("velo-{service}"))?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut read = BufReader::new(proc.stdout.take().unwrap());
        let event = format!("{service}-message");
        std::thread::spawn(move || {
            while let Ok(value) = receive(&mut read) {
                if app.emit(&event, value).is_err() {
                    break;
                }
            }
        });
        *slot = Some(proc);
    }
    let pipe = slot
        .as_mut()
        .and_then(|c| c.stdin.as_mut())
        .ok_or("服务尚未就绪")?;
    let body = message.to_string();
    write!(pipe, "Content-Length: {}\r\n\r\n{}", body.len(), body)
        .and_then(|_| pipe.flush())
        .map_err(|e| e.to_string())
}
#[test]
fn two_unicode_frames() {
    let mut input = &b"Content-Length: 5\r\n\r\n\"\xe4\xb8\xad\"Content-Length: 2\r\n\r\n{}"[..];
    assert_eq!(receive(&mut input).unwrap(), "中");
    assert!(receive(&mut input).unwrap().is_object());
}
