//! 标准 VNC 客户端驱动：TCP 连接、安全类型自动协商、认证与后续帧/输入循环。

use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use pr_core::{CoreError, InputEvent, Result};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;

use crate::rsa_aes::{authenticate_rsa_aes, RsaAesParams};
use crate::vencrypt::{
    authenticate_vencrypt, certificate_sha256, negotiate_vencrypt, upgrade_vencrypt_tls,
    vnc_auth_exchange, VncTlsConfig, VncTlsStream, VncVeNCryptSubtype,
};
use crate::{
    encode_client_cut_text, encode_framebuffer_update_request, encode_input_event,
    encode_key_event, encode_pointer_event, exchange_init, negotiate_rfb_3_8, read_security_result,
    Framebuffer, RsaAesServerKey, VncConfig, VncCredentials, VncEvent, VncRsaAesStream,
    VncRsaAesTransport, VncSecurityType, VncServerInit, VncSession,
};

/// 客户端连接认证配置（凭据与 TLS 信任策略，不落盘明文）。
#[derive(Debug, Clone)]
pub struct VncAuthConfig {
    /// 需要认证时提供的凭据；`None` 仅适用于 `None` 或 VeNCrypt `X509None`/`TlsNone`。
    pub credentials: Option<VncCredentials>,
    /// VeNCrypt TLS 服务器证书校验策略。
    pub tls: VncTlsConfig,
}

impl VncAuthConfig {
    pub fn no_credentials() -> Self {
        Self {
            credentials: None,
            tls: VncTlsConfig::system_roots(),
        }
    }

    pub fn password(password: impl Into<String>) -> Self {
        Self::with_credentials(VncCredentials::password_only(password))
    }

    pub fn with_credentials(credentials: VncCredentials) -> Self {
        Self {
            credentials: Some(credentials),
            tls: VncTlsConfig::system_roots(),
        }
    }

    pub fn with_tls(mut self, tls: VncTlsConfig) -> Self {
        self.tls = tls;
        self
    }
}

/// 认证完成后的 VNC 传输层：明文 TCP、VeNCrypt TLS 或 RSA-AES 加密流。
pub enum VncClientTransport<S> {
    Plain(S),
    Tls(Box<VncTlsStream<S>>),
    RsaAes(Box<VncRsaAesStream<S>>),
}

impl<S> VncClientTransport<S> {
    pub fn is_encrypted(&self) -> bool {
        !matches!(self, Self::Plain(_))
    }

