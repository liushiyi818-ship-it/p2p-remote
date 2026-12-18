//! 跨语言 FFI 出口契约（M2-4 / M3-1）：
//! - **Windows & Android**：通过 `flutter_rust_bridge` 暴露给 `apps/flutter`（Dart）
//! - **macOS & iOS**：通过 `uniffi` 暴露给 `apps/apple`（Swift，由 Apple 团队对接）
//!
//! 本模块所有 DTO 均为平台无关、可序列化的值类型，避免暴露 Rust 内部生命周期或裸指针。

pub mod device_store;

pub use device_store::{DeviceProfile, DeviceStore};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pr_apple::{
    build_set_display_configuration, compute_fingerprint_sha256, input::encode_input_block,
    DisplayConfig, KnownHostsStore, MediaStreamOffer, DEFAULT_MEDIA_UDP_PORT,
};
use pr_core::{CoreError, InputEvent, ProtocolKind, Result, SessionEvent, VideoCodec};
use pr_decode::{D3d11DecoderConfig, DecoderBackend, MediaCodecConfig};
use pr_discovery::{discover_lan, DiscoveredHost};
use pr_rdp::RdpConfig;
use pr_ssh::SshConfig;
use pr_vnc::VncConfig;
use serde::{Deserialize, Serialize};

/// 跨语言局域网设备 DTO（供 Flutter 设备列表展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiDeviceInfo {
    pub instance_name: String,
    pub hostname: String,
    pub port: u16,
    pub protocol: ProtocolKind,
}

impl From<DiscoveredHost> for FfiDeviceInfo {
    fn from(h: DiscoveredHost) -> Self {
        Self {
            instance_name: h.instance_name,
            hostname: h.hostname,
            port: h.port,
            protocol: h.protocol,
        }
    }
}

/// 扫描局域网 mDNS 设备并返回跨语言 DTO 列表。
pub async fn discover_lan_devices(timeout_ms: u64) -> Result<Vec<FfiDeviceInfo>> {
    let hosts = discover_lan(Duration::from_millis(timeout_ms.clamp(200, 10_000))).await?;
    Ok(hosts.into_iter().map(FfiDeviceInfo::from).collect())
}

/// 跨语言连接配置 DTO。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiConnectConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub protocol: ProtocolKind,
    /// Android / AMD 设备建议置为 `true`，强制使用 H.264 4:2:0（payload 123）。
    pub h264_only: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u16,
}

impl FfiConnectConfig {
    pub fn apple_lan_default(host: impl Into<String>, username: Option<String>) -> Self {
        Self {
            host: host.into(),
            port: 5900,
            username,
            protocol: ProtocolKind::AppleScreenSharing,
            h264_only: true,
            width: 1920,
            height: 1080,
            refresh_hz: 60,
        }
    }

    /// 构造默认保守的媒体流 offer（兼容 Windows AMD 与 Android MediaCodec）。
    pub fn to_media_offer(&self) -> MediaStreamOffer {
        MediaStreamOffer {
            codec: if self.h264_only {
                VideoCodec::H264
            } else {
                VideoCodec::Hevc
            },
            payload_type: pr_apple::RTP_PAYLOAD_H264,
            tiles_per_frame: 1,
            rtp_port: DEFAULT_MEDIA_UDP_PORT,
            max_width: self.width,
            max_height: self.height,
            max_fps: self.refresh_hz.min(u8::MAX as u16) as u8,
        }
    }

    /// 构造 Apple 虚拟显示器配置报文（`0x1d`）。
    pub fn to_apple_display_packet(&self) -> [u8; 13] {
        build_set_display_configuration(DisplayConfig {
            width: self.width,
            height: self.height,
            scale_factor: 1,
            refresh_hz: self.refresh_hz,
        })
    }

