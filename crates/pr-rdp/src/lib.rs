//! RDP 协议包装（M2-1，基于 IronRDP 0.18 / MIT OR Apache-2.0）。
//!
//! 目标能力：
//! - NLA / CredSSP 认证
//! - EGFX（H.264 / AVC420 图形管线）
//! - 动态分辨率、剪贴板、音频回传

pub use ironrdp;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ironrdp::cliprdr::backend::CliprdrBackend;
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use ironrdp::cliprdr::CliprdrClient;
use ironrdp::connector::connection_activation::{
    ConnectionActivationFactory, ConnectionActivationState,
};
use ironrdp::connector::{
    AudioPlaybackMode, BitmapConfig, ClientConnector, Config as ConnectorConfig, Credentials,
    DesktopSize, ServerName,
};
use ironrdp::core::{decode, encode_vec, MonotonicInstant, WriteBuf};
use ironrdp::displaycontrol::client::DisplayControlClient;
use ironrdp::dvc::DrdynvcClient;
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::input::{
    Database as InputDatabase, MouseButton as RdpMouseButton, MousePosition,
    Operation as InputOperation, Scancode, WheelRotations,
};
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType, RdpVersion};
use ironrdp::pdu::geometry::InclusiveRectangle;
use ironrdp::pdu::input::fast_path::FastPathInputEvent;
use ironrdp::pdu::nego::{ConnectionConfirm, ConnectionRequest, RequestFlags, SecurityProtocol};
use ironrdp::pdu::rdp::capability_sets::{
    client_codecs_capabilities, BitmapCodecs, InputFlags, MajorPlatformType, RailSupportLevel,
};
use ironrdp::pdu::rdp::client_info::TimezoneInfo;
use ironrdp::pdu::x224::X224;
use ironrdp::rdpsnd::client::{Rdpsnd, RdpsndClientHandler, RdpsndDvcState};
use ironrdp::rdpsnd::codec::AudioDecoder;
use ironrdp::rdpsnd::pdu::{AudioFormat, AudioFormatFlags, PitchPdu, VolumePdu, WaveFormat};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp_egfx::client::{GraphicsPipelineClient, GraphicsPipelineHandler};
use ironrdp_egfx::decode::H264Decoder;
use ironrdp_tls::{CertificateValidationCallback, TlsStream};
use ironrdp_tokio::{FramedWrite, TokioFramed};
use pr_core::{CoreError, InputEvent, Result, VideoCodec};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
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

/// 图形更新区域（包含右/下边界，与 RDP `InclusiveRectangle` 一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RdpRect {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl RdpRect {
    pub fn width(&self) -> u16 {
        self.right.saturating_sub(self.left).saturating_add(1)
    }

    pub fn height(&self) -> u16 {
        self.bottom.saturating_sub(self.top).saturating_add(1)
    }
}

impl From<InclusiveRectangle> for RdpRect {
    fn from(rect: InclusiveRectangle) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

/// RDP 活跃会话输出事件（图形更新、指针与终止通知）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RdpSessionEvent {
    GraphicsUpdate {
        region: RdpRect,
    },
    PointerDefault,
    PointerHidden,
    PointerPosition {
        x: u16,
        y: u16,
    },
    PointerBitmap {
        width: u16,
        height: u16,
        hotspot_x: u16,
        hotspot_y: u16,
        /// 预乘 alpha 的 RGBA 指针位图。
        rgba: Vec<u8>,
    },
    LogonComplete,
    SessionId(u32),
    /// 服务端剪贴板的 Unicode 文本（响应本端粘贴请求后解码得到）。
    ClipboardText {
        text: String,
    },
    /// 服务端发起 Deactivation-Reactivation 后，自动重激活完成并切换到新桌面尺寸。
    DesktopResized {
        width: u16,
        height: u16,
    },
    /// EGFX 逻辑帧已完成，相关图形更新已合成到帧缓冲。
    EgfxFrameComplete {
        frame_id: u32,
    },
    /// 服务端音频输出（RDPSND / AUDIO_PLAYBACK_DVC）解码后的交织 i16 PCM。
    AudioPcm {
        sample_rate: u32,
        channels: u16,
        timestamp: u32,
        pcm: Vec<i16>,
    },
    /// 服务端调整音频输出音量（0..=0xFFFF）。
    AudioVolume {
        left: u16,
        right: u16,
    },
    /// 服务端调整音频输出音调（16.16 定点数，0x10000 为原始音调）。
    AudioPitch {
        pitch: u32,
    },
    /// 服务端关闭音频输出流。
    AudioClose,
    Terminate(String),
}

/// 已解码 PCM 音频的格式信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RdpAudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug)]
enum AudioEvent {
    Pcm {
        sample_rate: u32,
        channels: u16,
        timestamp: u32,
        pcm: Vec<i16>,
    },
    Volume {
        left: u16,
        right: u16,
    },
    Pitch {
        pitch: u32,
    },
    Close,
}

#[derive(Debug, Default)]
struct AudioShared {
    format: Option<RdpAudioFormat>,
    decoded_chunks: u64,
    events: Vec<AudioEvent>,
}

fn pcm16_format(channels: u16, sample_rate: u32) -> AudioFormat {
    AudioFormat {
        format: WaveFormat::PCM,
        n_channels: channels,
        n_samples_per_sec: sample_rate,
        n_avg_bytes_per_sec: sample_rate * u32::from(channels) * 2,
        n_block_align: channels * 2,
        bits_per_sample: 16,
        data: None,
    }
}

#[derive(Debug)]
struct RdpAudioHandler {
    shared: Arc<Mutex<AudioShared>>,
    formats: Vec<AudioFormat>,
    decoder: Option<(AudioFormat, AudioDecoder)>,
    active: bool,
}

impl RdpAudioHandler {
    fn new(shared: Arc<Mutex<AudioShared>>) -> Self {
        Self {
            shared,
            formats: vec![
                pcm16_format(2, 48_000),
                pcm16_format(2, 44_100),
                pcm16_format(1, 48_000),
                pcm16_format(1, 44_100),
            ],
            decoder: None,
            active: false,
        }
    }

