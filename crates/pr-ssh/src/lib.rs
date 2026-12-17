//! SSH 终端 + SFTP + 隧道转发（M2-3，基于 `russh` 0.66 / Apache-2.0）。

use pr_core::{CoreError, Result};
pub use russh;
use russh::client::Config as RusshClientConfig;
use serde::{Deserialize, Serialize};

pub const DEFAULT_SSH_PORT: u16 = 22;

/// SSH 连接配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub term: String,
    pub cols: u16,
    pub rows: u16,
}

impl SshConfig {
    pub fn default_terminal(host: impl Into<String>, username: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: DEFAULT_SSH_PORT,
            username: username.into(),
            term: "xterm-256color".into(),
            cols: 120,
            rows: 36,
        }
    }

    /// 构造真实 `russh::client::Config`（含保活参数）。
    pub fn to_russh_config(&self) -> RusshClientConfig {
        RusshClientConfig {
            inactivity_timeout: Some(std::time::Duration::from_secs(60)),
            keepalive_interval: Some(std::time::Duration::from_secs(15)),
            ..Default::default()
        }
    }
}

/// SSH 本地端口转发隧道配置（用于 VNC-over-SSH）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelSpec {
    pub local_bind: String,
    pub remote_host: String,
    pub remote_port: u16,
}

impl TunnelSpec {
    pub fn vnc_default(local_port: u16) -> Self {
        Self {
            local_bind: format!("127.0.0.1:{local_port}"),
            remote_host: "127.0.0.1".into(),
            remote_port: 5900,
        }
    }
}

/// SFTP 目录条目模型（供 Flutter 文件浏览界面展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

/// SSH 会话封装。
#[derive(Debug)]
pub struct SshSession {
    config: SshConfig,
    tunnels: Vec<TunnelSpec>,
}

impl SshSession {
    pub fn new(config: SshConfig) -> Self {
        Self {
            config,
            tunnels: Vec::new(),
        }
    }

    pub fn config(&self) -> &SshConfig {
        &self.config
    }

    pub fn resize_pty(&mut self, cols: u16, rows: u16) -> Result<()> {
        if cols == 0 || rows == 0 {
            return Err(CoreError::Protocol(
                "PTY dimensions must be non-zero".into(),
            ));
        }
        self.config.cols = cols;
        self.config.rows = rows;
        Ok(())
    }

    pub fn register_tunnel(&mut self, tunnel: TunnelSpec) {
        self.tunnels.push(tunnel);
    }

    pub fn tunnels(&self) -> &[TunnelSpec] {
        &self.tunnels
    }

    /// 预留真实 `russh::client::connect` 会话建立入口。
    pub async fn connect(&mut self) -> Result<()> {
        let _cfg = self.config.to_russh_config();
        Err(CoreError::Unimplemented(
            "russh live interactive auth/PTY handler pending M2-3 UI wiring",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_session_builds_russh_config_and_tracks_tunnel() {
        let mut s = SshSession::new(SshConfig::default_terminal("192.168.1.30", "dev"));
        let rcfg = s.config().to_russh_config();
        assert_eq!(
            rcfg.keepalive_interval,
            Some(std::time::Duration::from_secs(15))
        );

        s.resize_pty(100, 30).unwrap();
        assert_eq!((s.config().cols, s.config().rows), (100, 30));

        s.register_tunnel(TunnelSpec::vnc_default(15900));
        assert_eq!(s.tunnels().len(), 1);
        assert_eq!(s.tunnels()[0].remote_port, 5900);
        assert!(s.resize_pty(0, 30).is_err());
    }
}
