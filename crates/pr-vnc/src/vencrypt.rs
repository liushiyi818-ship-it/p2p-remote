//! VeNCrypt（RFB 安全类型 19）：版本/子类型协商、TLS 升级与子类型认证。

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use pr_core::{CoreError, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;

use crate::tight;

pub const VENCRYPT_VERSION_MAJOR: u8 = 0;
pub const VENCRYPT_VERSION_MINOR: u8 = 2;
const VNC_AUTH_CHALLENGE_LEN: usize = 16;

/// VeNCrypt 子类型 ID。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum VncVeNCryptSubtype {
    Plain = 256,
    TlsNone = 257,
    TlsVnc = 258,
    TlsPlain = 259,
    X509None = 260,
    X509Vnc = 261,
    X509Plain = 262,
}

impl VncVeNCryptSubtype {
    pub const fn as_u32(self) -> u32 {
        self as u32
    }

    pub const fn from_u32(value: u32) -> Option<Self> {
        match value {
            256 => Some(Self::Plain),
            257 => Some(Self::TlsNone),
            258 => Some(Self::TlsVnc),
            259 => Some(Self::TlsPlain),
            260 => Some(Self::X509None),
            261 => Some(Self::X509Vnc),
            262 => Some(Self::X509Plain),
            _ => None,
        }
    }

    pub const fn is_tls(self) -> bool {
        !matches!(self, Self::Plain)
    }

    pub const fn uses_x509(self) -> bool {
        matches!(self, Self::X509None | Self::X509Vnc | Self::X509Plain)
    }
}

/// VeNCrypt Plain 认证凭据（不实现序列化，避免密码落盘）。
#[derive(Clone, PartialEq, Eq)]
pub struct VncCredentials {
    pub username: String,
    pub password: String,
}

impl VncCredentials {
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
        }
    }

    pub fn password_only(password: impl Into<String>) -> Self {
        Self {
            username: String::new(),
            password: password.into(),
        }
    }
}

impl fmt::Debug for VncCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VncCredentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// VeNCrypt TLS 服务器证书校验策略。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum VncTlsTrust {
    /// 使用操作系统信任根校验证书链与主机名。
    #[default]
    SystemRoots,
    /// 直接固定服务器叶子证书的 SHA-256 指纹（适用于局域网自签名证书 TOFU）。
    PinnedSha256(Vec<[u8; 32]>),
}

#[allow(deprecated)] // ring provider is deprecated only for lacking post-quantum KX, which LAN VNC does not need
fn ring_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// VeNCrypt TLS 配置。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VncTlsConfig {
    pub trust: VncTlsTrust,
}

impl VncTlsConfig {
    pub fn system_roots() -> Self {
        Self {
            trust: VncTlsTrust::SystemRoots,
        }
    }

    pub fn pinned_sha256(pins: Vec<[u8; 32]>) -> Self {
        Self {
            trust: VncTlsTrust::PinnedSha256(pins),
        }
    }
}

pub type VncTlsStream<S> = tokio_rustls::client::TlsStream<S>;

