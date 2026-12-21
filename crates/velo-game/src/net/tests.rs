use super::*;
use std::{io::Write, thread};

const HOST: &str = "127.0.0.1";
fn until(mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(
            Instant::now() < deadline,
            "loopback handshake or transfer timed out"
        );
        thread::sleep(Duration::from_millis(1));
    }
}
fn server() -> NetServer {
    NetServer::listen(HOST, 0, 10000).unwrap()
}
fn player(server: &mut NetServer, room: &str) -> NetClient {
    let mut client = NetClient::connect(HOST, server.port(), room, 10000).unwrap();
    assert!(!client.connected());
    assert!(!client.send("not ready", true));
    assert_eq!(client.ping_ms(), -1);
    until(|| {
        server.poll();
        client.poll();
        client.connected() && client.udp_ready() && client.ping_ms() >= 0
    });
    assert_eq!(client.room(), room);
    client
}

#[test]
fn reliable_order_and_large_unicode_payloads() {
    let mut server = server();
    let mut client = NetClient::connect(HOST, server.port(), "星空", 10000).unwrap();
    let large = "地球".repeat(32768);
    for body in ["", "start\0after", &large, "end"] {
        assert!(client.send(body, false));
    }
    until(|| {
        client.poll();
        server.poll() == 4
    });
    for body in ["", "start\0after", &large, "end"] {
        let p = server.recv().unwrap();
        assert_eq!(p.data, body);
        assert_eq!(p.room, "星空");
        assert!(!p.udp);
        assert!(server.send(p.peer, &p.data, false));
    }
    until(|| {
        server.poll();
        client.poll() == 4
    });
    for body in ["", "start\0after", &large, "end"] {
        let p = client.recv().unwrap();
        assert_eq!(p.data, body);
        assert_eq!(p.peer, 0);
        assert!(!p.udp);
    }
    assert!(server.recv().is_none());
    assert!(!client.send(&"a".repeat(MAX_TCP + 1), false));
    assert!(client.connected());
}

#[test]
fn room_membership_isolates_tcp_and_udp() {
    let mut server = server();
    let mut a = player(&mut server, "one");
    let mut b = player(&mut server, "one");
    let mut c = player(&mut server, "two");
    assert_ne!(a.peer_id(), b.peer_id());
    assert_eq!(server.peers("one"), 2);
    assert_eq!(server.peers("two"), 1);
    assert!(!server.broadcast("nobody", "empty", false));
    for udp in [false, true] {
        assert!(server.broadcast("one", "one", udp));
        assert!(server.broadcast("two", "two", udp));
        until(|| {
            server.poll();
            a.poll() > 0 && b.poll() > 0 && c.poll() > 0
        });
        for (who, room) in [(&mut a, "one"), (&mut b, "one"), (&mut c, "two")] {
            let p = who.recv().unwrap();
            assert_eq!(p.data, room);
            assert_eq!(p.udp, udp);
            assert_eq!(p.room, room);
            assert!(who.recv().is_none());
        }
    }
    let cookie = b.endpoint.cookie;
    assert!(b.join("two"));
    assert!(!b.join("other"));
    assert!(!b.udp_ready());
    until(|| {
        server.poll();
        b.poll();
        b.udp_ready()
    });
    assert_ne!(cookie, b.endpoint.cookie);
    assert_eq!(server.peers("one"), 1);
    assert_eq!(server.peers("two"), 2);
    assert_eq!(b.room(), "two");
    assert!(server.send(c.peer_id(), "only c", true));
    until(|| c.poll() > 0);
    assert_eq!(c.recv().unwrap().data, "only c");
    assert_eq!(b.poll(), 0);
}

#[test]
fn udp_roundtrip_and_payload_limits() {
    let mut server = server();
    let mut a = player(&mut server, "lobby");
    let payload = "a".repeat(MAX_UDP);
    assert!(!a.send(&"b".repeat(MAX_UDP + 1), true));
    assert!(a.send(&payload, true));
    until(|| server.poll() > 0);
    let packet = server.recv().unwrap();
    assert!(packet.udp);
    assert_eq!(packet.peer, a.peer_id());
    assert_eq!(packet.data, payload);
    assert!(server.send(packet.peer, &packet.data, true));
    until(|| a.poll() > 0);
    let echo = a.recv().unwrap();
    assert!(echo.udp);
    assert_eq!(echo.data, payload);
}

#[test]
fn stale_and_invalid_datagrams_cannot_rebind_the_peer() {
    let now = Instant::now();
    let a: SocketAddr = "127.0.0.1:9193".parse().unwrap();
    let b: SocketAddr = "127.0.0.1:9194".parse().unwrap();
    let mut route = Route::new(8, [7; 16]);
    let mut packet = Datagram {
        op: PROBE,
        peer: 8,
        cookie: [7; 16],
        sequence: 10,
        data: &[],
    };
    assert!(route.accept(&packet, a, now));
    assert!(!route.accept(&packet, b, now));
    packet.sequence = 11;
    packet.cookie[0] = 9;
    assert!(!route.accept(&packet, b, now));
    packet.cookie = [7; 16];
    packet.op = DATA;
    assert!(!route.accept(&packet, b, now));
    assert!(route.accept(&packet, a, now));
    packet.sequence = 9;
    assert!(!route.accept(&packet, a, now));
    assert_eq!(route.address, Some(a));
    assert!(Datagram::parse(&[0; 5]).is_none());
    assert!(Datagram::parse(&[0; DATAGRAM + 1]).is_none());
}