    fn push_event(&self, event: AudioEvent) {
        self.shared
            .lock()
            .expect("audio state poisoned")
            .events
            .push(event);
    }
}

impl RdpsndClientHandler for RdpAudioHandler {
    fn get_flags(&self) -> AudioFormatFlags {
        AudioFormatFlags::VOLUME | AudioFormatFlags::PITCH
    }

    fn get_formats(&self) -> &[AudioFormat] {
        &self.formats
    }

    fn wave(&mut self, format: &AudioFormat, timestamp: u32, data: Cow<'_, [u8]>) {
        let needs_new_decoder = match &self.decoder {
            Some((current, _)) => current != format,
            None => true,
        };
        if needs_new_decoder {
            let Ok(decoder) = AudioDecoder::new(format) else {
                return;
            };
            self.decoder = Some((format.clone(), decoder));
        }
        let Some((_, decoder)) = self.decoder.as_mut() else {
            return;
        };
        let mut pcm = Vec::new();
        if decoder.decode(&data, &mut pcm).is_err() || pcm.is_empty() {
            return;
        }
        self.active = true;
        let audio_format = RdpAudioFormat {
            sample_rate: format.n_samples_per_sec,
            channels: format.n_channels,
        };
        let mut shared = self.shared.lock().expect("audio state poisoned");
        shared.format = Some(audio_format);
        shared.decoded_chunks += 1;
        shared.events.push(AudioEvent::Pcm {
            sample_rate: audio_format.sample_rate,
            channels: audio_format.channels,
            timestamp,
            pcm,
        });
    }

    fn set_volume(&mut self, volume: VolumePdu) {
        self.push_event(AudioEvent::Volume {
            left: volume.volume_left,
            right: volume.volume_right,
        });
    }

    fn set_pitch(&mut self, pitch: PitchPdu) {
        self.push_event(AudioEvent::Pitch { pitch: pitch.pitch });
    }

    fn close(&mut self) {
        self.decoder = None;
        if std::mem::replace(&mut self.active, false) {
            self.push_event(AudioEvent::Close);
        }
    }
}

/// 为 EGFX H.264/AVC420/AVC444 图形管线创建解码器的工厂（每个表面一个解码器实例）。
pub type EgfxH264DecoderFactory = Arc<dyn Fn() -> Box<dyn H264Decoder> + Send + Sync>;

#[derive(Debug, Default)]
struct EgfxShared {
    completed_frames: Vec<u32>,
}

struct SessionGraphicsHandler {
    shared: Arc<Mutex<EgfxShared>>,
}

impl GraphicsPipelineHandler for SessionGraphicsHandler {
    fn on_frame_complete(&mut self, frame_id: u32) {
        self.shared
            .lock()
            .expect("egfx state poisoned")
            .completed_frames
            .push(frame_id);
    }
}

#[derive(Debug)]
enum ClipboardEvent {
    RemoteText(String),
}

#[derive(Debug, Default)]
struct ClipboardShared {
    ready: bool,
    local_text: Option<String>,
    format_list_pending: bool,
    pending_rebroadcast: bool,
    remote_text_pending: bool,
    pending_responses: Vec<OwnedFormatDataResponse>,
    events: Vec<ClipboardEvent>,
}

/// 仅支持 Unicode 文本（CF_UNICODETEXT）的 CLIPRDR 后端。
#[derive(Debug)]
struct RdpClipboardBackend {
    shared: Arc<Mutex<ClipboardShared>>,
    temp_dir: String,
}

impl RdpClipboardBackend {
    fn new(shared: Arc<Mutex<ClipboardShared>>) -> Self {
        let mut temp_dir = std::env::temp_dir().to_string_lossy().into_owned();
        if temp_dir.is_empty() || temp_dir.encode_utf16().count() >= 259 {
            temp_dir = ".".to_owned();
        }
        Self { shared, temp_dir }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClipboardShared> {
        self.shared.lock().expect("clipboard state poisoned")
    }
}

ironrdp::core::impl_as_any!(RdpClipboardBackend);

impl CliprdrBackend for RdpClipboardBackend {
    fn temporary_directory(&self) -> &str {
        &self.temp_dir
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }

    fn on_ready(&mut self) {
        let mut state = self.lock();
        state.ready = true;
        if state.pending_rebroadcast {
            state.pending_rebroadcast = false;
            state.format_list_pending = true;
        }
    }

    fn on_request_format_list(&mut self) {
        let mut state = self.lock();
        state.pending_rebroadcast = false;
        state.format_list_pending = true;
    }

    fn on_process_negotiated_capabilities(
        &mut self,
        _capabilities: ClipboardGeneralCapabilityFlags,
    ) {
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        let mut state = self.lock();
        state.remote_text_pending = available_formats
            .iter()
            .any(|format| format.id() == ClipboardFormatId::CF_UNICODETEXT);
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let response = if request.format == ClipboardFormatId::CF_UNICODETEXT {
            match &self.lock().local_text {
                Some(text) => OwnedFormatDataResponse::new_unicode_string(text),
                None => OwnedFormatDataResponse::new_error(),
            }
        } else {
            OwnedFormatDataResponse::new_error()
        };
        self.lock().pending_responses.push(response);
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if response.is_error() {
            return;
        }
        if let Ok(text) = response.to_unicode_string() {
            self.lock().events.push(ClipboardEvent::RemoteText(text));
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}

    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}

    fn on_lock(&mut self, _data_id: LockDataId) {}

