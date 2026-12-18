//! RDP 协议包装（M2-1，基于 IronRDP 0.18 / MIT OR Apache-2.0）。
//!
//! 目标能力：
//! - NLA / CredSSP 认证
//! - EGFX（H.264 / AVC420 图形管线）
//! - 动态分辨率、剪贴板、音频回传

pub use ironrdp;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ironrdp::connector::{
    AudioPlaybackMode, BitmapConfig, ClientConnector, Config as ConnectorConfig, Credentials,
    DesktopSize, ServerName,
};
use ironrdp::core::{decode, encode_vec};
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType, RdpVersion};
use ironrdp::pdu::nego::{ConnectionConfirm, ConnectionRequest, RequestFlags, SecurityProtocol};
use ironrdp::pdu::rdp::capability_sets::{
    client_codecs_capabilities, BitmapCodecs, MajorPlatformType, RailSupportLevel,
};
use ironrdp::pdu::rdp::client_info::TimezoneInfo;
use ironrdp::pdu::x224::X224;
use ironrdp_tls::{CertificateValidationCallback, TlsStream};
use ironrdp_tokio::TokioFramed;
use pr_core::{CoreError, Result, VideoCodec};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub const DEFAULT_RDP_PORT: u16 = 3389;
pub const TPKT_VERSION: u8 = 0x03;
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// RDP 连接配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub domain: Option<String>,
    pub width: u16,
    pub height: u16,
    /// 开启 NLA / CredSSP（Windows 10/11 专业版默认开启）。
    pub enable_nla: bool,
    /// 开启 EGFX（H.264/AVC420）。
    pub enable_egfx_h264: bool,
    pub enable_clipboard: bool,
    pub enable_audio: bool,
    /// TLS 服务器叶子证书 SHA-256 固定指纹（64 位十六进制，可带冒号/连字符）。
    /// 为空时使用系统根证书 + 域名严格校验；非空时仅接受列表内指纹（TOFU/自签名主机）。
    #[serde(default)]
    pub tls_cert_sha256_pins: Vec<String>,
}

impl RdpConfig {
    pub fn win11_default(host: impl Into<String>, username: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: DEFAULT_RDP_PORT,
            username: username.into(),
            domain: None,
            width: 1920,
            height: 1080,
            enable_nla: true,
            enable_egfx_h264: true,
            enable_clipboard: true,
            enable_audio: true,
            tls_cert_sha256_pins: Vec::new(),
        }
    }

    pub fn negotiated_codec(&self) -> VideoCodec {
        VideoCodec::H264
    }

    /// 追加服务器证书 SHA-256 固定指纹。
    #[must_use]
    pub fn with_tls_cert_sha256_pin(mut self, pin_hex: impl Into<String>) -> Self {
        self.tls_cert_sha256_pins.push(pin_hex.into());
        self
    }

    /// 解析并校验配置中的证书指纹列表。
    pub fn parsed_tls_pins(&self) -> Result<Vec<[u8; 32]>> {
        self.tls_cert_sha256_pins
            .iter()
            .map(|raw| parse_sha256_hex(raw))
            .collect()
    }

    /// 生成真实 IronRDP X.224 Connection Request PDU。
    pub fn build_connection_request(&self) -> ConnectionRequest {
        let mut protocol = SecurityProtocol::SSL;
        if self.enable_nla {
            protocol |= SecurityProtocol::HYBRID;
        }
        ConnectionRequest {
            nego_data: Some(ironrdp::pdu::nego::NegoRequestData::cookie(
                self.username.clone(),
            )),
            flags: RequestFlags::empty(),
            protocol,
            correlation_info: None,
        }
    }

    /// 将 Connection Request 编码为完整的 TPKT + X.224 线缆字节。
    pub fn encode_connection_request_bytes(&self) -> Result<Vec<u8>> {
        let pdu = X224(self.build_connection_request());
        encode_vec(&pdu)
            .map_err(|e| CoreError::Protocol(format!("failed to encode RDP X.224 request: {e}")))
    }
}

/// 连接建立后的协商结果摘要（供 UI / FFI 展示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RdpConnectionInfo {
    pub selected_protocol: SecurityProtocol,
    pub io_channel_id: u16,
    pub user_channel_id: u16,
    pub desktop_width: u16,
    pub desktop_height: u16,
    pub kerberos_authenticated: bool,
    pub tls_server_cert_sha256: String,
}

