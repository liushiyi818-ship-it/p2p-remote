//! 标准 VNC（RFB 3.8）协议（M2-2）。
//!
//! 支持目标：VNC auth、VeNCrypt/TLS、RSA-AES、Tight / ZRLE（兼容 wayvnc / TigerVNC / RealVNC）。

use pr_core::{CoreError, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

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

/// RFB 3.8 `ServerInit` 关键信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VncServerInit {
    pub width: u16,
    pub height: u16,
    pub name: String,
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

/// 执行标准 RFB 3.8 版本与安全类型握手。
pub async fn negotiate_rfb_3_8<S>(
    stream: &mut S,
    preferred: &[VncSecurityType],
) -> Result<VncSecurityType>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut ver = [0u8; 12];
    stream.read_exact(&mut ver).await?;
    if !ver.starts_with(b"RFB 003.") || ver[11] != b'\n' {
        return Err(CoreError::Protocol(format!(
            "invalid VNC RFB version: {:?}",
            String::from_utf8_lossy(&ver)
        )));
    }
    stream.write_all(RFB_VERSION_3_8).await?;
    stream.flush().await?;

    let count = stream.read_u8().await? as usize;
    if count == 0 {
        let len = stream.read_u32().await? as usize;
        let mut msg = vec![0u8; len.min(4096)];
        stream.read_exact(&mut msg).await?;
        return Err(CoreError::Protocol(format!(
            "VNC server rejected handshake: {}",
            String::from_utf8_lossy(&msg)
        )));
    }

    let mut offered = vec![0u8; count];
    stream.read_exact(&mut offered).await?;
    let selected = select_vnc_security(&offered, preferred)?;
    stream.write_u8(selected as u8).await?;
    stream.flush().await?;
    Ok(selected)
}

/// 发送 `ClientInit` 并解析 `ServerInit`。
pub async fn exchange_init<S>(stream: &mut S, shared: bool) -> Result<VncServerInit>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.write_u8(u8::from(shared)).await?;
    stream.flush().await?;

    let width = stream.read_u16().await?;
    let height = stream.read_u16().await?;
    let mut pixel_format = [0u8; 16];
    stream.read_exact(&mut pixel_format).await?;
    let name_len = stream.read_u32().await? as usize;
    if name_len > 4096 {
        return Err(CoreError::Protocol(format!(
            "VNC desktop name too long: {name_len}"
        )));
    }
    let mut name_buf = vec![0u8; name_len];
    stream.read_exact(&mut name_buf).await?;

    Ok(VncServerInit {
        width,
        height,
        name: String::from_utf8_lossy(&name_buf).into_owned(),
    })
}

/// VNC 会话封装。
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
            "RFB 3.8 Tight/ZRLE decoder loop pending M2-2 UI wiring",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[test]
    fn prefers_vencrypt_over_legacy_vnc_auth() {
        let cfg = VncConfig::lan_default("ubuntu.local");
        let chosen = select_vnc_security(&[2, 19, 1], &cfg.preferred_security).unwrap();
        assert_eq!(chosen, VncSecurityType::VeNCrypt);
        assert!(select_vnc_security(&[99], &cfg.preferred_security).is_err());
    }

    #[test]
    fn rfb_3_8_negotiation_and_server_init_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = VncConfig::lan_default("wayvnc.local");

            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                assert_eq!(&cver, RFB_VERSION_3_8);

                server.write_all(&[2, 2, 1]).await.unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::VncAuth as u8
                );

                assert_eq!(server.read_u8().await.unwrap(), 1); // shared=true
                server.write_u16(1920).await.unwrap();
                server.write_u16(1080).await.unwrap();
                server.write_all(&[0u8; 16]).await.unwrap();
                let name = b"Ubuntu Desktop";
                server.write_u32(name.len() as u32).await.unwrap();
                server.write_all(name).await.unwrap();
            });

            let sec = negotiate_rfb_3_8(&mut client, &cfg.preferred_security)
                .await
                .unwrap();
            assert_eq!(sec, VncSecurityType::VncAuth);

            let init = exchange_init(&mut client, true).await.unwrap();
            assert_eq!(init.width, 1920);
            assert_eq!(init.height, 1080);
            assert_eq!(init.name, "Ubuntu Desktop");
            srv.await.unwrap();
        });
    }
}
