//! Socket and task adapters for the native Velo standard library.
//! A socket handle owns the Rust socket and closes it on final ARC release.
//! Operations borrow it through shared descriptors, including across workers.
use super::*;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

mod concurrency;
mod http;
#[cfg(test)]
mod tests;

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 16 * 1024 * 1024;

fn port_number(port: i64) -> Result<u16, RtError> {
    u16::try_from(port).map_err(|_| invalid("port outside 0..65535"))
}
fn socket(stream: TcpStream) -> Result<TcpStream, RtError> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    Ok(stream)
}
fn connect(host: &str, port: u16) -> Result<TcpStream, RtError> {
    if port == 0 {
        return Err(invalid("a remote port must be between 1 and 65535"));
    }
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(stream) => return socket(stream),
            Err(e) => last = Some(e),
        }
    }
    Err(last
        .map(RtError::from)
        .unwrap_or_else(|| invalid("no addresses for host")))
}
fn read_tcp(mut stream: &TcpStream, limit: i64, exact: bool) -> Result<Vec<u8>, RtError> {
    if !(0..=MAX_BODY as i64).contains(&limit) {
        return Err(invalid("TCP read size outside 0..16 MiB"));
    }
    let mut buf = vec![0; limit as usize];
    if exact {
        stream.read_exact(&mut buf)?;
    } else {
        let n = stream.read(&mut buf)?;
        buf.truncate(n);
    }
    Ok(buf)
}
fn send_tcp(mut stream: &TcpStream, data: &[u8]) -> Result<i64, RtError> {
    stream.write_all(data)?;
    Ok(data.len() as i64)
}
fn utf8(bytes: Vec<u8>) -> Result<String, RtError> {
    String::from_utf8(bytes).map_err(|_| invalid("network payload is not UTF-8"))
}

/// Preserve recoverable OS failures as Velo Result[T, String] values. No
/// unrelated thread-local runtime error remains after a failed operation.
fn attempt(managed: bool, call: impl FnOnce() -> Result<i64, RtError>) -> Result<i64, RtError> {
    match call() {
        Ok(value) => ok(value, managed),
        Err(e) => err(e.message),
    }
}

std_exports! {
    fn velo_std_tcp_listen(host,port){
        attempt(true,||owned(TcpListener::bind((text(host)?,port_number(port)?))?))
    }
    fn velo_std_tcp_connect(host,port){
        attempt(true,||owned(connect(text(host)?,port_number(port)?)?))
    }
    fn velo_std_tcp_accept(listener){
        attempt(true,||owned(socket(get::<TcpListener>(listener)?.accept()?.0)?))
    }
    fn velo_std_tcp_port(listener){
        Ok(i64::from(get::<TcpListener>(listener)?.local_addr()?.port()))
    }
    fn velo_std_tcp_peer(stream){
        attempt(true,||string(get::<TcpStream>(stream)?.peer_addr()?.to_string()))
    }
    fn velo_std_tcp_send(stream,data){
        attempt(false,||send_tcp(get(stream)?,text(data)?.as_bytes()))
    }
    fn velo_std_tcp_read(stream,limit,exact){
        attempt(true,||string(utf8(read_tcp(get(stream)?,limit,exact!=0)?)?))
    }
    fn velo_std_tcp_send_bytes(stream,data){
        attempt(false,||{
            let bytes=items(data)?.iter().map(|&v|u8::try_from(v)
            .map_err(|_|invalid("byte outside 0..255"))).collect::<Result<Vec<_>,_>>()?;
            send_tcp(get(stream)?,&bytes)
        })
    }
    fn velo_std_tcp_recv_bytes(stream,limit){
        attempt(true,||{
            let data=read_tcp(get(stream)?,limit,false)?;
            words(data.into_iter().map(i64::from).collect(),false)
        })
    }
    fn velo_std_tcp_close(stream){
        attempt(false,||{
            get::<TcpStream>(stream)?.shutdown(Shutdown::Both)?;
            Ok(1)
        })
    }
    fn velo_std_udp_bind(host,port){
        attempt(true,||{
            let udp=UdpSocket::bind((text(host)?,port_number(port)?))?;
            udp.set_read_timeout(Some(TIMEOUT))?;
            udp.set_write_timeout(Some(TIMEOUT))?;
            owned(udp)
        })
    }
    fn velo_std_udp_address(socket){
        string(get::<UdpSocket>(socket)?.local_addr()?.to_string())
    }
    fn velo_std_udp_send(socket,peer,data){
        attempt(false,||Ok(get::<UdpSocket>(socket)?.send_to(text(data)?.as_bytes(),text(peer)?)? as i64))
    }
    fn velo_std_udp_recv(socket){
        attempt(true,||{
            let mut data=vec![0;65535];
            let (n,peer)=get::<UdpSocket>(socket)?.recv_from(&mut data)?;
            data.truncate(n);
            strings(vec![peer.to_string(),utf8(data)?])
        })
    }
    fn velo_std_http_request(method,url,body){
        attempt(true,||{
            let (status,payload)=http::request(text(method)?,text(url)?,text(body)?)?;
            strings(vec![status.to_string(),payload])
        })
    }
    fn velo_std_http_status(value){
        text(value)?.parse::<i64>().map_err(|_|invalid("invalid HTTP status"))
    }
    fn velo_std_http_read(stream){
        attempt(true,||strings(http::read_request(get(stream)?)?))
    }
    fn velo_std_http_reply(stream,status,body,head){
        attempt(false,||{
            http::reply(get(stream)?,status,text(body)?,head!=0)?;
            Ok(status)
        })
    }

    fn velo_std_spawn(env,kind){concurrency::spawn(env,kind)}
    fn velo_std_join(handle,_kind){concurrency::join(handle)}
    fn velo_std_drain_tasks(){concurrency::drain()}
    fn velo_std_sleep_ms(ms){concurrency::sleep(ms)}
    fn velo_std_task_sleep_ms(ms){concurrency::task_sleep(ms)}
    fn velo_std_channel(capacity,_kind){concurrency::channel(capacity)}
    fn velo_std_channel_send(queue,value,kind){concurrency::send(queue,value,kind)}
    fn velo_std_channel_recv(queue,_kind){concurrency::recv(queue)}
    fn velo_std_channel_close(queue,_kind){concurrency::close(queue)}
    fn velo_std_mutex(value,kind){concurrency::mutex(value,kind)}
    fn velo_std_mutex_get(lock,_kind){concurrency::read(lock)}
    fn velo_std_mutex_swap(lock,value,_kind){concurrency::swap(lock,value)}
    fn velo_std_mutex_update(lock,env,_kind){concurrency::update(lock,env)}
}