    fn on_unlock(&mut self, _data_id: LockDataId) {}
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

/// RDP 客户端会话（持有已认证的 TLS 帧流与活跃阶段状态机）。
pub struct RdpSession {
    config: RdpConfig,
    connected: bool,
    negotiated_protocol: Option<SecurityProtocol>,
    connection_info: Option<RdpConnectionInfo>,
    framed: Option<TokioFramed<TlsStream<TcpStream>>>,
    active_stage: Option<ActiveStage>,
    image: Option<DecodedImage>,
    input: InputDatabase,
    clipboard: Option<Arc<Mutex<ClipboardShared>>>,
    audio: Option<Arc<Mutex<AudioShared>>>,
    egfx: Option<Arc<Mutex<EgfxShared>>>,
    egfx_h264_decoder_factory: Option<EgfxH264DecoderFactory>,
    fastpath_input_supported: bool,
    activation_factory: Option<ConnectionActivationFactory>,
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
            active_stage: None,
            image: None,
            input: InputDatabase::new(),
            clipboard: None,
            audio: None,
            egfx: None,
            egfx_h264_decoder_factory: None,
            fastpath_input_supported: false,
            activation_factory: None,
        }
    }

    /// 注入 EGFX H.264 解码器工厂以启用 AVC420/AVC444。
    ///
    /// 未注入时客户端不宣告 AVC 能力集，仅走 EGFX V8 非 AVC 编解码路径。
    #[must_use]
    pub fn with_egfx_h264_decoder_factory(mut self, factory: EgfxH264DecoderFactory) -> Self {
        self.egfx_h264_decoder_factory = Some(factory);
        self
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

    /// 最近一次解码的帧缓冲（RgbA32，字节序 `[R, G, B, A]`）。
    pub fn framebuffer(&self) -> Option<&[u8]> {
        self.image.as_ref().map(DecodedImage::data)
    }

    /// 当前帧缓冲尺寸。
    pub fn framebuffer_dimensions(&self) -> Option<(u16, u16)> {
        self.image.as_ref().map(|img| (img.width(), img.height()))
    }

    /// 服务端是否允许发送 Fast-Path 输入事件。
    pub fn supports_fastpath_input(&self) -> bool {
        self.fastpath_input_supported
    }

    /// Display Control 动态通道是否已收到服务端能力集并可发送分辨率调整请求。
    pub fn display_control_ready(&self) -> Option<bool> {
        self.active_stage
            .as_ref()
            .and_then(ActiveStage::display_control_ready)
    }

    /// EGFX 图形管线动态通道是否已激活（能力协商完成）。
    pub fn egfx_active(&self) -> Option<bool> {
        self.active_stage
            .as_ref()
            .and_then(|stage| stage.get_dvc::<GraphicsPipelineClient>())
            .map(|dvc| dvc.processor().is_active())
    }

    /// EGFX 已解码完成帧累计计数。
    pub fn egfx_total_frames_decoded(&self) -> Option<u32> {
        self.active_stage
            .as_ref()
            .and_then(|stage| stage.get_dvc::<GraphicsPipelineClient>())
            .map(|dvc| dvc.processor().total_frames_decoded())
    }

    /// 最近解码的音频 PCM 格式（收到首个音频块后可用）。
    pub fn audio_format(&self) -> Option<RdpAudioFormat> {
        self.audio
            .as_ref()
            .and_then(|shared| shared.lock().expect("audio state poisoned").format)
    }

    /// 已解码的音频块累计数量。
    pub fn audio_decoded_chunks(&self) -> u64 {
        self.audio.as_ref().map_or(0, |shared| {
            shared.lock().expect("audio state poisoned").decoded_chunks
        })
    }

    /// 读取并处理服务端下一条 PDU，返回图形/指针/会话事件。
    ///
    /// 服务端关闭连接或要求终止时返回 `Terminate` 并清理活跃状态。
    pub async fn next_events(&mut self) -> Result<Vec<RdpSessionEvent>> {
        if !self.is_connected() || self.active_stage.is_none() || self.image.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }

        let read_result = {
            let framed = self.framed.as_mut().expect("checked connected");
            let pdu = framed.read_pdu().await;
            let received_at = framed.last_read_at();
            pdu.map(|(action, payload)| (action, payload, received_at))
        };
        let (action, payload, received_at) = match read_result {
            Ok(value) => value,
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                self.clear_active();
                return Ok(vec![RdpSessionEvent::Terminate(
                    "server closed connection".to_owned(),
                )]);
            }
            Err(err) => {
                self.clear_active();
                return Err(CoreError::Io(err));
            }
        };

        let outputs = {
            let stage = self.active_stage.as_mut().expect("checked active stage");
            let image = self.image.as_mut().expect("checked image");
            stage.process(image, action, &payload, received_at)
        };
        let outputs = match outputs {
            Ok(outputs) => outputs,
            Err(err) => {
                self.clear_active();
                return Err(CoreError::Protocol(format!(
                    "RDP active stage failed: {err}"
                )));
            }
        };

