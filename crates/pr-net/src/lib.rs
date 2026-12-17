//! 网络抽象层：M0–M3 使用直连系统 TCP/UDP，M4 无缝切换到 tsnet。

pub mod udp;

use std::net::SocketAddr;

use pr_core::Result;

pub use udp::{bind_udp, send_keepalive};

/// 传输层抽象：后续 M4 的 tailnet 只需实现此 trait 即可复用上层协议代码。
pub trait NetTransport: Send + Sync {
    fn description(&self) -> &'static str;
}

/// M0–M3 默认直连网络实现（局域网 TCP/UDP）。
#[derive(Debug, Default, Clone)]
pub struct DirectTransport;

impl NetTransport for DirectTransport {
    fn description(&self) -> &'static str {
        "direct-lan"
    }
}

/// 预留：创建到目标地址的 TCP 连接。
pub async fn connect_tcp(addr: SocketAddr) -> Result<tokio::net::TcpStream> {
    let stream = tokio::net::TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}
