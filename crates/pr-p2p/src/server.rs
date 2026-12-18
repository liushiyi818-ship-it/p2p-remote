//! 自建 P2P 信令 + 中继服务端（单端口同时监听 TCP 与 UDP）。
//!
//! - TCP 控制连接用于房间注册、HMAC 令牌互验、候选地址交换与路径选择；
//! - UDP 用于观测各端公网映射地址并协助打洞；
//! - 打洞直连失败时，两端各建立一条 TCP 中继连接，由服务端原样转发字节。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;

use pr_core::{CoreError, Result};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::protocol::{
    client_nonce, hex_u64, random_hex, random_nonzero_u64, read_json_line, validate_room,
    write_json_line, ClientMsg, Role, ServerMsg, PROTOCOL_VERSION,
};
use crate::udp::{decode_hello, UdpHello};

pub const DEFAULT_P2P_PORT: u16 = 7000;
pub const DEFAULT_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const RELAY_PAIR_TIMEOUT: Duration = Duration::from_secs(30);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct P2pServerConfig {
    /// 服务端等待双方上报打洞结果的最长时间，超时即回退中继。
    pub punch_timeout: Duration,
}

impl Default for P2pServerConfig {
    fn default() -> Self {
        Self {
            punch_timeout: DEFAULT_PUNCH_TIMEOUT,
        }
    }
}

pub struct P2pServer {
    tcp: TcpListener,
    udp: UdpSocket,
    config: P2pServerConfig,
}

impl P2pServer {
    pub async fn bind(listen: SocketAddr, config: P2pServerConfig) -> Result<Self> {
        let tcp = TcpListener::bind(listen).await?;
        let local = tcp.local_addr()?;
        let udp = UdpSocket::bind(local).await.map_err(|e| {
            CoreError::Protocol(format!(
                "failed to bind UDP rendezvous socket on {local}: {e}"
            ))
        })?;
        Ok(Self { tcp, udp, config })
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.tcp.local_addr()?)
    }

    pub async fn run(self) -> Result<()> {
        let P2pServer { tcp, udp, config } = self;
        let (event_tx, mut event_rx) = mpsc::unbounded_channel::<Event>();
        let mut core = ServerCore::new(event_tx.clone(), config.punch_timeout);
        let mut conn_seq: u64 = 0;
        let mut udp_buf = vec![0u8; 2048];

        loop {
            tokio::select! {
                accepted = tcp.accept() => {
                    if let Ok((stream, _peer)) = accepted {
                        conn_seq = conn_seq.wrapping_add(1);
                        let conn_id = conn_seq;
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            handle_connection(stream, conn_id, tx).await;
                        });
                    }
                }
                received = udp.recv_from(&mut udp_buf) => {
                    if let Ok((n, src)) = received {
                        if let Some(hello) = decode_hello(&udp_buf[..n]) {
                            core.on_udp_hello(src, hello);
                        }
                    }
                }
                event = event_rx.recv() => {
                    let Some(event) = event else { break; };
                    core.on_event(event);
                }
            }
        }
        Ok(())
    }
}

pub async fn run_server(listen: SocketAddr, config: P2pServerConfig) -> Result<()> {
    P2pServer::bind(listen, config).await?.run().await
}

enum Event {
    ControlOpened {
        conn_id: u64,
        tx: UnboundedSender<ServerMsg>,
        server_nonce: String,
    },
    ControlMsg {
        conn_id: u64,
        msg: ClientMsg,
    },
    ControlClosed(u64),
    RelayConn {
        token: String,
        stream: TcpStream,
    },
    RelayTimeout(u64),
    PunchTimeout {
        room: String,
        session_id: u64,
    },
}

struct ConnInfo {
    tx: UnboundedSender<ServerMsg>,
    server_nonce: String,
}

struct PeerInfo {
    conn_id: u64,
    tx: UnboundedSender<ServerMsg>,
    nonce: String,
    udp_observed: Option<SocketAddr>,
    candidates: Vec<SocketAddr>,
}

struct Room {
    host: PeerInfo,
    guest: Option<PeerInfo>,
    guest_decision: Option<bool>,
    guest_ready: bool,
    punch_started: bool,
    session_id: Option<u64>,
    host_punch: Option<bool>,
    guest_punch: Option<bool>,
}