        let mut events = Vec::new();
        let terminated = self.handle_stage_outputs(outputs, &mut events).await?;
        self.collect_egfx_events(&mut events);
        self.collect_audio_events(&mut events);
        if terminated {
            self.clear_active();
            return Ok(events);
        }
        if let Err(err) = self.flush_clipboard_outgoing().await {
            self.clear_active();
            return Err(err);
        }
        self.collect_clipboard_events(&mut events);
        Ok(events)
    }

    /// 驱动 EGFX 异步 H.264 解码器，发送已就绪帧确认并取回新合成的图形更新。
    ///
    /// 解码器在 `submit` 返回 `Pending` 后，调用方应在解码完成信号到达时调用本方法；
    /// 未连接或未启用 EGFX 时返回空事件列表。
    pub async fn poll_egfx_decoder(&mut self) -> Result<Vec<RdpSessionEvent>> {
        if !self.is_connected() || self.active_stage.is_none() || self.image.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }
        let outputs = {
            let stage = self.active_stage.as_mut().expect("checked active stage");
            let image = self.image.as_mut().expect("checked image");
            stage.poll_graphics_pipeline(image, monotonic_now())
        };
        let outputs = match outputs {
            Ok(outputs) => outputs,
            Err(err) => {
                self.clear_active();
                return Err(CoreError::Protocol(format!(
                    "RDP graphics pipeline poll failed: {err}"
                )));
            }
        };
        let mut events = Vec::new();
        let terminated = self.handle_stage_outputs(outputs, &mut events).await?;
        self.collect_egfx_events(&mut events);
        if terminated {
            self.clear_active();
        }
        Ok(events)
    }

    /// 将 `ActiveStage` 输出转换为会话事件并回写响应帧；返回是否已终止。
    async fn handle_stage_outputs(
        &mut self,
        outputs: Vec<ActiveStageOutput>,
        events: &mut Vec<RdpSessionEvent>,
    ) -> Result<bool> {
        let mut terminated = false;
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(frame) => {
                    if !frame.is_empty() {
                        if let Err(err) = self.write_frame(&frame).await {
                            self.clear_active();
                            return Err(err);
                        }
                    }
                }
                ActiveStageOutput::GraphicsUpdate(rect) => {
                    events.push(RdpSessionEvent::GraphicsUpdate {
                        region: rect.into(),
                    });
                }
                ActiveStageOutput::PointerDefault => {
                    events.push(RdpSessionEvent::PointerDefault);
                }
                ActiveStageOutput::PointerHidden => {
                    events.push(RdpSessionEvent::PointerHidden);
                }
                ActiveStageOutput::PointerPosition { x, y } => {
                    events.push(RdpSessionEvent::PointerPosition { x, y });
                }
                ActiveStageOutput::PointerBitmap(pointer) => {
                    events.push(RdpSessionEvent::PointerBitmap {
                        width: pointer.width,
                        height: pointer.height,
                        hotspot_x: pointer.hotspot_x,
                        hotspot_y: pointer.hotspot_y,
                        rgba: pointer.bitmap_data.clone(),
                    });
                }
                ActiveStageOutput::SaveSessionInfo {
                    logon_complete: true,
                } => {
                    events.push(RdpSessionEvent::LogonComplete);
                }
                ActiveStageOutput::SaveSessionInfo { .. } => {}
                ActiveStageOutput::SessionId(id) => {
                    events.push(RdpSessionEvent::SessionId(id));
                }
                ActiveStageOutput::DeactivateAll => {
                    let (width, height) = match self.reactivate_after_deactivate().await {
                        Ok(size) => size,
                        Err(err) => {
                            self.clear_active();
                            return Err(err);
                        }
                    };
                    events.push(RdpSessionEvent::DesktopResized { width, height });
                }
                ActiveStageOutput::Terminate(reason) => {
                    terminated = true;
                    events.push(RdpSessionEvent::Terminate(reason.description()));
                }
                _ => {}
            }
        }
        Ok(terminated)
    }

    fn collect_egfx_events(&self, events: &mut Vec<RdpSessionEvent>) {
        let Some(shared) = &self.egfx else {
            return;
        };
        let frames: Vec<u32> = {
            let mut state = shared.lock().expect("egfx state poisoned");
            std::mem::take(&mut state.completed_frames)
        };
        for frame_id in frames {
            events.push(RdpSessionEvent::EgfxFrameComplete { frame_id });
        }
    }

    fn collect_audio_events(&self, events: &mut Vec<RdpSessionEvent>) {
        let Some(shared) = &self.audio else {
            return;
        };
        let queued: Vec<AudioEvent> = {
            let mut state = shared.lock().expect("audio state poisoned");
            std::mem::take(&mut state.events)
        };
        for event in queued {
            events.push(match event {
                AudioEvent::Pcm {
                    sample_rate,
                    channels,
                    timestamp,
                    pcm,
                } => RdpSessionEvent::AudioPcm {
                    sample_rate,
                    channels,
                    timestamp,
                    pcm,
                },
                AudioEvent::Volume { left, right } => RdpSessionEvent::AudioVolume { left, right },
                AudioEvent::Pitch { pitch } => RdpSessionEvent::AudioPitch { pitch },
                AudioEvent::Close => RdpSessionEvent::AudioClose,
            });
        }
    }

    /// 更新本端剪贴板文本并通知服务端（需 `RdpConfig::enable_clipboard`）。
    pub async fn set_local_clipboard_text(&mut self, text: impl Into<String>) -> Result<()> {
        if !self.is_connected() || self.active_stage.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }
        let shared = self
            .clipboard
            .as_ref()
            .ok_or_else(|| CoreError::Protocol("RDP clipboard is not enabled".into()))?
            .clone();
        let ready = {
            let mut state = shared.lock().expect("clipboard state poisoned");
            state.local_text = Some(text.into());
            if state.ready {
                state.format_list_pending = true;
            } else {
                state.pending_rebroadcast = true;
            }
            state.ready
        };
        if ready {
            self.flush_clipboard_outgoing().await?;
        }
        Ok(())
    }

    /// 将剪贴板处理器与共享后端状态产生的待发送 PDU 编码并写入帧流。
    async fn flush_clipboard_outgoing(&mut self) -> Result<()> {
        let Some(shared) = self.clipboard.clone() else {
            return Ok(());
        };
        if self.active_stage.is_none() {
            return Ok(());
        }

        let responses: Vec<OwnedFormatDataResponse> = {
            let mut state = shared.lock().expect("clipboard state poisoned");
            std::mem::take(&mut state.pending_responses)
        };
        for response in responses {
            let frame = {
                let stage = self
                    .active_stage
                    .as_mut()
                    .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
                let messages = {
                    let cliprdr =
                        stage
                            .get_svc_processor_mut::<CliprdrClient>()
                            .ok_or_else(|| {
                                CoreError::Protocol("RDP clipboard channel is not available".into())
                            })?;
                    cliprdr.submit_format_data(response).map_err(|err| {
                        CoreError::Protocol(format!("RDP clipboard submit failed: {err}"))
                    })?
                };
                stage
                    .process_svc_processor_messages::<CliprdrClient>(messages)
                    .map_err(|err| {
                        CoreError::Protocol(format!("RDP clipboard encode failed: {err}"))
                    })?
            };
            self.write_frame(&frame).await?;
        }

        let (send_format_list, local_text) = {
            let mut state = shared.lock().expect("clipboard state poisoned");
            let pending = state.format_list_pending;
            if pending {
                state.format_list_pending = false;
            }
            (pending, state.local_text.clone())
        };
        if send_format_list {
            let formats = if local_text.is_some() {
                vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
            } else {
                Vec::new()
            };
            let frame = {
                let stage = self
                    .active_stage
                    .as_mut()
                    .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
                let messages = {
                    let cliprdr =
                        stage
                            .get_svc_processor_mut::<CliprdrClient>()
                            .ok_or_else(|| {
                                CoreError::Protocol("RDP clipboard channel is not available".into())
                            })?;
                    cliprdr.initiate_copy(&formats).map_err(|err| {
                        CoreError::Protocol(format!("RDP clipboard format list failed: {err}"))
                    })?
                };
                stage
                    .process_svc_processor_messages::<CliprdrClient>(messages)
                    .map_err(|err| {
                        CoreError::Protocol(format!("RDP clipboard encode failed: {err}"))
                    })?
            };
            self.write_frame(&frame).await?;
        }

        let ready = {
            let stage = self
                .active_stage
                .as_mut()
                .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
            stage
                .get_svc_processor::<CliprdrClient>()
                .is_some_and(CliprdrClient::is_ready)
        };
        if ready {
            let request_text = {
                let mut state = shared.lock().expect("clipboard state poisoned");
                let pending = state.remote_text_pending;
                if pending {
                    state.remote_text_pending = false;
                }
                pending
            };
            if request_text {
                let frame =
                    {
                        let stage = self.active_stage.as_mut().ok_or_else(|| {
                            CoreError::Protocol("RDP session is not active".into())
                        })?;
                        let messages = {
                            let cliprdr = stage
                                .get_svc_processor_mut::<CliprdrClient>()
                                .ok_or_else(|| {
                                    CoreError::Protocol(
                                        "RDP clipboard channel is not available".into(),
                                    )
                                })?;
                            cliprdr
                                .initiate_paste(ClipboardFormatId::CF_UNICODETEXT)
                                .map_err(|err| {
                                    CoreError::Protocol(format!(
                                        "RDP clipboard paste request failed: {err}"
                                    ))
                                })?
                        };
                        stage
                            .process_svc_processor_messages::<CliprdrClient>(messages)
                            .map_err(|err| {
                                CoreError::Protocol(format!("RDP clipboard encode failed: {err}"))
                            })?
                    };
                self.write_frame(&frame).await?;
            }
        }
        Ok(())
    }

    fn collect_clipboard_events(&self, events: &mut Vec<RdpSessionEvent>) {
        let Some(shared) = &self.clipboard else {
            return;
        };
        let queued: Vec<ClipboardEvent> = {
            let mut state = shared.lock().expect("clipboard state poisoned");
            std::mem::take(&mut state.events)
        };
        for event in queued {
            match event {
                ClipboardEvent::RemoteText(text) => {
                    events.push(RdpSessionEvent::ClipboardText { text });
                }
            }
        }
    }

    /// 将 UI 统一输入事件编码为 RDP Fast-Path 输入并发送到服务端。
    pub async fn send_input(&mut self, event: &InputEvent) -> Result<()> {
        if !self.is_connected() || self.active_stage.is_none() || self.image.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }
        let (width, height) = {
            let image = self.image.as_ref().expect("checked image");
            (image.width(), image.height())
        };
        let operations = input_operations(event, width, height)?;
        let events = self.input.apply(operations);
        self.write_input_events(&events).await
    }

    /// 释放当前按下的所有按键与鼠标按钮。
    pub async fn release_all_input(&mut self) -> Result<()> {
        if !self.is_connected() || self.active_stage.is_none() || self.image.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }
        let events = self.input.release_all();
        self.write_input_events(&events).await
    }

    async fn write_frame(&mut self, frame: &[u8]) -> Result<()> {
        let framed = self
            .framed
            .as_mut()
            .ok_or_else(|| CoreError::Protocol("RDP session is not connected".into()))?;
        framed.write_all(frame).await?;
        Ok(())
    }

    async fn write_input_events(&mut self, events: &[FastPathInputEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        if !self.fastpath_input_supported {
            return Err(CoreError::Unimplemented(
                "RDP slow-path input is not supported",
            ));
        }
        let outputs = {
            let stage = self
                .active_stage
                .as_mut()
                .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
            let image = self
                .image
                .as_mut()
                .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
            stage.process_fastpath_input(image, events)
        };
        let outputs = outputs.map_err(|err| {
            CoreError::Protocol(format!("RDP fast-path input encoding failed: {err}"))
        })?;
        for output in outputs {
            if let ActiveStageOutput::ResponseFrame(frame) = output {
                if !frame.is_empty() {
                    self.write_frame(&frame).await?;
                }
            }
        }
        Ok(())
    }

    fn clear_active(&mut self) {
        self.connected = false;
        self.framed = None;
        self.active_stage = None;
        self.input = InputDatabase::new();
        self.clipboard = None;
        self.audio = None;
        self.egfx = None;
        self.fastpath_input_supported = false;
        self.activation_factory = None;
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

    /// 通过 Display Control 动态通道（MS-RDPEDISP）请求调整远端分辨率。
    ///
    /// 需会话已连接且 Display Control 通道已就绪；服务端随后发起 Deactivation-Reactivation，
    /// 完成后 `next_events` 返回 [`RdpSessionEvent::DesktopResized`] 并切换到新帧缓冲尺寸。
    pub async fn resize(&mut self, width: u16, height: u16) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(CoreError::Protocol(
                "RDP resolution must be non-zero".into(),
            ));
        }
        if !self.is_connected() || self.active_stage.is_none() {
            return Err(CoreError::Protocol("RDP session is not active".into()));
        }
        let frame = {
            let stage = self.active_stage.as_mut().expect("checked active stage");
            match stage.encode_resize(u32::from(width), u32::from(height), None, None) {
                Some(Ok(frame)) => frame,
                Some(Err(err)) => {
                    return Err(CoreError::Protocol(format!(
                        "RDP display control resize failed: {err}"
                    )))
                }
                None => {
                    return Err(CoreError::Protocol(
                        "RDP Display Control channel is not ready".into(),
                    ))
                }
            }
        };
        self.write_frame(&frame).await
    }

    /// 收到 Server Deactivate All 后执行完整的 Deactivation-Reactivation 序列。
    async fn reactivate_after_deactivate(&mut self) -> Result<(u16, u16)> {
        let factory = self
            .activation_factory
            .as_ref()
            .ok_or_else(|| CoreError::Protocol("RDP reactivation factory is not available".into()))?
            .clone();
        let mut sequence = factory.create();
        let mut buf = WriteBuf::new();
        loop {
            match sequence.connection_activation_state() {
                ConnectionActivationState::Finalized {
                    desktop_size,
                    share_id,
                    input_flags,
                    static_channel_chunk_size,
                    enable_server_pointer,
                    pointer_software_rendering,
                    ..
                } => {
                    let stage = self
                        .active_stage
                        .as_mut()
                        .ok_or_else(|| CoreError::Protocol("RDP session is not active".into()))?;
                    let reactivated = stage.reactivate(
                        sequence.io_channel_id(),
                        sequence.user_channel_id(),
                        share_id,
                        enable_server_pointer,
                        pointer_software_rendering,
                        static_channel_chunk_size,
                    );
                    if !reactivated {
                        return Err(CoreError::Protocol(format!(
                            "RDP reactivation rejected static channel chunk size {static_channel_chunk_size}"
                        )));
                    }
                    let width = desktop_size.width;
                    let height = desktop_size.height;
                    self.image = Some(DecodedImage::new(PixelFormat::RgbA32, width, height));
                    self.fastpath_input_supported = input_flags
                        .intersects(InputFlags::FASTPATH_INPUT | InputFlags::FASTPATH_INPUT_2);
                    if let Some(info) = self.connection_info.as_mut() {
                        info.desktop_width = width;
                        info.desktop_height = height;
                    }
                    self.config.width = width;
                    self.config.height = height;
                    return Ok((width, height));
                }
                ConnectionActivationState::Redirected { redirection } => {
                    return Err(CoreError::Protocol(format!(
                        "RDP server requested redirection during reactivation (session {})",
                        redirection.session_id
                    )));
                }
                ConnectionActivationState::Consumed => {
                    return Err(CoreError::Protocol(
                        "RDP reactivation sequence is already consumed".into(),
                    ));
                }
                _ => {}
            }
            let framed = self
                .framed
                .as_mut()
                .ok_or_else(|| CoreError::Protocol("RDP session is not connected".into()))?;
            ironrdp_tokio::single_sequence_step(framed, &mut sequence, &mut buf)
                .await
                .map_err(|err| rdp_error("deactivation-reactivation", &err))?;
        }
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
        let mut drdynvc = DrdynvcClient::new()
            .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new())));
        let mut audio = None;
        if self.config.enable_audio {
            let shared = Arc::new(Mutex::new(AudioShared::default()));
            let dvc_state =
                RdpsndDvcState::new(Box::new(RdpAudioHandler::new(Arc::clone(&shared))));
            drdynvc = drdynvc
                .with_dynamic_channel(dvc_state.channel())
                .with_dynamic_channel(dvc_state.lossy_channel());
            audio = Some(shared);
        }
        let mut egfx = None;
        if self.config.enable_egfx_h264 {
            let shared = Arc::new(Mutex::new(EgfxShared::default()));
            let handler = SessionGraphicsHandler {
                shared: Arc::clone(&shared),
            };
            let gfx = if let Some(factory) = self.egfx_h264_decoder_factory.clone() {
                let primary = factory();
                let surface_factory = Box::new(move || Some(factory()));
                GraphicsPipelineClient::new(Box::new(handler), Some(primary))
                    .with_h264_decoder_factory(surface_factory)
            } else {
                GraphicsPipelineClient::new(Box::new(handler), None)
            };
            drdynvc = drdynvc.with_dynamic_channel(gfx);
            egfx = Some(shared);
        }
        connector = connector.with_static_channel(drdynvc);
        let mut clipboard = None;
        if self.config.enable_clipboard {
            let shared = Arc::new(Mutex::new(ClipboardShared::default()));
            let backend = RdpClipboardBackend::new(Arc::clone(&shared));
            connector = connector.with_static_channel(CliprdrClient::new(Box::new(backend)));
            clipboard = Some(shared);
        }
        if let Some(shared) = &audio {
            let handler = RdpAudioHandler::new(Arc::clone(shared));
            connector = connector.with_static_channel(Rdpsnd::new(Box::new(handler)));
        }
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
        let fastpath_input_supported = result
            .input_flags
            .intersects(InputFlags::FASTPATH_INPUT | InputFlags::FASTPATH_INPUT_2);
        let active_stage = ActiveStageBuilder {
            static_channels: result.static_channels,
            user_channel_id: result.user_channel_id,
            io_channel_id: result.io_channel_id,
            message_channel_id: result.message_channel_id,
            share_id: result.share_id,
            compression_type: result.compression_type,
            enable_server_pointer: result.enable_server_pointer,
            pointer_software_rendering: result.pointer_software_rendering,
        }
        .build();
        let image = DecodedImage::new(
            PixelFormat::RgbA32,
            result.desktop_size.width,
            result.desktop_size.height,
        );

        self.negotiated_protocol = Some(info.selected_protocol);
        self.connected = true;
        self.connection_info = Some(info.clone());
        self.framed = Some(framed);
        self.active_stage = Some(active_stage);
        self.image = Some(image);
        self.input = InputDatabase::new();
        self.clipboard = clipboard;
        self.audio = audio;
        self.egfx = egfx;
        self.fastpath_input_supported = fastpath_input_supported;
        self.activation_factory = Some(result.activation_factory);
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