/// 计算 DER 编码证书的 SHA-256 指纹。
pub fn certificate_sha256(cert_der: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(cert_der);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// 协商 VeNCrypt 版本与子类型，返回选中的子类型。客户端按 `preferred` 顺序选择。
pub async fn negotiate_vencrypt<S>(
    stream: &mut S,
    preferred: &[VncVeNCryptSubtype],
) -> Result<VncVeNCryptSubtype>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut version = [0u8; 2];
    stream.read_exact(&mut version).await?;
    let (major, minor) = (version[0], version[1]);
    if u16::from_be_bytes(version)
        < u16::from_be_bytes([VENCRYPT_VERSION_MAJOR, VENCRYPT_VERSION_MINOR])
    {
        stream.write_all(&[0, 0]).await?;
        stream.flush().await?;
        return Err(CoreError::Protocol(format!(
            "unsupported VeNCrypt version {major}.{minor}; need 0.2 or newer"
        )));
    }

    stream
        .write_all(&[VENCRYPT_VERSION_MAJOR, VENCRYPT_VERSION_MINOR])
        .await?;
    stream.flush().await?;

    let ack = stream.read_u8().await?;
    if ack != 0 {
        return Err(CoreError::Protocol(format!(
            "VeNCrypt server rejected version 0.2 (ack={ack})"
        )));
    }

    let count = stream.read_u8().await? as usize;
    if count == 0 {
        return Err(CoreError::Protocol(
            "VeNCrypt server offered no subtypes".into(),
        ));
    }

    let mut offered = Vec::with_capacity(count);
    for _ in 0..count {
        offered.push(stream.read_u32().await?);
    }

    let selected = preferred
        .iter()
        .copied()
        .find(|subtype| offered.contains(&subtype.as_u32()))
        .ok_or_else(|| {
            CoreError::Protocol(format!(
                "no supported VeNCrypt subtype offered in {offered:?}"
            ))
        })?;

    stream.write_u32(selected.as_u32()).await?;
    stream.flush().await?;
    Ok(selected)
}

/// 计算 VNC 认证响应：16 字节挑战按 8 字节分组用 bit-reverse 密码做 DES-ECB。
pub fn vnc_auth_response(password: &str, challenge: &[u8; 16]) -> Result<[u8; 16]> {
    use des::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};

    let key = tight::normalize_vnc_auth_key(password);
    let cipher = des::Des::new_from_slice(&key)
        .map_err(|_| CoreError::Protocol("invalid VNC DES auth key length".into()))?;
    let mut response = *challenge;
    for block in response.chunks_exact_mut(8) {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    Ok(response)
}

/// 完成 VNC 密码认证挑战/响应交换（不读取 SecurityResult）。
pub async fn vnc_auth_exchange<S>(stream: &mut S, password: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut challenge = [0u8; VNC_AUTH_CHALLENGE_LEN];
    stream.read_exact(&mut challenge).await?;
    let response = vnc_auth_response(password, &challenge)?;
    stream.write_all(&response).await?;
    stream.flush().await?;
    Ok(())
}

/// 发送 VeNCrypt Plain 凭据负载：u32 BE 用户名长度、u32 BE 密码长度、用户名、密码。
pub async fn write_plain_credentials<S>(stream: &mut S, credentials: &VncCredentials) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    let username = credentials.username.as_bytes();
    let password = credentials.password.as_bytes();
    let username_len = u32::try_from(username.len())
        .map_err(|_| CoreError::Protocol("VNC username too long".into()))?;
    let password_len = u32::try_from(password.len())
        .map_err(|_| CoreError::Protocol("VNC password too long".into()))?;

    stream.write_u32(username_len).await?;
    stream.write_u32(password_len).await?;
    stream.write_all(username).await?;
    stream.write_all(password).await?;
    stream.flush().await?;
    Ok(())
}

/// 执行 VeNCrypt 子类型认证并读取 SecurityResult。
pub async fn authenticate_vencrypt<S>(
    stream: &mut S,
    subtype: VncVeNCryptSubtype,
    credentials: &VncCredentials,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match subtype {
        VncVeNCryptSubtype::Plain
        | VncVeNCryptSubtype::TlsPlain
        | VncVeNCryptSubtype::X509Plain => write_plain_credentials(stream, credentials).await?,
        VncVeNCryptSubtype::TlsVnc | VncVeNCryptSubtype::X509Vnc => {
            vnc_auth_exchange(stream, &credentials.password).await?
        }
        VncVeNCryptSubtype::TlsNone | VncVeNCryptSubtype::X509None => {}
    }
    crate::read_security_result(stream).await
}

#[derive(Debug)]
struct PinnedCertVerifier {
    pins: Vec<[u8; 32]>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let fingerprint = certificate_sha256(end_entity.as_ref());
        if self.pins.contains(&fingerprint) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// 读取服务端 TLS 就绪字节（必须非 0）并在流上完成 TLS 握手。
pub async fn upgrade_vencrypt_tls<S>(
    mut stream: S,
    server_name: &str,
    config: &VncTlsConfig,
) -> Result<VncTlsStream<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let ready = stream.read_u8().await?;
    if ready == 0 {
        return Err(CoreError::Protocol(
            "VeNCrypt server failed to initialize TLS session".into(),
        ));
    }

