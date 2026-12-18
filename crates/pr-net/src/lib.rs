//! 网络抽象层：M0–M3 使用直连系统 TCP/UDP，M4 无缝切换到 tsnet。

pub mod udp;

use std::net::SocketAddr;
use std::time::Duration;

use pr_core::{CoreError, Result};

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

/// 创建到目标地址的 TCP 连接（开启 `TCP_NODELAY` 以降低键鼠与控制报文延迟）。
pub async fn connect_tcp(addr: SocketAddr) -> Result<tokio::net::TcpStream> {
    let stream = tokio::net::TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// 带超时限制的 TCP 连接（供局域网多协议探测快速失败）。
pub async fn connect_tcp_with_timeout(
    addr: SocketAddr,
    timeout: Duration,
) -> Result<tokio::net::TcpStream> {
    tokio::time::timeout(timeout, connect_tcp(addr))
        .await
        .map_err(|_| {
            CoreError::Protocol(format!("TCP connect to {addr} timed out after {timeout:?}"))
        })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn connect_tcp_with_timeout_succeeds_against_loopback() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let srv = tokio::spawn(async move {
                let (_sock, _) = listener.accept().await.unwrap();
            });
            let stream = connect_tcp_with_timeout(addr, Duration::from_secs(2))
                .await
                .unwrap();
            assert!(stream.nodelay().unwrap());
            srv.await.unwrap();
        });
    }
}