fn monotonic_now() -> MonotonicInstant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let elapsed = EPOCH.get_or_init(Instant::now).elapsed();
    MonotonicInstant::from_millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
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

fn input_operations(event: &InputEvent, width: u16, height: u16) -> Result<Vec<InputOperation>> {
    let mut operations = Vec::new();
    match event {
        InputEvent::PointerMove { x, y } => {
            operations.push(InputOperation::MouseMove(MousePosition {
                x: clamp_axis(*x, width),
                y: clamp_axis(*y, height),
            }));
        }
        InputEvent::PointerButton {
            button,
            pressed,
            x,
            y,
        } => {
            let button = rdp_mouse_button(*button)?;
            operations.push(InputOperation::MouseMove(MousePosition {
                x: clamp_axis(*x, width),
                y: clamp_axis(*y, height),
            }));
            operations.push(if *pressed {
                InputOperation::MouseButtonPressed(button)
            } else {
                InputOperation::MouseButtonReleased(button)
            });
        }
        InputEvent::Scroll { dx, dy } => {
            if *dy != 0 {
                operations.push(InputOperation::WheelRotations(WheelRotations {
                    is_vertical: true,
                    rotation_units: if *dy < 0 { 1 } else { -1 },
                }));
            }
            if *dx != 0 {
                operations.push(InputOperation::WheelRotations(WheelRotations {
                    is_vertical: false,
                    rotation_units: if *dx > 0 { 1 } else { -1 },
                }));
            }
        }
        InputEvent::Key {
            keysym,
            keycode,
            pressed,
        } => {
            operations.push(key_operation(*keysym, *keycode, *pressed)?);
        }
    }
    Ok(operations)
}

