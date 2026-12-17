//! Apple RFB 003.889 端到端会话状态机编排（M0）。
//!
//! 串联：握手（M0-2）→ TOFU 公钥校验（M0-4）→ 认证（M0-3）→ 记录层（M0-5/6）
//! → 虚拟显示器（M0-7）→ 媒体流 offer（M0-9，默认 H.264 payload 123）。

use pr_core::{CoreError, Result};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::display::{build_auto_fbu, build_set_display_configuration, DisplayConfig};
use crate::handshake::{perform_handshake, HandshakeResult, SelectedSecurityType};
use crate::known_hosts::{HostKeyStatus, KnownHostsStore};
use crate::media_offer::{encode_media_offer, MediaStreamOffer, DEFAULT_MEDIA_UDP_PORT};
use crate::record::{build_set_encryption, EncryptionMode, RecordLayer};

/// 会话生命周期阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    Init,
    Handshaked,
    HostVerified,
    Encrypted,
    StreamingConfigured,
}

/// Apple 高性能模式会话配置。
#[derive(Debug, Clone)]
pub struct AppleSessionConfig {
    pub host: String,
    pub port: u16,
    pub display: DisplayConfig,
    pub media_offer: MediaStreamOffer,
    pub encryption_mode: EncryptionMode,
}

impl AppleSessionConfig {
    pub fn safe_h264_1080p60(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            display: DisplayConfig::hd_1080p60(),
            media_offer: MediaStreamOffer::safe_h264_1080p60(DEFAULT_MEDIA_UDP_PORT),
            encryption_mode: EncryptionMode::SetEncryption2,
        }
    }
}

/// 客户端会话编排器（基于 `AsyncRead + AsyncWrite` 泛型，便于离线 duplex 测试）。
#[derive(Debug)]
pub struct AppleSession {
    config: AppleSessionConfig,
    phase: SessionPhase,
    handshake: Option<HandshakeResult>,
    record_layer: Option<RecordLayer>,
}

impl AppleSession {
    pub fn new(config: AppleSessionConfig) -> Self {
        Self {
            config,
            phase: SessionPhase::Init,
            handshake: None,
            record_layer: None,
        }
    }

    pub fn phase(&self) -> SessionPhase {
        self.phase
    }

    pub fn handshake_result(&self) -> Option<&HandshakeResult> {
        self.handshake.as_ref()
    }

    /// 执行 M0-2 版本与安全类型握手。
    pub async fn run_handshake<S>(&mut self, stream: &mut S) -> Result<&HandshakeResult>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let hs = perform_handshake(stream).await?;
        if hs.selected_security_type != SelectedSecurityType::AppleAuth33 {
            return Err(CoreError::Protocol(format!(
                "expected AppleAuth33 for high-perf mode, got {:?}",
                hs.selected_security_type
            )));
        }
        self.handshake = Some(hs);
        self.phase = SessionPhase::Handshaked;
        Ok(self.handshake.as_ref().unwrap())
    }

    /// 执行 M0-4 服务端 RSA 公钥 TOFU 固定检查。
    pub fn verify_host_key(
        &mut self,
        store: &mut KnownHostsStore,
        spki_der: &[u8],
    ) -> Result<HostKeyStatus> {
        if self.phase != SessionPhase::Handshaked {
            return Err(CoreError::Protocol(
                "verify_host_key must run after handshake".into(),
            ));
        }
        let status = store.verify_or_pin(&self.config.host, self.config.port, spki_der)?;
        self.phase = SessionPhase::HostVerified;
        Ok(status)
    }

    /// 发送明文前导 SetEncryption 并初始化记录层（M0-5/M0-6）。
    pub async fn enable_encryption<S>(
        &mut self,
        stream: &mut S,
        wrap_key: [u8; 16],
        initial_iv: [u8; 16],
    ) -> Result<()>
    where
        S: AsyncWrite + Unpin,
    {
        let preamble = build_set_encryption(self.config.encryption_mode);
        stream.write_all(&preamble).await?;
        stream.flush().await?;
        self.record_layer = Some(RecordLayer::from_shared_key(wrap_key, initial_iv));
        self.phase = SessionPhase::Encrypted;
        Ok(())
    }

    /// 通过记录层发送 `0x1d`、`0x09` 与 `0x1c`（默认 H.264 payload 123）。
    pub async fn configure_display_and_media<S>(&mut self, stream: &mut S) -> Result<Vec<Vec<u8>>>
    where
        S: AsyncWrite + Unpin,
    {
        let layer = self
            .record_layer
            .as_mut()
            .ok_or_else(|| CoreError::Protocol("record layer not initialized".into()))?;

        let display_pkt = build_set_display_configuration(self.config.display);
        let auto_fbu_pkt = build_auto_fbu(true);
        let media_offer_pkt = encode_media_offer(&self.config.media_offer)?;

        let frames = vec![
            layer.seal(&display_pkt)?,
            layer.seal(&auto_fbu_pkt)?,
            layer.seal(&media_offer_pkt)?,
        ];
        for f in &frames {
            stream.write_all(f).await?;
        }
        stream.flush().await?;
        self.phase = SessionPhase::StreamingConfigured;
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handshake::{RFB_VERSION_APPLE, SECURITY_TYPE_APPLE_AUTH};
    use tokio::io::{duplex, AsyncReadExt};

    #[test]
    fn full_m0_session_state_machine_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client_io, mut server_io) = duplex(4096);
            let server = tokio::spawn(async move {
                server_io.write_all(RFB_VERSION_APPLE).await.unwrap();
                let mut ver = [0u8; 12];
                server_io.read_exact(&mut ver).await.unwrap();
                assert_eq!(&ver, RFB_VERSION_APPLE);

                server_io
                    .write_all(&[2, SECURITY_TYPE_APPLE_AUTH, 2])
                    .await
                    .unwrap();
                let chosen = server_io.read_u8().await.unwrap();
                assert_eq!(chosen, SECURITY_TYPE_APPLE_AUTH);

                let mut preamble = [0u8; 2];
                server_io.read_exact(&mut preamble).await.unwrap();
                assert_eq!(preamble, [0x00, 0x02]);
                // Keep server half open until client finishes sending sealed frames
                let mut sink = Vec::new();
                let _ = server_io.read_to_end(&mut sink).await;
            });

            let mut session =
                AppleSession::new(AppleSessionConfig::safe_h264_1080p60("mac.local", 5900));
            assert_eq!(session.phase(), SessionPhase::Init);

            session.run_handshake(&mut client_io).await.unwrap();
            assert_eq!(session.phase(), SessionPhase::Handshaked);

            let mut store = KnownHostsStore::default();
            let status = session
                .verify_host_key(&mut store, b"mock-spki-der")
                .unwrap();
            assert!(matches!(status, HostKeyStatus::TrustedNew { .. }));
            assert_eq!(session.phase(), SessionPhase::HostVerified);

            session
                .enable_encryption(&mut client_io, [0x12u8; 16], [0x34u8; 16])
                .await
                .unwrap();
            assert_eq!(session.phase(), SessionPhase::Encrypted);

            let sealed_frames = session
                .configure_display_and_media(&mut client_io)
                .await
                .unwrap();
            assert_eq!(sealed_frames.len(), 3);
            assert_eq!(session.phase(), SessionPhase::StreamingConfigured);

            drop(client_io);
            server.await.unwrap();
        });
    }
}