struct TokenInfo {
    session_id: u64,
    role: Role,
}

#[derive(Default)]
struct RelayPair {
    host: Option<TcpStream>,
    guest: Option<TcpStream>,
}

struct ServerCore {
    conns: HashMap<u64, ConnInfo>,
    rooms: HashMap<String, Room>,
    tokens: HashMap<String, TokenInfo>,
    relays: HashMap<u64, RelayPair>,
    event_tx: UnboundedSender<Event>,
    punch_timeout: Duration,
}

impl ServerCore {
    fn new(event_tx: UnboundedSender<Event>, punch_timeout: Duration) -> Self {
        Self {
            conns: HashMap::new(),
            rooms: HashMap::new(),
            tokens: HashMap::new(),
            relays: HashMap::new(),
            event_tx,
            punch_timeout,
        }
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::ControlOpened {
                conn_id,
                tx,
                server_nonce,
            } => {
                self.conns.insert(conn_id, ConnInfo { tx, server_nonce });
            }
            Event::ControlMsg { conn_id, msg } => self.on_client_msg(conn_id, msg),
            Event::ControlClosed(conn_id) => self.on_closed(conn_id),
            Event::RelayConn { token, stream } => self.on_relay_conn(token, stream),
            Event::RelayTimeout(session_id) => {
                if self.relays.remove(&session_id).is_some() {
                    self.tokens.retain(|_, info| info.session_id != session_id);
                }
            }
            Event::PunchTimeout { room, session_id } => {
                let is_current = self
                    .rooms
                    .get(&room)
                    .is_some_and(|r| r.session_id == Some(session_id));
                if is_current {
                    self.finalize_punch(&room);
                }
            }
        }
    }

    fn on_client_msg(&mut self, conn_id: u64, msg: ClientMsg) {
        match msg {
            ClientMsg::Control | ClientMsg::RelayJoin { .. } => {}
            ClientMsg::HostRegister { room, nonce } => self.on_host_register(conn_id, room, nonce),
            ClientMsg::GuestJoin { room, nonce, proof } => {
                self.on_guest_join(conn_id, room, nonce, proof)
            }
            ClientMsg::HostDecision { accept, proof } => {
                self.on_host_decision(conn_id, accept, proof);
            }
            ClientMsg::GuestReady => self.on_guest_ready(conn_id),
            ClientMsg::PunchResult { ok } => self.on_punch_result(conn_id, ok),
        }
    }

    fn reply(&self, conn_id: u64, msg: ServerMsg) {
        if let Some(conn) = self.conns.get(&conn_id) {
            let _ = conn.tx.send(msg);
        }
    }

    fn conn_bound_to_room(&self, conn_id: u64) -> bool {
        self.rooms.values().any(|room| {
            room.host.conn_id == conn_id
                || room
                    .guest
                    .as_ref()
                    .is_some_and(|guest| guest.conn_id == conn_id)
        })
    }

    fn on_host_register(&mut self, conn_id: u64, room: String, nonce: String) {
        if let Err(err) = validate_room(&room) {
            self.reply(
                conn_id,
                ServerMsg::Error {
                    message: err.to_string(),
                },
            );
            return;
        }
        if self.conn_bound_to_room(conn_id) {
            self.reply(
                conn_id,
                ServerMsg::Error {
                    message: "this connection is already bound to a room".into(),
                },
            );
            return;
        }
        if self.rooms.contains_key(&room) {
            self.reply(
                conn_id,
                ServerMsg::Error {
                    message: format!("room '{room}' is already registered"),
                },
            );
            return;
        }
        let Some(tx) = self.conns.get(&conn_id).map(|c| c.tx.clone()) else {
            return;
        };
        let host = PeerInfo {
            conn_id,
            tx: tx.clone(),
            nonce,
            udp_observed: None,
            candidates: Vec::new(),
        };
        self.rooms.insert(
            room.clone(),
            Room {
                host,
                guest: None,
                guest_decision: None,
                guest_ready: false,
                punch_started: false,
                session_id: None,
                host_punch: None,
                guest_punch: None,
            },
        );
        let _ = tx.send(ServerMsg::Registered { room });
    }

    fn on_guest_join(&mut self, conn_id: u64, room: String, nonce: String, proof: String) {
        if validate_room(&room).is_err() {
            self.reply(
                conn_id,
                ServerMsg::Rejected {
                    reason: "invalid room id".into(),
                },
            );
            return;
        }
        if self.conn_bound_to_room(conn_id) {
            self.reply(
                conn_id,
                ServerMsg::Rejected {
                    reason: "this connection is already bound to a room".into(),
                },
            );
            return;
        }
        let Some((tx, server_nonce)) = self
            .conns
            .get(&conn_id)
            .map(|c| (c.tx.clone(), c.server_nonce.clone()))
        else {
            return;
        };
        let Some(room_state) = self.rooms.get_mut(&room) else {
            let _ = tx.send(ServerMsg::Rejected {
                reason: format!("room '{room}' is not registered"),
            });
            return;
        };
        if room_state.guest.is_some() {
            let _ = tx.send(ServerMsg::Rejected {
                reason: "room is busy with another guest".into(),
            });
            return;
        }
        let host_tx = room_state.host.tx.clone();
        room_state.guest = Some(PeerInfo {
            conn_id,
            tx,
            nonce: nonce.clone(),
            udp_observed: None,
            candidates: Vec::new(),
        });
        room_state.guest_decision = None;
        room_state.guest_ready = false;
        room_state.punch_started = false;
        room_state.session_id = None;
        room_state.host_punch = None;
        room_state.guest_punch = None;
        let _ = host_tx.send(ServerMsg::GuestPending {
            nonce,
            proof,
            server_nonce,
        });
        self.maybe_start_punch(&room);
    }

    fn on_host_decision(&mut self, conn_id: u64, accept: bool, proof: String) {
        let Some(room_id) = self
            .rooms
            .iter()
            .find(|(_, r)| r.host.conn_id == conn_id)
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        let Some(room) = self.rooms.get_mut(&room_id) else {
            return;
        };
        if accept {
            room.guest_decision = Some(true);
            if let Some(guest) = &room.guest {
                let _ = guest.tx.send(ServerMsg::Accepted {
                    host_nonce: room.host.nonce.clone(),
                    proof,
                });
            }
        } else {
            room.guest_decision = Some(false);
            room.guest_ready = false;
            if let Some(guest) = room.guest.take() {
                let _ = guest.tx.send(ServerMsg::Rejected {
                    reason: "host rejected guest (token mismatch)".into(),
                });
            }
        }
        if accept {
            self.maybe_start_punch(&room_id);
        }
    }

    fn on_guest_ready(&mut self, conn_id: u64) {
        let Some(room_id) = self
            .rooms
            .iter()
            .find(|(_, r)| {
                r.guest
                    .as_ref()
                    .is_some_and(|guest| guest.conn_id == conn_id)
            })
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        if let Some(room) = self.rooms.get_mut(&room_id) {
            if room.guest_decision != Some(true) {
                return;
            }
            room.guest_ready = true;
        }
        self.maybe_start_punch(&room_id);
    }

    fn on_punch_result(&mut self, conn_id: u64, ok: bool) {
        let Some(room_id) = self.rooms.iter().find_map(|(id, room)| {
            let matched = room.host.conn_id == conn_id
                || room
                    .guest
                    .as_ref()
                    .is_some_and(|guest| guest.conn_id == conn_id);
            matched.then(|| id.clone())
        }) else {
            return;
        };
        let mut ready = false;
        if let Some(room) = self.rooms.get_mut(&room_id) {
            if room.session_id.is_none() || !room.punch_started {
                return;
            }
            if room.host.conn_id == conn_id {
                room.host_punch = Some(ok);
            } else if room
                .guest
                .as_ref()
                .is_some_and(|guest| guest.conn_id == conn_id)
            {
                room.guest_punch = Some(ok);
            }
            ready = room.host_punch.is_some() && room.guest_punch.is_some();
        }
        if ready {
            self.finalize_punch(&room_id);
        }
    }

    fn on_udp_hello(&mut self, src: SocketAddr, hello: UdpHello) {
        if validate_room(&hello.room).is_err() {
            return;
        }
        let local = hello
            .local_addr
            .as_deref()
            .and_then(|raw| raw.parse::<SocketAddr>().ok());
        let Some(room) = self.rooms.get_mut(&hello.room) else {
            return;
        };
        let peer = match hello.role {
            Role::Host => Some(&mut room.host),
            Role::Guest => room.guest.as_mut(),
        };
        let Some(peer) = peer else {
            return;
        };
        peer.udp_observed = Some(src);
        let mut candidates = vec![src];
        if let Some(local) = local {
            if local != src {
                candidates.push(local);
            }
        }
        peer.candidates = candidates;
        self.maybe_start_punch(&hello.room);
    }

    fn maybe_start_punch(&mut self, room_id: &str) {
        let Some(room) = self.rooms.get(room_id) else {
            return;
        };
        if room.punch_started || !room.guest_ready || room.guest_decision != Some(true) {
            return;
        }
        let Some(guest) = room.guest.as_ref() else {
            return;
        };
        if room.host.udp_observed.is_none() || guest.udp_observed.is_none() {
            return;
        }
        let host_tx = room.host.tx.clone();
        let guest_tx = guest.tx.clone();
        let mut host_candidates = guest.candidates.clone();
        host_candidates.sort();
        host_candidates.dedup();
        let mut guest_candidates = room.host.candidates.clone();
        guest_candidates.sort();
        guest_candidates.dedup();
        let session_id = random_nonzero_u64();
        let timeout = self.punch_timeout;
        let event_tx = self.event_tx.clone();

        let Some(room) = self.rooms.get_mut(room_id) else {
            return;
        };
        room.punch_started = true;
        room.session_id = Some(session_id);
        room.host_punch = None;
        room.guest_punch = None;

        let session_hex = hex_u64(session_id);
        let _ = host_tx.send(ServerMsg::Punch {
            session_id: session_hex.clone(),
            candidates: host_candidates
                .iter()
                .map(|addr| addr.to_string())
                .collect(),
        });
        let _ = guest_tx.send(ServerMsg::Punch {
            session_id: session_hex,
            candidates: guest_candidates
                .iter()
                .map(|addr| addr.to_string())
                .collect(),
        });

        let room_id = room_id.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            let _ = event_tx.send(Event::PunchTimeout {
                room: room_id,
                session_id,
            });
        });
    }

    fn finalize_punch(&mut self, room_id: &str) {
        let Some(info) = self.rooms.get(room_id).and_then(|room| {
            let session_id = room.session_id?;
            let direct = room.host_punch == Some(true) && room.guest_punch == Some(true);
            let host_tx = room.host.tx.clone();
            let guest_tx = room.guest.as_ref().map(|guest| guest.tx.clone());
            Some((session_id, direct, host_tx, guest_tx))
        }) else {
            return;
        };
        let (session_id, direct, host_tx, guest_tx) = info;

        if direct {
            let _ = host_tx.send(ServerMsg::PathDirect {
                session_id: hex_u64(session_id),
            });
            if let Some(guest_tx) = guest_tx {
                let _ = guest_tx.send(ServerMsg::PathDirect {
                    session_id: hex_u64(session_id),
                });
            }
        } else if let Some(guest_tx) = guest_tx {
            let host_token = client_nonce();
            let guest_token = client_nonce();
            self.tokens.insert(
                host_token.clone(),
                TokenInfo {
                    session_id,
                    role: Role::Host,
                },
            );
            self.tokens.insert(
                guest_token.clone(),
                TokenInfo {
                    session_id,
                    role: Role::Guest,
                },
            );
            self.relays.insert(session_id, RelayPair::default());
            let _ = host_tx.send(ServerMsg::PathRelay {
                relay_token: host_token,
            });
            let _ = guest_tx.send(ServerMsg::PathRelay {
                relay_token: guest_token,
            });
            let event_tx = self.event_tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(RELAY_PAIR_TIMEOUT).await;
                let _ = event_tx.send(Event::RelayTimeout(session_id));
            });
        } else {
            let _ = host_tx.send(ServerMsg::Error {
                message: "guest disconnected before path selection".into(),
            });
        }
        self.rooms.remove(room_id);
    }

    fn on_relay_conn(&mut self, token: String, stream: TcpStream) {
        let Some(info) = self.tokens.remove(&token) else {
            return;
        };
        let Some(pair) = self.relays.get_mut(&info.session_id) else {
            return;
        };
        match info.role {
            Role::Host => {
                if pair.host.is_some() {
                    return;
                }
                pair.host = Some(stream);
            }
            Role::Guest => {
                if pair.guest.is_some() {
                    return;
                }
                pair.guest = Some(stream);
            }
        }
        let ready = self
            .relays
            .get(&info.session_id)
            .is_some_and(|pair| pair.host.is_some() && pair.guest.is_some());
        if ready {
            if let Some(pair) = self.relays.remove(&info.session_id) {
                if let (Some(mut host), Some(mut guest)) = (pair.host, pair.guest) {
                    tokio::spawn(async move {
                        let _ = tokio::io::copy_bidirectional(&mut host, &mut guest).await;
                    });
                }
            }
        }
    }

    fn on_closed(&mut self, conn_id: u64) {
        self.conns.remove(&conn_id);
        let hosted: Vec<String> = self
            .rooms
            .iter()
            .filter(|(_, room)| room.host.conn_id == conn_id)
            .map(|(room_id, _)| room_id.clone())
            .collect();
        for room_id in hosted {
            if let Some(room) = self.rooms.remove(&room_id) {
                if let Some(guest) = room.guest {
                    let _ = guest.tx.send(ServerMsg::Error {
                        message: "host disconnected".into(),
                    });
                }
            }
        }
        let guest_rooms: Vec<String> = self
            .rooms
            .iter()
            .filter(|(_, room)| {
                room.guest
                    .as_ref()
                    .is_some_and(|guest| guest.conn_id == conn_id)
            })
            .map(|(room_id, _)| room_id.clone())
            .collect();
        for room_id in guest_rooms {
            let Some(room) = self.rooms.get_mut(&room_id) else {
                continue;
            };
            room.guest = None;
            room.guest_decision = None;
            room.guest_ready = false;
            room.punch_started = false;
            room.session_id = None;
            room.host_punch = None;
            room.guest_punch = None;
            let _ = room.host.tx.send(ServerMsg::Error {
                message: "guest disconnected".into(),
            });
        }
    }
}