fn clamp_axis(value: i32, size: u16) -> u16 {
    let max = if size == 0 {
        u16::MAX
    } else {
        size.saturating_sub(1)
    };
    value.clamp(0, i32::from(max)) as u16
}

fn rdp_mouse_button(button: u8) -> Result<RdpMouseButton> {
    match button {
        0 => Ok(RdpMouseButton::Left),
        1 => Ok(RdpMouseButton::Middle),
        2 => Ok(RdpMouseButton::Right),
        3 => Ok(RdpMouseButton::X1),
        4 => Ok(RdpMouseButton::X2),
        other => Err(CoreError::Protocol(format!(
            "unsupported RDP mouse button: {other}"
        ))),
    }
}

fn key_operation(keysym: u32, keycode: u32, pressed: bool) -> Result<InputOperation> {
    if let Some(scancode) = keysym_to_scancode(keysym) {
        return Ok(if pressed {
            InputOperation::KeyPressed(scancode)
        } else {
            InputOperation::KeyReleased(scancode)
        });
    }
    if let Some(ch) = keysym_to_unicode_char(keysym) {
        return Ok(if pressed {
            InputOperation::UnicodeKeyPressed(ch)
        } else {
            InputOperation::UnicodeKeyReleased(ch)
        });
    }
    if keycode != 0 {
        let raw = u16::try_from(keycode)
            .map_err(|_| CoreError::Protocol(format!("RDP keycode out of range: {keycode}")))?;
        let scancode = Scancode::from_u16(raw);
        return Ok(if pressed {
            InputOperation::KeyPressed(scancode)
        } else {
            InputOperation::KeyReleased(scancode)
        });
    }
    Err(CoreError::Protocol(format!(
        "unsupported RDP keysym: 0x{keysym:08x}"
    )))
}

