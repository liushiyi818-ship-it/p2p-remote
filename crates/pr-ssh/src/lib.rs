//! SSH 终端 + SFTP + 隧道转发（M2-3，基于 `russh` 0.66 / Apache-2.0）。

pub mod client;
pub mod sftp;

pub use client::{
    LocalForward, SshAuth, SshClient, SshClientHandler, SshCommandOutput, SshHandlerError,
    SshServerKey, SshShell, SshShellEvent,
};
pub use sftp::{SftpClient, SftpFileAttrs};

use pr_core::{CoreError, Result};
pub use russh;
use russh::client::Config as RusshClientConfig;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

pub const DEFAULT_SSH_PORT: u16 = 22;

/// SSH 认证方式（不持久化明文密码，仅在内存或系统 Keychain 传递）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SshAuthMethod {
    Password,
    PublicKeyFile { key_path: String },
    Agent,
}

/// SSH 连接配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub term: String,
    pub cols: u16,
    pub rows: u16,
    pub auth: SshAuthMethod,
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
            auth: SshAuthMethod::Password,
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

/// PTY 尺寸变更请求 DTO（供 Flutter `xterm` 回调传递）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtyResize {
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u32,
    pub pixel_height: u32,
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

    pub fn rdp_default(local_port: u16) -> Self {
        Self {
            local_bind: format!("127.0.0.1:{local_port}"),
            remote_host: "127.0.0.1".into(),
            remote_port: 3389,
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

/// 读取并校验远端 SSH 服务端版本标识（RFC 4253 §4.2，允许前置提示行）。
pub async fn read_ssh_banner<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    let mut buf_reader = BufReader::new(reader);
    for _ in 0..16 {
        let mut line = String::new();
        let n = buf_reader.read_line(&mut line).await?;
        if n == 0 {
            return Err(CoreError::Protocol(
                "SSH server closed before banner".into(),
            ));
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.len() > 255 {
            return Err(CoreError::Protocol("SSH banner exceeds 255 bytes".into()));
        }
        if trimmed.starts_with("SSH-") {
            return Ok(trimmed.to_string());
        }
    }
    Err(CoreError::Protocol(
        "too many pre-banner lines from SSH server".into(),
    ))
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

    pub fn resize_pty(&mut self, cols: u16, rows: u16) -> Result<PtyResize> {
        if cols == 0 || rows == 0 {
            return Err(CoreError::Protocol(
                "PTY dimensions must be non-zero".into(),
            ));
        }
        self.config.cols = cols;
        self.config.rows = rows;
        Ok(PtyResize {
            cols,
            rows,
            pixel_width: 0,
            pixel_height: 0,
        })
    }

    /// 注册本地端口转发隧道，拒绝重复的 `local_bind`。
    pub fn register_tunnel(&mut self, tunnel: TunnelSpec) -> Result<()> {
        if self
            .tunnels
            .iter()
            .any(|t| t.local_bind == tunnel.local_bind)
        {
            return Err(CoreError::Protocol(format!(
                "duplicate tunnel local_bind: {}",
                tunnel.local_bind
            )));
        }
        self.tunnels.push(tunnel);
        Ok(())
    }

    pub fn remove_tunnel(&mut self, local_bind: &str) -> bool {
        let before = self.tunnels.len();
        self.tunnels.retain(|t| t.local_bind != local_bind);
        self.tunnels.len() != before
    }

    pub fn tunnels(&self) -> &[TunnelSpec] {
        &self.tunnels
    }

    /// 预留真实 `russh::client::connect` 会话建立入口。
    pub async fn connect(&mut self) -> Result<()> {
        let _cfg = self.config.to_russh_config();
        Err(CoreError::Unimplemented(
            "russh live interactive auth/PTY handler pending M2-3 UI wiring".to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_session_builds_russh_config_and_manages_tunnels() {
        let mut s = SshSession::new(SshConfig::default_terminal("192.168.1.30", "dev"));
        let rcfg = s.config().to_russh_config();
        assert_eq!(
            rcfg.keepalive_interval,
            Some(std::time::Duration::from_secs(15))
        );

        let resize = s.resize_pty(100, 30).unwrap();
        assert_eq!((resize.cols, resize.rows), (100, 30));
        assert_eq!((s.config().cols, s.config().rows), (100, 30));

        s.register_tunnel(TunnelSpec::vnc_default(15900)).unwrap();
        assert!(s.register_tunnel(TunnelSpec::vnc_default(15900)).is_err());
        s.register_tunnel(TunnelSpec::rdp_default(13389)).unwrap();
        assert_eq!(s.tunnels().len(), 2);
        assert!(s.remove_tunnel("127.0.0.1:15900"));
        assert!(!s.remove_tunnel("127.0.0.1:15900"));
        assert_eq!(s.tunnels().len(), 1);
        assert!(s.resize_pty(0, 30).is_err());
    }

    #[test]
    fn reads_ssh_banner_skipping_preamble() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            use tokio::io::{duplex, AsyncWriteExt};
            let (mut client, mut server) = duplex(256);
            let srv = tokio::spawn(async move {
                server
                    .write_all(b"Notice: authorized only\r\nSSH-2.0-OpenSSH_9.6p1\r\n")
                    .await
                    .unwrap();
            });
            let banner = read_ssh_banner(&mut client).await.unwrap();
            assert_eq!(banner, "SSH-2.0-OpenSSH_9.6p1");
            srv.await.unwrap();
        });
    }
}
