//! Single-word ARC handles. Velo user callbacks run in Velo, outside these locks.
use super::io::{fallible, unit};
use super::*;
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};
use velo_ext::http::{self, Download, Exchange, Listener, Socket};

fn lock<'a, T>(handle: i64) -> Result<MutexGuard<'a, T>, RtError> {
    get::<Mutex<T>>(handle)?
        .lock()
        .map_err(|_| invalid("HTTP handle poisoned"))
}
fn handle<T: 'static>(value: T) -> Result<i64, RtError> {
    owned(Mutex::new(value))
}
fn reply(data: http::Reply) -> Result<i64, RtError> {
    strings(vec![data.status.to_string(), data.text])
}
fn request(url: i64, post: i64, body: i64) -> Result<http::Reply, String> {
    http::request(
        text(url).map_err(|e| e.message)?,
        if post != 0 {
            Some(text(body).map_err(|e| e.message)?)
        } else {
            None
        },
    )
}

std_exports! {
    fn velo_std_web_request(url,post,body) {
        reply(request(url,post,body).map_err(invalid)?)
    }
    fn velo_std_web_try_request(url,post,body) {
        fallible(request(url,post,body),true,reply)
    }
    fn velo_std_web_json(body) {
        data::json(serde_json::from_str(text(body)?).map_err(|e|invalid(e.to_string()))?)
    }
    fn velo_std_web_download(url,path) {
        fallible(Download::begin(text(url)?,Path::new(text(path)?)),true,handle)
    }
    fn velo_std_web_total(id) {
        Ok(lock::<Download>(id)?.total.and_then(|v|i64::try_from(v).ok()).unwrap_or(-1))
    }
    fn velo_std_web_advance(id) {
        fallible(lock::<Download>(id)?.advance(),false,|n|Ok(n as i64))
    }
    fn velo_std_web_bind(host,port) {
        let Ok(port)=u16::try_from(port) else {return err("invalid HTTP port")};
        fallible(Listener::bind(text(host)?,port),true,owned)
    }
    fn velo_std_web_port(id) {
        Ok(get::<Listener>(id)?.port() as i64)
    }
    fn velo_std_web_next(id) {
        fallible(get::<Listener>(id)?.receive(),true,handle)
    }
    fn velo_std_web_error(id) {
        Ok(lock::<Exchange>(id)?.error as i64)
    }
    fn velo_std_web_method(id) {
        string(&lock::<Exchange>(id)?.method)
    }
    fn velo_std_web_path(id) {
        string(&lock::<Exchange>(id)?.path)
    }
    fn velo_std_web_body(id) {
        string(&lock::<Exchange>(id)?.body)
    }
    fn velo_std_web_reply(id,status,body) {
        let Ok(status)=u16::try_from(status) else {return err("invalid response status")};
        unit(lock::<Exchange>(id)?.reply(status,text(body)?))
    }
    fn velo_std_ws_requested(id) {
        Ok(i64::from(lock::<Exchange>(id)?.wants_upgrade()))
    }
    fn velo_std_ws_upgrade(id) {
        fallible(lock::<Exchange>(id)?.upgrade(),true,handle)
    }
    fn velo_std_ws_connect(url) {
        fallible(Socket::connect(text(url)?),true,handle)
    }
    fn velo_std_ws_send(id,value) {
        unit(lock::<Socket>(id)?.send(text(value)?))
    }
    fn velo_std_ws_recv(id) {
        fallible(lock::<Socket>(id)?.receive(),true,string)
    }
    fn velo_std_ws_close(id) {
        unit(lock::<Socket>(id)?.close())
    }
}
