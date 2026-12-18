//! UDP 打洞报文与基于 UDP 的可靠有序消息通道（窗口重传，用于直连数据面）。

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pr_core::{CoreError, Result};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, Mutex, Notify};

use crate::protocol::Role;

pub const UDP_MAGIC: &[u8; 8] = b"PRP2P\x00\x01\x00";
/// 单条可靠 UDP 消息的最大负载（隧道层按此分块，保证单包低于常见 1280 字节 MTU）。
pub const MAX_UDP_MESSAGE: usize = 1100;

pub const KIND_HELLO: u8 = 1;
pub const KIND_PUNCH: u8 = 2;
pub const KIND_PUNCH_ACK: u8 = 3;
const KIND_DATA: u8 = 4;
const KIND_ACK: u8 = 5;
const KIND_KEEPALIVE: u8 = 6;
const KIND_KEEPALIVE_ACK: u8 = 7;
const KIND_CLOSE: u8 = 8;

const MAGIC_LEN: usize = UDP_MAGIC.len();
const KIND_OFFSET: usize = MAGIC_LEN;
const SESSION_OFFSET: usize = MAGIC_LEN + 1;
const DATA_HEADER_LEN: usize = MAGIC_LEN + 1 + 8 + 4 + 4;
const ACK_LEN: usize = MAGIC_LEN + 1 + 8 + 4;
const PUNCH_LEN: usize = MAGIC_LEN + 1 + 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpHello {
    pub role: Role,
    pub room: String,
    pub local_addr: Option<String>,
}

pub fn encode_hello(role: Role, room: &str, local_addr: Option<SocketAddr>) -> Vec<u8> {
    let local = local_addr.map(|addr| addr.to_string()).unwrap_or_default();
    let room_len = room.len().min(255);
    let local_len = local.len().min(255);
    let mut out = Vec::with_capacity(MAGIC_LEN + 4 + room_len + local_len);
    out.extend_from_slice(UDP_MAGIC);
    out.push(KIND_HELLO);
    out.push(match role {
        Role::Host => 0,
        Role::Guest => 1,
    });
    out.push(room_len as u8);
    out.extend_from_slice(&room.as_bytes()[..room_len]);
    out.push(local_len as u8);
    out.extend_from_slice(&local.as_bytes()[..local_len]);
    out
}

pub fn decode_hello(packet: &[u8]) -> Option<UdpHello> {
    if packet.len() < MAGIC_LEN + 4 || &packet[..MAGIC_LEN] != UDP_MAGIC {
        return None;
    }
    if packet[KIND_OFFSET] != KIND_HELLO {
        return None;
    }
    let role = match packet[MAGIC_LEN + 1] {
        0 => Role::Host,
        1 => Role::Guest,
        _ => return None,
    };
    let room_len = packet[MAGIC_LEN + 2] as usize;
    let mut pos = MAGIC_LEN + 3;
    if packet.len() < pos + room_len + 1 {
        return None;
    }
    let room = std::str::from_utf8(&packet[pos..pos + room_len])
        .ok()?
        .to_string();
    pos += room_len;
    let local_len = packet[pos] as usize;
    pos += 1;
    if packet.len() < pos + local_len {
        return None;
    }
    let local = String::from_utf8(packet[pos..pos + local_len].to_vec()).ok()?;
    let local_addr = if local.is_empty() { None } else { Some(local) };
    Some(UdpHello {
        role,
        room,
        local_addr,
    })
}

pub fn encode_punch(kind: u8, session_id: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(PUNCH_LEN);
    out.extend_from_slice(UDP_MAGIC);
    out.push(kind);
    out.extend_from_slice(&session_id.to_be_bytes());
    out
}

pub fn parse_punch(packet: &[u8]) -> Option<(u8, u64)> {
    if packet.len() != PUNCH_LEN || &packet[..MAGIC_LEN] != UDP_MAGIC {
        return None;
    }
    let kind = packet[KIND_OFFSET];
    let session_id =
        u64::from_be_bytes(packet[SESSION_OFFSET..SESSION_OFFSET + 8].try_into().ok()?);
    Some((kind, session_id))
}