    pub fn peer_certificate_sha256(&self) -> Option<[u8; 32]> {
        match self {
            Self::Tls(tls) => {
                let certs = tls.get_ref().1.peer_certificates()?;
                certs.first().map(|cert| certificate_sha256(cert.as_ref()))
            }
            _ => None,
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for VncClientTransport<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
            Self::RsaAes(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for VncClientTransport<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
            Self::RsaAes(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
            Self::RsaAes(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
            Self::RsaAes(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

/// 已完成认证的 VNC 客户端，拥有传输层与 `VncSession` 帧缓冲/解码状态。
pub struct VncClient<S> {
    session: VncSession,
    transport: VncClientTransport<S>,
    security: VncSecurityType,
}

/// 直连 TCP 的 VNC 客户端。
pub type VncTcpClient = VncClient<TcpStream>;

impl<S> VncClient<S> {
    pub fn security_type(&self) -> VncSecurityType {
        self.security
    }

    pub fn session(&self) -> &VncSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut VncSession {
        &mut self.session
    }

    /// 拆分为帧缓冲/解码会话与传输层，供调用方用 `tokio::io::split` 并发读写。
    pub fn into_parts(self) -> (VncSession, VncClientTransport<S>) {
        (self.session, self.transport)
    }

    pub fn server_init(&self) -> &VncServerInit {
        self.session
            .server_init()
            .expect("VNC handshake always initializes server parameters")
    }

    pub fn framebuffer(&self) -> &Framebuffer {
        self.session
            .framebuffer()
            .expect("VNC handshake always initializes framebuffer")
    }

    pub fn is_encrypted(&self) -> bool {
        self.transport.is_encrypted()
    }

    pub fn peer_certificate_sha256(&self) -> Option<[u8; 32]> {
        self.transport.peer_certificate_sha256()
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> VncClient<S> {
    /// 在未加密流上完成 RFB 版本/安全类型协商，按服务端选择执行对应认证并初始化会话。
    ///
    /// `verify_rsa_host_key` 仅在服务端选择 RSA-AES 系安全类型时调用，且在发送客户端
    /// 密钥前执行；返回错误会中止握手。
    pub async fn handshake<F>(
        config: VncConfig,
        mut stream: S,
        auth: &VncAuthConfig,
        verify_rsa_host_key: F,
    ) -> Result<Self>
    where
        F: FnOnce(&RsaAesServerKey) -> Result<()>,
    {
        let preferred_security = config.preferred_security.clone();
        let preferred_vencrypt_subtypes = config.preferred_vencrypt_subtypes.clone();
        let host = config.host.clone();
        let shared = config.shared_session;
        let mut session = VncSession::new(config);

        let selected = negotiate_rfb_3_8(&mut stream, &preferred_security).await?;
        let transport = match selected {
            VncSecurityType::None => {
                read_security_result(&mut stream).await?;
                let init = exchange_init(&mut stream, shared).await?;
                session.apply_server_init(&mut stream, init).await?;
                VncClientTransport::Plain(stream)
            }
            VncSecurityType::VncAuth => {
                let credentials = auth.credentials.as_ref().ok_or_else(|| {
                    CoreError::Auth("VNC auth requires a password/credential".into())
                })?;
                vnc_auth_exchange(&mut stream, &credentials.password).await?;
                read_security_result(&mut stream).await?;
                let init = exchange_init(&mut stream, shared).await?;
                session.apply_server_init(&mut stream, init).await?;
                VncClientTransport::Plain(stream)
            }
            VncSecurityType::VeNCrypt => {
                let subtype = negotiate_vencrypt(&mut stream, &preferred_vencrypt_subtypes).await?;
                let mut transport = match subtype {
                    VncVeNCryptSubtype::Plain => VncClientTransport::Plain(stream),
                    VncVeNCryptSubtype::TlsNone
                    | VncVeNCryptSubtype::TlsVnc
                    | VncVeNCryptSubtype::TlsPlain => {
                        return Err(CoreError::Unimplemented(
                            "anonymous TLS VeNCrypt subtypes are not supported; use X.509 subtypes"
                                .to_owned(),
                        ));
                    }
                    VncVeNCryptSubtype::X509None
                    | VncVeNCryptSubtype::X509Vnc
                    | VncVeNCryptSubtype::X509Plain => {
                        let tls = upgrade_vencrypt_tls(stream, &host, &auth.tls).await?;
                        VncClientTransport::Tls(Box::new(tls))
                    }
                };
                let empty = VncCredentials::password_only("");
                let needs_credentials = !matches!(
                    subtype,
                    VncVeNCryptSubtype::TlsNone | VncVeNCryptSubtype::X509None
                );
                let credentials = if needs_credentials {
                    auth.credentials.as_ref().ok_or_else(|| {
                        CoreError::Auth(format!(
                            "VeNCrypt subtype {subtype:?} requires credentials"
                        ))
                    })?
                } else {
                    auth.credentials.as_ref().unwrap_or(&empty)
                };
                authenticate_vencrypt(&mut transport, subtype, credentials).await?;
                let init = exchange_init(&mut transport, shared).await?;
                session.apply_server_init(&mut transport, init).await?;
                transport
            }
            VncSecurityType::RsaAes
            | VncSecurityType::RsaAesNoEncrypt
            | VncSecurityType::RsaAes256
            | VncSecurityType::RsaAes256NoEncrypt => {
                let params = RsaAesParams::for_security_type(selected)
                    .expect("RSA-AES security type has params");
                let credentials = auth
                    .credentials
                    .as_ref()
                    .ok_or_else(|| CoreError::Auth(format!("{selected:?} requires credentials")))?;
                let rsa_transport =
                    authenticate_rsa_aes(stream, params, credentials, verify_rsa_host_key).await?;
                let mut transport = match rsa_transport {
                    VncRsaAesTransport::Plain(stream) => VncClientTransport::Plain(stream),
                    VncRsaAesTransport::Encrypted(stream) => VncClientTransport::RsaAes(stream),
                };
                read_security_result(&mut transport).await?;
                let init = exchange_init(&mut transport, shared).await?;
                session.apply_server_init(&mut transport, init).await?;
                transport
            }
        };

        Ok(Self {
            session,
            transport,
            security: selected,
        })
    }

    async fn write_client_message(&mut self, bytes: &[u8]) -> Result<()> {
        self.transport.write_all(bytes).await?;
        self.transport.flush().await?;
        Ok(())
    }

    /// 发送统一输入事件（RFB `PointerEvent` / `KeyEvent`）。
    pub async fn send_input(&mut self, event: &InputEvent) -> Result<()> {
        let bytes = encode_input_event(event);
        self.write_client_message(&bytes).await
    }

    pub async fn send_key_event(&mut self, keysym: u32, pressed: bool) -> Result<()> {
        let bytes = encode_key_event(keysym, pressed);
        self.write_client_message(&bytes).await
    }

    pub async fn send_pointer_event(&mut self, button_mask: u8, x: u16, y: u16) -> Result<()> {
        let bytes = encode_pointer_event(button_mask, x, y);
        self.write_client_message(&bytes).await
    }

    pub async fn send_client_cut_text(&mut self, text: &str) -> Result<()> {
        let bytes = encode_client_cut_text(text);
        self.write_client_message(&bytes).await
    }

    /// 按当前帧缓冲尺寸发送下一条 `FramebufferUpdateRequest`。
    pub async fn request_framebuffer_update(&mut self, incremental: bool) -> Result<()> {
        let fb = self.session.framebuffer().ok_or_else(|| {
            CoreError::Protocol("VNC framebuffer unavailable before handshake".into())
        })?;
        let req = encode_framebuffer_update_request(incremental, 0, 0, fb.width(), fb.height());
        self.write_client_message(&req).await
    }

    /// 读取并处理下一条服务端消息；服务端正常关闭时返回 `Ok(None)`。
    pub async fn read_server_message(&mut self) -> Result<Option<VncEvent>> {
        let Self {
            session, transport, ..
        } = self;
        session.read_server_message(transport).await
    }

    /// 持续运行解码器消息循环，自动发送后续更新请求，直到服务端关闭。
    pub async fn run<F>(&mut self, on_event: F) -> Result<()>
    where
        F: FnMut(VncEvent, &Framebuffer) -> Result<()>,
    {
        let Self {
            session, transport, ..
        } = self;
        session.connect(transport, on_event).await
    }

    pub async fn close(&mut self) -> Result<()> {
        self.transport.shutdown().await?;
        Ok(())
    }
}

impl VncClient<TcpStream> {
    /// 建立直连 TCP 连接并完成 RFB 认证与初始化。
    pub async fn connect<F>(
        addr: SocketAddr,
        config: VncConfig,
        auth: &VncAuthConfig,
        verify_rsa_host_key: F,
    ) -> Result<Self>
    where
        F: FnOnce(&RsaAesServerKey) -> Result<()>,
    {
        let stream = pr_net::connect_tcp(addr).await?;
        Self::handshake(config, stream, auth, verify_rsa_host_key).await
    }

    /// 带总超时的 TCP 连接、认证与初始化（包含认证握手，避免半开连接挂起）。
    pub async fn connect_with_timeout<F>(
        addr: SocketAddr,
        config: VncConfig,
        auth: &VncAuthConfig,
        verify_rsa_host_key: F,
        timeout: Duration,
    ) -> Result<Self>
    where
        F: FnOnce(&RsaAesServerKey) -> Result<()>,
    {
        tokio::time::timeout(
            timeout,
            Self::connect(addr, config, auth, verify_rsa_host_key),
        )
        .await
        .map_err(|_| {
            CoreError::Protocol(format!(
                "VNC connect/auth to {addr} timed out after {timeout:?}"
            ))
        })?
    }
}

#[cfg(test)]
mod tests;
