//! P2P 客户端：房间加入/注册、UDP 打洞、直连或中继路径选择与隧道建立。

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use pr_core::{CoreError, Result};
use pr_net::connect_tcp_with_timeout;
use tokio::net::{TcpStream, UdpSocket};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::protocol::{
    client_nonce, guest_proof, host_proof, parse_session_id, read_json_line, validate_room,
    validate_token, write_json_line, ClientMsg, Role, ServerMsg, PROTOCOL_VERSION,
};
use crate::tunnel::TunnelTransport;
use crate::udp::{
    encode_hello, encode_punch, parse_punch, ReliableUdpChannel, KIND_PUNCH, KIND_PUNCH_ACK,
};

pub const DEFAULT_PUNCH_WINDOW: Duration = Duration::from_millis(1500);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub server: SocketAddr,
    pub room: String,
    pub token: String,
    /// 主机侧本地要暴露的 TCP 服务地址（例如 Windows RDP 的 127.0.0.1:3389）。
    pub target: SocketAddr,
    pub punch_window: Duration,
    /// 跳过 UDP 打洞直接走中继（防火墙限制 UDP 或调试时使用）。
    pub force_relay: bool,
}

impl HostConfig {
    pub fn new(
        server: SocketAddr,
        room: impl Into<String>,
        token: impl Into<String>,
        target: SocketAddr,
    ) -> Self {
        Self {
            server,
            room: room.into(),
            token: token.into(),
            target,
            punch_window: DEFAULT_PUNCH_WINDOW,
            force_relay: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GuestConfig {
    pub server: SocketAddr,
    pub room: String,
    pub token: String,
    pub punch_window: Duration,
    /// 跳过 UDP 打洞直接走中继。
    pub force_relay: bool,
}

impl GuestConfig {
    pub fn new(server: SocketAddr, room: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            server,
            room: room.into(),
            token: token.into(),
            punch_window: DEFAULT_PUNCH_WINDOW,
            force_relay: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelPath {
    /// 直连：UDP 打洞成功后两端直接收发，不经过服务端流量。
    Direct,
    /// 中继：经服务端 TCP 转发。
    Relay,
}

impl fmt::Display for TunnelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => write!(f, "direct (UDP P2P)"),
            Self::Relay => write!(f, "relay (TCP via server)"),
        }
    }
}

pub struct Established {
    pub transport: TunnelTransport,
    pub path: TunnelPath,
    pub peer_addr: Option<SocketAddr>,
}

impl fmt::Debug for Established {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Established")
            .field("path", &self.path)
            .field("peer_addr", &self.peer_addr)
            .finish_non_exhaustive()
    }
}

struct HelloTask {
    handle: JoinHandle<()>,
}

impl Drop for HelloTask {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn spawn_udp_hello(
    udp: Arc<UdpSocket>,
    server: SocketAddr,
    role: Role,
    room: String,
    local: Option<SocketAddr>,
) -> HelloTask {
    let packet = encode_hello(role, &room, local);
    let handle = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(200));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if udp.send_to(&packet, server).await.is_err() {
                break;
            }
        }
    });
    HelloTask { handle }
}

async fn local_udp_candidate(server: SocketAddr, udp: &UdpSocket) -> Option<SocketAddr> {
    let port = udp.local_addr().ok()?.port();
    let probe = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    probe.connect(server).await.ok()?;
    let ip = probe.local_addr().ok()?.ip();
    if ip.is_unspecified() {
        None
    } else {
        Some(SocketAddr::new(ip, port))
    }
}

fn ensure_ipv4(server: SocketAddr) -> Result<()> {
    if server.is_ipv6() {
        return Err(CoreError::Protocol(
            "IPv6 P2P endpoints are not supported yet; use an IPv4 endpoint".into(),
        ));
    }
    Ok(())
}

async fn read_server_msg(stream: &mut TcpStream) -> Result<ServerMsg> {
    let line = read_json_line(stream).await?;
    serde_json::from_str(&line)
        .map_err(|e| CoreError::Protocol(format!("invalid server message: {e}")))
}

async fn write_client_msg(stream: &mut TcpStream, msg: &ClientMsg) -> Result<()> {
    write_json_line(stream, msg).await
}

async fn connect_control(server: SocketAddr) -> Result<(TcpStream, String)> {
    let mut stream = connect_tcp_with_timeout(server, CONNECT_TIMEOUT).await?;
    write_client_msg(&mut stream, &ClientMsg::Control).await?;
    match read_server_msg(&mut stream).await? {
        ServerMsg::Hello { nonce, version } => {
            if version != PROTOCOL_VERSION {
                return Err(CoreError::Protocol(format!(
                    "unsupported P2P protocol version {version} (expected {PROTOCOL_VERSION})"
                )));
            }
            Ok((stream, nonce))
        }
        other => Err(CoreError::Protocol(format!(
            "unexpected server greeting: {other:?}"
        ))),
    }
}

