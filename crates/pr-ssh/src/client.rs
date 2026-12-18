//! SSH 实时客户端：主机密钥校验、认证、命令执行、PTY Shell 与 direct-tcpip 本地转发。

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pr_core::{CoreError, Result};
use russh::client::{self, Handle};
use russh::keys::{self as ssh_keys, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, Disconnect};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::sync::oneshot;

use crate::{SshConfig, TunnelSpec};

/// 实时 SSH 认证凭据（仅驻留内存，不落盘；日志与错误中不包含密码/口令）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAuth {
    /// 无认证（仅用于测试服务端）。
    None,
    /// 密码认证（`SSH_MSG_USERAUTH_REQUEST` password 方法）。
    Password(String),
    /// OpenSSH 格式私钥文件认证，可选口令解密私钥。
    PublicKeyFile {
        key_path: PathBuf,
        passphrase: Option<String>,
    },
}

impl SshAuth {
    pub fn password(password: impl Into<String>) -> Self {
        Self::Password(password.into())
    }

    pub fn public_key_file(key_path: impl Into<PathBuf>) -> Self {
        Self::PublicKeyFile {
            key_path: key_path.into(),
            passphrase: None,
        }
    }

    pub fn public_key_file_with_passphrase(
        key_path: impl Into<PathBuf>,
        passphrase: impl Into<String>,
    ) -> Self {
        Self::PublicKeyFile {
            key_path: key_path.into(),
            passphrase: Some(passphrase.into()),
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Password(_) => "password",
            Self::PublicKeyFile { .. } => "publickey",
        }
    }
}

/// 服务端主机公钥信息（供 TOFU / SHA-256 固定指纹校验）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshServerKey {
    algorithm: String,
    public_key_bytes: Vec<u8>,
    fingerprint_sha256: [u8; 32],
    openssh_sha256: String,
}

impl SshServerKey {
    /// OpenSSH 算法名（例如 `ssh-ed25519`、`ssh-rsa`）。
    pub fn algorithm(&self) -> &str {
        &self.algorithm
    }

    /// SSH wire format 公钥字节（与 OpenSSH known_hosts 公钥 blob 一致）。
    pub fn public_key_bytes(&self) -> &[u8] {
        &self.public_key_bytes
    }

    /// 公钥字节的 SHA-256 原始摘要。
    pub fn fingerprint_sha256(&self) -> [u8; 32] {
        self.fingerprint_sha256
    }

    /// 公钥字节的 SHA-256 小写十六进制指纹（64 字符）。
    pub fn fingerprint_sha256_hex(&self) -> String {
        hex(&self.fingerprint_sha256)
    }

    /// OpenSSH `ssh-keygen -lf` 展示的 `SHA256:<base64>` 指纹。
    pub fn openssh_fingerprint(&self) -> &str {
        &self.openssh_sha256
    }
}

/// `russh` 客户端回调错误类型。
#[derive(Debug)]
pub enum SshHandlerError {
    Russh(russh::Error),
    Core(CoreError),
}

impl fmt::Display for SshHandlerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Russh(err) => write!(f, "SSH error: {err}"),
            Self::Core(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SshHandlerError {}

impl From<russh::Error> for SshHandlerError {
    fn from(err: russh::Error) -> Self {
        Self::Russh(err)
    }
}

impl From<CoreError> for SshHandlerError {
    fn from(err: CoreError) -> Self {
        Self::Core(err)
    }
}

impl SshHandlerError {
    fn into_core(self) -> CoreError {
        match self {
            Self::Russh(err) => ssh_err(err),
            Self::Core(err) => err,
        }
    }
}

type HostKeyVerifier = Box<dyn Fn(&SshServerKey) -> Result<()> + Send>;

/// `russh::client::Handler` 适配器：在密钥交换完成前校验服务端主机公钥。
pub struct SshClientHandler {
    verify_host_key: HostKeyVerifier,
    server_key: Arc<Mutex<Option<SshServerKey>>>,
}

impl client::Handler for SshClientHandler {
    type Error = SshHandlerError;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let public_key = server_public_key.public_key();
        let key_bytes = public_key.to_bytes().map_err(|err| {
            SshHandlerError::Core(CoreError::Protocol(format!(
                "invalid SSH server public key: {err}"
            )))
        })?;
        let fingerprint_sha256: [u8; 32] = Sha256::digest(&key_bytes).into();
        let info = SshServerKey {
            algorithm: public_key.algorithm().as_str().to_string(),
            fingerprint_sha256,
            openssh_sha256: public_key.fingerprint(HashAlg::Sha256).to_string(),
            public_key_bytes: key_bytes,
        };
        if let Ok(mut guard) = self.server_key.lock() {
            *guard = Some(info.clone());
        }
        (self.verify_host_key)(&info)?;
        Ok(true)
    }
}

