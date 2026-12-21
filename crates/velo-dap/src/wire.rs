//! Debug Adapter Protocol byte framing. Keep the child's output off stdout.
use crate::{Message, Sender};
use serde_json::{Value, json};
use std::io::{self, BufRead, ErrorKind::InvalidData, Read, Write};

pub fn input(tx: Sender) {
    let mut stream = io::stdin().lock();
    loop {
        match read(&mut stream) {
            Ok(Some(req)) => {
                if tx.send(Message::Request(req)).is_err() {
                    return;
                }
            }
            Ok(None) => break,
            Err(e) => {
                eprintln!("DAP: {e}");
                break;
            }
        }
    }
    let _ = tx.send(Message::Closed);
}

fn read(stream: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut size = None;
    let mut header = stream.take(8192);
    loop {
        let mut s = String::new();
        if header.read_line(&mut s)? == 0 {
            if header.limit() == 8192 {
                return Ok(None);
            }
            return Err(io::Error::new(
                InvalidData,
                "truncated or oversized DAP header",
            ));
        }
        if s == "\r\n" || s == "\n" {
            break;
        }
        let (key, n) = s
            .split_once(':')
            .ok_or_else(|| io::Error::new(InvalidData, "invalid DAP header"))?;
        if key.eq_ignore_ascii_case("Content-Length") {
            if size.is_some() {
                return Err(io::Error::new(InvalidData, "duplicate Content-Length"));
            }
            size = n
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=8 * 1024 * 1024).contains(n));
            if size.is_none() {
                return Err(io::Error::new(InvalidData, "invalid Content-Length"));
            }
        }
    }
    let size = size.ok_or_else(|| io::Error::new(InvalidData, "missing Content-Length"))?;
    let mut packet = vec![0; size];
    stream.read_exact(&mut packet)?;
    serde_json::from_slice(&packet)
        .map(Some)
        .map_err(io::Error::other)
}

#[derive(Default)]
pub struct Output {
    seq: u32,
}
impl Output {
    fn send(&mut self, mut packet: Value) -> io::Result<()> {
        self.seq += 1;
        packet["seq"] = json!(self.seq);
        let bytes = serde_json::to_vec(&packet)?;
        let mut out = io::stdout().lock();
        write!(out, "Content-Length: {}\r\n\r\n", bytes.len())?;
        out.write_all(&bytes)?;
        out.flush()
    }
    pub fn respond(&mut self, request: &Value, result: Result<Value, String>) -> io::Result<()> {
        let mut packet = json!({"type":"response","request_seq":request["seq"], "command":request["command"],"success":result.is_ok()});
        match result {
            Ok(body) => packet["body"] = body,
            Err(message) => packet["message"] = json!(message),
        };
        self.send(packet)
    }
    pub fn event(&mut self, name: &str, body: Value) -> io::Result<()> {
        self.send(json!({"type":"event","event":name,"body":body}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_lengths_and_back_to_back_frames() {
        let mut packets =
            &b"Content-Length: 5\r\n\r\n\"\xe6\x96\x87\"Content-Length: 2\r\n\r\n{}"[..];
        assert_eq!(read(&mut packets).unwrap(), Some(json!("文")));
        assert_eq!(read(&mut packets).unwrap(), Some(json!({})));
        assert_eq!(read(&mut packets).unwrap(), None);
    }
    #[test]
    fn reject_invalid_lengths_without_allocating() {
        for bad in [
            "Content-Length: 9000000\r\n\r\n",
            "Content-Length: 2\r\nContent-Length: 3\r\n\r\n{}",
            "Content-Length: 4\r\n\r\n{}",
        ] {
            assert!(read(&mut bad.as_bytes()).is_err());
        }
    }
}
