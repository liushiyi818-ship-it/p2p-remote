//! RDP 协议包装（M2-1，基于 IronRDP 0.18 / MIT OR Apache-2.0）。
//!
//! 目标能力：
//! - NLA / CredSSP 认证
//! - EGFX（H.264 / AVC420 图形管线）
//! - 动态分辨率、剪贴板、音频回传

pub use ironrdp;
use ironrdp::core::{decode, encode_vec};
use ironrdp::pdu::nego::{ConnectionConfirm, ConnectionRequest, RequestFlags, SecurityProtocol};
use ironrdp::pdu::x224::X224;
use pr_core::{CoreError, Result, VideoCodec};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const DEFAULT_RDP_PORT: u16 = 3389;
pub const TPKT_VERSION: u8 = 0x03;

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
        }
    }

    pub fn negotiated_codec(&self) -> VideoCodec {
        VideoCodec::H264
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

/// RDP 客户端会话骨架。
#[derive(Debug)]
pub struct RdpSession {
    config: RdpConfig,
    connected: bool,
    negotiated_protocol: Option<SecurityProtocol>,
}

impl RdpSession {
    pub fn new(config: RdpConfig) -> Self {
        Self {
            config,
            connected: false,
            negotiated_protocol: None,
        }
    }

    pub fn config(&self) -> &RdpConfig {
        &self.config
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn negotiated_protocol(&self) -> Option<SecurityProtocol> {
        self.negotiated_protocol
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

    /// 预留真实 IronRDP TCP/TLS/NLA 连接入口。
    pub async fn connect(&mut self) -> Result<()> {
        Err(CoreError::Unimplemented(
            "IronRDP live TLS/NLA transport pending M2-1 connector wiring",
        ))
    }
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
