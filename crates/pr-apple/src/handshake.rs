//! RFB 003.889 版本握手与安全类型协商（M0-2）。
//!
//! 本模块所有 I/O 函数均基于 `tokio::io::{AsyncRead, AsyncWrite}` 泛型，
//! 便于在单元测试中使用 `tokio::io::duplex` 离线验证，无需真机。

use pr_core::{CoreError, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tracing::{debug, info};

/// Apple 屏幕共享高性能模式版本串（12 字节）。
pub const RFB_VERSION_APPLE: &[u8; 12] = b"RFB 003.889\n";
/// 标准 RFB 3.8 版本串（12 字节）。
pub const RFB_VERSION_3_8: &[u8; 12] = b"RFB 003.008\n";

/// Apple type 33 认证（RSA1 信封 + SRP-6a）。
pub const SECURITY_TYPE_APPLE_AUTH: u8 = 33;
/// Apple Diffie-Hellman（旧版 / 标准模式备选）。
pub const SECURITY_TYPE_APPLE_DH: u8 = 30;
/// 标准 VNC 密码认证。
pub const SECURITY_TYPE_VNC_AUTH: u8 = 2;
/// 无认证。
pub const SECURITY_TYPE_NONE: u8 = 1;

/// 解析后的 RFB 协议版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RfbVersion {
    pub major: u16,
    pub minor: u16,
}

impl RfbVersion {
    pub const APPLE_HIGH_PERF: Self = Self {
        major: 3,
        minor: 889,
    };
    pub const RFB_3_8: Self = Self { major: 3, minor: 8 };

    pub fn is_apple_extended(self) -> bool {
        self.major == 3 && self.minor == 889
    }

    pub fn to_wire(self) -> [u8; 12] {
        let mut buf = [0u8; 12];
        let s = format!("RFB {:03}.{:03}\n", self.major, self.minor);
        buf.copy_from_slice(s.as_bytes());
        buf
    }
}

/// 协商选中的安全类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedSecurityType {
    AppleAuth33,
    AppleDh30,
    VncAuth2,
    None1,
    Other(u8),
}

impl SelectedSecurityType {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::AppleAuth33 => SECURITY_TYPE_APPLE_AUTH,
            Self::AppleDh30 => SECURITY_TYPE_APPLE_DH,
            Self::VncAuth2 => SECURITY_TYPE_VNC_AUTH,
            Self::None1 => SECURITY_TYPE_NONE,
            Self::Other(v) => v,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            SECURITY_TYPE_APPLE_AUTH => Self::AppleAuth33,
            SECURITY_TYPE_APPLE_DH => Self::AppleDh30,
            SECURITY_TYPE_VNC_AUTH => Self::VncAuth2,
            SECURITY_TYPE_NONE => Self::None1,
            other => Self::Other(other),
        }
    }
}

/// 握手完成后的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeResult {
    pub server_version: RfbVersion,
    pub negotiated_version: RfbVersion,
    pub server_security_types: Vec<u8>,
    pub selected_security_type: SelectedSecurityType,
}

/// 解析 12 字节 RFB 版本头，例如 `b"RFB 003.889\n"`。
pub fn parse_rfb_version(bytes: &[u8; 12]) -> Result<RfbVersion> {
    if &bytes[0..4] != b"RFB " || bytes[7] != b'.' || bytes[11] != b'\n' {
        return Err(CoreError::Protocol(format!(
            "invalid RFB version header: {:?}",
            String::from_utf8_lossy(bytes)
        )));
    }
    let major_str = std::str::from_utf8(&bytes[4..7])
        .map_err(|_| CoreError::Protocol("non-UTF8 RFB major version".into()))?;
    let minor_str = std::str::from_utf8(&bytes[8..11])
        .map_err(|_| CoreError::Protocol("non-UTF8 RFB minor version".into()))?;

    let major = major_str
        .parse::<u16>()
        .map_err(|_| CoreError::Protocol(format!("invalid RFB major: {major_str}")))?;
    let minor = minor_str
        .parse::<u16>()
        .map_err(|_| CoreError::Protocol(format!("invalid RFB minor: {minor_str}")))?;

    Ok(RfbVersion { major, minor })
}

/// 从服务端提供的安全类型列表中选择最优类型。
/// 优先级：type 33（Apple SRP+RSA1） > type 30（Apple DH） > type 2（VNC） > type 1（无认证）。
pub fn select_security_type(types: &[u8]) -> Result<SelectedSecurityType> {
    if types.contains(&SECURITY_TYPE_APPLE_AUTH) {
        return Ok(SelectedSecurityType::AppleAuth33);
    }
    if types.contains(&SECURITY_TYPE_APPLE_DH) {
        return Ok(SelectedSecurityType::AppleDh30);
    }
    if types.contains(&SECURITY_TYPE_VNC_AUTH) {
        return Ok(SelectedSecurityType::VncAuth2);
    }
    if types.contains(&SECURITY_TYPE_NONE) {
        return Ok(SelectedSecurityType::None1);
    }
    Err(CoreError::Protocol(format!(
        "no supported security type offered by server: {types:?}"
    )))
}

