use super::*;
use std::{io::Cursor, thread};

#[test]
fn incomplete_download_preserves_destination() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("save");
    std::fs::write(&destination, b"old").unwrap();
    let mut d = Download {
        source: Box::new(Cursor::new(b"partial")),
        staged: Some(NamedTempFile::new_in(dir.path()).unwrap()),
        destination: destination.clone(),
        received: 0,
        total: Some(100),
    };
    assert_eq!(d.advance().unwrap(), 7);
    assert!(d.advance().is_err());
    assert_eq!(std::fs::read(destination).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn chunked_progress_and_error_status() {
    let server = Listener::bind("127.0.0.1", 0).unwrap();
    let url = format!("http://127.0.0.1:{}/file", server.port());
    let bytes = vec![0xff; 180_000];
    let served = bytes.clone();
    let t = thread::spawn(move || {
        let mut req = server.receive().unwrap();
        req.take()
            .unwrap()
            .respond(Response::from_data(served))
            .unwrap();
        let mut err = server.receive().unwrap();
        err.reply(503, "null").unwrap();
        assert!(err.reply(503, "null").is_err());
    });
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("download");
    let mut d = Download::begin(&url, &destination).unwrap();
    let mut last = 0;
    let mut calls = 0;
    loop {
        let n = d.advance().unwrap();
        if n == 0 {
            break;
        }
        assert!(n > last && n - last <= 65536);
        assert!(!destination.exists());
        calls += 1;
        last = n;
    }
    assert!(calls >= 3);
    assert!(Download::begin(&url, &destination).is_err());
    t.join().unwrap();
    assert_eq!(std::fs::read(destination).unwrap(), bytes);
}

#[test]
fn bad_json_never_reaches_a_route() {
    let server = Listener::bind("127.0.0.1", 0).unwrap();
    let url = format!("http://127.0.0.1:{}/post", server.port());
    let t = thread::spawn(move || {
        let mut req = server.receive().unwrap();
        assert_eq!(req.error, 400);
        req.reply(req.error, "null").unwrap();
    });
    let reply = request(&url, Some("{")).unwrap();
    assert_eq!(reply.status, 400);
    t.join().unwrap();
}

#[test]
fn malformed_upgrade_is_an_http_error_and_the_listener_can_continue() {
    let server = Listener::bind("127.0.0.1", 0).unwrap();
    let port = server.port();
    let worker = thread::spawn(move || {
        let mut bad = server.receive().unwrap();
        assert_eq!(bad.error, 400);
        bad.reply(bad.error, "null").unwrap();
        let mut good = server.receive().unwrap();
        assert_eq!(good.error, 0);
        good.reply(200, "true").unwrap();
    });
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    client.set_read_timeout(Some(TIMEOUT)).unwrap();
    client
        .write_all(
            b"GET /echo HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
        Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: invalid\r\n\r\n",
        )
        .unwrap();
    let mut status = [0; 12];
    client.read_exact(&mut status).unwrap();
    assert_eq!(&status, b"HTTP/1.1 400");
    drop(client);
    assert_eq!(
        request(&format!("http://127.0.0.1:{port}/"), None)
            .unwrap()
            .text,
        "true"
    );
    worker.join().unwrap();
}

#[test]
fn https_sends_a_tls_handshake_and_rejects_plaintext() {
    let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("https://{}/", server.local_addr().unwrap());
    let t = thread::spawn(move || {
        let (mut peer, _) = server.accept().unwrap();
        peer.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut record = [0; 5];
        peer.read_exact(&mut record).unwrap();
        assert_eq!(record[0], 22);
        let _ = peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    });
    assert!(request(&url, None).is_err());
    t.join().unwrap();
}