/// 读取一帧完整 TPKT 报文（4 字节头 + 载荷）。
pub async fn read_tpkt_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header).await?;
    if header[0] != TPKT_VERSION {
        return Err(CoreError::Protocol(format!(
            "invalid TPKT version: 0x{:02x}",
            header[0]
        )));
    }
    let total_len = u16::from_be_bytes([header[2], header[3]]) as usize;
    if total_len < 4 {
        return Err(CoreError::Protocol(format!(
            "invalid TPKT length: {total_len}"
        )));
    }
    let mut frame = vec![0u8; total_len];
    frame[..4].copy_from_slice(&header);
    reader.read_exact(&mut frame[4..]).await?;
    Ok(frame)
}

/// 在异步流上发送 X.224 Connection Request 并解码服务端返回的 Connection Confirm。
pub async fn exchange_connection_request<S>(
    stream: &mut S,
    config: &RdpConfig,
) -> Result<ConnectionConfirm>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let req_bytes = config.encode_connection_request_bytes()?;
    stream.write_all(&req_bytes).await?;
    stream.flush().await?;

    let resp_frame = read_tpkt_frame(stream).await?;
    let confirm: X224<ConnectionConfirm> = decode(&resp_frame)
        .map_err(|e| CoreError::Protocol(format!("failed to decode RDP X.224 confirm: {e}")))?;
    Ok(confirm.0)
}

/// RDP 客户端会话（持有已认证的 TLS 帧流，等待后续输入/图形管线接入）。
pub struct RdpSession {
    config: RdpConfig,
    connected: bool,
    negotiated_protocol: Option<SecurityProtocol>,
    connection_info: Option<RdpConnectionInfo>,
    framed: Option<TokioFramed<TlsStream<TcpStream>>>,
}

impl fmt::Debug for RdpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RdpSession")
            .field("config", &self.config)
            .field("connected", &self.connected)
            .field("negotiated_protocol", &self.negotiated_protocol)
            .field("connection_info", &self.connection_info)
            .finish_non_exhaustive()
    }
}

impl RdpSession {
    pub fn new(config: RdpConfig) -> Self {
        Self {
            config,
            connected: false,
            negotiated_protocol: None,
            connection_info: None,
            framed: None,
        }
    }

    pub fn config(&self) -> &RdpConfig {
        &self.config
    }

    pub fn is_connected(&self) -> bool {
        self.connected && self.framed.is_some()
    }

    pub fn negotiated_protocol(&self) -> Option<SecurityProtocol> {
        self.negotiated_protocol
    }

    pub fn connection_info(&self) -> Option<&RdpConnectionInfo> {
        self.connection_info.as_ref()
    }