/// SSH 命令执行输出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshCommandOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_status: Option<u32>,
}

/// 交互式 Shell/终端事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshShellEvent {
    Data(Vec<u8>),
    ExtendedData { ext: u32, data: Vec<u8> },
    Eof,
    ExitStatus(u32),
    ExitSignal { signal: String, message: String },
}

/// 已分配 PTY 的交互式 Shell 通道。
pub struct SshShell {
    channel: Channel<client::Msg>,
    term: String,
    cols: u16,
    rows: u16,
}

impl SshShell {
    pub fn term(&self) -> &str {
        &self.term
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// 读取下一条终端事件；通道关闭返回 `Ok(None)`。
    pub async fn read_event(&mut self) -> Result<Option<SshShellEvent>> {
        loop {
            let Some(msg) = self.channel.wait().await else {
                return Ok(None);
            };
            match msg {
                ChannelMsg::Data { data } => return Ok(Some(SshShellEvent::Data(data.to_vec()))),
                ChannelMsg::ExtendedData { data, ext } => {
                    return Ok(Some(SshShellEvent::ExtendedData {
                        ext,
                        data: data.to_vec(),
                    }));
                }
                ChannelMsg::Eof => return Ok(Some(SshShellEvent::Eof)),
                ChannelMsg::ExitStatus { exit_status } => {
                    return Ok(Some(SshShellEvent::ExitStatus(exit_status)));
                }
                ChannelMsg::ExitSignal {
                    signal_name,
                    error_message,
                    ..
                } => {
                    return Ok(Some(SshShellEvent::ExitSignal {
                        signal: format!("{signal_name:?}"),
                        message: error_message,
                    }));
                }
                ChannelMsg::Close => return Ok(None),
                _ => {}
            }
        }
    }

    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.channel.data(data).await.map_err(ssh_err)?;
        Ok(())
    }

    /// 发送窗口尺寸变更（`window-change` 通道请求）。
    pub async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        if cols == 0 || rows == 0 {
            return Err(CoreError::Protocol(
                "PTY dimensions must be non-zero".into(),
            ));
        }
        self.channel
            .window_change(cols as u32, rows as u32, 0, 0)
            .await
            .map_err(ssh_err)?;
        self.cols = cols;
        self.rows = rows;
        Ok(())
    }

    pub async fn eof(&mut self) -> Result<()> {
        self.channel.eof().await.map_err(ssh_err)?;
        Ok(())
    }

    pub async fn close(&mut self) -> Result<()> {
        self.channel.close().await.map_err(ssh_err)?;
        Ok(())
    }
}