#[test]
fn disconnect_reported_once_and_other_players_keep_playing() {
    let mut srv = server();
    let a = player(&mut srv, "one");
    let mut b = player(&mut srv, "one");
    let id = a.peer_id();
    drop(a);
    until(|| {
        srv.poll();
        srv.peers("one") == 1
    });
    assert_eq!(srv.disconnected(), id);
    assert_eq!(srv.disconnected(), 0);
    assert!(!srv.send(id, "no", false));
    assert!(srv.send(b.peer_id(), "yes", false));
    until(|| b.poll() > 0);
    assert_eq!(b.recv().unwrap().data, "yes");
    drop(srv);
    until(|| {
        b.poll();
        !b.alive()
    });
    assert!(!b.connected());
    assert_eq!(b.ping_ms(), -1);
}

#[test]
fn stalled_peer_times_out_without_a_busy_wait() {
    let mut server = server();
    let mut client = player(&mut server, "arena");
    for _ in 0..3 {
        server.poll();
        client.poll();
    }
    let later = Instant::now() + Duration::from_secs(11);
    server.tick(later);
    server.tick(later + Duration::from_secs(11));
    assert_eq!(server.disconnected(), client.peer_id());
    assert_eq!(server.peers("arena"), 0);
    let mut other = player(&mut server, "arena");
    other.tick(later);
    other.tick(later + Duration::from_secs(11));
    assert!(!other.connected());
    assert!(!other.send("dead", false));
}

#[test]
fn hello_limits_and_malformed_frames_do_not_poison_server() {
    let mut server = server();
    assert!(NetClient::connect(HOST, server.port(), "", 10000).is_err());
    assert!(NetClient::connect(HOST, server.port(), &"a".repeat(MAX_ROOM + 1), 10000).is_err());
    assert!(NetServer::listen(HOST, 0, 0).is_err());
    let mut malformed = TcpStream::connect((HOST, server.port())).unwrap();
    malformed.write_all(b"VG\x01\x01\xff\xff\xff\xff").unwrap();
    server.poll();
    until(|| {
        server.poll();
        server.peers.is_empty()
    });
    assert_eq!(server.disconnected(), 0);
    let mut player = player(&mut server, "arena");
    assert!(player.send("accepted", false));
    until(|| server.poll() > 0);
    assert_eq!(server.recv().unwrap().data, "accepted");
}

#[test]
fn fragmented_tcp_frames_and_heartbeats() {
    let tcp = TcpListener::bind((HOST, 0)).unwrap();
    let mut raw = TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
    let now = Instant::now();
    let mut stream = Stream::open(tcp.accept().unwrap().0, now).unwrap();
    raw.write_all(b"VG\x01\x05\x00").unwrap();
    assert!(stream.next(now).unwrap().is_none());
    raw.write_all(b"\x00\x00\x03ab").unwrap();
    assert!(stream.next(now).unwrap().is_none());
    raw.write_all(b"cVG\x01\x05\x00\x00\x00\x01d").unwrap();
    for data in ["abc", "d"] {
        until(|| {
            if let Some((op, value)) = stream.next(now).unwrap() {
                assert_eq!(op, DATA);
                assert_eq!(value, data.as_bytes());
                true
            } else {
                false
            }
        });
    }
    let period = Duration::from_millis(500);
    assert!(stream.maintain(now, period));
    assert!(stream.maintain(now + period, period));
    assert!(
        stream
            .control(PONG, &1u64.to_be_bytes(), now + period * 2)
            .unwrap()
    );
    assert_eq!(stream.ping_ms, 1000);
}

#[test]
fn bounded_backpressure_and_rejected_bad_utf8() {
    let mut inbox = Inbox::default();
    assert!(inbox.push(1, "lobby", false, vec![0xff]).is_err());
    for _ in 0..MAX_MESSAGES {
        inbox.push(1, "lobby", false, vec![]).unwrap();
    }
    assert!(inbox.push(1, "lobby", false, vec![]).is_err());
    assert!(inbox.pop().is_some());
    inbox.push(1, "lobby", false, vec![]).unwrap();
    let tcp = TcpListener::bind((HOST, 0)).unwrap();
    let _client = TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
    let now = Instant::now();
    let mut stream = Stream::open(tcp.accept().unwrap().0, now).unwrap();
    let full = vec![0; MAX_TCP];
    assert!(stream.enqueue(DATA, &full));
    assert!(stream.enqueue(DATA, &full));
    assert!(!stream.enqueue(DATA, b"x"));
}
