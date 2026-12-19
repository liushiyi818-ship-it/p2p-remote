//! P2P 隧道 FFI 契约：主机注册、访客加入与隧道生命周期句柄。
//!
//! 房间令牌由调用方传入，不落盘；`Debug` 输出已做脱敏处理。

use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ffi_error::{FfiError as CoreError, FfiResult};
use pr_p2p::{
    connect_guest, connect_host, run_guest_tunnel, run_host_tunnel, GuestConfig, HostConfig,
    TunnelPath,
};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

/// 默认 UDP 打洞等待窗口（毫秒）。
pub const DEFAULT_FFI_PUNCH_WINDOW_MS: u64 = 1500;

fn default_punch_window_ms() -> u64 {
    DEFAULT_FFI_PUNCH_WINDOW_MS
}

/// 实际建立的 P2P 数据路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FfiTunnelPath {
    /// UDP 打洞直连（数据不经过服务端）。
    Direct,
    /// 经服务端 TCP 中继。
    Relay,
}

impl fmt::Display for FfiTunnelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => write!(f, "direct (UDP P2P)"),
            Self::Relay => write!(f, "relay (TCP via server)"),
        }
    }
}

impl From<TunnelPath> for FfiTunnelPath {
    fn from(path: TunnelPath) -> Self {
        match path {
            TunnelPath::Direct => Self::Direct,
            TunnelPath::Relay => Self::Relay,
        }
    }
}

/// 主机侧 P2P 配置：注册房间并把本机 TCP 服务（如 RDP 3389）暴露给访客。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiP2pHostConfig {
    pub server: String,
    pub room: String,
    pub token: String,
    pub target: String,
    #[serde(default = "default_punch_window_ms")]
    pub punch_window_ms: u64,
    #[serde(default)]
    pub force_relay: bool,
}

impl FfiP2pHostConfig {
    #[flutter_rust_bridge::frb(ignore)]
    pub fn new(
        server: impl Into<String>,
        room: impl Into<String>,
        token: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            server: server.into(),
            room: room.into(),
            token: token.into(),
            target: target.into(),
            punch_window_ms: DEFAULT_FFI_PUNCH_WINDOW_MS,
            force_relay: false,
        }
    }
}

impl fmt::Debug for FfiP2pHostConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FfiP2pHostConfig")
            .field("server", &self.server)
            .field("room", &self.room)
            .field("token", &"<redacted>")
            .field("target", &self.target)
            .field("punch_window_ms", &self.punch_window_ms)
            .field("force_relay", &self.force_relay)
            .finish()
    }
}

/// 访客侧 P2P 配置：加入房间并在本地监听端口转发到主机目标服务。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiP2pGuestConfig {
    pub server: String,
    pub room: String,
    pub token: String,
    pub listen: String,
    #[serde(default = "default_punch_window_ms")]
    pub punch_window_ms: u64,
    #[serde(default)]
    pub force_relay: bool,
}

impl FfiP2pGuestConfig {
    #[flutter_rust_bridge::frb(ignore)]
    pub fn new(
        server: impl Into<String>,
        room: impl Into<String>,
        token: impl Into<String>,
        listen: impl Into<String>,
    ) -> Self {
        Self {
            server: server.into(),
            room: room.into(),
            token: token.into(),
            listen: listen.into(),
            punch_window_ms: DEFAULT_FFI_PUNCH_WINDOW_MS,
            force_relay: false,
        }
    }
}

impl fmt::Debug for FfiP2pGuestConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FfiP2pGuestConfig")
            .field("server", &self.server)
            .field("room", &self.room)
            .field("token", &"<redacted>")
            .field("listen", &self.listen)
            .field("punch_window_ms", &self.punch_window_ms)
            .field("force_relay", &self.force_relay)
            .finish()
    }
}

/// P2P 隧道状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiP2pTunnelState {
    pub active: bool,
    pub path: FfiTunnelPath,
    pub room: String,
    /// 成功打洞时的对端 UDP 地址；中继路径为 `None`。
    pub peer_addr: Option<String>,
    /// 访客侧实际监听的本地地址；主机侧为 `None`。
    pub local_listen_addr: Option<String>,
    /// 主机侧被暴露的目标服务地址；访客侧为 `None`。
    pub target_addr: Option<String>,
}

struct TunnelInner {
    task: JoinHandle<()>,
    active: bool,
    state: FfiP2pTunnelState,
}

/// 已启动的 P2P 隧道句柄；丢弃或调用 `stop` 会中止转发任务。
pub struct FfiP2pTunnel {
    inner: Arc<Mutex<TunnelInner>>,
}

impl fmt::Debug for FfiP2pTunnel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FfiP2pTunnel")
            .field("state", &self.state())
            .finish()
    }
}

impl FfiP2pTunnel {
    /// 查询当前隧道状态（任务已结束时 `active` 自动变为 `false`）。
    pub fn state(&self) -> FfiP2pTunnelState {
        let mut guard = self.inner.lock().expect("p2p tunnel poisoned");
        if guard.active && guard.task.is_finished() {
            guard.active = false;
        }
        let mut state = guard.state.clone();
        state.active = guard.active;
        state
    }