const F_KEY_SCANCODES: [u8; 12] = [
    0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58,
];

fn keysym_to_scancode(keysym: u32) -> Option<Scancode> {
    let (extended, code) = match keysym {
        0xFF08 => (false, 0x0E),         // BackSpace
        0xFF09 => (false, 0x0F),         // Tab
        0xFF0D => (false, 0x1C),         // Return
        0xFF1B => (false, 0x01),         // Escape
        0xFF63 => (true, 0x52),          // Insert
        0xFFFF => (true, 0x53),          // Delete
        0xFF50 => (true, 0x47),          // Home
        0xFF57 => (true, 0x4F),          // End
        0xFF55 => (true, 0x49),          // Prior / Page_Up
        0xFF56 => (true, 0x51),          // Next / Page_Down
        0xFF51 => (true, 0x4B),          // Left
        0xFF52 => (true, 0x48),          // Up
        0xFF53 => (true, 0x4D),          // Right
        0xFF54 => (true, 0x50),          // Down
        0xFFE1 => (false, 0x2A),         // Shift_L
        0xFFE2 => (false, 0x36),         // Shift_R
        0xFFE3 => (false, 0x1D),         // Control_L
        0xFFE4 => (true, 0x1D),          // Control_R
        0xFFE5 => (false, 0x3A),         // Caps_Lock
        0xFFE7 | 0xFFEB => (true, 0x5B), // Meta_L / Super_L
        0xFFE8 | 0xFFEC => (true, 0x5C), // Meta_R / Super_R
        0xFFE9 => (false, 0x38),         // Alt_L
        0xFFEA => (true, 0x38),          // Alt_R
        0xFF7F => (false, 0x45),         // Num_Lock
        0xFF14 => (false, 0x46),         // Scroll_Lock
        0xFF67 => (true, 0x5D),          // Menu
        0xFF8D => (true, 0x1C),          // KP_Enter
        0xFFAA => (true, 0x37),          // KP_Multiply
        0xFFAB => (true, 0x4E),          // KP_Add
        0xFFAD => (true, 0x4A),          // KP_Subtract
        0xFFAE => (true, 0x53),          // KP_Decimal
        0xFFAF => (true, 0x35),          // KP_Divide
        0xFFB0..=0xFFB9 => {
            let idx = (keysym - 0xFFB0) as usize;
            (
                true,
                [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49][idx],
            )
        }
        0xFFBE..=0xFFC9 => {
            let idx = (keysym - 0xFFBE) as usize;
            (false, F_KEY_SCANCODES[idx])
        }
        0x20..=0x7E => (false, ascii_to_scancode(keysym as u8)?),
        _ => return None,
    };
    Some(Scancode::from_u8(extended, code))
}