/// 决定客户端回发的 RFB 版本。
pub fn choose_client_version(server: RfbVersion) -> Result<RfbVersion> {
    if server.major != 3 {
        return Err(CoreError::Protocol(format!(
            "unsupported RFB major version: {}.{:03}",
            server.major, server.minor
        )));
    }
    if server.minor >= 889 {
        Ok(RfbVersion::APPLE_HIGH_PERF)
    } else if server.minor >= 8 {
        Ok(RfbVersion::RFB_3_8)
    } else {
        Err(CoreError::Protocol(format!(
            "server RFB version too old: {}.{:03}",
            server.major, server.minor
        )))
    }
}

/// 读取服务端 RFB 错误原因（4 字节大端长度 + UTF-8 字符串）。
pub async fn read_reason_string<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    let len = reader.read_u32().await? as usize;
    if len > 4096 {
        return Err(CoreError::Protocol(format!(
            "server reason string too long: {len}"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// 执行完整 M0-2 握手流程：版本协商 + 安全类型协商。
pub async fn perform_handshake<S>(stream: &mut S) -> Result<HandshakeResult>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut ver_buf = [0u8; 12];
    stream.read_exact(&mut ver_buf).await?;
    let server_version = parse_rfb_version(&ver_buf)?;
    let negotiated_version = choose_client_version(server_version)?;

    debug!(
        ?server_version,
        ?negotiated_version,
        "RFB version parsed, sending client version"
    );
    stream.write_all(&negotiated_version.to_wire()).await?;
    stream.flush().await?;

    let count = stream.read_u8().await? as usize;
    if count == 0 {
        let reason = read_reason_string(stream).await?;
        return Err(CoreError::Protocol(format!(
            "server rejected connection during handshake: {reason}"
        )));
    }

    let mut server_security_types = vec![0u8; count];
    stream.read_exact(&mut server_security_types).await?;
    let selected_security_type = select_security_type(&server_security_types)?;

    info!(
        ?server_security_types,
        ?selected_security_type,
        "selected RFB security type"
    );
    stream.write_all(&[selected_security_type.as_u8()]).await?;
    stream.flush().await?;

    Ok(HandshakeResult {
        server_version,
        negotiated_version,
        server_security_types,
        selected_security_type,
    })
}

/// 读取服务端 SecurityResult（u32 大端；0 表示成功，非 0 时读取失败原因）。
pub async fn read_security_result<R: AsyncRead + Unpin>(reader: &mut R) -> Result<()> {
    let status = reader.read_u32().await?;
    if status == 0 {
        Ok(())
    } else {
        let reason = read_reason_string(reader)
            .await
            .unwrap_or_else(|_| format!("authentication failed with status code {status}"));
        Err(CoreError::Auth(format!(
            "SecurityResult={status}: {reason}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[test]
    fn parse_apple_version() {
        let ver = parse_rfb_version(RFB_VERSION_APPLE).unwrap();
        assert_eq!(ver, RfbVersion::APPLE_HIGH_PERF);
        assert!(ver.is_apple_extended());
        assert_eq!(&ver.to_wire(), RFB_VERSION_APPLE);
    }

    #[test]
    fn parse_standard_3_8_version() {
        let ver = parse_rfb_version(RFB_VERSION_3_8).unwrap();
        assert_eq!(ver, RfbVersion::RFB_3_8);
        assert!(!ver.is_apple_extended());
    }

    #[test]
    fn reject_invalid_version_header() {
        assert!(parse_rfb_version(b"HTTP/1.1 200").is_err());
        assert!(parse_rfb_version(b"RFB 003-889\n").is_err());
    }

    #[test]
    fn prefers_type_33_over_others() {
        let chosen = select_security_type(&[2, 30, 33, 1]).unwrap();
        assert_eq!(chosen, SelectedSecurityType::AppleAuth33);
    }

    #[test]
    fn falls_back_when_33_absent() {
        assert_eq!(
            select_security_type(&[30, 2]).unwrap(),
            SelectedSecurityType::AppleDh30
        );
        assert_eq!(
            select_security_type(&[2]).unwrap(),
            SelectedSecurityType::VncAuth2
        );
    }

    #[test]
    fn handshake_over_duplex_selects_apple_33() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);

            let server_task = tokio::spawn(async move {
                server.write_all(RFB_VERSION_APPLE).await.unwrap();
                let mut client_ver = [0u8; 12];
                server.read_exact(&mut client_ver).await.unwrap();
                assert_eq!(&client_ver, RFB_VERSION_APPLE);

                // Offer types [30, 33, 2]
                server.write_all(&[3, 30, 33, 2]).await.unwrap();
                let chosen = server.read_u8().await.unwrap();
                assert_eq!(chosen, SECURITY_TYPE_APPLE_AUTH);
            });

            let result = perform_handshake(&mut client).await.unwrap();
            assert_eq!(result.negotiated_version, RfbVersion::APPLE_HIGH_PERF);
            assert_eq!(
                result.selected_security_type,
                SelectedSecurityType::AppleAuth33
            );
            server_task.await.unwrap();
        });
    }

    #[test]
    fn handshake_zero_security_types_returns_reason() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);

            let server_task = tokio::spawn(async move {
                server.write_all(RFB_VERSION_APPLE).await.unwrap();
                let mut client_ver = [0u8; 12];
                server.read_exact(&mut client_ver).await.unwrap();

                let msg = b"too many auth failures";
                server.write_u8(0).await.unwrap();
                server.write_u32(msg.len() as u32).await.unwrap();
                server.write_all(msg).await.unwrap();
            });

            let err = perform_handshake(&mut client).await.unwrap_err();
            assert!(err.to_string().contains("too many auth failures"));
            server_task.await.unwrap();
        });
    }
}