fn encode_data(session_id: u64, seq: u32, ack: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DATA_HEADER_LEN + payload.len());
    out.extend_from_slice(UDP_MAGIC);
    out.push(KIND_DATA);
    out.extend_from_slice(&session_id.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ack.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn parse_data(packet: &[u8]) -> Option<(u64, u32, u32, &[u8])> {
    if packet.len() < DATA_HEADER_LEN
        || &packet[..MAGIC_LEN] != UDP_MAGIC
        || packet[KIND_OFFSET] != KIND_DATA
    {
        return None;
    }
    let session_id =
        u64::from_be_bytes(packet[SESSION_OFFSET..SESSION_OFFSET + 8].try_into().ok()?);
    let seq = u32::from_be_bytes(
        packet[SESSION_OFFSET + 8..SESSION_OFFSET + 12]
            .try_into()
            .ok()?,
    );
    let ack = u32::from_be_bytes(
        packet[SESSION_OFFSET + 12..SESSION_OFFSET + 16]
            .try_into()
            .ok()?,
    );
    Some((session_id, seq, ack, &packet[DATA_HEADER_LEN..]))
}

fn encode_ack(session_id: u64, next_expected: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(ACK_LEN);
    out.extend_from_slice(UDP_MAGIC);
    out.push(KIND_ACK);
    out.extend_from_slice(&session_id.to_be_bytes());
    out.extend_from_slice(&next_expected.to_be_bytes());
    out
}

fn parse_ack(packet: &[u8]) -> Option<(u64, u32)> {
    if packet.len() != ACK_LEN
        || &packet[..MAGIC_LEN] != UDP_MAGIC
        || packet[KIND_OFFSET] != KIND_ACK
    {
        return None;
    }
    let session_id =
        u64::from_be_bytes(packet[SESSION_OFFSET..SESSION_OFFSET + 8].try_into().ok()?);
    let ack = u32::from_be_bytes(
        packet[SESSION_OFFSET + 8..SESSION_OFFSET + 12]
            .try_into()
            .ok()?,
    );
    Some((session_id, ack))
}

#[derive(Debug, Clone)]
pub struct ReliableConfig {
    pub initial_rto: Duration,
    pub max_rto: Duration,
    pub window: usize,
    pub max_retries: u32,
    pub queue_capacity: usize,
    pub keepalive_interval: Duration,
    /// 超过该时长未收到对端任何有效报文即认为连接已断开（零值表示不检测）。
    pub peer_timeout: Duration,
}

impl Default for ReliableConfig {
    fn default() -> Self {
        Self {
            initial_rto: Duration::from_millis(150),
            max_rto: Duration::from_millis(1500),
            window: 32,
            max_retries: 12,
            queue_capacity: 256,
            keepalive_interval: Duration::from_secs(4),
            peer_timeout: Duration::from_secs(20),
        }
    }
}

/// 在已打洞成功的 UDP 套接字上提供可靠、有序、保留消息边界的数据通道。
pub struct ReliableUdpChannel {
    out_tx: mpsc::Sender<Vec<u8>>,
    recv_rx: Mutex<mpsc::Receiver<Vec<u8>>>,
    closed: Arc<AtomicBool>,
    close_notify: Arc<Notify>,
}

impl Drop for ReliableUdpChannel {
    fn drop(&mut self) {
        mark_closed(&self.closed, &self.close_notify);
    }
}

impl ReliableUdpChannel {
    pub async fn start(
        socket: Arc<UdpSocket>,
        peer: SocketAddr,
        session_id: u64,
    ) -> Result<Arc<Self>> {
        Self::start_with_config(socket, peer, session_id, ReliableConfig::default()).await
    }

    pub async fn start_with_config(
        socket: Arc<UdpSocket>,
        peer: SocketAddr,
        session_id: u64,
        config: ReliableConfig,
    ) -> Result<Arc<Self>> {
        let (out_tx, out_rx) = mpsc::channel(config.queue_capacity.max(1));
        let (recv_tx, recv_rx) = mpsc::channel(256);
        let (ack_tx, ack_rx) = mpsc::unbounded_channel::<u32>();
        let closed = Arc::new(AtomicBool::new(false));
        let close_notify = Arc::new(Notify::new());
        let ack_to_send = Arc::new(AtomicU32::new(1));
        let epoch = Instant::now();
        let last_peer_ms = Arc::new(AtomicU64::new(0));

        tokio::spawn(recv_loop(
            socket.clone(),
            peer,
            session_id,
            closed.clone(),
            close_notify.clone(),
            recv_tx,
            ack_tx,
            ack_to_send.clone(),
            epoch,
            last_peer_ms.clone(),
        ));
        tokio::spawn(send_loop(
            socket,
            peer,
            session_id,
            out_rx,
            ack_rx,
            closed.clone(),
            close_notify.clone(),
            ack_to_send,
            epoch,
            last_peer_ms,
            config,
        ));

        Ok(Arc::new(Self {
            out_tx,
            recv_rx: Mutex::new(recv_rx),
            closed,
            close_notify,
        }))
    }

    pub async fn send_msg(&self, msg: Vec<u8>) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Protocol("P2P UDP channel is closed".into()));
        }
        if msg.len() > MAX_UDP_MESSAGE {
            return Err(CoreError::Protocol(format!(
                "P2P UDP message too large: {} bytes (max {MAX_UDP_MESSAGE})",
                msg.len()
            )));
        }
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| CoreError::Protocol("P2P UDP channel is closed".into()))
    }

    pub async fn recv_msg(&self) -> Option<Vec<u8>> {
        self.recv_rx.lock().await.recv().await
    }

    pub fn close(&self) {
        mark_closed(&self.closed, &self.close_notify);
    }
}

