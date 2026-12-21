//! One UTF-8 HTTP/1.0 or HTTP/1.1 message per connection. Neither endpoint
//! reuses a descriptor, follows redirects, negotiates TLS or decompresses data.
use super::{MAX_BODY, RtError, TcpStream, connect, invalid, utf8};
use std::io::{BufRead, BufReader, Read, Write};

const MAX_HEAD: usize = 64 * 1024;
type Outcome<T> = Result<T, RtError>;

fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_|\x60~".contains(&b))
}
fn origin(path: &str) -> bool {
    path.starts_with('/') && path.bytes().all(|b| b.is_ascii_graphic() && b != b'#')
}
struct Url<'a> {
    host: &'a str,
    port: u16,
    authority: &'a str,
    path: String,
}
fn url(input: &str) -> Outcome<Url<'_>> {
    let rest = input
        .strip_prefix("http://")
        .ok_or_else(|| invalid("expected a plain http:// URL"))?;
    let rest = rest.split('#').next().unwrap_or_default();
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, suffix) = rest.split_at(split);
    if !authority.bytes().all(|b| b.is_ascii_graphic()) || authority.contains(['@', '\\']) {
        return Err(invalid("invalid HTTP authority"));
    }
    let (host, tail) = if let Some(ip) = authority.strip_prefix('[') {
        let (host, tail) = ip
            .split_once(']')
            .ok_or_else(|| invalid("unclosed IPv6 address"))?;
        host.parse::<std::net::Ipv6Addr>()
            .map_err(|_| invalid("invalid IPv6 address"))?;
        (host, tail)
    } else {
        authority.split_at(authority.find(':').unwrap_or(authority.len()))
    };
    if host.is_empty() {
        return Err(invalid("empty HTTP host"));
    }
    let port = if tail.is_empty() {
        80
    } else {
        tail.strip_prefix(':')
            .and_then(|s| s.parse().ok())
            .filter(|p| *p != 0)
            .ok_or_else(|| invalid("invalid HTTP port"))?
    };
    let path = if suffix.starts_with('/') {
        suffix.to_owned()
    } else {
        format!("/{suffix}")
    };
    if !origin(&path) {
        return Err(invalid("invalid HTTP request target"));
    }
    Ok(Url {
        host,
        port,
        authority,
        path,
    })
}

fn line(reader: &mut impl BufRead, budget: &mut usize) -> Outcome<String> {
    let mut bytes = Vec::new();
    let n = reader.take(*budget as u64).read_until(b'\n', &mut bytes)?;
    *budget -= n;
    if !bytes.ends_with(b"\r\n") {
        return Err(invalid("truncated or oversized HTTP headers"));
    }
    bytes.truncate(n - 2);
    if bytes.iter().any(|&b| b != b'\t' && b.is_ascii_control()) {
        return Err(invalid("invalid HTTP header character"));
    }
    utf8(bytes)
}
fn header(line: &str) -> Outcome<(&str, &str)> {
    let (key, value) = line
        .split_once(':')
        .ok_or_else(|| invalid("malformed HTTP header"))?;
    if !token(key) {
        return Err(invalid("invalid HTTP header name"));
    }
    Ok((key, value.trim_matches([' ', '\t'])))
}
#[derive(Clone, Copy)]
enum Framing {
    Length(usize),
    Chunked,
    Unspecified,
}
fn headers(reader: &mut impl BufRead, budget: &mut usize) -> Outcome<Framing> {
    let mut framing = Framing::Unspecified;
    loop {
        let content = line(reader, budget)?;
        if content.is_empty() {
            return Ok(framing);
        }
        let (key, value) = header(&content)?;
        let length = key.eq_ignore_ascii_case("content-length");
        if !(length || key.eq_ignore_ascii_case("transfer-encoding")) {
            continue;
        }
        if !matches!(framing, Framing::Unspecified) {
            return Err(invalid("duplicate or conflicting HTTP framing headers"));
        }
        if length {
            if !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("invalid HTTP Content-Length"));
            }
            let n = value
                .parse()
                .map_err(|_| invalid("invalid HTTP Content-Length"))?;
            framing = Framing::Length(n);
        } else if value.eq_ignore_ascii_case("chunked") {
            framing = Framing::Chunked;
        } else {
            return Err(invalid("unsupported HTTP transfer encoding"));
        }
    }
}
fn append(reader: &mut impl BufRead, body: &mut Vec<u8>, size: usize) -> Outcome<()> {
    if size > MAX_BODY - body.len() {
        return Err(invalid("HTTP payload exceeds 16 MiB"));
    }
    let from = body.len();
    body.resize(from + size, 0);
    reader.read_exact(&mut body[from..])?;
    Ok(())
}
fn payload(reader: &mut impl BufRead, framing: Framing, until_close: bool) -> Outcome<String> {
    let mut data = vec![];
    match framing {
        Framing::Length(size) => append(reader, &mut data, size)?,
        Framing::Unspecified if until_close => {
            reader.take(MAX_BODY as u64 + 1).read_to_end(&mut data)?;
            if data.len() > MAX_BODY {
                return Err(invalid("HTTP payload exceeds 16 MiB"));
            }
        }
        Framing::Unspecified => {}
        Framing::Chunked => {
            let mut budget = MAX_HEAD;
            loop {
                let row = line(reader, &mut budget)?;
                let digits = row.split(';').next().unwrap_or_default();
                if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(invalid("invalid HTTP chunk size"));
                }
                let size = usize::from_str_radix(digits, 16)
                    .map_err(|_| invalid("invalid HTTP chunk size"))?;
                if size == 0 {
                    loop {
                        let trailer = line(reader, &mut budget)?;
                        if trailer.is_empty() {
                            break;
                        }
                        header(&trailer)?;
                    }
                    break;
                }
                append(reader, &mut data, size)?;
                if !line(reader, &mut budget)?.is_empty() {
                    return Err(invalid("missing HTTP chunk delimiter"));
                }
            }
        }
    }
    utf8(data)
}

