//! Networking has its own lifetime so a server can bind before Window.open.
//! Sockets and inboxes stay on the thread that created them.
use super::*;
use std::{collections::HashMap, io};
use velo_game::net::{NetClient, NetServer, Packet};

enum Socket {
    Server(NetServer),
    Client(NetClient),
}
struct Endpoint {
    socket: Socket,
    current: Option<Packet>,
}

#[derive(Default)]
struct Network {
    sockets: HashMap<i64, Endpoint>,
    next: i64,
    error: String,
}
impl Network {
    fn register(&mut self, result: io::Result<Socket>) -> i64 {
        match result {
            Ok(socket) => {
                self.next += 1;
                self.sockets.insert(
                    self.next,
                    Endpoint {
                        socket,
                        current: None,
                    },
                );
                self.error.clear();
                self.next
            }
            Err(e) => {
                self.error = e.to_string();
                0
            }
        }
    }
}
thread_local! {static NETWORK:RefCell<Network>=RefCell::new(Network::default());}
fn endpoint<T: Default>(id: i64, f: impl FnOnce(&mut Endpoint) -> T) -> T {
    NETWORK.with(|n| {
        n.borrow_mut()
            .sockets
            .get_mut(&id)
            .map(f)
            .unwrap_or_default()
    })
}
fn packet<T: Default>(id: i64, f: impl FnOnce(&Packet) -> T) -> T {
    endpoint(id, |s| s.current.as_ref().map(f).unwrap_or_default())
}
fn server<T: Default>(id: i64, f: impl FnOnce(&mut NetServer) -> T) -> T {
    endpoint(id, |s| match &mut s.socket {
        Socket::Server(v) => f(v),
        _ => T::default(),
    })
}
fn client<T: Default>(id: i64, f: impl FnOnce(&mut NetClient) -> T) -> T {
    endpoint(id, |s| match &mut s.socket {
        Socket::Client(v) => f(v),
        _ => T::default(),
    })
}
fn port(value: i64) -> io::Result<u16> {
    u16::try_from(value)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "port must be 0..65535"))
}

std_exports! {
    fn velo_game_net_listen(host,number,timeout) {
        let host=text(host)?;
        let socket=port(number).and_then(|p|NetServer::listen(host,p,timeout as u64)).map(Socket::Server);
        Ok(NETWORK.with(|n|n.borrow_mut().register(socket)))
    }
    fn velo_game_net_connect(host,number,room,timeout) {
        let (host,room)=(text(host)?,text(room)?);
        let socket=port(number).and_then(|p|NetClient::connect(host,p,room,timeout as u64)).map(Socket::Client);
        Ok(NETWORK.with(|n|n.borrow_mut().register(socket)))
    }
    fn velo_game_net_error(){string(NETWORK.with(|n|n.borrow().error.clone()))}
    fn velo_game_net_port(id){Ok(server(id,|s|s.port()) as i64)}
    fn velo_game_net_valid(id){
        Ok(endpoint(id,|v|match &v.socket{
            Socket::Client(c)=>c.alive(),Socket::Server(_)=>true
        }) as i64)
    }
    fn velo_game_net_close(id){
        NETWORK.with(|n|{n.borrow_mut().sockets.remove(&id);});
        Ok(0)
    }
    fn velo_game_net_poll(id){
        Ok(endpoint(id,|v|match &mut v.socket{
            Socket::Client(c)=>c.poll(),Socket::Server(s)=>s.poll()
        }) as i64)
    }
    fn velo_game_net_recv(id){
        Ok(endpoint(id,|v|{
            v.current=match &mut v.socket{
                Socket::Client(c)=>c.recv(),Socket::Server(s)=>s.recv()
            };
            v.current.is_some()
        }) as i64)
    }
    fn velo_game_net_data(id){
        string(endpoint(id,|v|v.current.as_mut().map(|p|std::mem::take(&mut p.data)).unwrap_or_default()))
    }
    fn velo_game_net_peer(id){Ok(packet(id,|p|p.peer))}
    fn velo_game_net_room(id){string(packet(id,|p|p.room.clone()))}
    fn velo_game_net_udp(id){Ok(packet(id,|p|p.udp) as i64)}
    fn velo_game_net_send(id,peer,data,udp){
        let data=text(data)?;
        if data.is_empty(){return Ok(0);}
        Ok(endpoint(id,|v|match &mut v.socket{
            Socket::Client(c)=>c.send(data,udp!=0),Socket::Server(s)=>s.send(peer,data,udp!=0)
        }) as i64)
    }
    fn velo_game_net_broadcast(id,data,room,udp){
        let (data,room)=(text(data)?,text(room)?);
        if data.is_empty(){return Ok(0);}
        Ok(server(id,|s|s.broadcast(data,room,udp!=0)) as i64)
    }
    fn velo_game_net_disconnected(id){Ok(server(id,NetServer::disconnected))}
    fn velo_game_net_peers(id,room){
        let room=text(room)?;
        Ok(server(id,|s|s.peers(room)) as i64)
    }
    fn velo_game_net_connected(id){Ok(client(id,|c|c.connected()) as i64)}
    fn velo_game_net_udp_ready(id){Ok(client(id,|c|c.udp_ready()) as i64)}
    fn velo_game_net_ping_ms(id){Ok(client(id,|c|Some(c.ping_ms())).unwrap_or(-1))}
    fn velo_game_net_peer_id(id){Ok(client(id,|c|c.peer_id()))}
    fn velo_game_net_join(id,room){
        let room=text(room)?;
        Ok(client(id,|c|c.join(room)) as i64)
    }
    fn velo_game_net_current_room(id){string(client(id,|c|c.room().to_owned()))}
}