    /// 在已有异步流上执行初始 X.224 协商并记录服务端选定的安全协议。
    pub async fn negotiate_on_stream<S>(&mut self, stream: &mut S) -> Result<SecurityProtocol>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        match exchange_connection_request(stream, &self.config).await? {
            ConnectionConfirm::Response { protocol, .. } => {
                self.negotiated_protocol = Some(protocol);
                Ok(protocol)
            }
            ConnectionConfirm::Failure { code } => Err(CoreError::Protocol(format!(
                "RDP negotiation failed: {code:?}"
            ))),
        }
    }

    /// 请求动态分辨率调整（M2-1 接入 IronRDP DISP 通道后启用）。
    pub fn resize(&mut self, width: u16, height: u16) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(CoreError::Protocol(
                "RDP resolution must be non-zero".into(),
            ));
        }
        self.config.width = width;
        self.config.height = height;
        Ok(())
    }

    /// 建立真实 RDP 连接：X.224 协商 → TLS（严格校验或指纹固定）→ NLA/CredSSP（可选）→ 能力交换与激活。
    ///
    /// 密码仅由调用方传入（不保存在 `RdpConfig`、不落盘）。
    pub async fn connect(&mut self, password: &str) -> Result<RdpConnectionInfo> {
        self.connect_with_timeout(password, DEFAULT_CONNECT_TIMEOUT)
            .await
    }

    /// 带总超时的连接入口（覆盖 TCP、TLS、NLA 与能力协商全过程）。
    pub async fn connect_with_timeout(
        &mut self,
        password: &str,
        timeout: Duration,
    ) -> Result<RdpConnectionInfo> {
        tokio::time::timeout(timeout, self.connect_inner(password))
            .await
            .map_err(|_| {
                CoreError::Protocol(format!(
                    "RDP connection to {}:{} timed out after {}s",
                    self.config.host,
                    self.config.port,
                    timeout.as_secs()
                ))
            })?
    }

    async fn connect_inner(&mut self, password: &str) -> Result<RdpConnectionInfo> {
        if self.connected {
            return Err(CoreError::Protocol(
                "RDP session is already connected".into(),
            ));
        }
        let pins = self.config.parsed_tls_pins()?;
        let tcp = TcpStream::connect((self.config.host.as_str(), self.config.port)).await?;
        let _ = tcp.set_nodelay(true);
        let client_addr = tcp.local_addr()?;

        let mut connector =
            ClientConnector::new(self.build_connector_config(password), client_addr);
        let mut framed = TokioFramed::new(tcp);
        let should_upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .map_err(|e| rdp_error("X.224 negotiation", &e))?;

        let (tcp_stream, leftover) = framed.into_inner();
        let (tls_stream, server_public_key, cert_sha256) =
            upgrade_rdp_tls(tcp_stream, &self.config.host, &pins).await?;

        let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
        let mut framed = TokioFramed::new_with_leftover(tls_stream, leftover);
        let mut network_client = LocalOnlyNetworkClient;
        let outcome = ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut network_client,
            ServerName::new(self.config.host.clone()),
            server_public_key,
            None,
        )
        .await
        .map_err(|e| rdp_error("NLA/capability exchange", &e))?;

        let result = outcome
            .into_connected()
            .map_err(|e| rdp_error("connection finalization", &e))?;
        let info = RdpConnectionInfo {
            selected_protocol: result.selected_protocol,
            io_channel_id: result.io_channel_id,
            user_channel_id: result.user_channel_id,
            desktop_width: result.desktop_size.width,
            desktop_height: result.desktop_size.height,
            kerberos_authenticated: result.kerberos_authenticated,
            tls_server_cert_sha256: to_hex(&cert_sha256),
        };

        self.negotiated_protocol = Some(info.selected_protocol);
        self.connected = true;
        self.connection_info = Some(info.clone());
        self.framed = Some(framed);
        Ok(info)
    }

    #[allow(deprecated)]
    fn build_connector_config(&self, password: &str) -> ConnectorConfig {
        let codecs = client_codecs_capabilities(&[]).unwrap_or_else(|_| BitmapCodecs(Vec::new()));
        let bitmap = BitmapConfig {
            lossy_compression: false,
            color_depth: 32,
            codecs,
            drawing_orders: false,
        };
        let audio_playback_mode = if self.config.enable_audio {
            AudioPlaybackMode::Client
        } else {
            AudioPlaybackMode::Disabled
        };
        ConnectorConfig {
            desktop_size: DesktopSize {
                width: self.config.width,
                height: self.config.height,
            },
            monitor_layout: None,
            desktop_scale_factor: 0,
            desktop_physical_size: None,
            desktop_orientation: None,
            device_scale_factor: None,
            monitor_extended_layout: None,
            relative_mouse_input: false,
            enable_tls: true,
            enable_credssp: self.config.enable_nla,
            enable_standard_rdp_security: false,
            credentials: Credentials::UsernamePassword {
                username: self.config.username.clone(),
                password: password.to_owned(),
            },
            domain: self.config.domain.clone(),
            client_build: 0,
            client_name: "prdesk".to_owned(),
            keyboard_type: KeyboardType::IBM_ENHANCED,
            keyboard_subtype: 0,
            keyboard_functional_keys_count: 12,
            keyboard_layout: 0,
            connection_type: ConnectionType::Lan,
            ime_file_name: String::new(),
            bitmap: Some(bitmap),
            dig_product_id: String::new(),
            client_dir: String::new(),
            alternate_shell: String::new(),
            work_dir: String::new(),
            remote_application_mode: false,
            rail_support_level: RailSupportLevel::SUPPORTED,
            platform: MajorPlatformType::UNSPECIFIED,
            hardware_id: None,
            request_data: None,
            autologon: false,
            enable_audio_playback: self.config.enable_audio,
            enable_audio_capture: false,
            audio_playback_mode: Some(audio_playback_mode),
            performance_flags: Default::default(),
            license_cache: None,
            timezone_info: TimezoneInfo::default(),
            compression_type: None,
            enable_server_pointer: true,
            pointer_software_rendering: false,
            multitransport_flags: None,
            support_dyn_vc_gfx_protocol: self.config.enable_egfx_h264,
            rdp_version: RdpVersion::V5_PLUS,
        }
    }
}

