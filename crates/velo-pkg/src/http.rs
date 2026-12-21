//! Registry HTTP/1.1 transport. No redirects, credential forwarding, or
//! execution of commands. Accept fixed-size and chunked response bodies.
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(15);

pub(super) struct Response {
    pub status: u16,
    pub data: Vec<u8>,
    pub etag: Option<String>,
}

pub(super) fn request(
    url: &Url,
    path: &str,
    body: Option<(&[u8], Option<&str>)>,
    limit: usize,
) -> Result<Response, String> {
    let host = url.host_str().ok_or("registry host missing")?;
    let port = url.port_or_known_default().ok_or("invalid registry port")?;
    let addresses = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?;
    let mut stream = addresses
        .into_iter()
        .find_map(|addr| TcpStream::connect_timeout(&addr, TIMEOUT).ok())
        .ok_or_else(|| format!("cannot connect to registry {host}:{port}"))?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .and_then(|_| stream.set_write_timeout(Some(TIMEOUT)))
        .map_err(|e| e.to_string())?;
    let prefix = url.path().trim_end_matches('/');
    let method = if body.is_some() { "PUT" } else { "GET" };
    let mut headers = format!(
        "{method} {prefix}/{path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if let Some((bytes, etag)) = body {
        headers.push_str(&format!(
            "Content-Length: {}\r\nContent-Type: application/json\r\n",
            bytes.len()
        ));
        if let Some(value) = etag {
            if value.chars().any(char::is_control) {
                return Err("invalid HTTP ETag".into());
            }
            headers.push_str(&format!("If-Match: {value}\r\n"))
        } else {
            headers.push_str("If-None-Match: *\r\n")
        }
    }
    headers.push_str("\r\n");
    stream
        .write_all(headers.as_bytes())
        .map_err(|e| e.to_string())?;
    if let Some((bytes, _)) = body {
        stream.write_all(bytes).map_err(|e| e.to_string())?
    }
    let response = parse(BufReader::new(stream), limit)?;
    if (200..300).contains(&response.status) || (body.is_none() && response.status == 404) {
        Ok(response)
    } else {
        Err(format!("{method} {path}: HTTP {}", response.status))
    }
}

fn parse(reader: impl BufRead, limit: usize) -> Result<Response, String> {
    let mut reader = reader.take((limit + 128 * 1024) as u64);
    let line = |r: &mut dyn BufRead| -> Result<String, String> {
        let mut s = String::new();
        r.take(8193).read_line(&mut s).map_err(|e| e.to_string())?;
        if s.len() > 8192 || !s.ends_with('\n') {
            return Err("invalid HTTP response".into());
        }
        Ok(s.trim().to_string())
    };
    let status = line(&mut reader)?
        .split_ascii_whitespace()
        .nth(1)
        .and_then(|x| x.parse().ok())
        .ok_or("missing HTTP status")?;
    let (mut length, mut chunked, mut etag) = (None, false, None);
    loop {
        let s = line(&mut reader)?;
        if s.is_empty() {
            break;
        }
        let (k, v) = s.split_once(':').ok_or("invalid HTTP header")?;
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "content-length" => length = Some(v.parse::<usize>().map_err(|_| "bad HTTP length")?),
            "transfer-encoding" if v.eq_ignore_ascii_case("chunked") => chunked = true,
            "etag" => etag = Some(v.to_owned()),
            _ => {}
        }
    }
    let mut data = vec![];
    if chunked {
        loop {
            let size = line(&mut reader)?;
            let n = usize::from_str_radix(size.split(';').next().unwrap(), 16)
                .map_err(|_| "invalid chunk size")?;
            if n == 0 {
                break;
            }
            let pos = data.len();
            if n > limit - pos {
                return Err("registry response too large".into());
            }
            data.resize(pos + n, 0);
            reader
                .read_exact(&mut data[pos..])
                .map_err(|e| e.to_string())?;
            if !line(&mut reader)?.is_empty() {
                return Err("invalid chunk terminator".into());
            }
        }
    } else if let Some(n) = length {
        if n > limit {
            return Err("registry response too large".into());
        }
        data.resize(n, 0);
        reader.read_exact(&mut data).map_err(|e| e.to_string())?;
    } else {
        reader
            .take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() > limit {
            return Err("registry response too large".into());
        }
    }
    Ok(Response { status, data, etag })
}
#[test]
fn chunked_http_respects_response_limit() {
    let bytes =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n1\r\nd\r\n0\r\n\r\n";
    assert_eq!(parse(&bytes[..], 4).unwrap().data, b"abcd");
    assert!(parse(&bytes[..], 3).is_err());
}
