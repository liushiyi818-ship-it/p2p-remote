//! 自建 P2P 连接模块：房间令牌互验、服务端信令、UDP 打洞直连与 TCP 中继回退。
//!
//! 设计目的：让 Android / Windows 客户端无需公网 IP 或端口映射即可连接到运行在
//! NAT 后的被控主机（例如暴露 Windows 本机 RDP 3389、VNC 5900 或 SSH 22）。
//! 数据面直连优先走 UDP 打洞，直连失败自动回退到自建服务端 TCP 中继。
//!
//! 典型用法见 `prdesk p2p-serve` / `p2p-host` / `p2p-connect` 子命令。

pub mod client;
pub mod protocol;
pub mod server;
pub mod tunnel;
pub mod udp;

pub use client::{
    connect_guest, connect_host, Established, GuestConfig, HostConfig, TunnelPath,
    DEFAULT_PUNCH_WINDOW,
};
pub use server::{run_server, P2pServer, P2pServerConfig, DEFAULT_P2P_PORT, DEFAULT_PUNCH_TIMEOUT};
pub use tunnel::{run_guest_tunnel, run_host_tunnel, TunnelTransport, TUNNEL_DATA_CHUNK};