struct PunchOutcome {
    ok: bool,
    peer_addr: Option<SocketAddr>,
}

async fn run_punch(
    udp: &UdpSocket,
    session_id: u64,
    candidates: &[String],
    window: Duration,
    force_relay: bool,
) -> PunchOutcome {
    if force_relay {
        return PunchOutcome {
            ok: false,
            peer_addr: None,
        };
    }
    let parsed: Vec<SocketAddr> = candidates
        .iter()
        .filter_map(|raw| raw.parse::<SocketAddr>().ok())
        .collect();
    if parsed.is_empty() {
        return PunchOutcome {
            ok: false,
            peer_addr: None,
        };
    }

    let deadline = Instant::now() + window;
    let mut next_send = Instant::now();
    let mut peer_addr = None;
    let mut ok = false;
    let mut buf = [0u8; 256];
    let punch_packet = encode_punch(KIND_PUNCH, session_id);

    while Instant::now() < deadline {
        if next_send <= Instant::now() {
            for candidate in &parsed {
                let _ = udp.send_to(&punch_packet, candidate).await;
            }
            next_send = Instant::now() + Duration::from_millis(100);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let wait = remaining.min(Duration::from_millis(60));
        if let Ok(Ok((n, src))) = tokio::time::timeout(wait, udp.recv_from(&mut buf)).await {
            let Some((kind, sid)) = parse_punch(&buf[..n]) else {
                continue;
            };
            if sid != session_id {
                continue;
            }
            match kind {
                KIND_PUNCH => {
                    let _ = udp
                        .send_to(&encode_punch(KIND_PUNCH_ACK, session_id), src)
                        .await;
                    if peer_addr.is_none() {
                        peer_addr = Some(src);
                    }
                }
                KIND_PUNCH_ACK => {
                    peer_addr = Some(src);
                    ok = true;
                    break;
                }
                _ => {}
            }
        }
    }

    PunchOutcome { ok, peer_addr }
}

async fn open_relay_transport(server: SocketAddr, relay_token: String) -> Result<TunnelTransport> {
    let mut stream = connect_tcp_with_timeout(server, CONNECT_TIMEOUT).await?;
    write_client_msg(&mut stream, &ClientMsg::RelayJoin { token: relay_token }).await?;
    Ok(TunnelTransport::from_tcp(stream))
}

/// 访客侧建立 P2P 通道（阻塞到路径确定并建立数据面传输）。
pub async fn connect_guest(config: &GuestConfig) -> Result<Established> {
    validate_room(&config.room)?;
    validate_token(&config.token)?;
    ensure_ipv4(config.server)?;

    let (mut control, server_nonce) = connect_control(config.server).await?;
    let udp = Arc::new(UdpSocket::bind("0.0.0.0:0").await?);
    let local = local_udp_candidate(config.server, &udp).await;
    let _hello = spawn_udp_hello(
        udp.clone(),
        config.server,
        Role::Guest,
        config.room.clone(),
        local,
    );

    let guest_nonce = client_nonce();
    write_client_msg(
        &mut control,
        &ClientMsg::GuestJoin {
            room: config.room.clone(),
            nonce: guest_nonce.clone(),
            proof: guest_proof(&config.token, &server_nonce, &guest_nonce),
        },
    )
    .await?;

    loop {
        match read_server_msg(&mut control).await? {
            ServerMsg::Accepted { proof, .. } => {
                if proof != host_proof(&config.token, &guest_nonce) {
                    return Err(CoreError::Auth(
                        "host authentication failed (wrong room token?)".into(),
                    ));
                }
                write_client_msg(&mut control, &ClientMsg::GuestReady).await?;
                break;
            }
            ServerMsg::Rejected { reason } => return Err(CoreError::Auth(reason)),
            ServerMsg::Error { message } => return Err(CoreError::Protocol(message)),
            _ => {}
        }
    }

    let (session_id, candidates) = loop {
        match read_server_msg(&mut control).await? {
            ServerMsg::Punch {
                session_id,
                candidates,
            } => break (parse_session_id(&session_id)?, candidates),
            ServerMsg::Rejected { reason } => return Err(CoreError::Auth(reason)),
            ServerMsg::Error { message } => return Err(CoreError::Protocol(message)),
            _ => {}
        }
    };

    let outcome = run_punch(
        &udp,
        session_id,
        &candidates,
        config.punch_window,
        config.force_relay,
    )
    .await;
    write_client_msg(&mut control, &ClientMsg::PunchResult { ok: outcome.ok }).await?;

    loop {
        match read_server_msg(&mut control).await? {
            ServerMsg::PathDirect { session_id: sid } => {
                if parse_session_id(&sid)? != session_id {
                    return Err(CoreError::Protocol("direct path session mismatch".into()));
                }
                drop(control);
                let peer = outcome.peer_addr.ok_or_else(|| {
                    CoreError::Protocol(
                        "server selected direct path without a peer UDP address".into(),
                    )
                })?;
                let channel = ReliableUdpChannel::start(udp.clone(), peer, session_id).await?;
                return Ok(Established {
                    transport: TunnelTransport::from_udp(channel),
                    path: TunnelPath::Direct,
                    peer_addr: Some(peer),
                });
            }
            ServerMsg::PathRelay { relay_token } => {
                drop(control);
                let transport = open_relay_transport(config.server, relay_token).await?;
                return Ok(Established {
                    transport,
                    path: TunnelPath::Relay,
                    peer_addr: None,
                });
            }
            ServerMsg::Error { message } => return Err(CoreError::Protocol(message)),
            _ => {}
        }
    }
}

/// 主机侧建立 P2P 通道（注册房间、等待访客并完成路径建立）。
pub async fn connect_host(config: &HostConfig) -> Result<Established> {
    validate_room(&config.room)?;
    validate_token(&config.token)?;
    ensure_ipv4(config.server)?;

    let (mut control, _server_nonce) = connect_control(config.server).await?;
    let udp = Arc::new(UdpSocket::bind("0.0.0.0:0").await?);
    let local = local_udp_candidate(config.server, &udp).await;
    let _hello = spawn_udp_hello(
        udp.clone(),
        config.server,
        Role::Host,
        config.room.clone(),
        local,
    );

    let host_nonce = client_nonce();
    write_client_msg(
        &mut control,
        &ClientMsg::HostRegister {
            room: config.room.clone(),
            nonce: host_nonce,
        },
    )
    .await?;

    let (session_id, candidates) = loop {
        match read_server_msg(&mut control).await? {
            ServerMsg::Registered { .. } => {}
            ServerMsg::GuestPending {
                nonce,
                proof,
                server_nonce,
            } => {
                if proof == guest_proof(&config.token, &server_nonce, &nonce) {
                    write_client_msg(
                        &mut control,
                        &ClientMsg::HostDecision {
                            accept: true,
                            proof: host_proof(&config.token, &nonce),
                        },
                    )
                    .await?;
                } else {
                    write_client_msg(
                        &mut control,
                        &ClientMsg::HostDecision {
                            accept: false,
                            proof: String::new(),
                        },
                    )
                    .await?;
                }
            }
            ServerMsg::Punch {
                session_id,
                candidates,
            } => break (parse_session_id(&session_id)?, candidates),
            ServerMsg::Rejected { reason } => return Err(CoreError::Auth(reason)),
            ServerMsg::Error { message } => return Err(CoreError::Protocol(message)),
            _ => {}
        }
    };

    let outcome = run_punch(
        &udp,
        session_id,
        &candidates,
        config.punch_window,
        config.force_relay,
    )
    .await;
    write_client_msg(&mut control, &ClientMsg::PunchResult { ok: outcome.ok }).await?;

    loop {
        match read_server_msg(&mut control).await? {
            ServerMsg::PathDirect { session_id: sid } => {
                if parse_session_id(&sid)? != session_id {
                    return Err(CoreError::Protocol("direct path session mismatch".into()));
                }
                drop(control);
                let peer = outcome.peer_addr.ok_or_else(|| {
                    CoreError::Protocol(
                        "server selected direct path without a peer UDP address".into(),
                    )
                })?;
                let channel = ReliableUdpChannel::start(udp.clone(), peer, session_id).await?;
                return Ok(Established {
                    transport: TunnelTransport::from_udp(channel),
                    path: TunnelPath::Direct,
                    peer_addr: Some(peer),
                });
            }
            ServerMsg::PathRelay { relay_token } => {
                drop(control);
                let transport = open_relay_transport(config.server, relay_token).await?;
                return Ok(Established {
                    transport,
                    path: TunnelPath::Relay,
                    peer_addr: None,
                });
            }
            ServerMsg::Error { message } => return Err(CoreError::Protocol(message)),
            _ => {}
        }
    }
}