    /// 转换为对应协议的强类型配置描述（供内核分发）。
    pub fn describe_backend(&self) -> String {
        match self.protocol {
            ProtocolKind::AppleScreenSharing => {
                format!(
                    "apple-rfb-003.889 {}:{} ({}x{}@{})",
                    self.host, self.port, self.width, self.height, self.refresh_hz
                )
            }
            ProtocolKind::Rdp => {
                let rdp = RdpConfig::win11_default(
                    &self.host,
                    self.username.as_deref().unwrap_or("user"),
                );
                format!("rdp {}:{} (nla={})", rdp.host, rdp.port, rdp.enable_nla)
            }
            ProtocolKind::Vnc => {
                let vnc = VncConfig::lan_default(&self.host);
                format!("vnc {}:{}", vnc.host, vnc.port)
            }
            ProtocolKind::Ssh => {
                let ssh = SshConfig::default_terminal(
                    &self.host,
                    self.username.as_deref().unwrap_or("user"),
                );
                format!("ssh {}@{}:{}", ssh.username, ssh.host, ssh.port)
            }
        }
    }
}

/// 从 JSON 反序列化连接配置（便于 C-ABI / MethodChannel 快速联调）。
pub fn connect_config_from_json(json: &str) -> Result<FfiConnectConfig> {
    serde_json::from_str(json)
        .map_err(|e| CoreError::Protocol(format!("invalid connect config json: {e}")))
}

/// 将会话快照序列化为 JSON。
pub fn snapshot_to_json(snapshot: &SessionSnapshot) -> Result<String> {
    serde_json::to_string(snapshot)
        .map_err(|e| CoreError::Protocol(format!("failed to serialize snapshot: {e}")))
}

/// 外部纹理句柄抽象（零拷贝交给 Flutter `Texture` widget）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalTextureHandle {
    /// Windows D3D11 共享纹理句柄（DXGI/D3D11）。
    D3d11SharedHandle { handle: u64 },
    /// Android `SurfaceTexture` 对应的纹理 ID。
    AndroidSurfaceTexture { texture_id: i64 },
    /// CPU 回退或调试占位。
    Unassigned,
}

/// 返回指定平台解码后端的推荐默认配置摘要。
pub fn recommended_decoder_h264_only(backend: DecoderBackend) -> bool {
    match backend {
        DecoderBackend::D3d11Va => !D3d11DecoderConfig::default().allow_hevc_444,
        DecoderBackend::MediaCodec => !MediaCodecConfig::safe_default().supports_hevc_444,
        DecoderBackend::SoftwareFallback => true,
    }
}

/// 按协议将统一 `InputEvent` 编码为对应协议的明文线缆字节（调试/单测/分发用）。
pub fn encode_input_for_protocol(protocol: ProtocolKind, event: &InputEvent) -> Vec<u8> {
    match protocol {
        ProtocolKind::AppleScreenSharing => encode_input_block(event).to_vec(),
        ProtocolKind::Vnc => pr_vnc::encode_input_event(event),
        ProtocolKind::Rdp | ProtocolKind::Ssh => Vec::new(),
    }
}

/// 当前会话状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session_id: u64,
    pub host: String,
    pub protocol: ProtocolKind,
    pub negotiated_codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub texture: ExternalTextureHandle,
    pub connected: bool,
}

/// TOFU 主机公钥校验 DTO（与 Flutter `host_trust_dialog.dart` 对应）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiHostTrustResult {
    pub trusted: bool,
    pub is_new_host: bool,
    pub fingerprint_sha256: String,
    pub previous_fingerprint_sha256: Option<String>,
}

/// 校验远端主机公钥指纹（仅读取/比对，不在用户确认前自动写入或覆盖）。
pub fn verify_host_key_tofu(
    store: &KnownHostsStore,
    host: &str,
    port: u16,
    public_key_der: &[u8],
) -> FfiHostTrustResult {
    let key_id = format!("{}:{}", host.trim().to_ascii_lowercase(), port);
    let fp = compute_fingerprint_sha256(public_key_der);
    match store.hosts.get(&key_id) {
        None => FfiHostTrustResult {
            trusted: false,
            is_new_host: true,
            fingerprint_sha256: fp,
            previous_fingerprint_sha256: None,
        },
        Some(entry) if entry.fingerprint_sha256 == fp => FfiHostTrustResult {
            trusted: true,
            is_new_host: false,
            fingerprint_sha256: fp,
            previous_fingerprint_sha256: None,
        },
        Some(entry) => FfiHostTrustResult {
            trusted: false,
            is_new_host: false,
            fingerprint_sha256: fp,
            previous_fingerprint_sha256: Some(entry.fingerprint_sha256.clone()),
        },
    }
}