    let provider = ring_crypto_provider();
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| CoreError::Protocol(format!("VeNCrypt TLS setup failed: {e}")))?;

    let client_config = match &config.trust {
        VncTlsTrust::SystemRoots => {
            let loaded = rustls_native_certs::load_native_certs();
            let mut roots = rustls::RootCertStore::empty();
            for cert in loaded.certs {
                let _ = roots.add(cert);
            }
            if roots.is_empty() {
                return Err(CoreError::Auth(
                    "no trusted system root certificates available for VeNCrypt TLS".into(),
                ));
            }
            builder.with_root_certificates(roots).with_no_client_auth()
        }
        VncTlsTrust::PinnedSha256(pins) => {
            if pins.is_empty() {
                return Err(CoreError::Protocol(
                    "VeNCrypt TLS certificate pin list is empty".into(),
                ));
            }
            let verifier = PinnedCertVerifier {
                pins: pins.clone(),
                algorithms: provider.signature_verification_algorithms,
            };
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth()
        }
    };

    let name = ServerName::try_from(server_name.to_owned()).map_err(|e| {
        CoreError::Protocol(format!(
            "invalid VeNCrypt TLS server name {server_name:?}: {e}"
        ))
    })?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));
    connector.connect(name, stream).await.map_err(|e| {
        let is_tls_error = e
            .get_ref()
            .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some());
        if is_tls_error {
            CoreError::Auth(format!("VeNCrypt TLS handshake failed: {e}"))
        } else {
            CoreError::Io(e.to_string())
        }
    })
}

/// 探测得到的 VeNCrypt TLS 服务端叶子证书及其 SHA-256 指纹。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VncProbedCertificate {
    pub certificate_der: Vec<u8>,
    pub fingerprint_sha256: String,
}