/// 本地端口转发句柄（`local_bind` -> SSH direct-tcpip -> `remote_host:remote_port`）。
pub struct LocalForward {
    local_addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl LocalForward {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// 停止监听并等待接受循环退出（已建立的转发连接在后台继续直至关闭）。
    pub async fn close(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for LocalForward {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

/// 已完成认证的 SSH 客户端（可克隆句柄用于并发打开通道/隧道）。
#[derive(Clone)]
pub struct SshClient {
    handle: Arc<tokio::sync::Mutex<Handle<SshClientHandler>>>,
    config: SshConfig,
    server_key: SshServerKey,
}

impl SshClient {
    /// 建立 TCP 连接、校验主机公钥并完成认证。
    pub async fn connect<F>(
        addr: SocketAddr,
        config: SshConfig,
        auth: SshAuth,
        verify_host_key: F,
    ) -> Result<Self>
    where
        F: Fn(&SshServerKey) -> Result<()> + Send + 'static,
    {
        let mut russh_config = config.to_russh_config();
        russh_config.nodelay = true;
        let server_key_state = Arc::new(Mutex::new(None));
        let handler = SshClientHandler {
            verify_host_key: Box::new(verify_host_key),
            server_key: Arc::clone(&server_key_state),
        };
        let mut handle = client::connect(Arc::new(russh_config), addr, handler)
            .await
            .map_err(SshHandlerError::into_core)?;

        let auth_label = auth.label();
        let auth_result = match auth {
            SshAuth::None => handle.authenticate_none(config.username.as_str()).await,
            SshAuth::Password(password) => {
                handle
                    .authenticate_password(config.username.as_str(), password)
                    .await
            }
            SshAuth::PublicKeyFile {
                key_path,
                passphrase,
            } => {
                let key =
                    ssh_keys::load_secret_key(&key_path, passphrase.as_deref()).map_err(|err| {
                        CoreError::Auth(format!(
                            "failed to load SSH private key {}: {err}",
                            key_path.display()
                        ))
                    })?;
                let hash_alg = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(ssh_err)?
                    .flatten();
                handle
                    .authenticate_publickey(
                        config.username.as_str(),
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                    )
                    .await
            }
        }
        .map_err(ssh_err)?;

        if !auth_result.success() {
            let mut detail = String::new();
            if let russh::client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            } = &auth_result
            {
                detail = format!(" (remaining={remaining_methods:?}, partial={partial_success})");
            }
            return Err(CoreError::Auth(format!(
                "SSH authentication failed for {}@{}:{} using {auth_label}{detail}",
                config.username, config.host, config.port,
            )));
        }

        let server_key = server_key_state
            .lock()
            .map_err(|_| CoreError::Protocol("SSH server key state poisoned".into()))?
            .clone()
            .ok_or_else(|| CoreError::Protocol("SSH server public key was not captured".into()))?;
        Ok(Self {
            handle: Arc::new(tokio::sync::Mutex::new(handle)),
            config,
            server_key,
        })
    }

    /// 带总超时的 TCP 连接、主机密钥校验与认证。
    pub async fn connect_with_timeout<F>(
        addr: SocketAddr,
        config: SshConfig,
        auth: SshAuth,
        verify_host_key: F,
        timeout: Duration,
    ) -> Result<Self>
    where
        F: Fn(&SshServerKey) -> Result<()> + Send + 'static,
    {
        tokio::time::timeout(timeout, Self::connect(addr, config, auth, verify_host_key))
            .await
            .map_err(|_| {
                CoreError::Protocol(format!(
                    "SSH connect/auth to {addr} timed out after {timeout:?}"
                ))
            })?
    }

    pub fn config(&self) -> &SshConfig {
        &self.config
    }

    pub fn server_key(&self) -> &SshServerKey {
        &self.server_key
    }

    pub fn is_closed(&self) -> bool {
        self.handle
            .try_lock()
            .map(|handle| handle.is_closed())
            .unwrap_or(false)
    }

    pub async fn disconnect(&self) -> Result<()> {
        let handle = self.handle.lock().await;
        handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await
            .map_err(ssh_err)?;
        Ok(())
    }

    /// 打开 session 通道并执行单条命令，收集 stdout/stderr/退出码。
    pub async fn run_command(&self, command: &str) -> Result<SshCommandOutput> {
        let mut channel = {
            let handle = self.handle.lock().await;
            handle.channel_open_session().await.map_err(ssh_err)?
        };
        channel
            .exec(true, command.as_bytes().to_vec())
            .await
            .map_err(ssh_err)?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_status = None;
        let mut request_failed = false;

        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext } => {
                    if ext == 1 {
                        stderr.extend_from_slice(&data);
                    }
                }
                ChannelMsg::ExitStatus {
                    exit_status: status,
                } => exit_status = Some(status),
                ChannelMsg::ExitSignal {
                    signal_name,
                    error_message,
                    ..
                } => {
                    return Err(CoreError::Protocol(format!(
                        "SSH command terminated by signal {signal_name:?}: {error_message}"
                    )));
                }
                ChannelMsg::Failure => request_failed = true,
                ChannelMsg::Eof => {}
                ChannelMsg::Close => break,
                _ => {}
            }
        }

        if request_failed && exit_status.is_none() && stdout.is_empty() && stderr.is_empty() {
            return Err(CoreError::Protocol("SSH exec request rejected".into()));
        }
        Ok(SshCommandOutput {
            stdout,
            stderr,
            exit_status,
        })
    }

