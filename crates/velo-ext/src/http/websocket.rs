use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::net::{TcpStream, ToSocketAddrs};
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, handshake::derive_accept_key, protocol::Role,
};

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}
pub struct Socket(WebSocket<Box<dyn Stream>>);

impl Socket {
    pub fn connect(url: &str) -> Result<Self> {
        let request = url.into_client_request().map_err(issue)?;
        let uri = request.uri();
        let tls = match uri.scheme_str() {
            Some("ws") => false,
            Some("wss") => true,
            _ => return Err("expected ws:// or wss://".into()),
        };
        let host = uri
            .host()
            .ok_or("missing WebSocket host")?
            .trim_matches(['[', ']']);
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        let stream = (host, port)
            .to_socket_addrs()
            .map_err(issue)?
            .find_map(|addr| TcpStream::connect_timeout(&addr, TIMEOUT).ok())
            .ok_or("cannot connect to WebSocket host")?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(issue)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(issue)?;
        let socket: Box<dyn Stream> = if tls {
            let roots =
                rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config = rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .map_err(issue)?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let client = rustls::ClientConnection::new(
                Arc::new(config),
                host.to_owned().try_into().map_err(issue)?,
            )
            .map_err(issue)?;
            Box::new(rustls::StreamOwned::new(client, stream))
        } else {
            Box::new(stream)
        };
        tungstenite::client(request, socket)
            .map(|(ws, _)| Self(ws))
            .map_err(issue)
    }

    pub(super) fn upgrade_key(req: &Request) -> Option<&str> {
        let key = header(req, "Sec-WebSocket-Key")?;
        if req.method().as_str() != "GET"
            || req.http_version().0 != 1
            || req.http_version().1 < 1
            || !header(req, "Connection").is_some_and(|v| {
                v.split(',')
                    .any(|w| w.trim().eq_ignore_ascii_case("upgrade"))
            })
            || !header(req, "Upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
            || header(req, "Sec-WebSocket-Version") != Some("13")
            || key.len() != 24
            || !STANDARD.decode(key).is_ok_and(|v| v.len() == 16)
        {
            return None;
        }
        Some(key)
    }

    pub(super) fn upgrade(req: Request) -> Result<Self> {
        let key = Self::upgrade_key(&req).ok_or("invalid WebSocket handshake")?;
        let accept = derive_accept_key(key.as_bytes());
        let h = Header::from_bytes("Sec-WebSocket-Accept", accept.as_bytes())
            .map_err(|_| "invalid accept header")?;
        let stream = req.upgrade("websocket", Response::empty(101).with_header(h));
        Ok(Self(WebSocket::from_raw_socket(
            Box::new(stream),
            Role::Server,
            None,
        )))
    }

    pub fn send(&mut self, text: &str) -> Result<()> {
        self.0.send(Message::text(text)).map_err(issue)
    }
    pub fn receive(&mut self) -> Result<String> {
        loop {
            match self.0.read().map_err(issue)? {
                Message::Text(text) => return Ok(text.to_string()),
                Message::Ping(_) => self.0.flush().map_err(issue)?,
                Message::Close(_) => {
                    let _ = self.0.flush();
                    return Err("WebSocket closed".into());
                }
                Message::Binary(_) => return Err("expected a WebSocket text message".into()),
                _ => {}
            }
        }
    }
    pub fn close(&mut self) -> Result<()> {
        self.0.close(None).map_err(issue)
    }
}
