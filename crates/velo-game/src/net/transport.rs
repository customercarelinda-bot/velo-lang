//! Both transports share a versioned prefix. Multiplayer traffic is plaintext:
//! the session cookie binds a datagram source to a TCP handshake, not a login.
use std::{
    collections::VecDeque,
    io::{self, ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream, UdpSocket},
    time::{Duration, Instant},
};

const PREFIX: [u8; 3] = *b"VG\x01";
const HEADER: usize = 8;
pub(super) const MAX_TCP: usize = 1024 * 1024;
const MAX_OUT: usize = MAX_TCP * 2 + 2 * HEADER;
pub(super) const MAX_UDP: usize = 1152;
const UDP_HEADER: usize = 36;
pub(super) const DATAGRAM: usize = MAX_UDP + UDP_HEADER;
pub(super) const MAX_ROOM: usize = 96;
pub(super) const JOIN: u8 = 1;
pub(super) const WELCOME: u8 = 2;
pub(super) const PING: u8 = 3;
pub(super) const PONG: u8 = 4;
pub(super) const DATA: u8 = 5;
pub(super) const PROBE: u8 = 6;
pub(super) const READY: u8 = 7;

pub(super) fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid VeloPlay frame")
}

pub(super) fn valid_room(room: &str) -> bool {
    !room.trim().is_empty() && room.len() <= MAX_ROOM && !room.contains(char::is_control)
}