    /// 请求 PTY 并启动交互式 Shell。
    pub async fn open_shell(&self, term: &str, cols: u16, rows: u16) -> Result<SshShell> {
        if cols == 0 || rows == 0 {
            return Err(CoreError::Protocol(
                "PTY dimensions must be non-zero".into(),
            ));
        }
        let mut channel = {
            let handle = self.handle.lock().await;
            handle.channel_open_session().await.map_err(ssh_err)?
        };
        channel
            .request_pty(true, term, cols as u32, rows as u32, 0, 0, &[])
            .await
            .map_err(ssh_err)?;
        wait_channel_success(&mut channel, "pty request").await?;
        channel.request_shell(true).await.map_err(ssh_err)?;
        wait_channel_success(&mut channel, "shell request").await?;
        Ok(SshShell {
            channel,
            term: term.to_string(),
            cols,
            rows,
        })
    }

    /// 打开 `sftp` 子系统通道并完成 SFTP v3 版本交换。
    pub async fn open_sftp(&self) -> Result<crate::SftpClient> {
        let mut channel = {
            let handle = self.handle.lock().await;
            handle.channel_open_session().await.map_err(ssh_err)?
        };
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(ssh_err)?;
        wait_channel_success(&mut channel, "sftp subsystem request").await?;
        crate::SftpClient::open(channel).await
    }

    /// 打开 direct-tcpip 通道并把本地 TCP 流与远端目标双向桥接（VNC-over-SSH 核心）。
    pub async fn forward_tcp_stream(
        &self,
        mut local: TcpStream,
        remote_host: &str,
        remote_port: u16,
    ) -> Result<()> {
        if remote_port == 0 {
            return Err(CoreError::Protocol(
                "SSH tunnel remote port must be non-zero".into(),
            ));
        }
        let local_addr = local.local_addr()?;
        let channel = {
            let handle = self.handle.lock().await;
            handle
                .channel_open_direct_tcpip(
                    remote_host.to_string(),
                    remote_port as u32,
                    local_addr.ip().to_string(),
                    local_addr.port() as u32,
                )
                .await
                .map_err(ssh_err)?
        };
        let mut tunnel = channel.into_stream();
        tokio::io::copy_bidirectional(&mut local, &mut tunnel).await?;
        Ok(())
    }

    /// 绑定本地端口，把每个新连接经 SSH direct-tcpip 转发到远端目标。
    pub async fn serve_local_forward(&self, tunnel: &TunnelSpec) -> Result<LocalForward> {
        if tunnel.remote_port == 0 {
            return Err(CoreError::Protocol(
                "SSH tunnel remote port must be non-zero".into(),
            ));
        }
        let listener = tokio::net::TcpListener::bind(&tunnel.local_bind).await?;
        let local_addr = listener.local_addr()?;
        let client = self.clone();
        let remote_host = tunnel.remote_host.clone();
        let remote_port = tunnel.remote_port;
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();

        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let client = client.clone();
                                let remote_host = remote_host.clone();
                                tokio::spawn(async move {
                                    let _ = client
                                        .forward_tcp_stream(stream, &remote_host, remote_port)
                                        .await;
                                });
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        Ok(LocalForward {
            local_addr,
            shutdown: Some(shutdown_tx),
            task: Some(task),
        })
    }
}

async fn wait_channel_success(channel: &mut Channel<client::Msg>, what: &str) -> Result<()> {
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::Success => return Ok(()),
            ChannelMsg::Failure => {
                return Err(CoreError::Protocol(format!("SSH server rejected {what}")));
            }
            ChannelMsg::Close | ChannelMsg::Eof => {
                return Err(CoreError::Protocol(format!(
                    "SSH channel closed before replying to {what}"
                )));
            }
            _ => {}
        }
    }
    Err(CoreError::Protocol(format!(
        "SSH channel closed before replying to {what}"
    )))
}

fn ssh_err(err: russh::Error) -> CoreError {
    CoreError::Protocol(format!("SSH error: {err}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests;
