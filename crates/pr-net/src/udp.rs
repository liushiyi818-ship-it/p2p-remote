//! UDP 报文收发与保活抽象（M0-11：用于 5900/5901 映射保活与 SRTP/RTCP 传输）。
//! M4 接入 `tsnet` 时可替换为保留报文边界的 `PacketConn`。

use std::net::SocketAddr;

use pr_core::Result;
use tokio::net::UdpSocket;

/// 绑定本地 UDP 套接字（例如 `0.0.0.0:5901` 或 `0.0.0.0:0`）。
pub async fn bind_udp(local_addr: SocketAddr) -> Result<UdpSocket> {
    let sock = UdpSocket::bind(local_addr).await?;
    Ok(sock)
}

/// 发送单个 UDP 报文（可用于每秒发送 RTCP RR / 保活包打开 NAT/防火墙映射）。
pub async fn send_keepalive(
    socket: &UdpSocket,
    remote: SocketAddr,
    payload: &[u8],
) -> Result<usize> {
    let n = socket.send_to(payload, remote).await?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_udp_keepalive_roundtrip() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let rx = bind_udp("127.0.0.1:0".parse().unwrap()).await.unwrap();
            let tx = bind_udp("127.0.0.1:0".parse().unwrap()).await.unwrap();
            let target = rx.local_addr().unwrap();

            let sent = send_keepalive(&tx, target, b"rr-keepalive").await.unwrap();
            assert_eq!(sent, 12);

            let mut buf = [0u8; 64];
            let (n, _from) = rx.recv_from(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"rr-keepalive");
        });
    }
}