/// Unconsumed bytes survive partial reads and partial writes. Memory is bounded
/// independently for each peer, including peers which never read their socket.
pub(super) struct Stream {
    socket: TcpStream,
    input: Vec<u8>,
    start: usize,
    output: VecDeque<u8>,
    pub(super) last_seen: Instant,
    pub(super) next_ping: Instant,
    pings: VecDeque<(u64, Instant)>,
    pub(super) ping_ms: i64,
    nonce: u64,
    pub(super) broken: bool,
}
impl Stream {
    pub(super) fn open(socket: TcpStream, now: Instant) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            input: vec![],
            start: 0,
            output: VecDeque::new(),
            last_seen: now,
            next_ping: now,
            pings: VecDeque::new(),
            ping_ms: -1,
            nonce: 0,
            broken: false,
        })
    }
    pub(super) fn socket_shutdown(&self) -> io::Result<()> {
        self.socket.shutdown(std::net::Shutdown::Both)
    }
    pub(super) fn enqueue(&mut self, op: u8, data: &[u8]) -> bool {
        if self.broken || data.len() > MAX_TCP || self.output.len() + HEADER + data.len() > MAX_OUT
        {
            return false;
        }
        self.output.extend(PREFIX);
        self.output.push_back(op);
        self.output.extend((data.len() as u32).to_be_bytes());
        self.output.extend(data);
        true
    }
    pub(super) fn flush(&mut self) -> bool {
        // Bound the work spent on one player in one tick.
        for _ in 0..16 {
            if self.output.is_empty() {
                break;
            }
            match self.socket.write(self.output.as_slices().0) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Ok(0) | Err(_) => {
                    self.broken = true;
                    break;
                }
                Ok(n) => {
                    self.output.drain(..n);
                }
            }
        }
        !self.broken
    }
    pub(super) fn send(&mut self, op: u8, data: &[u8]) -> bool {
        self.enqueue(op, data) && self.flush()
    }
    pub(super) fn maintain(&mut self, now: Instant, period: Duration) -> bool {
        if now >= self.next_ping {
            self.nonce = self.nonce.wrapping_add(1);
            if !self.enqueue(PING, &self.nonce.to_be_bytes()) {
                return false;
            }
            self.next_ping = now + period;
            if self.pings.len() == 32 {
                self.pings.pop_front();
            }
            self.pings.push_back((self.nonce, now));
        }
        self.flush()
    }
    /// Consume protocol-only frames. A delayed echo must match its original
    /// send time even if newer probes have already been sent.
    pub(super) fn control(&mut self, op: u8, data: &[u8], now: Instant) -> io::Result<bool> {
        match op {
            PING if data.len() == 8 && self.enqueue(PONG, data) => Ok(true),
            PONG if data.len() == 8 => {
                if let Some(i) = self
                    .pings
                    .iter()
                    .position(|(nonce, _)| nonce.to_be_bytes() == data)
                {
                    let (_, instant) = self.pings.remove(i).unwrap();
                    self.ping_ms = now.saturating_duration_since(instant).as_millis() as i64;
                }
                Ok(true)
            }
            PING | PONG => Err(invalid()),
            _ => Ok(false),
        }
    }
    pub(super) fn next(&mut self, now: Instant) -> io::Result<Option<(u8, Vec<u8>)>> {
        loop {
            let unread = &self.input[self.start..];
            if unread.len() >= HEADER {
                let len = u32::from_be_bytes(unread[4..8].try_into().unwrap()) as usize;
                if unread[..3] != PREFIX || len > MAX_TCP {
                    return Err(invalid());
                }
                if unread.len() >= HEADER + len {
                    let frame = (unread[3], unread[HEADER..HEADER + len].to_vec());
                    self.start += HEADER + len;
                    self.last_seen = now;
                    return Ok(Some(frame));
                }
            }
            if self.start != 0 {
                self.input.drain(..self.start);
                self.start = 0;
            }
            let mut buf = [0u8; 8192];
            match self.socket.read(&mut buf) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.input.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

/// Layout: magic/version/type | peer id | random cookie | sequence | bytes.
/// All multi-byte integers are big endian. No retransmission of game snapshots.
pub(super) struct Datagram<'a> {
    pub(super) op: u8,
    pub(super) peer: i64,
    pub(super) cookie: [u8; 16],
    pub(super) sequence: u64,
    pub(super) data: &'a [u8],
}
impl<'a> Datagram<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Option<Self> {
        if !(UDP_HEADER..=DATAGRAM).contains(&bytes.len()) || bytes[..3] != PREFIX {
            return None;
        }
        let op = bytes[3];
        if !matches!(op, DATA | PROBE | READY) || op != DATA && bytes.len() != UDP_HEADER {
            return None;
        }
        Some(Self {
            op,
            peer: i64::from_be_bytes(bytes[4..12].try_into().ok()?),
            cookie: bytes[12..28].try_into().ok()?,
            sequence: u64::from_be_bytes(bytes[28..36].try_into().ok()?),
            data: &bytes[UDP_HEADER..],
        })
    }
}
#[derive(Default)]
pub(super) struct Route {
    pub(super) peer: i64,
    pub(super) cookie: [u8; 16],
    pub(super) address: Option<SocketAddr>,
    last: Option<Instant>,
    incoming: u64,
    outgoing: u64,
}
impl Route {
    pub(super) fn new(peer: i64, cookie: [u8; 16]) -> Self {
        Self {
            peer,
            cookie,
            ..Self::default()
        }
    }
    pub(super) fn ready(&self, now: Instant, timeout: Duration) -> bool {
        self.last
            .is_some_and(|t| now.saturating_duration_since(t) < timeout)
    }
    /// Only a successful authenticated probe may establish a new UDP address.
    /// An out-of-order or repeated sequence cannot rewind player state.
    pub(super) fn accept(
        &mut self,
        packet: &Datagram<'_>,
        source: SocketAddr,
        now: Instant,
    ) -> bool {
        if self.peer == 0
            || packet.peer != self.peer
            || packet.cookie != self.cookie
            || packet.sequence <= self.incoming
        {
            return false;
        }
        if packet.op == PROBE {
            self.address = Some(source);
        }
        if Some(source) != self.address {
            return false;
        }
        self.incoming = packet.sequence;
        self.last = Some(now);
        true
    }
    pub(super) fn send(&mut self, udp: &UdpSocket, op: u8, data: &[u8], client: bool) -> bool {
        let Some(addr) = self.address else {
            return false;
        };
        if data.len() > MAX_UDP {
            return false;
        }
        let Some(seq) = self.outgoing.checked_add(1) else {
            return false;
        };
        self.outgoing = seq;
        let mut frame = [0u8; DATAGRAM];
        frame[..3].copy_from_slice(&PREFIX);
        frame[3] = op;
        frame[4..12].copy_from_slice(&self.peer.to_be_bytes());
        frame[12..28].copy_from_slice(&self.cookie);
        frame[28..36].copy_from_slice(&seq.to_be_bytes());
        let len = UDP_HEADER + data.len();
        frame[UDP_HEADER..len].copy_from_slice(data);
        let sent = if client {
            udp.send(&frame[..len])
        } else {
            udp.send_to(&frame[..len], addr)
        };
        matches!(sent,Ok(n) if n==len)
    }
}
