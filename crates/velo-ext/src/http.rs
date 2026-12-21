//! Bounded UTF-8 HTTP requests, streamed downloads and blocking server sessions.
//! No ambient TLS provider and no process-global certificate configuration.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tempfile::NamedTempFile;
use tiny_http::{Header, Request, Response, Server};
use ureq::{Agent, tls::TlsConfig};

#[cfg(test)]
mod tests;
mod websocket;
pub use websocket::Socket;

type Result<T> = std::result::Result<T, String>;
const TEXT_LIMIT: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

fn issue(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls_rustcrypto::provider())
}

static CLIENT: LazyLock<Agent> = LazyLock::new(|| {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .proxy(None)
        .tls_config(
            TlsConfig::builder()
                .unversioned_rustls_crypto_provider(provider())
                .build(),
        )
        .build()
        .into()
});

pub struct Reply {
    pub status: u16,
    pub text: String,
}

pub fn request(url: &str, json: Option<&str>) -> Result<Reply> {
    let response = match json {
        Some(body) => CLIENT
            .post(url)
            .header("Content-Type", "application/json")
            .send(body),
        None => CLIENT.get(url).call(),
    }
    .map_err(issue)?;
    Ok(Reply {
        status: response.status().as_u16(),
        text: response
            .into_body()
            .into_with_config()
            .limit(TEXT_LIMIT)
            .read_to_string()
            .map_err(issue)?,
    })
}

/// Each call to advance streams one bounded chunk. The caller can run its
/// progress callback between reads without unwinding through Rust or holding locks.
pub struct Download {
    source: Box<dyn Read + Send>,
    destination: PathBuf,
    staged: Option<NamedTempFile>,
    received: u64,
    pub total: Option<u64>,
}

impl Download {
    pub fn begin(url: &str, path: &Path) -> Result<Self> {
        let response = CLIENT
            .get(url)
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(issue)?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        let total = if response.headers().contains_key("content-encoding") {
            None
        } else {
            response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok()?.parse().ok())
        };
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = NamedTempFile::new_in(parent).map_err(issue)?;
        Ok(Self {
            source: Box::new(response.into_body().into_reader()),
            destination: path.to_owned(),
            staged: Some(staged),
            received: 0,
            total,
        })
    }

    /// 0 signals EOF only after a successful flush and atomic replacement.
    pub fn advance(&mut self) -> Result<u64> {
        let mut file = self.staged.take().ok_or("download already finished")?;
        let mut buf = [0; 64 * 1024];
        let n = self.source.read(&mut buf).map_err(issue)?;
        if n == 0 {
            if self.total.is_some_and(|bytes| bytes != self.received) {
                return Err("incomplete HTTP download".into());
            }
            file.as_file().sync_all().map_err(issue)?;
            file.persist(&self.destination).map_err(issue)?;
            return Ok(0);
        }
        file.write_all(&buf[..n]).map_err(issue)?;
        self.received += n as u64;
        self.staged = Some(file);
        Ok(self.received)
    }
}

pub struct Listener(Server);
impl Listener {
    pub fn bind(host: &str, port: u16) -> Result<Self> {
        Server::http((host, port)).map(Self).map_err(issue)
    }
    pub fn port(&self) -> u16 {
        self.0.server_addr().to_ip().map_or(0, |addr| addr.port())
    }
    pub fn receive(&self) -> Result<Exchange> {
        let mut request = self.0.recv().map_err(issue)?;
        let mut body = String::new();
        let mut error = 0;
        // tiny_http exposes the live socket as the body of upgrade requests.
        // Reject malformed handshakes as HTTP 400 before dispatch. Propagating
        // a protocol error from a route would stop the Velo listen loop.
        if header(&request, "Connection")
            .is_some_and(|v| v.to_ascii_lowercase().contains("upgrade"))
            || header(&request, "Upgrade").is_some()
        {
            if Socket::upgrade_key(&request).is_none() {
                error = 400;
            }
        } else if request.body_length().is_some_and(|v| v as u64 > TEXT_LIMIT) {
            error = 413;
        } else if request
            .as_reader()
            .take(TEXT_LIMIT + 1)
            .read_to_string(&mut body)
            .is_err()
        {
            error = 400;
        } else if body.len() as u64 > TEXT_LIMIT {
            error = 413;
        } else if header(&request, "Content-Type").is_some_and(|v| {
            let media = v
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            media == "application/json" || media.ends_with("+json")
        }) && serde_json::from_str::<serde_json::Value>(&body).is_err()
        {
            error = 400;
        }
        let method = request.method().as_str().to_owned();
        let path = request
            .url()
            .split('?')
            .next()
            .unwrap_or_default()
            .to_owned();
        Ok(Exchange {
            request: Some(request),
            method,
            path,
            body,
            error,
        })
    }
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

/// The request owns its HTTP reply stream. Replying or upgrading consumes it.
pub struct Exchange {
    request: Option<Request>,
    pub method: String,
    pub path: String,
    pub body: String,
    pub error: u16,
}

impl Exchange {
    fn take(&mut self) -> Result<Request> {
        self.request
            .take()
            .ok_or_else(|| "request already answered".into())
    }
    pub fn reply(&mut self, status: u16, json: &str) -> Result<()> {
        let content_type = Header::from_bytes("Content-Type", "application/json; charset=utf-8")
            .map_err(|_| "invalid header")?;
        self.take()?
            .respond(
                Response::from_string(json)
                    .with_status_code(status)
                    .with_header(content_type),
            )
            .map_err(issue)
    }
    pub fn wants_upgrade(&self) -> bool {
        self.request
            .as_ref()
            .and_then(|req| header(req, "Upgrade"))
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    }
    pub fn upgrade(&mut self) -> Result<Socket> {
        Socket::upgrade(self.take()?)
    }
}