/// 供上层 UI 查询当前内核支持的协议清单。
pub fn supported_protocols() -> Vec<ProtocolKind> {
    vec![
        ProtocolKind::AppleScreenSharing,
        ProtocolKind::Rdp,
        ProtocolKind::Vnc,
        ProtocolKind::Ssh,
    ]
}

#[derive(Debug)]
struct SessionRecord {
    config: FfiConnectConfig,
    texture: ExternalTextureHandle,
    connected: bool,
    events: Vec<SessionEvent>,
    last_input_count: usize,
}

/// 线程安全会话管理器（M2 阶段由 `flutter_rust_bridge` 全局实例持有）。
#[derive(Debug, Default, Clone)]
pub struct SessionManager {
    inner: Arc<Mutex<ManagerState>>,
}

#[derive(Debug, Default)]
struct ManagerState {
    next_id: u64,
    sessions: HashMap<u64, SessionRecord>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建会话并返回唯一 `session_id`。
    pub fn create_session(&self, config: FfiConnectConfig) -> u64 {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        guard.next_id += 1;
        let id = guard.next_id;
        guard.sessions.insert(
            id,
            SessionRecord {
                config,
                texture: ExternalTextureHandle::Unassigned,
                connected: false,
                events: vec![SessionEvent::Connecting],
                last_input_count: 0,
            },
        );
        id
    }

    /// 绑定平台外部纹理（Windows D3D11 共享句柄 / Android SurfaceTexture）。
    pub fn attach_texture(&self, session_id: u64, texture: ExternalTextureHandle) -> Result<()> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.texture = texture;
        Ok(())
    }

    /// 解绑平台外部纹理（例如页面销毁或切换到后台时释放资源）。
    pub fn detach_texture(&self, session_id: u64) -> Result<()> {
        self.attach_texture(session_id, ExternalTextureHandle::Unassigned)
    }

    /// 请求动态更新会话分辨率与刷新率。
    pub fn update_display(
        &self,
        session_id: u64,
        width: u32,
        height: u32,
        refresh_hz: u16,
    ) -> Result<SessionSnapshot> {
        if width == 0 || height == 0 || refresh_hz == 0 {
            return Err(CoreError::Protocol(
                "display dimensions and refresh_hz must be non-zero".into(),
            ));
        }
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.config.width = width;
        rec.config.height = height;
        rec.config.refresh_hz = refresh_hz;
        Ok(snapshot_from(session_id, rec))
    }

    /// 标记会话进入已连接状态（M2 接入真实传输任务后由内核回调驱动）。
    pub fn mark_connected(&self, session_id: u64) -> Result<SessionSnapshot> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.connected = true;
        rec.events.push(SessionEvent::Connected {
            width: rec.config.width,
            height: rec.config.height,
        });
        Ok(snapshot_from(session_id, rec))
    }

    /// 投递统一输入事件（触控板/直触/键盘均已映射为 `InputEvent`）。
    pub fn send_input(&self, session_id: u64, event: InputEvent) -> Result<usize> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        let _encoded = encode_input_for_protocol(rec.config.protocol, &event);
        rec.last_input_count += 1;
        Ok(rec.last_input_count)
    }

    /// 查询会话快照。
    pub fn snapshot(&self, session_id: u64) -> Result<SessionSnapshot> {
        let guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        Ok(snapshot_from(session_id, rec))
    }

    /// 按 `session_id` 升序返回全部活跃会话快照。
    pub fn list_snapshots(&self) -> Vec<SessionSnapshot> {
        let guard = self.inner.lock().expect("session manager poisoned");
        let mut list: Vec<SessionSnapshot> = guard
            .sessions
            .iter()
            .map(|(&id, rec)| snapshot_from(id, rec))
            .collect();
        list.sort_by_key(|s| s.session_id);
        list
    }

    /// 弹出当前缓存的事件队列（供 Flutter 事件流消费）。
    pub fn drain_events(&self, session_id: u64) -> Result<Vec<SessionEvent>> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        Ok(std::mem::take(&mut rec.events))
    }

    /// 关闭并清理会话。
    pub fn close_session(&self, session_id: u64) -> bool {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        guard.sessions.remove(&session_id).is_some()
    }
}