fn mark_closed(closed: &AtomicBool, notify: &Notify) {
    if !closed.swap(true, Ordering::SeqCst) {
        notify.notify_waiters();
        notify.notify_one();
    }
}

fn rto_for(retries: u32, config: &ReliableConfig) -> Duration {
    let factor = 1u32 << retries.min(4);
    config
        .initial_rto
        .saturating_mul(factor)
        .min(config.max_rto)
}

fn mark_peer_alive(epoch: Instant, last_peer_ms: &AtomicU64) {
    let elapsed = epoch.elapsed().as_millis() as u64;
    last_peer_ms.store(elapsed, Ordering::Relaxed);
}

#[allow(clippy::too_many_arguments)]
async fn recv_loop(
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    session_id: u64,
    closed: Arc<AtomicBool>,
    close_notify: Arc<Notify>,
    recv_tx: mpsc::Sender<Vec<u8>>,
    ack_tx: mpsc::UnboundedSender<u32>,
    ack_to_send: Arc<AtomicU32>,
    epoch: Instant,
    last_peer_ms: Arc<AtomicU64>,
) {
    let mut buf = vec![0u8; 2048];
    let mut next_expected: u32 = 1;

    loop {
        if closed.load(Ordering::SeqCst) {
            break;
        }
        let received = tokio::select! {
            _ = close_notify.notified() => break,
            res = socket.recv_from(&mut buf) => res,
        };
        let (n, src) = match received {
            Ok(value) => value,
            Err(_) => {
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                // Windows 在对端端口暂不可达时会返回 WSAECONNRESET 等瞬态错误，
                // 直接退出会把仍可恢复的直连通道误判为断开。
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
        };
        if src != peer {
            continue;
        }
        let packet = &buf[..n];
        if packet.len() <= KIND_OFFSET || &packet[..MAGIC_LEN] != UDP_MAGIC {
            continue;
        }
        match packet[KIND_OFFSET] {
            KIND_DATA => {
                let Some((sid, seq, ack, payload)) = parse_data(packet) else {
                    continue;
                };
                if sid != session_id {
                    continue;
                }
                mark_peer_alive(epoch, &last_peer_ms);
                let _ = ack_tx.send(ack);
                if seq == next_expected {
                    next_expected = next_expected.wrapping_add(1);
                    ack_to_send.store(next_expected, Ordering::Relaxed);
                    let _ = socket
                        .send_to(&encode_ack(session_id, next_expected), peer)
                        .await;
                    if recv_tx.send(payload.to_vec()).await.is_err() {
                        break;
                    }
                } else {
                    let _ = socket
                        .send_to(&encode_ack(session_id, next_expected), peer)
                        .await;
                }
            }
            KIND_ACK => {
                if let Some((sid, ack)) = parse_ack(packet) {
                    if sid == session_id {
                        mark_peer_alive(epoch, &last_peer_ms);
                        let _ = ack_tx.send(ack);
                    }
                }
            }
            KIND_KEEPALIVE | KIND_KEEPALIVE_ACK | KIND_CLOSE => {
                let Some((kind, sid)) = parse_punch(packet) else {
                    continue;
                };
                if sid != session_id {
                    continue;
                }
                match kind {
                    KIND_KEEPALIVE => {
                        mark_peer_alive(epoch, &last_peer_ms);
                        let _ = socket
                            .send_to(&encode_punch(KIND_KEEPALIVE_ACK, session_id), peer)
                            .await;
                    }
                    KIND_KEEPALIVE_ACK => {
                        mark_peer_alive(epoch, &last_peer_ms);
                    }
                    KIND_CLOSE => {
                        mark_closed(&closed, &close_notify);
                        break;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    mark_closed(&closed, &close_notify);
}

struct Unacked {
    data: Arc<Vec<u8>>,
    sent_at: Instant,
    retries: u32,
}

#[allow(clippy::too_many_arguments)]
async fn send_loop(
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    session_id: u64,
    mut out_rx: mpsc::Receiver<Vec<u8>>,
    mut ack_rx: mpsc::UnboundedReceiver<u32>,
    closed: Arc<AtomicBool>,
    close_notify: Arc<Notify>,
    ack_to_send: Arc<AtomicU32>,
    epoch: Instant,
    last_peer_ms: Arc<AtomicU64>,
    config: ReliableConfig,
) {
    let mut pending: VecDeque<Vec<u8>> = VecDeque::new();
    let mut unacked: BTreeMap<u32, Unacked> = BTreeMap::new();
    let mut next_seq: u32 = 1;
    let mut last_send = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        if closed.load(Ordering::SeqCst) {
            break;
        }
        if !config.peer_timeout.is_zero() {
            let elapsed_ms = epoch.elapsed().as_millis() as u64;
            let timeout_ms = config.peer_timeout.as_millis() as u64;
            if elapsed_ms.saturating_sub(last_peer_ms.load(Ordering::Relaxed)) >= timeout_ms {
                mark_closed(&closed, &close_notify);
                break;
            }
        }

        let mut disconnected = false;
        loop {
            match out_rx.try_recv() {
                Ok(msg) => pending.push_back(msg),
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        while let Ok(ack) = ack_rx.try_recv() {
            unacked.retain(|seq, _| *seq >= ack);
        }

        while unacked.len() < config.window.max(1) && !pending.is_empty() {
            let Some(data) = pending.pop_front() else {
                break;
            };
            let seq = next_seq;
            next_seq = next_seq.wrapping_add(1);
            let ack = ack_to_send.load(Ordering::Relaxed);
            let packet = encode_data(session_id, seq, ack, &data);
            let now = Instant::now();
            let _ = socket.send_to(&packet, peer).await;
            last_send = now;
            unacked.insert(
                seq,
                Unacked {
                    data: Arc::new(data),
                    sent_at: now,
                    retries: 0,
                },
            );
        }

        let now = Instant::now();
        let mut resend: Vec<(u32, Arc<Vec<u8>>)> = Vec::new();
        let mut exhausted = false;
        for (seq, entry) in unacked.iter_mut() {
            let rto = rto_for(entry.retries, &config);
            if now.saturating_duration_since(entry.sent_at) >= rto {
                if entry.retries >= config.max_retries {
                    exhausted = true;
                    break;
                }
                entry.retries += 1;
                entry.sent_at = now;
                resend.push((*seq, entry.data.clone()));
            }
        }
        if exhausted {
            mark_closed(&closed, &close_notify);
            break;
        }
        for (seq, data) in resend {
            let ack = ack_to_send.load(Ordering::Relaxed);
            let packet = encode_data(session_id, seq, ack, &data);
            let _ = socket.send_to(&packet, peer).await;
            last_send = Instant::now();
        }

        if !config.keepalive_interval.is_zero()
            && now.saturating_duration_since(last_send) >= config.keepalive_interval
        {
            let _ = socket
                .send_to(&encode_punch(KIND_KEEPALIVE, session_id), peer)
                .await;
            last_send = now;
        }

        if disconnected {
            mark_closed(&closed, &close_notify);
            break;
        }

        tokio::select! {
            _ = tick.tick() => {}
            msg = out_rx.recv() => match msg {
                Some(msg) => pending.push_back(msg),
                None => {
                    mark_closed(&closed, &close_notify);
                    break;
                }
            },
        }
    }

    let _ = socket
        .send_to(&encode_punch(KIND_CLOSE, session_id), peer)
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_and_punch_codec_roundtrip() {
        let local: SocketAddr = "192.168.1.20:45678".parse().unwrap();
        let packet = encode_hello(Role::Guest, "room-1", Some(local));
        let decoded = decode_hello(&packet).unwrap();
        assert_eq!(decoded.role, Role::Guest);
        assert_eq!(decoded.room, "room-1");
        assert_eq!(decoded.local_addr.as_deref(), Some("192.168.1.20:45678"));

        let no_local = encode_hello(Role::Host, "room-2", None);
        let decoded = decode_hello(&no_local).unwrap();
        assert_eq!(decoded.local_addr, None);

        assert!(decode_hello(b"garbage").is_none());
        assert!(decode_hello(&packet[..packet.len() - 1]).is_none());

        let punch = encode_punch(KIND_PUNCH, 0xdead_beef);
        assert_eq!(parse_punch(&punch), Some((KIND_PUNCH, 0xdead_beef)));
        assert!(parse_punch(&punch[..punch.len() - 1]).is_none());
    }

    #[test]
    fn data_and_ack_codec_roundtrip() {
        let data = encode_data(7, 3, 2, b"hello");
        let (sid, seq, ack, payload) = parse_data(&data).unwrap();
        assert_eq!((sid, seq, ack, payload), (7, 3, 2, b"hello".as_slice()));
        assert!(parse_data(&data[..DATA_HEADER_LEN - 1]).is_none());

        let packet = encode_ack(7, 4);
        assert_eq!(parse_ack(&packet), Some((7, 4)));
        assert!(parse_ack(&packet[..ACK_LEN - 1]).is_none());
    }

    fn test_config() -> ReliableConfig {
        ReliableConfig {
            initial_rto: Duration::from_millis(40),
            max_rto: Duration::from_millis(200),
            window: 8,
            max_retries: 12,
            queue_capacity: 64,
            keepalive_interval: Duration::from_millis(50),
            peer_timeout: Duration::from_secs(5),
        }
    }

    #[test]
    fn reliable_channel_delivers_ordered_messages_over_loopback() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sock_a = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let sock_b = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let addr_a = sock_a.local_addr().unwrap();
            let addr_b = sock_b.local_addr().unwrap();
            let ch_a = ReliableUdpChannel::start_with_config(sock_a, addr_b, 11, test_config())
                .await
                .unwrap();
            let ch_b = ReliableUdpChannel::start_with_config(sock_b, addr_a, 11, test_config())
                .await
                .unwrap();

            let sender = ch_a.clone();
            let send_task = tokio::spawn(async move {
                for i in 0..20u8 {
                    sender.send_msg(vec![i; 600]).await.unwrap();
                }
            });
            for i in 0..20u8 {
                let msg = tokio::time::timeout(Duration::from_secs(3), ch_b.recv_msg())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(msg, vec![i; 600]);
            }
            send_task.await.unwrap();
        });
    }

    #[test]
    fn reliable_channel_recovers_from_packet_loss() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sock_a = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let sock_b = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let real_a = sock_a.local_addr().unwrap();
            let real_b = sock_b.local_addr().unwrap();

            let proxy_a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let proxy_b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let proxy_a_addr = proxy_a.local_addr().unwrap();
            let proxy_b_addr = proxy_b.local_addr().unwrap();
            let proxy = tokio::spawn(async move {
                let mut buf_a = vec![0u8; 2048];
                let mut buf_b = vec![0u8; 2048];
                let mut seen = 0u32;
                loop {
                    tokio::select! {
                        res = proxy_a.recv_from(&mut buf_a) => {
                            let Ok((n, _)) = res else { break };
                            seen += 1;
                            if seen % 4 == 0 {
                                continue;
                            }
                            let _ = proxy_b.send_to(&buf_a[..n], real_b).await;
                        }
                        res = proxy_b.recv_from(&mut buf_b) => {
                            let Ok((n, _)) = res else { break };
                            seen += 1;
                            if seen % 4 == 0 {
                                continue;
                            }
                            let _ = proxy_a.send_to(&buf_b[..n], real_a).await;
                        }
                    }
                }
            });

            let ch_a =
                ReliableUdpChannel::start_with_config(sock_a, proxy_a_addr, 99, test_config())
                    .await
                    .unwrap();
            let ch_b =
                ReliableUdpChannel::start_with_config(sock_b, proxy_b_addr, 99, test_config())
                    .await
                    .unwrap();

            let sender_a = ch_a.clone();
            let sender_b = ch_b.clone();
            let send_a = tokio::spawn(async move {
                for i in 0..10u8 {
                    sender_a.send_msg(vec![i; 400]).await.unwrap();
                }
            });
            let send_b = tokio::spawn(async move {
                for i in 0..5u8 {
                    sender_b.send_msg(vec![100 + i; 300]).await.unwrap();
                }
            });

            for i in 0..10u8 {
                let msg = tokio::time::timeout(Duration::from_secs(8), ch_b.recv_msg())
                    .await
                    .expect("timed out waiting for A->B message")
                    .expect("channel closed");
                assert_eq!(msg, vec![i; 400]);
            }
            for i in 0..5u8 {
                let msg = tokio::time::timeout(Duration::from_secs(8), ch_a.recv_msg())
                    .await
                    .expect("timed out waiting for B->A message")
                    .expect("channel closed");
                assert_eq!(msg, vec![100 + i; 300]);
            }
            send_a.await.unwrap();
            send_b.await.unwrap();
            proxy.abort();
        });
    }

    #[test]
    fn reliable_channel_close_notifies_peer_and_rejects_sends() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sock_a = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let sock_b = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let addr_a = sock_a.local_addr().unwrap();
            let addr_b = sock_b.local_addr().unwrap();
            let ch_a = ReliableUdpChannel::start_with_config(sock_a, addr_b, 21, test_config())
                .await
                .unwrap();
            let ch_b = ReliableUdpChannel::start_with_config(sock_b, addr_a, 21, test_config())
                .await
                .unwrap();

            ch_a.close();
            assert!(ch_a.send_msg(vec![1, 2, 3]).await.is_err());
            let received = tokio::time::timeout(Duration::from_secs(2), ch_b.recv_msg())
                .await
                .expect("peer close notification timed out");
            assert!(received.is_none());
            assert!(ch_a.recv_msg().await.is_none());
        });
    }

    #[test]
    fn reliable_channel_detects_silent_peer_timeout() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sock_a = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            let blackhole = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let blackhole_addr = blackhole.local_addr().unwrap();
            let addr_a = sock_a.local_addr().unwrap();
            let mut config = test_config();
            config.keepalive_interval = Duration::from_millis(30);
            config.peer_timeout = Duration::from_millis(200);
            let ch = ReliableUdpChannel::start_with_config(sock_a, blackhole_addr, 22, config)
                .await
                .unwrap();

            let received = tokio::time::timeout(Duration::from_secs(2), ch.recv_msg())
                .await
                .expect("peer timeout did not close channel");
            assert!(received.is_none());
            drop(blackhole);
            let _ = addr_a;
        });
    }
}