fn response(reader: &mut impl BufRead, head: bool) -> Outcome<(u16, String)> {
    let mut budget = MAX_HEAD;
    loop {
        let first = line(reader, &mut budget)?;
        let mut parts = first.splitn(3, ' ');
        if !matches!(parts.next(), Some("HTTP/1.1" | "HTTP/1.0")) {
            return Err(invalid("expected an HTTP/1.x response"));
        }
        let code = parts
            .next()
            .filter(|code| code.len() == 3)
            .and_then(|code| code.parse::<u16>().ok())
            .filter(|n| (100..=599).contains(n))
            .ok_or_else(|| invalid("invalid HTTP status code"))?;
        let framing = headers(reader, &mut budget)?;
        if code == 101 {
            return Err(invalid("unsupported HTTP upgrade"));
        }
        if code < 200 {
            continue;
        }
        let body = if head || matches!(code, 204 | 304) {
            String::new()
        } else {
            payload(reader, framing, true)?
        };
        return Ok((code, body));
    }
}
pub(super) fn request(method: &str, address: &str, body: &str) -> Outcome<(u16, String)> {
    if !token(method) || method == "CONNECT" {
        return Err(invalid("invalid or unsupported HTTP method"));
    }
    let url = url(address)?;
    if body.len() > MAX_BODY {
        return Err(invalid("HTTP payload exceeds 16 MiB"));
    }
    let mut stream = connect(url.host, url.port)?;
    write!(
        stream,
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
        url.path,
        url.authority,
        body.len()
    )?;
    stream.write_all(body.as_bytes())?;
    response(&mut BufReader::new(stream), method == "HEAD")
}
pub(super) fn read_request(stream: &TcpStream) -> Outcome<Vec<String>> {
    let mut reader = BufReader::new(stream);
    let mut budget = MAX_HEAD;
    let first = line(&mut reader, &mut budget)?;
    let mut parts = first.split(' ');
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    if !token(method)
        || !origin(path)
        || !matches!(parts.next(), Some("HTTP/1.1" | "HTTP/1.0"))
        || parts.next().is_some()
    {
        return Err(invalid("invalid HTTP/1.x request line"));
    }
    let framing = headers(&mut reader, &mut budget)?;
    let body = payload(&mut reader, framing, false)?;
    Ok(vec![method.to_owned(), path.to_owned(), body])
}
pub(super) fn reply(mut stream: &TcpStream, status: i64, body: &str, head: bool) -> Outcome<()> {
    if !(200..=599).contains(&status) {
        return Err(invalid("expected HTTP response status 200..599"));
    }
    if body.len() > MAX_BODY {
        return Err(invalid("HTTP payload exceeds 16 MiB"));
    }
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "Response",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\n"
    )?;
    if matches!(status, 204 | 304) {
        stream.write_all(b"\r\n")?;
    } else {
        write!(stream, "Content-Length: {}\r\n\r\n", body.len())?;
        if !head {
            stream.write_all(body.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_ipv6_and_query_only_targets() {
        let parsed = url("http://[::1]:8300?tag=one#part").unwrap();
        assert_eq!(parsed.host, "::1");
        assert_eq!(parsed.port, 8300);
        assert_eq!(parsed.path, "/?tag=one");
        for s in [
            "https://localhost/",
            "http://",
            "http://host:99999",
            "http://host/path\r\nX: forged",
            "http://a@host",
        ] {
            assert!(url(s).is_err(), "{s}");
        }
    }
    #[test]
    fn chunked_and_informational_responses() {
        let mut input=&b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nVe\r\n2;extra=x\r\nlo\r\n0\r\nTrailer: yes\r\n\r\n"[..];
        assert_eq!(
            response(&mut input, false).unwrap(),
            (200, "Velo".to_owned())
        );
        let mut head = &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n"[..];
        assert_eq!(response(&mut head, true).unwrap(), (200, String::new()));
    }
    #[test]
    fn rejects_bad_lengths_and_truncation() {
        for tail in [
            "Content-Length: 2\r\n\r\nx",
            "Content-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            "Content-Length: 999999999\r\n\r\n",
            "Transfer-Encoding: chunked\r\n\r\nzzz\r\n",
            "bad name: value\r\n\r\n",
        ] {
            let input = format!("HTTP/1.1 200 OK\r\n{tail}");
            assert!(response(&mut input.as_bytes(), false).is_err(), "{tail}");
        }
    }
}