fn snapshot_from(session_id: u64, rec: &SessionRecord) -> SessionSnapshot {
    let negotiated_codec = if rec.config.h264_only {
        VideoCodec::H264
    } else {
        VideoCodec::Hevc
    };
    SessionSnapshot {
        session_id,
        host: rec.config.host.clone(),
        protocol: rec.config.protocol,
        negotiated_codec,
        width: rec.config.width,
        height: rec.config.height,
        texture: rec.texture,
        connected: rec.connected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lifecycle_and_texture_binding() {
        let mgr = SessionManager::new();
        let cfg = FfiConnectConfig::apple_lan_default("mac.local", Some("dev".into()));
        let json = serde_json::to_string(&cfg).unwrap();
        let roundtrip = connect_config_from_json(&json).unwrap();
        assert_eq!(roundtrip, cfg);

        assert_eq!(cfg.to_media_offer().payload_type, 123);
        assert_eq!(cfg.to_apple_display_packet()[0], 0x1d);
        assert!(cfg.describe_backend().contains("apple-rfb-003.889"));
        assert!(recommended_decoder_h264_only(DecoderBackend::D3d11Va));
        assert!(recommended_decoder_h264_only(DecoderBackend::MediaCodec));

        let sid = mgr.create_session(cfg);
        assert_eq!(mgr.list_snapshots().len(), 1);

        mgr.attach_texture(
            sid,
            ExternalTextureHandle::AndroidSurfaceTexture { texture_id: 42 },
        )
        .unwrap();
        let snap = mgr.mark_connected(sid).unwrap();
        assert!(snap.connected);
        assert_eq!(snap.negotiated_codec, VideoCodec::H264);
        assert_eq!(
            snap.texture,
            ExternalTextureHandle::AndroidSurfaceTexture { texture_id: 42 }
        );
        assert!(snapshot_to_json(&snap).unwrap().contains("mac.local"));

        let resized = mgr.update_display(sid, 2560, 1440, 60).unwrap();
        assert_eq!((resized.width, resized.height), (2560, 1440));
        assert!(mgr.update_display(sid, 0, 1080, 60).is_err());

        mgr.detach_texture(sid).unwrap();
        assert_eq!(
            mgr.snapshot(sid).unwrap().texture,
            ExternalTextureHandle::Unassigned
        );

        let count = mgr
            .send_input(sid, InputEvent::PointerMove { x: 100, y: 200 })
            .unwrap();
        assert_eq!(count, 1);

        let vnc_bytes = encode_input_for_protocol(
            ProtocolKind::Vnc,
            &InputEvent::Key {
                keysym: 0x0041,
                keycode: 0,
                pressed: true,
            },
        );
        assert_eq!(vnc_bytes.len(), 8);
        assert_eq!(vnc_bytes[0], pr_vnc::MSG_KEY_EVENT);

        let events = mgr.drain_events(sid).unwrap();
        assert_eq!(events.len(), 2);
        assert!(mgr.close_session(sid));
        assert!(mgr.snapshot(sid).is_err());
        assert!(mgr.list_snapshots().is_empty());
    }

    #[test]
    fn tofu_host_key_verification_reports_unknown_trusted_and_mismatch() {
        let mut store = KnownHostsStore::default();
        let key_a = b"pubkey-der-a";
        let key_b = b"pubkey-der-b";

        let r1 = verify_host_key_tofu(&store, "mac.local", 5900, key_a);
        assert!(!r1.trusted);
        assert!(r1.is_new_host);

        store.replace_key("mac.local", 5900, key_a);
        let r2 = verify_host_key_tofu(&store, "mac.local", 5900, key_a);
        assert!(r2.trusted);
        assert!(!r2.is_new_host);

        let r3 = verify_host_key_tofu(&store, "mac.local", 5900, key_b);
        assert!(!r3.trusted);
        assert!(!r3.is_new_host);
        assert!(r3.previous_fingerprint_sha256.is_some());
    }
}