fn ascii_to_scancode(byte: u8) -> Option<u8> {
    match byte {
        b'1' => Some(0x02),
        b'2' => Some(0x03),
        b'3' => Some(0x04),
        b'4' => Some(0x05),
        b'5' => Some(0x06),
        b'6' => Some(0x07),
        b'7' => Some(0x08),
        b'8' => Some(0x09),
        b'9' => Some(0x0A),
        b'0' => Some(0x0B),
        b'-' => Some(0x0C),
        b'=' => Some(0x0D),
        b'q' | b'Q' => Some(0x10),
        b'w' | b'W' => Some(0x11),
        b'e' | b'E' => Some(0x12),
        b'r' | b'R' => Some(0x13),
        b't' | b'T' => Some(0x14),
        b'y' | b'Y' => Some(0x15),
        b'u' | b'U' => Some(0x16),
        b'i' | b'I' => Some(0x17),
        b'o' | b'O' => Some(0x18),
        b'p' | b'P' => Some(0x19),
        b'[' => Some(0x1A),
        b']' => Some(0x1B),
        b'a' | b'A' => Some(0x1E),
        b's' | b'S' => Some(0x1F),
        b'd' | b'D' => Some(0x20),
        b'f' | b'F' => Some(0x21),
        b'g' | b'G' => Some(0x22),
        b'h' | b'H' => Some(0x23),
        b'j' | b'J' => Some(0x24),
        b'k' | b'K' => Some(0x25),
        b'l' | b'L' => Some(0x26),
        b';' => Some(0x27),
        b'\'' => Some(0x28),
        b'`' => Some(0x29),
        b'\\' => Some(0x2B),
        b'z' | b'Z' => Some(0x2C),
        b'x' | b'X' => Some(0x2D),
        b'c' | b'C' => Some(0x2E),
        b'v' | b'V' => Some(0x2F),
        b'b' | b'B' => Some(0x30),
        b'n' | b'N' => Some(0x31),
        b'm' | b'M' => Some(0x32),
        b',' => Some(0x33),
        b'.' => Some(0x34),
        b'/' => Some(0x35),
        b' ' => Some(0x39),
        _ => None,
    }
}

fn keysym_to_unicode_char(keysym: u32) -> Option<char> {
    let codepoint = if keysym >= 0x0100_0000 {
        keysym - 0x0100_0000
    } else if (0x20..=0xFF).contains(&keysym) {
        keysym
    } else {
        return None;
    };
    char::from_u32(codepoint).filter(|ch| !ch.is_control())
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
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            assert!(session.resize(0, 1080).await.is_err());
            assert!(session.resize(2560, 1440).await.is_err());
            assert_eq!(session.config().width, 1920);
            assert_eq!(session.config().height, 1080);
        });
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

    #[test]
    fn input_event_mapping_covers_keysyms_unicode_scroll_and_clamp() {
        let ctrl = input_operations(
            &InputEvent::Key {
                keysym: 0xFFE3,
                keycode: 0,
                pressed: true,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(
            matches!(ctrl.as_slice(), [InputOperation::KeyPressed(scan)] if scan.as_u8() == (false, 0x1D))
        );

        let right = input_operations(
            &InputEvent::Key {
                keysym: 0xFF53,
                keycode: 0,
                pressed: false,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(
            matches!(right.as_slice(), [InputOperation::KeyReleased(scan)] if scan.as_u8() == (true, 0x4D))
        );

        let upper_a = input_operations(
            &InputEvent::Key {
                keysym: 0x41,
                keycode: 0,
                pressed: true,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(
            matches!(upper_a.as_slice(), [InputOperation::KeyPressed(scan)] if scan.as_u8() == (false, 0x1E))
        );

        let unicode = input_operations(
            &InputEvent::Key {
                keysym: 0x0100_0000 + 0x4E2D,
                keycode: 0,
                pressed: true,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(matches!(
            unicode.as_slice(),
            [InputOperation::UnicodeKeyPressed('中')]
        ));

        let raw_keycode = input_operations(
            &InputEvent::Key {
                keysym: 0,
                keycode: 0xE04B,
                pressed: false,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(
            matches!(raw_keycode.as_slice(), [InputOperation::KeyReleased(scan)] if scan.as_u8() == (true, 0x4B))
        );
        assert!(input_operations(
            &InputEvent::Key {
                keysym: 0,
                keycode: 0,
                pressed: true,
            },
            1280,
            720,
        )
        .is_err());

        let clamped =
            input_operations(&InputEvent::PointerMove { x: -5, y: 9999 }, 1280, 720).unwrap();
        assert!(matches!(
            clamped.as_slice(),
            [InputOperation::MouseMove(MousePosition { x: 0, y: 719 })]
        ));

        let wheel_up = input_operations(&InputEvent::Scroll { dx: 0, dy: -2 }, 1280, 720).unwrap();
        assert!(matches!(
            wheel_up.as_slice(),
            [InputOperation::WheelRotations(WheelRotations {
                is_vertical: true,
                rotation_units: 1,
            })]
        ));
        let wheel_right =
            input_operations(&InputEvent::Scroll { dx: 2, dy: 0 }, 1280, 720).unwrap();
        assert!(matches!(
            wheel_right.as_slice(),
            [InputOperation::WheelRotations(WheelRotations {
                is_vertical: false,
                rotation_units: 1,
            })]
        ));

        let button = input_operations(
            &InputEvent::PointerButton {
                button: 2,
                pressed: true,
                x: 10,
                y: 20,
            },
            1280,
            720,
        )
        .unwrap();
        assert!(matches!(
            button.as_slice(),
            [
                InputOperation::MouseMove(MousePosition { x: 10, y: 20 }),
                InputOperation::MouseButtonPressed(RdpMouseButton::Right),
            ]
        ));
    }
}