    /// 停止隧道；返回是否确实中止了一个仍在运行的隧道。
    pub fn stop(&self) -> bool {
        let mut guard = self.inner.lock().expect("p2p tunnel poisoned");
        if !guard.active {
            return false;
        }
        let running = !guard.task.is_finished();
        guard.task.abort();
        guard.active = false;
        running
    }
}

impl Drop for FfiP2pTunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 从 JSON 反序列化主机侧 P2P 配置。
pub fn p2p_host_config_from_json(json: &str) -> FfiResult<FfiP2pHostConfig> {
    serde_json::from_str(json)
        .map_err(|e| CoreError::Protocol(format!("invalid p2p host config json: {e}")))
}

/// 从 JSON 反序列化访客侧 P2P 配置。
pub fn p2p_guest_config_from_json(json: &str) -> FfiResult<FfiP2pGuestConfig> {
    serde_json::from_str(json)
        .map_err(|e| CoreError::Protocol(format!("invalid p2p guest config json: {e}")))
}

/// 将 P2P 隧道状态序列化为 JSON。
pub fn p2p_tunnel_state_to_json(state: &FfiP2pTunnelState) -> FfiResult<String> {
    serde_json::to_string(state)
        .map_err(|e| CoreError::Protocol(format!("failed to serialize p2p state: {e}")))
}

async fn resolve_endpoint(raw: &str) -> FfiResult<SocketAddr> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(CoreError::Protocol("empty network endpoint".into()));
    }
    if let Ok(addr) = raw.parse::<SocketAddr>() {
        return Ok(addr);
    }
    let addrs = tokio::net::lookup_host(raw)
        .await
        .map_err(|e| CoreError::Protocol(format!("failed to resolve {raw}: {e}")))?;
    let mut first = None;
    for addr in addrs {
        if addr.is_ipv4() {
            return Ok(addr);
        }
        if first.is_none() {
            first = Some(addr);
        }
    }
    first.ok_or_else(|| CoreError::Protocol(format!("no socket address resolved for {raw}")))
}

fn punch_window(ms: u64) -> Duration {
    Duration::from_millis(ms.max(10))
}

/// 启动主机侧 P2P 隧道：注册房间，等待访客配对后把连接转发到 `target`。
pub async fn start_p2p_host(config: FfiP2pHostConfig) -> FfiResult<FfiP2pTunnel> {
    let server_addr = resolve_endpoint(&config.server).await?;
    let target_addr = resolve_endpoint(&config.target).await?;

    let mut host_cfg = HostConfig::new(server_addr, config.room.clone(), config.token, target_addr);
    host_cfg.punch_window = punch_window(config.punch_window_ms);
    host_cfg.force_relay = config.force_relay;

    let established = connect_host(&host_cfg).await?;
    let path = FfiTunnelPath::from(established.path);
    let peer_addr = established.peer_addr.map(|addr| addr.to_string());
    let local_listen_addr = None;
    let target_for_task = target_addr;
    let target_addr = Some(target_for_task.to_string());

    let task = tokio::spawn(async move {
        let _ = run_host_tunnel(established.transport, target_for_task).await;
    });

    let state = FfiP2pTunnelState {
        active: true,
        path,
        room: config.room,
        peer_addr,
        local_listen_addr,
        target_addr,
    };
    Ok(FfiP2pTunnel {
        inner: Arc::new(Mutex::new(TunnelInner {
            task,
            active: true,
            state,
        })),
    })
}

/// 启动访客侧 P2P 隧道：加入房间并在 `listen` 上监听，把连接转发到主机目标服务。
pub async fn start_p2p_guest(config: FfiP2pGuestConfig) -> FfiResult<FfiP2pTunnel> {
    let server_addr = resolve_endpoint(&config.server).await?;
    let listen_addr = resolve_endpoint(&config.listen).await?;
    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
    let bound_listen = listener.local_addr()?;

    let mut guest_cfg = GuestConfig::new(server_addr, config.room.clone(), config.token);
    guest_cfg.punch_window = punch_window(config.punch_window_ms);
    guest_cfg.force_relay = config.force_relay;

    let established = connect_guest(&guest_cfg).await?;
    let path = FfiTunnelPath::from(established.path);
    let peer_addr = established.peer_addr.map(|addr| addr.to_string());

    let task = tokio::spawn(async move {
        let _ = run_guest_tunnel(established.transport, listener).await;
    });

    let state = FfiP2pTunnelState {
        active: true,
        path,
        room: config.room,
        peer_addr,
        local_listen_addr: Some(bound_listen.to_string()),
        target_addr: None,
    };
    Ok(FfiP2pTunnel {
        inner: Arc::new(Mutex::new(TunnelInner {
            task,
            active: true,
            state,
        })),
    })
}
