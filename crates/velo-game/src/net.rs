//! A frame-driven TCP and UDP transport. No worker threads, no borrowed
//! foreign memory and no implicit global world. Poll each endpoint regularly,
//! including while paused. Use TLS/a VPN elsewhere for untrusted networks.
#[cfg(test)]
mod tests;
mod transport;
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, ErrorKind},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};
use transport::*;

const MAX_PEERS: usize = 256;
const MAX_MESSAGES: usize = 1024;
const MAX_BUFFERED: usize = 4 * MAX_TCP;
const FRAMES_PER_TICK: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Sender assigned by the listening endpoint. Zero denotes the server.
    pub peer: i64,
    pub room: String,
    pub data: String,
    pub udp: bool,
}

#[derive(Default)]
struct Inbox {
    bytes: usize,
    pending: VecDeque<Packet>,
}
impl Inbox {
    fn push(&mut self, peer: i64, room: &str, udp: bool, bytes: Vec<u8>) -> io::Result<()> {
        if self.pending.len() >= MAX_MESSAGES || self.bytes + bytes.len() > MAX_BUFFERED {
            // A reliable stream is disconnected rather than silently delivering
            // an incomplete operation log. UDP snapshots are best-effort.
            return Err(io::Error::new(ErrorKind::OutOfMemory, "game inbox is full"));
        }
        let data = String::from_utf8(bytes).map_err(|_| invalid())?;
        self.bytes += data.len();
        self.pending.push_back(Packet {
            peer,
            room: room.to_owned(),
            data,
            udp,
        });
        Ok(())
    }
    fn pop(&mut self) -> Option<Packet> {
        let packet = self.pending.pop_front()?;
        self.bytes -= packet.data.len();
        Some(packet)
    }
}

#[derive(Clone, Copy)]
struct Timing {
    timeout: Duration,
    period: Duration,
}
impl Timing {
    fn new(timeout_ms: u64) -> io::Result<Self> {
        if !(100..=3_600_000).contains(&timeout_ms) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "timeout_ms must be 100..3600000",
            ));
        }
        let timeout = Duration::from_millis(timeout_ms);
        Ok(Self {
            timeout,
            period: (timeout / 4).min(Duration::from_millis(500)),
        })
    }
}

