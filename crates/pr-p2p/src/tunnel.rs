//! 隧道帧复用与传输抽象：在一条 P2P 通道上复用多条本地 TCP 连接。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pr_core::{CoreError, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

use crate::udp::ReliableUdpChannel;

/// 每个隧道数据帧的最大负载：加上 5 字节帧头后仍小于 UDP 可靠消息上限。
pub const TUNNEL_DATA_CHUNK: usize = 1000;

const FRAME_OPEN: u8 = 1;
const FRAME_DATA: u8 = 2;
const FRAME_CLOSE: u8 = 3;
const FRAME_HEADER_LEN: usize = 5;
const MAX_TCP_FRAME_LEN: usize = 1024 * 1024;
const TARGET_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// TCP 中继上的长度前缀成帧传输（通常通过 [`TunnelTransport::from_tcp`] 创建）。
pub struct TcpMessageTransport {
    reader: AsyncMutex<OwnedReadHalf>,
    writer: AsyncMutex<OwnedWriteHalf>,
}

impl TcpMessageTransport {
    fn new(stream: TcpStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            reader: AsyncMutex::new(reader),
            writer: AsyncMutex::new(writer),
        }
    }

    async fn send_msg(&self, msg: &[u8]) -> Result<()> {
        if msg.len() > MAX_TCP_FRAME_LEN {
            return Err(CoreError::Protocol(format!(
                "P2P relay frame too large: {} bytes",
                msg.len()
            )));
        }
        let len = u32::try_from(msg.len())
            .map_err(|_| CoreError::Protocol("P2P relay frame length overflow".into()))?;
        let mut writer = self.writer.lock().await;
        writer.write_all(&len.to_be_bytes()).await?;
        writer.write_all(msg).await?;
        Ok(())
    }

    async fn recv_msg(&self) -> Option<Vec<u8>> {
        let mut reader = self.reader.lock().await;
        let len = reader.read_u32().await.ok()? as usize;
        if len > MAX_TCP_FRAME_LEN {
            return None;
        }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).await.ok()?;
        Some(buf)
    }
}

/// 数据面传输：直连 UDP 可靠通道，或经服务端转发的 TCP 中继（长度前缀成帧）。
#[derive(Clone)]
pub enum TunnelTransport {
    Udp(Arc<ReliableUdpChannel>),
    Tcp(Arc<TcpMessageTransport>),
}

impl TunnelTransport {
    pub fn from_udp(channel: Arc<ReliableUdpChannel>) -> Self {
        Self::Udp(channel)
    }

    pub fn from_tcp(stream: TcpStream) -> Self {
        Self::Tcp(Arc::new(TcpMessageTransport::new(stream)))
    }

    pub async fn send_frame(&self, frame: &[u8]) -> Result<()> {
        match self {
            Self::Udp(channel) => channel.send_msg(frame.to_vec()).await,
            Self::Tcp(transport) => transport.send_msg(frame).await,
        }
    }

    pub async fn recv_frame(&self) -> Option<Vec<u8>> {
        match self {
            Self::Udp(channel) => channel.recv_msg().await,
            Self::Tcp(transport) => transport.recv_msg().await,
        }
    }
}

fn encode_frame(kind: u8, id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_HEADER_LEN + payload.len());
    out.push(kind);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn frame_open(id: u32) -> Vec<u8> {
    encode_frame(FRAME_OPEN, id, &[])
}

fn frame_data(id: u32, payload: &[u8]) -> Vec<u8> {
    encode_frame(FRAME_DATA, id, payload)
}

fn frame_close(id: u32) -> Vec<u8> {
    encode_frame(FRAME_CLOSE, id, &[])
}

fn parse_frame(frame: &[u8]) -> Option<(u8, u32, &[u8])> {
    if frame.len() < FRAME_HEADER_LEN {
        return None;
    }
    let id = u32::from_be_bytes(frame[1..FRAME_HEADER_LEN].try_into().ok()?);
    Some((frame[0], id, &frame[FRAME_HEADER_LEN..]))
}

#[derive(Default)]
struct StreamMap {
    inner: Mutex<HashMap<u32, mpsc::Sender<Vec<u8>>>>,
}

impl StreamMap {
    fn insert(&self, id: u32, tx: mpsc::Sender<Vec<u8>>) {
        self.lock().insert(id, tx);
    }

    fn remove(&self, id: u32) {
        self.lock().remove(&id);
    }

    fn get(&self, id: u32) -> Option<mpsc::Sender<Vec<u8>>> {
        self.lock().get(&id).cloned()
    }

    fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u32, mpsc::Sender<Vec<u8>>>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 访客侧：监听本地 TCP 端口，把每个本地连接复用到 P2P 隧道送到主机侧目标服务。
pub async fn run_guest_tunnel(transport: TunnelTransport, listener: TcpListener) -> Result<()> {
    let streams = Arc::new(StreamMap::default());
    let next_id = Arc::new(AtomicU32::new(1));

    let accept_transport = transport.clone();
    let accept_streams = streams.clone();
    let accept_next = next_id;
    let accept_task = tokio::spawn(async move {
        loop {
            let Ok((stream, _peer)) = listener.accept().await else {
                break;
            };
            let id = accept_next.fetch_add(1, Ordering::Relaxed);
            let transport = accept_transport.clone();
            let streams = accept_streams.clone();
            tokio::spawn(async move {
                handle_guest_connection(stream, id, transport, streams).await;
            });
        }
    });

    guest_recv_loop(transport, streams.clone()).await;
    streams.clear();
    accept_task.abort();
    Ok(())
}

async fn handle_guest_connection(
    stream: TcpStream,
    id: u32,
    transport: TunnelTransport,
    streams: Arc<StreamMap>,
) {
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
    streams.insert(id, tx);
    if transport.send_frame(&frame_open(id)).await.is_err() {
        streams.remove(id);
        return;
    }

    let read_transport = transport.clone();
    let read_streams = streams.clone();
    let read_task = tokio::spawn(async move {
        let mut buf = vec![0u8; TUNNEL_DATA_CHUNK];
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => {
                    let _ = read_transport.send_frame(&frame_close(id)).await;
                    break;
                }
                Ok(n) => {
                    if read_transport
                        .send_frame(&frame_data(id, &buf[..n]))
                        .await
                        .is_err()
                    {
                        read_streams.remove(id);
                        break;
                    }
                }
            }
        }
    });

    let mut write_failed = false;
    while let Some(data) = rx.recv().await {
        if writer.write_all(&data).await.is_err() {
            write_failed = true;
            break;
        }
    }
    if write_failed {
        read_task.abort();
        let _ = transport.send_frame(&frame_close(id)).await;
        let _ = writer.shutdown().await;
    } else {
        let _ = writer.shutdown().await;
        let _ = read_task.await;
    }
    streams.remove(id);
}

async fn guest_recv_loop(transport: TunnelTransport, streams: Arc<StreamMap>) {
    while let Some(frame) = transport.recv_frame().await {
        let Some((kind, id, payload)) = parse_frame(&frame) else {
            continue;
        };
        match kind {
            FRAME_DATA => {
                if let Some(tx) = streams.get(id) {
                    let _ = tx.send(payload.to_vec()).await;
                }
            }
            FRAME_CLOSE => streams.remove(id),
            _ => {}
        }
    }
    streams.clear();
}

/// 主机侧：接收访客的流打开请求，连接本地目标服务（如 RDP 127.0.0.1:3389）并双向转发。
pub async fn run_host_tunnel(transport: TunnelTransport, target: SocketAddr) -> Result<()> {
    let streams = Arc::new(StreamMap::default());

    while let Some(frame) = transport.recv_frame().await {
        let Some((kind, id, payload)) = parse_frame(&frame) else {
            continue;
        };
        match kind {
            FRAME_OPEN => {
                if streams.get(id).is_some() {
                    continue;
                }
                let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
                streams.insert(id, tx);
                let transport = transport.clone();
                let streams = streams.clone();
                tokio::spawn(async move {
                    let stream = match tokio::time::timeout(
                        TARGET_CONNECT_TIMEOUT,
                        TcpStream::connect(target),
                    )
                    .await
                    {
                        Ok(Ok(stream)) => stream,
                        _ => {
                            streams.remove(id);
                            let _ = transport.send_frame(&frame_close(id)).await;
                            return;
                        }
                    };
                    let _ = stream.set_nodelay(true);
                    let (mut reader, mut writer) = stream.into_split();

                    let read_transport = transport.clone();
                    let read_streams = streams.clone();
                    let read_task = tokio::spawn(async move {
                        let mut buf = vec![0u8; TUNNEL_DATA_CHUNK];
                        loop {
                            match reader.read(&mut buf).await {
                                Ok(0) | Err(_) => {
                                    let _ = read_transport.send_frame(&frame_close(id)).await;
                                    break;
                                }
                                Ok(n) => {
                                    if read_transport
                                        .send_frame(&frame_data(id, &buf[..n]))
                                        .await
                                        .is_err()
                                    {
                                        read_streams.remove(id);
                                        break;
                                    }
                                }
                            }
                        }
                    });

                    let mut write_failed = false;
                    while let Some(data) = rx.recv().await {
                        if writer.write_all(&data).await.is_err() {
                            write_failed = true;
                            break;
                        }
                    }
                    if write_failed {
                        read_task.abort();
                        let _ = transport.send_frame(&frame_close(id)).await;
                        let _ = writer.shutdown().await;
                    } else {
                        let _ = writer.shutdown().await;
                        let _ = read_task.await;
                    }
                    streams.remove(id);
                });
            }
            FRAME_DATA => {
                if let Some(tx) = streams.get(id) {
                    let _ = tx.send(payload.to_vec()).await;
                }
            }
            FRAME_CLOSE => streams.remove(id),
            _ => {}
        }
    }

    streams.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_roundtrip() {
        let open = frame_open(7);
        assert_eq!(parse_frame(&open), Some((FRAME_OPEN, 7, b"".as_slice())));

        let data = frame_data(9, b"payload");
        assert_eq!(
            parse_frame(&data),
            Some((FRAME_DATA, 9, b"payload".as_slice()))
        );

        let close = frame_close(9);
        assert_eq!(parse_frame(&close), Some((FRAME_CLOSE, 9, b"".as_slice())));
        assert!(parse_frame(&[1, 2]).is_none());
    }
}