/// NTLM 模式下的 CredSSP 不需要访问 KDC/网络；若被请求说明配置走了 Kerberos 路径。
struct LocalOnlyNetworkClient;

impl ironrdp_tokio::NetworkClient for LocalOnlyNetworkClient {
    fn send(
        &mut self,
        _network_request: &ironrdp::connector::sspi::generator::NetworkRequest,
    ) -> impl std::future::Future<Output = ironrdp::connector::ConnectorResult<Vec<u8>>> {
        use ironrdp::connector::ConnectorErrorExt as _;
        std::future::ready(Err(ironrdp::connector::ConnectorError::reason(
            "CredSSP network",
            "Kerberos/KDC network requests are not supported (NTLM-only NLA)",
        )))
    }
}

fn rdp_error(stage: &str, err: &ironrdp::connector::ConnectorError) -> CoreError {
    let message = format!("RDP {stage} failed: {err}");
    use ironrdp::connector::ConnectorErrorKind;
    match err.kind() {
        ConnectorErrorKind::AccessDenied
        | ConnectorErrorKind::Credssp(_)
        | ConnectorErrorKind::Negotiation(_) => CoreError::Auth(message),
        _ => CoreError::Protocol(message),
    }
}

async fn upgrade_rdp_tls(
    stream: TcpStream,
    host: &str,
    pins: &[[u8; 32]],
) -> Result<(TlsStream<TcpStream>, Vec<u8>, [u8; 32])> {
    let (tls_stream, cert) = if pins.is_empty() {
        // 严格校验失败时记录叶子证书，便于首次连接核对指纹后以 --tls-cert-sha256 重试。
        let captured: Arc<std::sync::Mutex<Option<Vec<u8>>>> =
            Arc::new(std::sync::Mutex::new(None));
        let captured_in_cb = Arc::clone(&captured);
        let callback: CertificateValidationCallback = Arc::new(move |leaf, _endpoint, _reason| {
            if let Ok(mut guard) = captured_in_cb.lock() {
                *guard = Some(leaf.to_vec());
            }
            false
        });
        match ironrdp_tls::upgrade_with_certificate_validation_callback(stream, host, callback)
            .await
        {
            Ok(result) => result,
            Err(err) => {
                let captured_leaf = captured.lock().ok().and_then(|guard| guard.clone());
                let message = if let Some(leaf) = captured_leaf {
                    let fingerprint = to_hex(&Sha256::digest(&leaf));
                    format!(
                        "RDP TLS upgrade to {host} failed: {err}; server certificate SHA-256 is {fingerprint} (verify and retry with --tls-cert-sha256 {fingerprint})"
                    )
                } else {
                    format!("RDP TLS upgrade to {host} failed: {err}")
                };
                return Err(CoreError::Protocol(message));
            }
        }
    } else {
        // 自签名/局域网证书在系统校验失败时先放行握手，随后在本函数内强制比对指纹；
        // 未通过前不会向服务端发送任何 RDP 数据或凭据。
        let callback: CertificateValidationCallback = Arc::new(|_leaf, _endpoint, _reason| true);
        ironrdp_tls::upgrade_with_certificate_validation_callback(stream, host, callback)
            .await
            .map_err(|e| CoreError::Protocol(format!("RDP TLS upgrade to {host} failed: {e}")))?
    };

    let server_public_key = ironrdp_tls::extract_tls_server_public_key(&cert)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| CoreError::Protocol("RDP TLS server public key missing".into()))?;
    let leaf = tls_stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .ok_or_else(|| CoreError::Protocol("RDP TLS server certificate missing".into()))?;
    let actual: [u8; 32] = Sha256::digest(leaf.as_ref()).into();
    if !pins.is_empty() && !pins.contains(&actual) {
        let expected = pins
            .iter()
            .map(|pin| to_hex(pin))
            .collect::<Vec<_>>()
            .join(",");
        return Err(CoreError::Auth(format!(
            "RDP TLS certificate SHA-256 mismatch: got {}, expected [{expected}]",
            to_hex(&actual)
        )));
    }
    Ok((tls_stream, server_public_key, actual))
}