#[derive(Debug)]
struct CapturingCertVerifier {
    captured: Arc<Mutex<Option<Vec<u8>>>>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for CapturingCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if let Ok(mut guard) = self.captured.lock() {
            *guard = Some(end_entity.as_ref().to_vec());
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// 探测 VeNCrypt TLS 服务端叶子证书（不发送任何凭据或后续协议数据）。
///
/// 仅用于未固定指纹、TLS 校验失败后的 TOFU 确认；调用方确认指纹后应把该指纹
/// 传入 `VncTlsConfig::pinned_sha256` 重连。
pub async fn probe_vencrypt_tls_certificate(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<VncProbedCertificate> {
    tokio::time::timeout(timeout, async move {
        let stream = TcpStream::connect((host, port)).await.map_err(|e| {
            CoreError::Io(format!(
                "VeNCrypt TLS certificate probe TCP connect to {host}:{port} failed: {e}"
            ))
        })?;
        let _ = stream.set_nodelay(true);
        probe_vencrypt_tls_stream(stream, host).await
    })
    .await
    .map_err(|_| {
        CoreError::Protocol(format!(
            "VeNCrypt TLS certificate probe to {host}:{port} timed out after {}s",
            timeout.as_secs()
        ))
    })?
}

async fn probe_vencrypt_tls_stream<S>(mut stream: S, host: &str) -> Result<VncProbedCertificate>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut config = crate::VncConfig::lan_default(host);
    config.preferred_security = vec![crate::VncSecurityType::VeNCrypt];
    let security = crate::negotiate_rfb_3_8(&mut stream, &config.preferred_security).await?;
    if security != crate::VncSecurityType::VeNCrypt {
        return Err(CoreError::Protocol(format!(
            "VeNCrypt TLS certificate probe expected VeNCrypt, server selected {security:?}"
        )));
    }
    let subtype = negotiate_vencrypt(&mut stream, &config.preferred_vencrypt_subtypes).await?;
    if !subtype.is_tls() {
        return Err(CoreError::Protocol(format!(
            "VeNCrypt TLS certificate probe expected a TLS subtype, server selected {subtype:?}"
        )));
    }

    let ready = stream.read_u8().await?;
    if ready == 0 {
        return Err(CoreError::Protocol(
            "VeNCrypt server failed to initialize TLS session".into(),
        ));
    }

    let provider = ring_crypto_provider();
    let captured = Arc::new(Mutex::new(None::<Vec<u8>>));
    let verifier = CapturingCertVerifier {
        captured: Arc::clone(&captured),
        algorithms: provider.signature_verification_algorithms,
    };
    let client_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CoreError::Protocol(format!("VeNCrypt TLS setup failed: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(|e| {
        CoreError::Protocol(format!("invalid VeNCrypt TLS server name {host:?}: {e}"))
    })?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));
    let tls = connector.connect(name, stream).await.map_err(|e| {
        CoreError::Protocol(format!(
            "VeNCrypt TLS certificate probe to {host} failed: {e}"
        ))
    })?;
    let certificate_der = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|cert| cert.as_ref().to_vec())
        .or_else(|| captured.lock().ok().and_then(|guard| guard.clone()))
        .ok_or_else(|| {
            CoreError::Protocol("VeNCrypt TLS handshake returned no certificate".into())
        })?;
    let fingerprint_sha256 = hex_lower(&certificate_sha256(&certificate_der));
    Ok(VncProbedCertificate {
        certificate_der,
        fingerprint_sha256,
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// VeNCrypt 握手完成后的传输层（明文 `Plain` 或 TLS）。
pub enum VncTransport<S> {
    Plain(S),
    Tls(Box<VncTlsStream<S>>),
}

impl<S> VncTransport<S> {
    pub fn is_encrypted(&self) -> bool {
        matches!(self, Self::Tls(_))
    }

    pub fn tls(&self) -> Option<&VncTlsStream<S>> {
        match self {
            Self::Plain(_) => None,
            Self::Tls(stream) => Some(stream),
        }
    }

    pub fn peer_certificate_sha256(&self) -> Option<[u8; 32]> {
        let tls = self.tls()?;
        let certs = tls.get_ref().1.peer_certificates()?;
        certs.first().map(|cert| certificate_sha256(cert.as_ref()))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for VncTransport<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for VncTransport<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        VncConfig, VncSession, MSG_FRAMEBUFFER_UPDATE_REQUEST, MSG_SET_ENCODINGS,
        MSG_SET_PIXEL_FORMAT, RFB_VERSION_3_8,
    };
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use std::time::Duration;
    use tokio::io::duplex;

    const TEST_CERT_DER: &[u8] = include_bytes!("../tests/fixtures/vencrypt_test_cert.der");
    const TEST_KEY_DER: &[u8] = include_bytes!("../tests/fixtures/vencrypt_test_key.der");

    fn test_tls_acceptor() -> tokio_rustls::TlsAcceptor {
        let cert = CertificateDer::from(TEST_CERT_DER.to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_KEY_DER.to_vec()));
        let provider = ring_crypto_provider();
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        tokio_rustls::TlsAcceptor::from(Arc::new(config))
    }

    #[test]
    fn vencrypt_negotiates_version_and_subtype() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            server.write_all(&[0, 2]).await.unwrap();
            server.write_u8(0).await.unwrap();
            server.write_u8(2).await.unwrap();
            server.write_u32(256).await.unwrap();
            server.write_u32(261).await.unwrap();

            let selected = negotiate_vencrypt(
                &mut client,
                &[VncVeNCryptSubtype::X509Vnc, VncVeNCryptSubtype::Plain],
            )
            .await
            .unwrap();
            assert_eq!(selected, VncVeNCryptSubtype::X509Vnc);

            let mut version = [0u8; 2];
            server.read_exact(&mut version).await.unwrap();
            assert_eq!(version, [0, 2]);
            assert_eq!(server.read_u32().await.unwrap(), 261);
        });
    }

    #[test]
    fn vencrypt_rejects_old_version_and_bad_ack() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);
            server.write_all(&[0, 1]).await.unwrap();
            let err = negotiate_vencrypt(&mut client, &[VncVeNCryptSubtype::X509Vnc])
                .await
                .unwrap_err();
            assert!(matches!(err, CoreError::Protocol(msg) if msg.contains("unsupported VeNCrypt version")));
            let mut version = [0u8; 2];
            server.read_exact(&mut version).await.unwrap();
            assert_eq!(version, [0, 0]);

            let (mut client, mut server) = duplex(256);
            server.write_all(&[0, 2, 0xFF]).await.unwrap();
            let err = negotiate_vencrypt(&mut client, &[VncVeNCryptSubtype::X509Vnc])
                .await
                .unwrap_err();
            assert!(matches!(err, CoreError::Protocol(msg) if msg.contains("rejected version")));
            let mut version = [0u8; 2];
            server.read_exact(&mut version).await.unwrap();
            assert_eq!(version, [0, 2]);
        });
    }

    #[test]
    fn vencrypt_rejects_empty_or_disjoint_subtypes() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);
            server.write_all(&[0, 2, 0, 0]).await.unwrap();
            let err = negotiate_vencrypt(&mut client, &[VncVeNCryptSubtype::X509Vnc])
                .await
                .unwrap_err();
            assert!(matches!(err, CoreError::Protocol(msg) if msg.contains("no subtypes")));

            let (mut client, mut server) = duplex(256);
            server.write_all(&[0, 2, 0, 2]).await.unwrap();
            server.write_u32(256).await.unwrap();
            server.write_u32(257).await.unwrap();
            let err = negotiate_vencrypt(&mut client, &[VncVeNCryptSubtype::X509Vnc])
                .await
                .unwrap_err();
            assert!(matches!(err, CoreError::Protocol(msg) if msg.contains("no supported VeNCrypt subtype")));
        });
    }

    #[test]
    fn vnc_auth_des_known_answer() {
        let challenge = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let response = vnc_auth_response("pass12", &challenge).unwrap();
        assert_eq!(
            response,
            [
                0xb8, 0x0d, 0xe5, 0x95, 0x6a, 0x1b, 0x84, 0xee, 0x16, 0xe8, 0x1f, 0x8e, 0x08, 0x2a,
                0xb0, 0x8e
            ]
        );
    }

    #[test]
    fn vencrypt_plain_auth_wire_format_and_redacted_debug() {
        let creds = VncCredentials::new("alice", "s3cret");
        assert!(!format!("{creds:?}").contains("s3cret"));
        assert!(format!("{creds:?}").contains("<redacted>"));

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);
            server.write_u32(0).await.unwrap();
            authenticate_vencrypt(&mut client, VncVeNCryptSubtype::Plain, &creds)
                .await
                .unwrap();

            assert_eq!(server.read_u32().await.unwrap(), 5);
            assert_eq!(server.read_u32().await.unwrap(), 6);
            let mut user = [0u8; 5];
            server.read_exact(&mut user).await.unwrap();
            assert_eq!(&user, b"alice");
            let mut pass = [0u8; 6];
            server.read_exact(&mut pass).await.unwrap();
            assert_eq!(&pass, b"s3cret");
        });
    }

    #[test]
    fn vencrypt_tls_certificate_probe_captures_self_signed_leaf() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (client, mut server) = duplex(8192);
            let acceptor = test_tls_acceptor();
            let server_task = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut client_version = [0u8; 12];
                server.read_exact(&mut client_version).await.unwrap();
                server.write_all(&[1, 19]).await.unwrap();
                assert_eq!(server.read_u8().await.unwrap(), 19);
                server.write_all(&[0, 2]).await.unwrap();
                let mut version = [0u8; 2];
                server.read_exact(&mut version).await.unwrap();
                assert_eq!(version, [0, 2]);
                server.write_u8(0).await.unwrap();
                server.write_u8(1).await.unwrap();
                server
                    .write_u32(VncVeNCryptSubtype::X509Vnc.as_u32())
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u32().await.unwrap(),
                    VncVeNCryptSubtype::X509Vnc.as_u32()
                );
                server.write_u8(1).await.unwrap();
                server.flush().await.unwrap();
                let _ = acceptor.accept(server).await;
            });

            let probe = probe_vencrypt_tls_stream(client, "vencrypt-test.local")
                .await
                .unwrap();
            assert_eq!(probe.certificate_der, TEST_CERT_DER);
            assert_eq!(
                probe.fingerprint_sha256,
                hex_lower(&certificate_sha256(TEST_CERT_DER))
            );
            server_task.await.unwrap();
        });
    }

    #[test]
    fn vencrypt_tls_rejects_zero_init_byte() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (client, mut server) = duplex(256);
            server.write_u8(0).await.unwrap();
            let err = upgrade_vencrypt_tls(
                client,
                "vencrypt-test.local",
                &VncTlsConfig::pinned_sha256(vec![certificate_sha256(TEST_CERT_DER)]),
            )
            .await
            .err()
            .unwrap();
            assert!(matches!(err, CoreError::Protocol(msg) if msg.contains("failed to initialize TLS session")));
        });
    }

    #[test]
    fn vencrypt_x509_vnc_handshake_over_tls() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (client, mut server) = duplex(8192);
            let acceptor = test_tls_acceptor();
            let pin = certificate_sha256(TEST_CERT_DER);
            let mut session = VncSession::new(VncConfig::lan_default("vencrypt-test.local"));
            let creds = VncCredentials::password_only("pass12");
            let tls = VncTlsConfig::pinned_sha256(vec![pin]);

            let server_task = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                server.write_all(&[1, 19]).await.unwrap();
                assert_eq!(server.read_u8().await.unwrap(), 19);

                server.write_all(&[0, 2]).await.unwrap();
                let mut version = [0u8; 2];
                server.read_exact(&mut version).await.unwrap();
                assert_eq!(version, [0, 2]);
                server.write_u8(0).await.unwrap();
                server.write_u8(2).await.unwrap();
                server.write_u32(256).await.unwrap();
                server.write_u32(261).await.unwrap();
                assert_eq!(server.read_u32().await.unwrap(), 261);
                server.write_u8(1).await.unwrap();

                let mut tls = acceptor.accept(server).await.unwrap();
                let challenge = [0x11u8; 16];
                tls.write_all(&challenge).await.unwrap();
                let mut response = [0u8; 16];
                tls.read_exact(&mut response).await.unwrap();
                assert_eq!(response, vnc_auth_response("pass12", &challenge).unwrap());
                tls.write_u32(0).await.unwrap();

                assert_eq!(tls.read_u8().await.unwrap(), 1);
                tls.write_u16(800).await.unwrap();
                tls.write_u16(600).await.unwrap();
                tls.write_all(&crate::PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"TLS Desktop";
                tls.write_u32(name.len() as u32).await.unwrap();
                tls.write_all(name).await.unwrap();

                let mut pf_msg = [0u8; 20];
                tls.read_exact(&mut pf_msg).await.unwrap();
                assert_eq!(pf_msg[0], MSG_SET_PIXEL_FORMAT);
                let mut enc_hdr = [0u8; 4];
                tls.read_exact(&mut enc_hdr).await.unwrap();
                assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                tls.read_exact(&mut enc_body).await.unwrap();
                let mut req = [0u8; 10];
                tls.read_exact(&mut req).await.unwrap();
                assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
                tls.flush().await.unwrap();
            });

            let transport = session
                .handshake_vencrypt(client, &creds, &tls)
                .await
                .unwrap();
            assert!(transport.is_encrypted());
            assert_eq!(transport.peer_certificate_sha256(), Some(pin));
            let init = session.server_init().unwrap();
            assert_eq!((init.width, init.height), (800, 600));
            assert_eq!(init.name, "TLS Desktop");
            drop(transport);
            server_task.await.unwrap();
        });
    }

    #[test]
    fn vencrypt_x509_plain_sends_credentials_over_tls() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (client, mut server) = duplex(8192);
            let acceptor = test_tls_acceptor();
            let pin = certificate_sha256(TEST_CERT_DER);
            let mut config = VncConfig::lan_default("vencrypt-test.local");
            config.preferred_vencrypt_subtypes = vec![VncVeNCryptSubtype::X509Plain];
            let mut session = VncSession::new(config);
            let creds = VncCredentials::new("alice", "s3cret");
            let tls = VncTlsConfig::pinned_sha256(vec![pin]);

            let server_task = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                server.write_all(&[1, 19]).await.unwrap();
                assert_eq!(server.read_u8().await.unwrap(), 19);
                server.write_all(&[0, 2]).await.unwrap();
                let mut version = [0u8; 2];
                server.read_exact(&mut version).await.unwrap();
                server.write_u8(0).await.unwrap();
                server.write_u8(1).await.unwrap();
                server.write_u32(262).await.unwrap();
                assert_eq!(server.read_u32().await.unwrap(), 262);
                server.write_u8(1).await.unwrap();

                let mut tls = acceptor.accept(server).await.unwrap();
                assert_eq!(tls.read_u32().await.unwrap(), 5);
                assert_eq!(tls.read_u32().await.unwrap(), 6);
                let mut payload = [0u8; 11];
                tls.read_exact(&mut payload).await.unwrap();
                assert_eq!(&payload, b"alices3cret");
                tls.write_u32(0).await.unwrap();

                assert_eq!(tls.read_u8().await.unwrap(), 1);
                tls.write_u16(640).await.unwrap();
                tls.write_u16(480).await.unwrap();
                tls.write_all(&crate::PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"TLS Plain";
                tls.write_u32(name.len() as u32).await.unwrap();
                tls.write_all(name).await.unwrap();

                let mut pf_msg = [0u8; 20];
                tls.read_exact(&mut pf_msg).await.unwrap();
                let mut enc_hdr = [0u8; 4];
                tls.read_exact(&mut enc_hdr).await.unwrap();
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                tls.read_exact(&mut enc_body).await.unwrap();
                let mut req = [0u8; 10];
                tls.read_exact(&mut req).await.unwrap();
                tls.flush().await.unwrap();
            });

            let transport = session
                .handshake_vencrypt(client, &creds, &tls)
                .await
                .unwrap();
            assert_eq!(session.server_init().unwrap().name, "TLS Plain");
            drop(transport);
            server_task.await.unwrap();
        });
    }

    #[test]
    fn vencrypt_x509_rejects_unpinned_certificate() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (client, mut server) = duplex(8192);
            let acceptor = test_tls_acceptor();
            let server_task = tokio::spawn(async move {
                server.write_u8(1).await.unwrap();
                let result =
                    tokio::time::timeout(Duration::from_secs(5), acceptor.accept(server)).await;
                assert!(result.map(|r| r.is_err()).unwrap_or(true));
            });

            let err = upgrade_vencrypt_tls(
                client,
                "vencrypt-test.local",
                &VncTlsConfig::pinned_sha256(vec![[0u8; 32]]),
            )
            .await
            .err()
            .unwrap();
            assert!(
                matches!(err, CoreError::Auth(_)),
                "unexpected error: {err:?}"
            );
            server_task.await.unwrap();
        });
    }

    #[test]
    fn default_vencrypt_subtypes_prefer_x509() {
        let cfg = VncConfig::lan_default("vnc.local");
        assert_eq!(
            cfg.preferred_vencrypt_subtypes,
            vec![
                VncVeNCryptSubtype::X509Vnc,
                VncVeNCryptSubtype::X509Plain,
                VncVeNCryptSubtype::X509None
            ]
        );
        assert!(VncVeNCryptSubtype::X509Vnc.is_tls());
        assert!(VncVeNCryptSubtype::X509Vnc.uses_x509());
        assert!(!VncVeNCryptSubtype::Plain.is_tls());
        assert_eq!(
            VncVeNCryptSubtype::from_u32(262),
            Some(VncVeNCryptSubtype::X509Plain)
        );
        assert_eq!(VncVeNCryptSubtype::from_u32(999), None);
    }
}
