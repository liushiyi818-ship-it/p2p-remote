//! RDP 协议包装（M2-1，基于 IronRDP 0.18 / MIT OR Apache-2.0）。
//!
//! 目标能力：
//! - NLA / CredSSP 认证
//! - EGFX（H.264 / AVC420 图形管线）
//! - 动态分辨率、剪贴板、音频回传

pub use ironrdp;
use ironrdp::pdu::nego::{ConnectionRequest, RequestFlags, SecurityProtocol};
use pr_core::{CoreError, Result, VideoCodec};
use serde::{Deserialize, Serialize};

pub const DEFAULT_RDP_PORT: u16 = 3389;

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
}

/// RDP 客户端会话骨架。
#[derive(Debug)]
pub struct RdpSession {
    config: RdpConfig,
    connected: bool,
}

impl RdpSession {
    pub fn new(config: RdpConfig) -> Self {
        Self {
            config,
            connected: false,
        }
    }

    pub fn config(&self) -> &RdpConfig {
        &self.config
    }

    pub fn is_connected(&self) -> bool {
        self.connected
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
            "IronRDP live TCP/TLS/NLA transport pending M2-1 connector wiring",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_win11_config_builds_ironrdp_connection_request() {
        let cfg = RdpConfig::win11_default("192.168.1.20", "alice");
        assert_eq!(cfg.port, 3389);
        assert!(cfg.enable_nla);
        assert!(cfg.enable_egfx_h264);

        let req = cfg.build_connection_request();
        assert!(req.protocol.contains(SecurityProtocol::HYBRID));
        assert!(req.protocol.contains(SecurityProtocol::SSL));

        let mut session = RdpSession::new(cfg);
        session.resize(2560, 1440).unwrap();
        assert_eq!(session.config().width, 2560);
        assert_eq!(session.config().height, 1440);
        assert!(session.resize(0, 1080).is_err());
    }
}
