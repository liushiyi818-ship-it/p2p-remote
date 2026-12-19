//! 跨语言 FFI 出口契约（M2-4 / M3-1）：
//! - **Windows & Android**：通过 `flutter_rust_bridge` 暴露给 `apps/flutter`（Dart）
//! - **macOS & iOS**：通过 `uniffi` 暴露给 `apps/apple`（Swift，由 Apple 团队对接）
//!
//! 本模块所有 DTO 均为平台无关、可序列化的值类型，避免暴露 Rust 内部生命周期或裸指针。

#![allow(unexpected_cfgs)]

mod frb_generated;

pub mod device_store;
pub mod ffi_error;
pub mod p2p;
mod transport;

pub use device_store::{DeviceProfile, DeviceStore};
pub use ffi_error::FfiError;
pub use p2p::{
    p2p_guest_config_from_json, p2p_host_config_from_json, p2p_tunnel_state_to_json,
    start_p2p_guest, start_p2p_host, FfiP2pGuestConfig, FfiP2pHostConfig, FfiP2pTunnel,
    FfiP2pTunnelState, FfiTunnelPath, DEFAULT_FFI_PUNCH_WINDOW_MS,
};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ffi_error::{FfiError as CoreError, FfiResult};
use pr_apple::{
    build_set_display_configuration, compute_fingerprint_sha256, input::encode_input_block,
    DisplayConfig, KnownHostsStore, MediaStreamOffer, DEFAULT_MEDIA_UDP_PORT,
};
use pr_core::{InputEvent, ProtocolKind, SessionEvent, VideoCodec};
use pr_decode::{D3d11DecoderConfig, DecoderBackend, MediaCodecConfig};
use pr_discovery::{discover_lan, DiscoveredHost};
use pr_media::{AudioFrame, AudioSink, AudioVolume};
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
pub async fn discover_lan_devices(timeout_ms: u64) -> FfiResult<Vec<FfiDeviceInfo>> {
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
    /// 主机 TLS 证书 / VNC RSA-AES 主机公钥的 SHA-256 固定指纹（TOFU 用户确认后由调用方传入，不落盘）。
    #[serde(default)]
    pub tls_cert_sha256_pins: Vec<String>,
}