fn parse_sha256_hex(raw: &str) -> Result<[u8; 32]> {
    let normalized: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':' && *c != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if normalized.len() != 64 {
        return Err(CoreError::Protocol(format!(
            "invalid SHA-256 fingerprint (expected 64 hex chars): {raw}"
        )));
    }
    let mut out = [0u8; 32];
    for (i, chunk) in normalized.as_bytes().chunks_exact(2).enumerate() {
        let s = std::str::from_utf8(chunk)
            .map_err(|_| CoreError::Protocol(format!("invalid SHA-256 fingerprint: {raw}")))?;
        out[i] = u8::from_str_radix(s, 16)
            .map_err(|_| CoreError::Protocol(format!("invalid SHA-256 fingerprint: {raw}")))?;
    }
    Ok(out)
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp::pdu::nego::ResponseFlags;
    use tokio::io::duplex;

    #[test]
    fn default_win11_config_builds_ironrdp_connection_request() {
        let cfg = RdpConfig::win11_default("192.168.1.20", "alice");
        assert_eq!(cfg.port, 3389);
        assert!(cfg.enable_nla);
        assert!(cfg.enable_egfx_h264);
        assert!(cfg.tls_cert_sha256_pins.is_empty());

        let req = cfg.build_connection_request();
        assert!(req.protocol.contains(SecurityProtocol::HYBRID));
        assert!(req.protocol.contains(SecurityProtocol::SSL));

        let wire = cfg.encode_connection_request_bytes().unwrap();
        assert_eq!(wire[0], TPKT_VERSION);
        let decoded: X224<ConnectionRequest> = decode(&wire).unwrap();
        assert_eq!(decoded.0.protocol, req.protocol);

        let mut session = RdpSession::new(cfg);
        session.resize(2560, 1440).unwrap();
        assert_eq!(session.config().width, 2560);
        assert_eq!(session.config().height, 1440);
        assert!(session.resize(0, 1080).is_err());
    }

    #[test]
    fn tls_pin_parser_accepts_colon_and_plain_hex() {
        let plain = "7a4ce7045d39279d09220975f2016fdd9257bea4a037ff90f37a68c12b48c686";
        let colon = "7A:4C:E7:04:5D:39:27:9D:09:22:09:75:F2:01:6F:DD:92:57:BE:A4:A0:37:FF:90:F3:7A:68:C1:2B:48:C6:86";
        assert_eq!(
            parse_sha256_hex(plain).unwrap(),
            parse_sha256_hex(colon).unwrap()
        );
        assert!(parse_sha256_hex("abcd").is_err());
        assert!(parse_sha256_hex(&"zz".repeat(32)).is_err());

        let cfg = RdpConfig::win11_default("127.0.0.1", "alice").with_tls_cert_sha256_pin(colon);
        assert_eq!(cfg.parsed_tls_pins().unwrap().len(), 1);
    }

    #[test]
    fn x224_negotiation_roundtrip_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = RdpConfig::win11_default("192.168.1.20", "alice");

            let srv = tokio::spawn(async move {
                let req_frame = read_tpkt_frame(&mut server).await.unwrap();
                let req: X224<ConnectionRequest> = decode(&req_frame).unwrap();
                assert!(req.0.protocol.contains(SecurityProtocol::HYBRID));

                let confirm = X224(ConnectionConfirm::Response {
                    flags: ResponseFlags::empty(),
                    protocol: SecurityProtocol::HYBRID,
                });
                let resp_bytes = encode_vec(&confirm).unwrap();
                server.write_all(&resp_bytes).await.unwrap();
                server.flush().await.unwrap();
            });

            let mut session = RdpSession::new(cfg);
            let selected = session.negotiate_on_stream(&mut client).await.unwrap();
            assert_eq!(selected, SecurityProtocol::HYBRID);
            assert_eq!(
                session.negotiated_protocol(),
                Some(SecurityProtocol::HYBRID)
            );
            srv.await.unwrap();
        });
    }
}