struct Peer {
    stream: Stream,
    room: String,
    udp: Route,
    accepted: Instant,
}
impl Peer {
    fn poll(&mut self, id: i64, now: Instant, timing: Timing, inbox: &mut Inbox) -> io::Result<()> {
        for _ in 0..FRAMES_PER_TICK {
            let Some((op, bytes)) = self.stream.next(now)? else {
                break;
            };
            if self.stream.control(op, &bytes, now)? {
                continue;
            }
            match op {
                JOIN => {
                    let room = String::from_utf8(bytes).map_err(|_| invalid())?;
                    if !valid_room(&room) {
                        return Err(invalid());
                    }
                    // A new room always requires a new cookie. In-flight UDP
                    // snapshots from the previous room cannot enter this one.
                    let mut cookie = [0u8; 16];
                    getrandom::fill(&mut cookie)
                        .map_err(|_| io::Error::other("session randomness unavailable"))?;
                    self.udp = Route::new(id, cookie);
                    self.room = room;
                    let mut response = id.to_be_bytes().to_vec();
                    response.extend(cookie);
                    response.extend(self.room.as_bytes());
                    if !self.stream.enqueue(WELCOME, &response) {
                        return Err(invalid());
                    }
                }
                DATA if !self.room.is_empty() => inbox.push(id, &self.room, false, bytes)?,
                _ => return Err(invalid()),
            }
        }
        let last = if self.room.is_empty() {
            self.accepted
        } else {
            self.stream.last_seen
        };
        if now.saturating_duration_since(last) >= timing.timeout
            || !self.stream.maintain(now, timing.period)
        {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    }
    fn send(&mut self, sock: &UdpSocket, message: &str, udp: bool, timeout: Duration) -> bool {
        if self.room.is_empty() {
            return false;
        }
        if udp {
            self.udp.ready(Instant::now(), timeout)
                && self.udp.send(sock, DATA, message.as_bytes(), false)
        } else {
            self.stream.send(DATA, message.as_bytes())
        }
    }
}

pub struct NetServer {
    tcp: TcpListener,
    udp: UdpSocket,
    peers: BTreeMap<i64, Peer>,
    next_id: i64,
    inbox: Inbox,
    lost: VecDeque<i64>,
    timing: Timing,
    port: u16,
}
impl NetServer {
    /// Both transports use this port. Port zero selects an ephemeral pair.
    pub fn listen(host: &str, port: u16, timeout_ms: u64) -> io::Result<Self> {
        let timing = Timing::new(timeout_ms)?;
        // Another program may already be using the same ephemeral UDP port.
        for _ in 0..8 {
            let tcp = TcpListener::bind((host, port))?;
            let bound = tcp.local_addr()?;
            let udp = match UdpSocket::bind(bound) {
                Err(e) if port == 0 && e.kind() == ErrorKind::AddrInUse => continue,
                other => other?,
            };
            tcp.set_nonblocking(true)?;
            udp.set_nonblocking(true)?;
            return Ok(Self {
                tcp,
                udp,
                peers: BTreeMap::new(),
                next_id: 1,
                inbox: Inbox::default(),
                lost: VecDeque::new(),
                timing,
                port: bound.port(),
            });
        }
        Err(ErrorKind::AddrInUse.into())
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn peers(&self, room: &str) -> usize {
        self.peers
            .values()
            .filter(|p| !p.room.is_empty() && p.room == room)
            .count()
    }
    pub fn disconnected(&mut self) -> i64 {
        self.lost.pop_front().unwrap_or(0)
    }
    pub fn send(&mut self, peer: i64, data: &str, udp: bool) -> bool {
        self.peers
            .get_mut(&peer)
            .is_some_and(|p| p.send(&self.udp, data, udp, self.timing.timeout))
    }
    /// Returns true only when there was at least one recipient and every
    /// matching peer accepted the send. Other rooms are never included.
    pub fn broadcast(&mut self, data: &str, room: &str, udp: bool) -> bool {
        let mut any = false;
        let mut all = true;
        for peer in self.peers.values_mut().filter(|p| p.room == room) {
            any = true;
            all &= peer.send(&self.udp, data, udp, self.timing.timeout);
        }
        any && all
    }
    pub fn recv(&mut self) -> Option<Packet> {
        self.inbox.pop()
    }
    pub fn poll(&mut self) -> usize {
        self.tick(Instant::now())
    }
    fn tick(&mut self, now: Instant) -> usize {
        for _ in 0..32 {
            let Ok((socket, _)) = self.tcp.accept() else {
                break;
            };
            if self.peers.len() >= MAX_PEERS {
                continue;
            }
            let Ok(stream) = Stream::open(socket, now) else {
                continue;
            };
            let id = self.next_id;
            self.next_id += 1;
            self.peers.insert(
                id,
                Peer {
                    stream,
                    room: String::new(),
                    udp: Route::default(),
                    accepted: now,
                },
            );
        }
        self.peers.retain(|&id, peer| {
            if peer.poll(id, now, self.timing, &mut self.inbox).is_ok() {
                return true;
            }
            if !peer.room.is_empty() {
                if self.lost.len() == MAX_MESSAGES {
                    self.lost.pop_front();
                }
                self.lost.push_back(id);
            }
            false
        });
        let mut bytes = [0; DATAGRAM + 1];
        for _ in 0..MAX_MESSAGES {
            let (n, from) = match self.udp.recv_from(&mut bytes) {
                Ok(value) => value,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => continue,
            };
            let Some(packet) = Datagram::parse(&bytes[..n]) else {
                continue;
            };
            let Some(peer) = self.peers.get_mut(&packet.peer) else {
                continue;
            };
            if !matches!(packet.op, PROBE | DATA) || !peer.udp.accept(&packet, from, now) {
                continue;
            }
            if packet.op == PROBE {
                peer.udp.send(&self.udp, READY, &[], false);
            } else {
                let _ = self
                    .inbox
                    .push(packet.peer, &peer.room, true, packet.data.to_vec());
            }
        }
        self.inbox.pending.len()
    }
}

pub struct NetClient {
    stream: Stream,
    udp: UdpSocket,
    server: SocketAddr,
    endpoint: Route,
    next_probe: Instant,
    timing: Timing,
    room: String,
    inbox: Inbox,
    alive: bool,
    joining: bool,
}
impl NetClient {
    /// DNS and initial TCP connect happen here. The greeting and UDP endpoint
    /// registration are driven by poll(), so local peers can share one thread.
    pub fn connect(host: &str, port: u16, room: &str, timeout_ms: u64) -> io::Result<Self> {
        if !valid_room(room) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "invalid game room"));
        }
        let timing = Timing::new(timeout_ms)?;
        let mut failure = io::Error::from(ErrorKind::AddrNotAvailable);
        for server in (host, port).to_socket_addrs()? {
            let socket = match TcpStream::connect_timeout(
                &server,
                timing.timeout.min(Duration::from_secs(3)),
            ) {
                Ok(s) => s,
                Err(e) => {
                    failure = e;
                    continue;
                }
            };
            let local = socket.local_addr()?;
            let udp = UdpSocket::bind(SocketAddr::new(local.ip(), 0))?;
            udp.set_nonblocking(true)?;
            udp.connect(server)?;
            let now = Instant::now();
            let mut stream = Stream::open(socket, now)?;
            if !stream.send(JOIN, room.as_bytes()) {
                return Err(ErrorKind::BrokenPipe.into());
            }
            return Ok(Self {
                stream,
                udp,
                server,
                endpoint: Route::default(),
                next_probe: now,
                timing,
                room: String::new(),
                inbox: Inbox::default(),
                alive: true,
                joining: true,
            });
        }
        Err(failure)
    }
    pub fn connected(&self) -> bool {
        self.alive && self.endpoint.peer != 0
    }
    pub fn alive(&self) -> bool {
        self.alive
    }
    pub fn udp_ready(&self) -> bool {
        self.connected()
            && !self.joining
            && self.endpoint.ready(Instant::now(), self.timing.timeout)
    }
    pub fn peer_id(&self) -> i64 {
        self.endpoint.peer
    }
    pub fn ping_ms(&self) -> i64 {
        if self.connected() {
            self.stream.ping_ms
        } else {
            -1
        }
    }
    pub fn room(&self) -> &str {
        &self.room
    }
    pub fn join(&mut self, room: &str) -> bool {
        if !self.connected() || self.joining || !valid_room(room) {
            return false;
        }
        self.joining = self.stream.send(JOIN, room.as_bytes());
        self.joining
    }
    pub fn send(&mut self, data: &str, udp: bool) -> bool {
        if udp {
            self.udp_ready() && self.endpoint.send(&self.udp, DATA, data.as_bytes(), true)
        } else {
            self.alive && self.stream.send(DATA, data.as_bytes())
        }
    }
    pub fn recv(&mut self) -> Option<Packet> {
        self.inbox.pop()
    }
    pub fn poll(&mut self) -> usize {
        self.tick(Instant::now())
    }
    fn tick(&mut self, now: Instant) -> usize {
        if self.alive && self.pump(now).is_err() {
            self.alive = false;
            let _ = self.stream.socket_shutdown();
        }
        self.inbox.pending.len()
    }
    fn pump(&mut self, now: Instant) -> io::Result<()> {
        for _ in 0..FRAMES_PER_TICK {
            let Some((op, data)) = self.stream.next(now)? else {
                break;
            };
            if self.stream.control(op, &data, now)? {
                continue;
            }
            match op {
                WELCOME if self.joining && data.len() > 24 => {
                    let id = i64::from_be_bytes(data[..8].try_into().unwrap());
                    let cookie = data[8..24].try_into().unwrap();
                    let room = std::str::from_utf8(&data[24..]).map_err(|_| invalid())?;
                    if !valid_room(room) || id <= 0 || (self.peer_id() != 0 && self.peer_id() != id)
                    {
                        return Err(invalid());
                    }
                    self.room = room.to_owned();
                    self.endpoint = Route::new(id, cookie);
                    self.endpoint.address = Some(self.server);
                    self.joining = false;
                    self.next_probe = now;
                }
                DATA if self.connected() => self.inbox.push(0, &self.room, false, data)?,
                _ => return Err(invalid()),
            }
        }
        if now.saturating_duration_since(self.stream.last_seen) >= self.timing.timeout
            || !self.stream.maintain(now, self.timing.period)
        {
            return Err(ErrorKind::TimedOut.into());
        }
        if !self.joining && now >= self.next_probe {
            self.endpoint.send(&self.udp, PROBE, &[], true);
            self.next_probe = now + self.timing.period;
        }
        let mut bytes = [0u8; DATAGRAM + 1];
        for _ in 0..FRAMES_PER_TICK {
            let n = match self.udp.recv(&mut bytes) {
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => continue,
            };
            let Some(packet) = Datagram::parse(&bytes[..n]) else {
                continue;
            };
            if !matches!(packet.op, DATA | READY)
                || !self.endpoint.accept(&packet, self.server, now)
            {
                continue;
            }
            if packet.op == DATA && !self.joining {
                let _ = self.inbox.push(0, &self.room, true, packet.data.to_vec());
            }
        }
        Ok(())
    }
}