impl FfiConnectConfig {
    #[flutter_rust_bridge::frb(ignore)]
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
            tls_cert_sha256_pins: Vec::new(),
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
pub fn connect_config_from_json(json: &str) -> FfiResult<FfiConnectConfig> {
    serde_json::from_str(json)
        .map_err(|e| CoreError::Protocol(format!("invalid connect config json: {e}")))
}

/// 将会话快照序列化为 JSON。
pub fn snapshot_to_json(snapshot: &SessionSnapshot) -> FfiResult<String> {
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
pub fn encode_input_for_protocol(protocol: ProtocolKind, event: InputEvent) -> Vec<u8> {
    match protocol {
        ProtocolKind::AppleScreenSharing => encode_input_block(&event).to_vec(),
        ProtocolKind::Vnc => pr_vnc::encode_input_event(&event),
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

/// 从 JSON 文件加载 known_hosts 存储（文件不存在时返回空存储）。
pub fn known_hosts_store_load(path: String) -> FfiResult<KnownHostsStore> {
    Ok(KnownHostsStore::load(std::path::Path::new(&path))?)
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

/// 在用户明确确认后写入/替换主机公钥指纹并持久化到 `path`。
///
/// 返回的 `FfiHostTrustResult` 中 `trusted` 恒为 `true`，`is_new_host` 表示此前
/// 是否没有该主机记录，`previous_fingerprint_sha256` 仅在替换旧指纹时非空。
pub fn trust_host_key_tofu(
    store: &KnownHostsStore,
    path: String,
    host: &str,
    port: u16,
    public_key_der: &[u8],
) -> FfiResult<FfiHostTrustResult> {
    let previous = verify_host_key_tofu(store, host, port, public_key_der);
    let mut next = store.clone();
    let fingerprint_sha256 = next.replace_key(host, port, public_key_der);
    next.save(std::path::Path::new(&path))?;
    Ok(FfiHostTrustResult {
        trusted: true,
        is_new_host: previous.is_new_host,
        fingerprint_sha256,
        previous_fingerprint_sha256: previous.previous_fingerprint_sha256,
    })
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
    control: Option<transport::SessionControl>,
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
    ///
    /// RDP/VNC 会话会立即在后台线程启动真实协议传输（凭据仅驻留内存：显式 `password`
    /// 优先，否则读取 `RDP_PASSWORD`/`PR_RDP_PASSWORD` 或 `VNC_PASSWORD`/`PR_VNC_PASSWORD`）；
    /// 连接与断开结果通过 `events` 队列和 `snapshot` 暴露。
    pub fn create_session(&self, config: FfiConnectConfig, password: Option<String>) -> u64 {
        let id;
        let inner = Arc::clone(&self.inner);
        let protocol = config.protocol;
        let launch = match protocol {
            ProtocolKind::Rdp | ProtocolKind::Vnc => Some(config.clone()),
            ProtocolKind::AppleScreenSharing | ProtocolKind::Ssh => None,
        };
        let (control, command_rx) = match launch {
            Some(_) => {
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                (Some(transport::SessionControl::new(tx)), Some(rx))
            }
            None => (None, None),
        };
        {
            let mut guard = self.inner.lock().expect("session manager poisoned");
            guard.next_id += 1;
            id = guard.next_id;
            guard.sessions.insert(
                id,
                SessionRecord {
                    config,
                    texture: ExternalTextureHandle::Unassigned,
                    connected: false,
                    events: vec![SessionEvent::Connecting],
                    last_input_count: 0,
                    control,
                },
            );
        }
        match (protocol, launch, command_rx) {
            (_, Some(spawn_config), Some(rx)) => {
                transport::spawn_session(inner, id, spawn_config, password, rx);
            }
            (ProtocolKind::AppleScreenSharing, _, _) => transport::push_event(
                &inner,
                id,
                SessionEvent::Disconnected {
                    reason: "Apple Screen Sharing live transport is not implemented in this build (handshake primitives only)".into(),
                },
            ),
            (ProtocolKind::Ssh, _, _) => transport::push_event(
                &inner,
                id,
                SessionEvent::Disconnected {
                    reason: "SSH is not driven by the graphical SessionManager; use the SSH terminal transport".into(),
                },
            ),
            _ => {}
        }
        id
    }

    /// 绑定平台外部纹理（Windows D3D11 共享句柄 / Android SurfaceTexture）。
    pub fn attach_texture(&self, session_id: u64, texture: ExternalTextureHandle) -> FfiResult<()> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.texture = texture;
        Ok(())
    }

    /// 解绑平台外部纹理（例如页面销毁或切换到后台时释放资源）。
    pub fn detach_texture(&self, session_id: u64) -> FfiResult<()> {
        self.attach_texture(session_id, ExternalTextureHandle::Unassigned)
    }

    /// 请求动态更新会话分辨率与刷新率。
    pub fn update_display(
        &self,
        session_id: u64,
        width: u32,
        height: u32,
        refresh_hz: u16,
    ) -> FfiResult<SessionSnapshot> {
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
        if let Some(control) = &rec.control {
            control.send(transport::SessionCommand::Resize {
                width: transport::clamp_dimension(width),
                height: transport::clamp_dimension(height),
            });
        }
        Ok(snapshot_from(session_id, rec))
    }

    /// 标记会话进入已连接状态（M2 接入真实传输任务后由内核回调驱动）。
    pub fn mark_connected(&self, session_id: u64) -> FfiResult<SessionSnapshot> {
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
    pub fn send_input(&self, session_id: u64, event: InputEvent) -> FfiResult<usize> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        let _encoded = encode_input_for_protocol(rec.config.protocol, event.clone());
        rec.last_input_count += 1;
        if let Some(control) = &rec.control {
            control.send(transport::SessionCommand::Input(event));
        }
        Ok(rec.last_input_count)
    }

    /// 发送本地剪贴板文本到远端（RDP CLIPRDR / VNC ClientCutText）。
    pub fn send_clipboard_text(&self, session_id: u64, text: String) -> FfiResult<()> {
        let guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        let control = rec.control.as_ref().ok_or_else(|| {
            CoreError::Protocol(format!(
                "session {session_id} does not support clipboard sync"
            ))
        })?;
        control.send(transport::SessionCommand::ClipboardText(text));
        Ok(())
    }

    /// 查询会话快照。
    pub fn snapshot(&self, session_id: u64) -> FfiResult<SessionSnapshot> {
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
    pub fn drain_events(&self, session_id: u64) -> FfiResult<Vec<SessionEvent>> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        Ok(std::mem::take(&mut rec.events))
    }

    /// 关闭并清理会话（后台传输线程收到 `Close` 后释放连接与输入状态）。
    pub fn close_session(&self, session_id: u64) -> bool {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        match guard.sessions.remove(&session_id) {
            Some(rec) => {
                if let Some(control) = rec.control {
                    control.send(transport::SessionCommand::Close);
                }
                true
            }
            None => false,
        }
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

/// 当前平台音频输出后端名称（`"wasapi"` / `"audiotrack"` / `"unsupported"`）。
pub fn audio_backend_name() -> String {
    pr_media::platform_audio_backend().to_string()
}

/// 供 Android embedding 在任意 Java native 方法中注册 `JNIEnv*`，以便后续创建
/// `AudioTrack` 播放器。返回 0 表示成功，-1 表示失败。
///
/// # Safety
/// `jni_env` 必须是当前线程上由 JVM 传入的有效 `JNIEnv*`（JNI C ABI）。
#[flutter_rust_bridge::frb(ignore)]
#[no_mangle]
pub unsafe extern "system" fn prdesk_android_bind_jni_env(jni_env: *mut std::ffi::c_void) -> i32 {
    match unsafe { pr_media::audio::audiotrack::set_java_vm_from_jni_env(jni_env) } {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

/// `MainActivity.prdeskAndroidBindJniEnv` 的 JNI 导出入口；类名/包名变化时需同步更新符号。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "system" fn Java_com_example_p2p_1remote_1flutter_MainActivity_prdeskAndroidBindJniEnv(
    jni_env: *mut std::ffi::c_void,
    _this: *mut std::ffi::c_void,
) -> i32 {
    unsafe { prdesk_android_bind_jni_env(jni_env) }
}

/// 跨语言音频播放器：把 RDPSND 解码出的 PCM 按当前音量写入平台默认输出设备。
pub struct FfiAudioPlayer {
    volume: Mutex<AudioVolume>,
    pitch: Mutex<u32>,
    sink: Mutex<Option<Box<dyn AudioSink>>>,
}

/// RDPSND 原始音调（16.16 定点数 1.0）。
const ORIGINAL_AUDIO_PITCH: u32 = 0x10000;

impl FfiAudioPlayer {
    /// 打开当前平台默认音频输出设备（Windows WASAPI / Android AudioTrack）。
    pub fn open() -> FfiResult<Self> {
        Ok(Self::from_boxed(pr_media::open_default_sink()?))
    }

    /// 使用自定义 `AudioSink` 构造（测试或由平台层注入播放后端）。
    #[flutter_rust_bridge::frb(ignore)]
    pub fn with_sink(sink: impl AudioSink + 'static) -> Self {
        Self::from_boxed(Box::new(sink))
    }

    fn from_boxed(sink: Box<dyn AudioSink>) -> Self {
        Self {
            volume: Mutex::new(AudioVolume::FULL),
            pitch: Mutex::new(ORIGINAL_AUDIO_PITCH),
            sink: Mutex::new(Some(sink)),
        }
    }

    pub fn set_volume(&self, left: u16, right: u16) {
        *self.volume.lock().expect("audio volume poisoned") = AudioVolume::new(left, right);
    }

    pub fn volume(&self) -> AudioVolume {
        *self.volume.lock().expect("audio volume poisoned")
    }

    /// 记录服务端请求的输出音调（16.16 定点数，0x10000 为原始音调）。
    /// 当前平台音频输出后端不改变实际播放音调，仅保留最近一次设置值。
    pub fn set_pitch(&self, pitch: u32) {
        *self.pitch.lock().expect("audio pitch poisoned") = pitch;
    }

    pub fn pitch(&self) -> u32 {
        *self.pitch.lock().expect("audio pitch poisoned")
    }

    /// 写入一帧 PCM（写入前按当前音量缩放）；`timestamp` 单位与 RDPSND 一致为微秒。
    pub fn write_pcm(
        &self,
        sample_rate: u32,
        channels: u16,
        timestamp: u32,
        mut pcm: Vec<i16>,
    ) -> FfiResult<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        if sample_rate == 0 || channels == 0 {
            return Err(CoreError::Protocol(
                "invalid PCM frame format (sample rate/channels must be non-zero)".into(),
            ));
        }
        let ch = usize::from(channels);
        if pcm.len() % ch != 0 {
            return Err(CoreError::Protocol(format!(
                "PCM sample count {} is not divisible by {channels} channels",
                pcm.len()
            )));
        }
        self.volume().apply_to(&mut pcm, channels);
        let mut guard = self.sink.lock().expect("audio sink poisoned");
        let sink = guard
            .as_mut()
            .ok_or_else(|| CoreError::Protocol("audio player is closed".into()))?;
        Ok(sink.write_frame(&AudioFrame {
            sample_rate,
            channels,
            timestamp_us: u64::from(timestamp),
            samples: pcm,
        })?)
    }

    /// 排空当前输出缓冲。
    pub fn flush(&self) -> FfiResult<()> {
        let mut guard = self.sink.lock().expect("audio sink poisoned");
        if let Some(sink) = guard.as_mut() {
            sink.flush()?;
        }
        Ok(())
    }

    /// 释放底层输出设备；返回是否确实关闭了一个打开的播放器。
    pub fn close(&self) -> bool {
        self.sink
            .lock()
            .expect("audio sink poisoned")
            .take()
            .is_some()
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

        let sid = mgr.create_session(cfg, None);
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
            InputEvent::Key {
                keysym: 0x0041,
                keycode: 0,
                pressed: true,
            },
        );
        assert_eq!(vnc_bytes.len(), 8);
        assert_eq!(vnc_bytes[0], pr_vnc::MSG_KEY_EVENT);

        let events = mgr.drain_events(sid).unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0], SessionEvent::Connecting);
        assert!(matches!(events[1], SessionEvent::Disconnected { .. }));
        assert_eq!(
            events[2],
            SessionEvent::Connected {
                width: 1920,
                height: 1080
            }
        );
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

    #[test]
    fn known_hosts_store_ffi_load_and_trust_roundtrip() {
        let path = std::env::temp_dir().join(format!(
            "p2p-remote-known-hosts-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let path_str = path.to_string_lossy().into_owned();

        let empty = known_hosts_store_load(path_str.clone()).unwrap();
        let key_a = b"pubkey-der-a";
        let first =
            trust_host_key_tofu(&empty, path_str.clone(), "Mac.local", 5900, key_a).unwrap();
        assert!(first.trusted);
        assert!(first.is_new_host);
        assert!(first.previous_fingerprint_sha256.is_none());

        let loaded = known_hosts_store_load(path_str.clone()).unwrap();
        let matched = verify_host_key_tofu(&loaded, "mac.local", 5900, key_a);
        assert!(matched.trusted);
        assert!(!matched.is_new_host);
        assert_eq!(matched.fingerprint_sha256, first.fingerprint_sha256);

        let key_b = b"pubkey-der-b";
        let changed =
            trust_host_key_tofu(&loaded, path_str.clone(), "mac.local", 5900, key_b).unwrap();
        assert!(changed.trusted);
        assert!(!changed.is_new_host);
        assert_eq!(
            changed.previous_fingerprint_sha256.as_deref(),
            Some(first.fingerprint_sha256.as_str())
        );
        let reloaded = known_hosts_store_load(path_str.clone()).unwrap();
        assert!(verify_host_key_tofu(&reloaded, "mac.local", 5900, key_b).trusted);
        assert!(verify_host_key_tofu(&reloaded, "mac.local", 5900, key_a)
            .previous_fingerprint_sha256
            .is_some());

        let _ = std::fs::remove_file(&path);
    }

    #[derive(Clone, Default)]
    struct RecordingSink {
        frames: Arc<Mutex<Vec<AudioFrame>>>,
        flushes: Arc<Mutex<usize>>,
    }

    impl AudioSink for RecordingSink {
        fn write_frame(&mut self, frame: &AudioFrame) -> pr_core::Result<()> {
            self.frames.lock().unwrap().push(frame.clone());
            Ok(())
        }

        fn flush(&mut self) -> pr_core::Result<()> {
            *self.flushes.lock().unwrap() += 1;
            Ok(())
        }
    }

    #[test]
    fn ffi_audio_player_scales_volume_forwards_pcm_and_closes() {
        assert!(matches!(
            audio_backend_name().as_str(),
            "wasapi" | "audiotrack" | "unsupported"
        ));

        let sink = RecordingSink::default();
        let frames = sink.frames.clone();
        let flushes = sink.flushes.clone();
        let player = FfiAudioPlayer::with_sink(sink);
        assert_eq!(player.volume(), AudioVolume::FULL);
        assert_eq!(player.pitch(), 0x10000);
        player.set_pitch(0x18000);
        assert_eq!(player.pitch(), 0x18000);

        player
            .write_pcm(48_000, 2, 12_345, vec![10_000, -20_000, 32_767, -32_768])
            .unwrap();
        player.set_volume(32_768, 16_384);
        player
            .write_pcm(48_000, 2, 25_000, vec![10_000, -20_000, 32_767, -32_768])
            .unwrap();
        player.flush().unwrap();

        assert!(player.write_pcm(48_000, 2, 0, Vec::new()).is_ok());
        assert!(player.write_pcm(0, 2, 0, vec![0, 0]).is_err());
        assert!(player.write_pcm(48_000, 2, 0, vec![0, 0, 0]).is_err());

        let recorded = frames.lock().unwrap().clone();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].timestamp_us, 12_345);
        assert_eq!(recorded[0].samples, vec![10_000, -20_000, 32_767, -32_768]);
        assert_eq!(recorded[1].samples, vec![5_000, -5_000, 16_383, -8_192]);
        assert_eq!(*flushes.lock().unwrap(), 1);

        assert!(player.close());
        assert!(!player.close());
        assert!(player.flush().is_ok());
        assert!(player.write_pcm(48_000, 2, 0, vec![1, 2]).is_err());
    }

    #[test]
    fn android_bind_jni_env_rejects_null_pointer() {
        let rc = unsafe { prdesk_android_bind_jni_env(std::ptr::null_mut()) };
        assert_eq!(rc, -1);
    }
}
