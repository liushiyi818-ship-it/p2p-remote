//! 标准 VNC（RFB 3.8）协议骨架（M2-2）。
//!
//! 支持目标：VNC auth、VeNCrypt/TLS、RSA-AES、Tight / ZRLE（兼容 wayvnc / TigerVNC / RealVNC）。

use pr_core::{CoreError, Result};
use serde::{Deserialize, Serialize};

pub const RFB_VERSION_3_8: &[u8; 12] = b"RFB 003.008\n";
pub const DEFAULT_VNC_PORT: u16 = 5900;

/// VNC 认证类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VncSecurityType {
    None = 1,
    VncAuth = 2,
    VeNCrypt = 19,
    RsaAes = 5,
}

/// VNC 像素编码优先级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VncEncoding {
    Tight = 7,
    Zrle = 16,
    CopyRect = 1,
    Raw = 0,
}

/// VNC 连接配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VncConfig {
    pub host: String,
    pub port: u16,
    pub preferred_security: Vec<VncSecurityType>,
    pub preferred_encodings: Vec<VncEncoding>,
    pub shared_session: bool,
}

impl VncConfig {
    pub fn lan_default(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: DEFAULT_VNC_PORT,
            preferred_security: vec![
                VncSecurityType::VeNCrypt,
                VncSecurityType::RsaAes,
                VncSecurityType::VncAuth,
                VncSecurityType::None,
            ],
            preferred_encodings: vec![
                VncEncoding::Tight,
                VncEncoding::Zrle,
                VncEncoding::CopyRect,
                VncEncoding::Raw,
            ],
            shared_session: true,
        }
    }
}

/// 从服务端提供的安全类型字节列表中选择最安全的支持项。
pub fn select_vnc_security(
    offered: &[u8],
    preferred: &[VncSecurityType],
) -> Result<VncSecurityType> {
    for &p in preferred {
        if offered.contains(&(p as u8)) {
            return Ok(p);
        }
    }
    Err(CoreError::Protocol(format!(
        "no supported VNC security type in {offered:?}"
    )))
}

/// VNC 会话骨架。
#[derive(Debug)]
pub struct VncSession {
    config: VncConfig,
}

impl VncSession {
    pub fn new(config: VncConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &VncConfig {
        &self.config
    }

    pub async fn connect(&mut self) -> Result<()> {
        Err(CoreError::Unimplemented(
            "RFB 3.8 live session pending M2-2 decoder/auth integration",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_vencrypt_over_legacy_vnc_auth() {
        let cfg = VncConfig::lan_default("ubuntu.local");
        let chosen = select_vnc_security(&[2, 19, 1], &cfg.preferred_security).unwrap();
        assert_eq!(chosen, VncSecurityType::VeNCrypt);
        assert!(select_vnc_security(&[99], &cfg.preferred_security).is_err());
    }
}