async fn handle_connection(mut stream: TcpStream, conn_id: u64, event_tx: UnboundedSender<Event>) {
    let _ = stream.set_nodelay(true);
    let Ok(Ok(first_line)) =
        tokio::time::timeout(HANDSHAKE_TIMEOUT, read_json_line(&mut stream)).await
    else {
        return;
    };
    let Ok(first_msg) = serde_json::from_str::<ClientMsg>(&first_line) else {
        return;
    };
    match first_msg {
        ClientMsg::Control => {
            let server_nonce = random_hex(16);
            let hello = ServerMsg::Hello {
                nonce: server_nonce.clone(),
                version: PROTOCOL_VERSION,
            };
            if write_json_line(&mut stream, &hello).await.is_err() {
                return;
            }
            let (mut reader, mut writer) = stream.into_split();
            let (tx, mut rx) = mpsc::unbounded_channel::<ServerMsg>();
            tokio::spawn(async move {
                while let Some(msg) = rx.recv().await {
                    if write_json_line(&mut writer, &msg).await.is_err() {
                        break;
                    }
                }
            });
            if event_tx
                .send(Event::ControlOpened {
                    conn_id,
                    tx,
                    server_nonce,
                })
                .is_err()
            {
                return;
            }
            loop {
                let Ok(line) = read_json_line(&mut reader).await else {
                    break;
                };
                if let Ok(msg) = serde_json::from_str::<ClientMsg>(&line) {
                    if event_tx.send(Event::ControlMsg { conn_id, msg }).is_err() {
                        break;
                    }
                }
            }
            let _ = event_tx.send(Event::ControlClosed(conn_id));
        }
        ClientMsg::RelayJoin { token } => {
            let _ = event_tx.send(Event::RelayConn { token, stream });
        }
        _ => {}
    }
}
