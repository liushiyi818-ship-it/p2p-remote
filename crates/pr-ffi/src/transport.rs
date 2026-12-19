//! 真实协议传输驱动：每个 RDP/VNC 会话在独立线程的 Tokio 运行时中执行连接、
//! 事件循环、输入转发、动态分辨率与关闭流程，并把状态变化写回 `SessionManager`。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pr_core::{CoreError, InputEvent, SessionEvent};
use pr_rdp::{
    probe_rdp_server_certificate, RdpConfig, RdpConnectProgress, RdpEndReason, RdpSession,
    RdpSessionEvent,
};
use pr_vnc::{
    encode_client_cut_text, encode_framebuffer_update_request, encode_input_event,
    probe_vencrypt_tls_certificate, RsaAesServerKey, VncAuthConfig, VncConfig, VncEvent,
    VncTcpClient, VncTlsConfig,
};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{FfiConnectConfig, ManagerState};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// 帧发布节拍：约 60Hz，与安卓屏幕刷新对齐，避免和 UI 轮询错拍产生周期性掉帧。
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[flutter_rust_bridge::frb(ignore)]
pub(crate) enum SessionCommand {
    Input(InputEvent),
    Resize { width: u16, height: u16 },
    ClipboardText(String),
    Close,
}

#[derive(Debug)]
#[flutter_rust_bridge::frb(opaque)]
pub(crate) struct SessionControl(mpsc::UnboundedSender<SessionCommand>);

impl SessionControl {
    pub(crate) fn new(sender: mpsc::UnboundedSender<SessionCommand>) -> Self {
        Self(sender)
    }

    pub(crate) fn send(&self, command: SessionCommand) {
        let _ = self.0.send(command);
    }
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn clamp_dimension(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn push_event(inner: &Arc<Mutex<ManagerState>>, id: u64, event: SessionEvent) {
    update_record(inner, id, |rec| rec.events.push(event));
}

/// 大帧发布最小间隔：整屏/半屏以上区域的高频更新（如视频播放）限制到约 30fps，
/// 小区域交互更新仍保持 60fps。
const LARGE_FRAME_MIN_INTERVAL: Duration = Duration::from_millis(24);
const LARGE_FRAME_MIN_PIXELS: usize = 1280 * 720;

/// 帧缓冲增量发送器：首帧或尺寸变化发送全帧，其余仅发送变化矩形。
/// 同一个会话最多只保留一个未被 UI 取走的帧事件：UI 消费较慢时本次发布直接跳过，
/// 由调用方保留脏区并在后续拍基于最新帧缓冲重新差分，避免事件队列堆积和大帧回退。
#[flutter_rust_bridge::frb(ignore)]
#[derive(Debug, Default)]
struct FrameEmitter {
    previous: Option<FrameState>,
    last_emit: Option<Instant>,
}

#[flutter_rust_bridge::frb(ignore)]
#[derive(Debug)]
struct FrameState {
    width: u16,
    height: u16,
    rgba: Vec<u8>,
}

impl FrameEmitter {
    fn emit(
        &mut self,
        inner: &Arc<Mutex<ManagerState>>,
        id: u64,
        width: u16,
        height: u16,
        rgba: &[u8],
    ) -> bool {
        self.emit_within(inner, id, width, height, rgba, None)
    }

    /// `bounds` 为本次允许扫描的脏矩形 `(min_x, min_y, max_x, max_y)`（右/下为开区间），
    /// `None` 表示扫描整帧。仅用于缩小差分范围，帧缓冲内容仍以实际像素比较为准。
    ///
    /// 返回 `true` 表示当前帧缓冲已与发送端状态同步（已发送增量或像素没有变化，
    /// 调用方可清除脏区）；返回 `false` 表示上一帧事件尚未被消费、本次大帧被节流
    /// 或帧数据无效，调用方应保留脏区并在后续拍重试。
    fn emit_within(
        &mut self,
        inner: &Arc<Mutex<ManagerState>>,
        id: u64,
        width: u16,
        height: u16,
        rgba: &[u8],
        bounds: Option<(usize, usize, usize, usize)>,
    ) -> bool {
        let expected = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return false;
        }
        if has_pending_frame_event(inner, id)
            || self.should_throttle(width, height, bounds)
        {
            return false;
        }
        let same_dimensions = self
            .previous
            .as_ref()
            .is_some_and(|prev| prev.width == width && prev.height == height);
        if !same_dimensions {
            push_full_frame(inner, id, width, height, rgba);
            self.previous = Some(FrameState {
                width,
                height,
                rgba: rgba.to_vec(),
            });
            self.last_emit = Some(Instant::now());
            return true;
        }
        let previous = self.previous.as_mut().expect("dimensions checked");
        let Some(rect) = diff_patch_rect(&previous.rgba, rgba, width, height, bounds) else {
            return true;
        };
        let patch = capture_patch(&mut previous.rgba, rgba, width, rect);
        let (x, y, patch_width, patch_height) = rect;
        push_event(
            inner,
            id,
            SessionEvent::FramePatch {
                x: x as u32,
                y: y as u32,
                width: patch_width as u32,
                height: patch_height as u32,
                rgba: patch,
            },
        );
        self.last_emit = Some(Instant::now());
        true
    }

    fn should_throttle(
        &self,
        width: u16,
        height: u16,
        bounds: Option<(usize, usize, usize, usize)>,
    ) -> bool {
        let Some(last) = self.last_emit else {
            return false;
        };
        let width = usize::from(width);
        let height = usize::from(height);
        let total = width.saturating_mul(height);
        if total < LARGE_FRAME_MIN_PIXELS {
            return false;
        }
        let area = match bounds {
            Some((x0, y0, x1, y1)) => {
                let x0 = x0.min(width);
                let y0 = y0.min(height);
                let x1 = x1.min(width);
                let y1 = y1.min(height);
                x1.saturating_sub(x0).saturating_mul(y1.saturating_sub(y0))
            }
            None => total,
        };
        if area.saturating_mul(2) < total {
            return false;
        }
        last.elapsed() < LARGE_FRAME_MIN_INTERVAL
    }
}

fn has_pending_frame_event(inner: &Arc<Mutex<ManagerState>>, id: u64) -> bool {
    let guard = inner.lock().expect("session manager poisoned");
    guard.sessions.get(&id).is_some_and(|rec| {
        rec.events.iter().any(|event| {
            matches!(
                event,
                SessionEvent::Frame { .. } | SessionEvent::FramePatch { .. }
            )
        })
    })
}

fn push_full_frame(
    inner: &Arc<Mutex<ManagerState>>,
    id: u64,
    width: u16,
    height: u16,
    rgba: &[u8],
) {
    push_event(
        inner,
        id,
        SessionEvent::Frame {
            width: u32::from(width),
            height: u32::from(height),
            rgba: rgba.to_vec(),
        },
    );
}

fn diff_patch_rect(
    previous: &[u8],
    current: &[u8],
    width: u16,
    height: u16,
    bounds: Option<(usize, usize, usize, usize)>,
) -> Option<(usize, usize, usize, usize)> {
    let width = usize::from(width);
    let height = usize::from(height);
    let row_bytes = width.checked_mul(4)?;
    if previous.len() != row_bytes * height || current.len() != row_bytes * height {
        return None;
    }
    let (scan_x0, scan_y0, scan_x1, scan_y1) = match bounds {
        Some((x0, y0, x1, y1)) => (x0.min(width), y0.min(height), x1.min(width), y1.min(height)),
        None => (0, 0, width, height),
    };
    if scan_x0 >= scan_x1 || scan_y0 >= scan_y1 {
        return None;
    }
    let mut min_x = width;
    let mut max_x = 0;
    let mut min_y = height;
    let mut max_y = 0;
    for y in scan_y0..scan_y1 {
        let start = y * row_bytes;
        let prev_row = &previous[start..start + row_bytes];
        let cur_row = &current[start..start + row_bytes];
        let x_start = scan_x0 * 4;
        let x_end = scan_x1 * 4;
        if prev_row[x_start..x_end] == cur_row[x_start..x_end] {
            continue;
        }
        let mut first_x = scan_x0;
        while first_x < scan_x1
            && prev_row[first_x * 4..first_x * 4 + 4] == cur_row[first_x * 4..first_x * 4 + 4]
        {
            first_x += 1;
        }
        let mut last_x = scan_x1;
        while last_x > first_x
            && prev_row[(last_x - 1) * 4..last_x * 4] == cur_row[(last_x - 1) * 4..last_x * 4]
        {
            last_x -= 1;
        }
        min_x = min_x.min(first_x);
        max_x = max_x.max(last_x);
        min_y = min_y.min(y);
        max_y = max_y.max(y + 1);
    }
    if min_x >= max_x || min_y >= max_y {
        None
    } else {
        Some((min_x, min_y, max_x - min_x, max_y - min_y))
    }
}

/// 从当前帧提取脏矩形补丁，同时把同一区域同步进 `previous`（一次遍历完成拷贝）。
fn capture_patch(
    previous: &mut [u8],
    current: &[u8],
    width: u16,
    rect: (usize, usize, usize, usize),
) -> Vec<u8> {
    let width = usize::from(width);
    let (x, y, patch_width, patch_height) = rect;
    let row_bytes = width * 4;
    let patch_row_bytes = patch_width * 4;
    if x == 0 && patch_width == width {
        let start = y * row_bytes;
        let len = patch_row_bytes * patch_height;
        let patch = current[start..start + len].to_vec();
        previous[start..start + len].copy_from_slice(&patch);
        return patch;
    }
    let mut patch = Vec::with_capacity(patch_row_bytes * patch_height);
    for row in y..y + patch_height {
        let start = row * row_bytes + x * 4;
        let slice = &current[start..start + patch_row_bytes];
        patch.extend_from_slice(slice);
        previous[start..start + patch_row_bytes].copy_from_slice(slice);
    }
    patch
}

/// 待发送音频 PCM 事件上限（事件数与累计 PCM 字节数双阈值）；
/// 超出时丢弃最早的 PCM 事件，保留音量/关闭等控制事件。
/// 同一采样格式的连续 PCM 追加到队尾尚未消费的事件，减少跨 FFI 事件数量。
const MAX_PENDING_AUDIO_PCM_EVENTS: usize = 128;
const MAX_PENDING_AUDIO_PCM_BYTES: usize = 512 * 1024;

fn push_audio_pcm(
    inner: &Arc<Mutex<ManagerState>>,
    id: u64,
    sample_rate: u32,
    channels: u16,
    timestamp: u32,
    pcm: Vec<i16>,
) {
    let incoming_bytes = pcm.len().saturating_mul(std::mem::size_of::<i16>());
    if incoming_bytes > MAX_PENDING_AUDIO_PCM_BYTES {
        return;
    }
    update_record(inner, id, |rec| {
        if let Some(SessionEvent::AudioPcm {
            sample_rate: tail_rate,
            channels: tail_channels,
            pcm: tail_pcm,
            ..
        }) = rec.events.last_mut()
        {
            let merged_bytes = tail_pcm
                .len()
                .saturating_add(pcm.len())
                .saturating_mul(std::mem::size_of::<i16>());
            if *tail_rate == sample_rate
                && *tail_channels == channels
                && merged_bytes <= MAX_PENDING_AUDIO_PCM_BYTES
            {
                tail_pcm.extend_from_slice(&pcm);
                return;
            }
        }
        let mut pending_count = 0usize;
        let mut pending_bytes = 0usize;
        for event in &rec.events {
            if let SessionEvent::AudioPcm { pcm, .. } = event {
                pending_count += 1;
                pending_bytes = pending_bytes
                    .saturating_add(pcm.len().saturating_mul(std::mem::size_of::<i16>()));
            }
        }
        let mut drop_oldest = 0usize;
        let mut result_count = pending_count + 1;
        let mut result_bytes = pending_bytes.saturating_add(incoming_bytes);
        for event in &rec.events {
            if result_count <= MAX_PENDING_AUDIO_PCM_EVENTS
                && result_bytes <= MAX_PENDING_AUDIO_PCM_BYTES
            {
                break;
            }
            if let SessionEvent::AudioPcm { pcm, .. } = event {
                drop_oldest += 1;
                result_count -= 1;
                result_bytes = result_bytes
                    .saturating_sub(pcm.len().saturating_mul(std::mem::size_of::<i16>()));
            }
        }
        if drop_oldest > 0 {
            let mut remaining = drop_oldest;
            rec.events.retain(|event| {
                if remaining > 0 && matches!(event, SessionEvent::AudioPcm { .. }) {
                    remaining -= 1;
                    false
                } else {
                    true
                }
            });
        }
        rec.events.push(SessionEvent::AudioPcm {
            sample_rate,
            channels,
            timestamp,
            pcm,
        });
    });
}

fn update_record(
    inner: &Arc<Mutex<ManagerState>>,
    id: u64,
    update: impl FnOnce(&mut crate::SessionRecord),
) {
    let mut guard = inner.lock().expect("session manager poisoned");
    if let Some(rec) = guard.sessions.get_mut(&id) {
        update(rec);
    }
}

fn mark_connected(inner: &Arc<Mutex<ManagerState>>, id: u64, width: u16, height: u16) {
    let width = u32::from(width.max(1));
    let height = u32::from(height.max(1));
    update_record(inner, id, |rec| {
        rec.config.width = width;
        rec.config.height = height;
        rec.connected = true;
        rec.events.push(SessionEvent::Connected { width, height });
    });
}

fn mark_disconnected(inner: &Arc<Mutex<ManagerState>>, id: u64, reason: impl Into<String>) {
    let reason = reason.into();
    update_record(inner, id, |rec| {
        rec.connected = false;
        rec.events.push(SessionEvent::Disconnected { reason });
    });
}

fn update_desktop_size(inner: &Arc<Mutex<ManagerState>>, id: u64, width: u16, height: u16) {
    let width = u32::from(width.max(1));
    let height = u32::from(height.max(1));
    update_record(inner, id, |rec| {
        rec.config.width = width;
        rec.config.height = height;
    });
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn spawn_session(
    inner: Arc<Mutex<ManagerState>>,
    id: u64,
    config: FfiConnectConfig,
    password: Option<String>,
    commands: UnboundedReceiver<SessionCommand>,
) {
    let thread_inner = Arc::clone(&inner);
    let spawned = std::thread::Builder::new()
        .name(format!("pr-session-{id}"))
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    mark_disconnected(
                        &thread_inner,
                        id,
                        format!("failed to start session runtime: {err}"),
                    );
                    return;
                }
            };
            let local = tokio::task::LocalSet::new();
            local.block_on(
                &runtime,
                run_session(Arc::clone(&thread_inner), id, config, password, commands),
            );
        });
    if let Err(err) = spawned {
        mark_disconnected(&inner, id, format!("failed to spawn session thread: {err}"));
    }
}

async fn run_session(
    inner: Arc<Mutex<ManagerState>>,
    id: u64,
    config: FfiConnectConfig,
    password: Option<String>,
    commands: UnboundedReceiver<SessionCommand>,
) {
    match config.protocol {
        pr_core::ProtocolKind::Rdp => run_rdp(inner, id, config, password, commands).await,
        pr_core::ProtocolKind::Vnc => run_vnc(inner, id, config, password, commands).await,
        pr_core::ProtocolKind::AppleScreenSharing | pr_core::ProtocolKind::Ssh => {
            mark_disconnected(
                &inner,
                id,
                "protocol is not driven by the live SessionManager transport",
            );
        }
    }
}

fn resolve_secret(explicit: Option<String>, env_keys: &[&str]) -> Option<String> {
    if explicit.is_some() {
        return explicit;
    }
    env_keys
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
}

fn resolve_pin_env(env_keys: &[&str]) -> Result<Option<String>, String> {
    let raw = env_keys.iter().find_map(|key| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    });
    match raw {
        Some(value) => Ok(Some(hex::normalize_sha256(&value)?)),
        None => Ok(None),
    }
}

async fn resolve_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    let lookup = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((host, port))).await;
    match lookup {
        Ok(Ok(mut addrs)) => addrs
            .next()
            .ok_or_else(|| format!("no address resolved for {host}:{port}")),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err(format!("DNS lookup for {host} timed out")),
    }
}

async fn run_rdp(
    inner: Arc<Mutex<ManagerState>>,
    id: u64,
    config: FfiConnectConfig,
    password: Option<String>,
    mut commands: UnboundedReceiver<SessionCommand>,
) {
    let username = config
        .username
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "user".to_owned());
    let mut rdp = RdpConfig::win11_default(&config.host, username);
    rdp.port = config.port;
    rdp.width = if config.width == 0 {
        1920
    } else {
        clamp_dimension(config.width)
    };
    rdp.height = if config.height == 0 {
        1080
    } else {
        clamp_dimension(config.height)
    };
    rdp.tls_cert_sha256_pins = config.tls_cert_sha256_pins.clone();
    let pins_empty = rdp.tls_cert_sha256_pins.is_empty();

    let password =
        resolve_secret(password, &["PR_RDP_PASSWORD", "RDP_PASSWORD"]).unwrap_or_default();
    let progress_inner = Arc::clone(&inner);
    let mut session = RdpSession::new(rdp).with_progress_callback(move |progress| {
        if matches!(progress, RdpConnectProgress::Login { .. }) {
            push_event(&progress_inner, id, SessionEvent::Authenticating);
        }
    });

    let connected = session
        .connect_with_timeout(&password, CONNECT_TIMEOUT)
        .await;
    drop(password);
    if connected.is_err()
        && pins_empty
        && matches!(session.last_end_reason(), Some(RdpEndReason::Tls))
    {
        if let Ok(probed) =
            probe_rdp_server_certificate(&config.host, config.port, CONNECT_TIMEOUT).await
        {
            let fingerprint = probed.identity.sha256.clone();
            push_event(
                &inner,
                id,
                SessionEvent::HostCertificate {
                    certificate_der: probed.certificate_der,
                    fingerprint_sha256: fingerprint.clone(),
                },
            );
            mark_disconnected(
                &inner,
                id,
                format!(
                    "RDP server certificate is not trusted; confirm host fingerprint {fingerprint} to continue"
                ),
            );
            return;
        }
    }
    match connected {
        Ok(info) => {
            let (width, height) = session
                .framebuffer_dimensions()
                .unwrap_or((info.desktop_width, info.desktop_height));
            mark_connected(&inner, id, width, height);
        }
        Err(err) => {
            mark_disconnected(
                &inner,
                id,
                format!(
                    "RDP connection to {}:{} failed: {err}",
                    config.host, config.port
                ),
            );
            return;
        }
    }

    let mut frame_dirty = false;
    // 自上次发布以来 GraphicsUpdate 区域的并集（右/下为开区间）；None 表示需要整帧扫描。
    let mut dirty_bounds: Option<(usize, usize, usize, usize)> = None;
    let mut frame_emitter = FrameEmitter::default();
    let mut frame_tick = tokio::time::interval(FRAME_INTERVAL);
    frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    frame_tick.tick().await;

    loop {
        tokio::select! {
            result = session.next_events() => {
                match result {
                    Ok(events) => {
                        let mut terminated = None;
                        for event in events {
                            match event {
                                RdpSessionEvent::ClipboardText { text } => {
                                    push_event(&inner, id, SessionEvent::ClipboardText(text));
                                }
                                RdpSessionEvent::DesktopResized { width, height } => {
                                    update_desktop_size(&inner, id, width, height);
                                    frame_dirty = true;
                                    dirty_bounds = None;
                                }
                                RdpSessionEvent::GraphicsUpdate { region } => {
                                    frame_dirty = true;
                                    let rect = (
                                        usize::from(region.left),
                                        usize::from(region.top),
                                        usize::from(region.right) + 1,
                                        usize::from(region.bottom) + 1,
                                    );
                                    dirty_bounds = Some(match dirty_bounds {
                                        Some(prev) => (
                                            prev.0.min(rect.0),
                                            prev.1.min(rect.1),
                                            prev.2.max(rect.2),
                                            prev.3.max(rect.3),
                                        ),
                                        None => rect,
                                    });
                                }
                                RdpSessionEvent::EgfxFrameComplete { .. } => {
                                    // 像素更新会伴随 GraphicsUpdate；仅在没有待处理脏区时
                                    // 作为兜底，避免帧完成事件单独触发整帧无谓差分。
                                    if dirty_bounds.is_some() {
                                        frame_dirty = true;
                                    }
                                }
                                RdpSessionEvent::AudioPcm {
                                    sample_rate,
                                    channels,
                                    timestamp,
                                    pcm,
                                } => {
                                    push_audio_pcm(
                                        &inner,
                                        id,
                                        sample_rate,
                                        channels,
                                        timestamp,
                                        pcm,
                                    );
                                }
                                RdpSessionEvent::AudioVolume { left, right } => {
                                    push_event(
                                        &inner,
                                        id,
                                        SessionEvent::AudioVolume { left, right },
                                    );
                                }
                                RdpSessionEvent::AudioPitch { pitch } => {
                                    push_event(&inner, id, SessionEvent::AudioPitch { pitch });
                                }
                                RdpSessionEvent::AudioClose => {
                                    push_event(&inner, id, SessionEvent::AudioClose);
                                }
                                RdpSessionEvent::PointerDefault => {
                                    push_event(&inner, id, SessionEvent::PointerDefault);
                                }
                                RdpSessionEvent::PointerHidden => {
                                    push_event(&inner, id, SessionEvent::PointerHidden);
                                }
                                RdpSessionEvent::PointerPosition { x, y } => {
                                    push_event(
                                        &inner,
                                        id,
                                        SessionEvent::PointerPosition { x, y },
                                    );
                                }
                                RdpSessionEvent::PointerBitmap {
                                    width,
                                    height,
                                    hotspot_x,
                                    hotspot_y,
                                    rgba,
                                } => {
                                    push_event(
                                        &inner,
                                        id,
                                        SessionEvent::PointerBitmap {
                                            width,
                                            height,
                                            hotspot_x,
                                            hotspot_y,
                                            rgba,
                                        },
                                    );
                                }
                                RdpSessionEvent::Terminate(reason) => {
                                    terminated = Some(reason);
                                }
                                _ => {}
                            }
                        }
                        if let Some(reason) = terminated {
                            let reason = if reason.trim().is_empty() {
                                "RDP session terminated".to_owned()
                            } else {
                                reason
                            };
                            mark_disconnected(&inner, id, reason);
                            break;
                        }
                    }
                    Err(err) => {
                        mark_disconnected(&inner, id, format!("RDP session ended: {err}"));
                        break;
                    }
                }
            }
            _ = frame_tick.tick() => {
                if frame_dirty {
                    if let (Some((width, height)), Some(rgba)) =
                        (session.framebuffer_dimensions(), session.framebuffer())
                    {
                        if frame_emitter
                            .emit_within(&inner, id, width, height, rgba, dirty_bounds)
                        {
                            frame_dirty = false;
                            dirty_bounds = None;
                        }
                    } else {
                        frame_dirty = false;
                        dirty_bounds = None;
                    }
                }
            }
            command = commands.recv() => {
                match command {
                    Some(SessionCommand::Input(event)) => {
                        let _ = session.send_input(&event).await;
                    }
                    Some(SessionCommand::Resize { width, height }) => {
                        let _ = session.resize(width, height).await;
                    }
                    Some(SessionCommand::ClipboardText(text)) => {
                        let _ = session.set_local_clipboard_text(text).await;
                    }
                    Some(SessionCommand::Close) | None => {
                        if session.is_connected() {
                            let _ = session.release_all_input().await;
                        }
                        break;
                    }
                }
            }
        }
    }
}

type ProbedRsaHostKey = (Vec<u8>, String);

enum VncDriverEvent {
    Clipboard(String),
    Resized { width: u16, height: u16 },
    Closed(Option<String>),
}

enum ReaderStep {
    Message(pr_core::Result<Option<VncEvent>>),
    Tick,
}

async fn run_vnc(
    inner: Arc<Mutex<ManagerState>>,
    id: u64,
    config: FfiConnectConfig,
    password: Option<String>,
    mut commands: UnboundedReceiver<SessionCommand>,
) {
    let mut vnc = VncConfig::lan_default(&config.host);
    vnc.port = config.port;

    let mut tls_pins = Vec::with_capacity(config.tls_cert_sha256_pins.len());
    for raw in &config.tls_cert_sha256_pins {
        match hex::parse_sha256(raw) {
            Ok(pin) => tls_pins.push(pin),
            Err(message) => {
                mark_disconnected(
                    &inner,
                    id,
                    format!("invalid VNC TLS certificate pin: {message}"),
                );
                return;
            }
        }
    }

    let mut auth = match resolve_secret(password, &["PR_VNC_PASSWORD", "VNC_PASSWORD"]) {
        Some(password) => VncAuthConfig::password(password),
        None => VncAuthConfig::no_credentials(),
    };
    if !tls_pins.is_empty() {
        auth = auth.with_tls(VncTlsConfig::pinned_sha256(tls_pins.clone()));
    }

    let rsa_pin = match resolve_pin_env(&["PR_VNC_RSA_HOST_KEY_SHA256", "VNC_RSA_HOST_KEY_SHA256"])
    {
        Ok(pin) => pin,
        Err(message) => {
            mark_disconnected(
                &inner,
                id,
                format!("invalid VNC RSA host key pin: {message}"),
            );
            return;
        }
    };
    let mut pin_candidates: Vec<String> = tls_pins.iter().map(|pin| hex::hex_bytes(pin)).collect();
    if let Some(pin) = rsa_pin {
        if !pin_candidates
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&pin))
        {
            pin_candidates.push(pin);
        }
    }

    let addr = match resolve_addr(&config.host, config.port).await {
        Ok(addr) => addr,
        Err(err) => {
            mark_disconnected(
                &inner,
                id,
                format!(
                    "VNC connection to {}:{} failed: {err}",
                    config.host, config.port
                ),
            );
            return;
        }
    };
    let probed_rsa: Arc<Mutex<Option<ProbedRsaHostKey>>> = Arc::new(Mutex::new(None));
    let rsa_candidates = pin_candidates.clone();
    let probed_rsa_cb = Arc::clone(&probed_rsa);
    let verify_rsa = move |key: &RsaAesServerKey| -> pr_core::Result<()> {
        let actual = key.fingerprint_sha256_hex();
        if let Ok(mut guard) = probed_rsa_cb.lock() {
            *guard = Some((key.key_bytes(), actual.clone()));
        }
        if rsa_candidates.is_empty() {
            return Err(CoreError::Auth(format!(
                "VNC RSA-AES host key is not trusted; confirm host fingerprint {actual}"
            )));
        }
        if rsa_candidates
            .iter()
            .any(|expected| expected.eq_ignore_ascii_case(&actual))
        {
            Ok(())
        } else {
            Err(CoreError::Auth(format!(
                "VNC RSA-AES host key fingerprint mismatch: pinned {}, server {actual}",
                rsa_candidates.join(", ")
            )))
        }
    };

    let client = match VncTcpClient::connect_with_timeout(
        addr,
        vnc,
        &auth,
        verify_rsa,
        CONNECT_TIMEOUT,
    )
    .await
    {
        Ok(client) => client,
        Err(err) => {
            if pin_candidates.is_empty() {
                let probed = probed_rsa.lock().ok().and_then(|guard| guard.clone());
                if let Some((key_bytes, fingerprint)) = probed {
                    push_event(
                        &inner,
                        id,
                        SessionEvent::HostCertificate {
                            certificate_der: key_bytes,
                            fingerprint_sha256: fingerprint.clone(),
                        },
                    );
                    mark_disconnected(
                            &inner,
                            id,
                            format!(
                                "VNC RSA-AES host key is not trusted; confirm host fingerprint {fingerprint} to continue"
                            ),
                        );
                    return;
                }
                let tls_trust_failed = matches!(
                    &err,
                    CoreError::Auth(message)
                        if message.contains("VeNCrypt TLS handshake failed")
                            || message.contains("no trusted system root certificates")
                );
                if tls_trust_failed {
                    if let Ok(probed) =
                        probe_vencrypt_tls_certificate(&config.host, config.port, CONNECT_TIMEOUT)
                            .await
                    {
                        let fingerprint = probed.fingerprint_sha256;
                        push_event(
                            &inner,
                            id,
                            SessionEvent::HostCertificate {
                                certificate_der: probed.certificate_der,
                                fingerprint_sha256: fingerprint.clone(),
                            },
                        );
                        mark_disconnected(
                                &inner,
                                id,
                                format!(
                                    "VNC TLS certificate is not trusted; confirm host fingerprint {fingerprint} to continue"
                                ),
                            );
                        return;
                    }
                }
            }
            mark_disconnected(
                &inner,
                id,
                format!(
                    "VNC connection to {}:{} failed: {err}",
                    config.host, config.port
                ),
            );
            return;
        }
    };
    drop(auth);

    let (width, height) = {
        let framebuffer = client.framebuffer();
        (framebuffer.width(), framebuffer.height())
    };
    mark_connected(&inner, id, width, height);

    let (mut session, transport) = client.into_parts();
    let (mut reader, mut writer) = tokio::io::split(transport);
    let (write_tx, mut write_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<VncDriverEvent>();

    let writer_events = event_tx.clone();
    let writer_task = tokio::task::spawn_local(async move {
        while let Some(bytes) = write_rx.recv().await {
            if let Err(err) = writer.write_all(&bytes).await {
                let _ = writer_events.send(VncDriverEvent::Closed(Some(format!(
                    "VNC write failed: {err}"
                ))));
                return;
            }
            if let Err(err) = writer.flush().await {
                let _ = writer_events.send(VncDriverEvent::Closed(Some(format!(
                    "VNC flush failed: {err}"
                ))));
                return;
            }
        }
    });

    let reader_events = event_tx.clone();
    let reader_inner = Arc::clone(&inner);
    let update_tx = write_tx.clone();
    let reader_task = tokio::task::spawn_local(async move {
        let mut frame_pending = false;
        let mut frame_emitter = FrameEmitter::default();
        let mut last_frame_emit: Option<Instant> = None;
        loop {
            if frame_pending {
                let due = last_frame_emit
                    .map(|last| last.elapsed() >= FRAME_INTERVAL)
                    .unwrap_or(true);
                if due {
                    if let Some(fb) = session.framebuffer() {
                        let (width, height) = (fb.width(), fb.height());
                        if frame_emitter
                            .emit(&reader_inner, id, width, height, fb.as_bytes())
                        {
                            frame_pending = false;
                        }
                        last_frame_emit = Some(Instant::now());
                    } else {
                        frame_pending = false;
                    }
                }
            }
            let sleep_for = if frame_pending {
                last_frame_emit
                    .map(|last| FRAME_INTERVAL.saturating_sub(last.elapsed()))
                    .unwrap_or(Duration::ZERO)
            } else {
                Duration::from_secs(3600)
            };
            let step = tokio::select! {
                result = session.read_server_message(&mut reader) => ReaderStep::Message(result),
                _ = tokio::time::sleep(sleep_for) => ReaderStep::Tick,
            };
            match step {
                ReaderStep::Tick => {}
                ReaderStep::Message(Ok(Some(event))) => {
                    let resized = event.contains_desktop_size();
                    let framebuffer_update = event.is_framebuffer_update();
                    match event {
                        VncEvent::ClipboardText(text) => {
                            if reader_events.send(VncDriverEvent::Clipboard(text)).is_err() {
                                break;
                            }
                        }
                        VncEvent::FramebufferUpdated { .. } => {
                            if resized {
                                if let Some(fb) = session.framebuffer() {
                                    if reader_events
                                        .send(VncDriverEvent::Resized {
                                            width: fb.width(),
                                            height: fb.height(),
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                            }
                        }
                        VncEvent::Bell => {}
                    }
                    if framebuffer_update {
                        frame_pending = true;
                        if let Some(fb) = session.framebuffer() {
                            let request = encode_framebuffer_update_request(
                                !resized,
                                0,
                                0,
                                fb.width(),
                                fb.height(),
                            );
                            if update_tx.send(request.to_vec()).is_err() {
                                break;
                            }
                        }
                    }
                }
                ReaderStep::Message(Ok(None)) => {
                    let _ = reader_events.send(VncDriverEvent::Closed(None));
                    break;
                }
                ReaderStep::Message(Err(err)) => {
                    let _ = reader_events.send(VncDriverEvent::Closed(Some(format!(
                        "VNC session ended: {err}"
                    ))));
                    break;
                }
            }
        }
    });
    drop(event_tx);

    loop {
        tokio::select! {
            command = commands.recv() => {
                match command {
                    Some(SessionCommand::Input(event)) => {
                        let _ = write_tx.send(encode_input_event(&event));
                    }
                    Some(SessionCommand::Resize { .. }) => {}
                    Some(SessionCommand::ClipboardText(text)) => {
                        let _ = write_tx.send(encode_client_cut_text(&text));
                    }
                    Some(SessionCommand::Close) | None => break,
                }
            }
            event = event_rx.recv() => {
                match event {
                    Some(VncDriverEvent::Clipboard(text)) => {
                        push_event(&inner, id, SessionEvent::ClipboardText(text));
                    }
                    Some(VncDriverEvent::Resized { width, height }) => {
                        update_desktop_size(&inner, id, width, height);
                    }
                    Some(VncDriverEvent::Closed(reason)) => {
                        mark_disconnected(
                            &inner,
                            id,
                            reason.unwrap_or_else(|| "VNC server closed connection".to_owned()),
                        );
                        break;
                    }
                    None => {
                        mark_disconnected(&inner, id, "VNC session ended");
                        break;
                    }
                }
            }
        }
    }

    reader_task.abort();
    writer_task.abort();
}

mod hex {
    pub(super) fn normalize_sha256(raw: &str) -> Result<String, String> {
        Ok(hex_bytes(&parse_sha256(raw)?))
    }

    pub(super) fn parse_sha256(raw: &str) -> Result<[u8; 32], String> {
        let cleaned: String = raw
            .chars()
            .filter(|ch| *ch != ':' && *ch != '-' && !ch.is_whitespace())
            .collect();
        if cleaned.len() != 64 {
            return Err(format!("expected 64 hex characters, got {}", cleaned.len()));
        }
        let mut out = [0u8; 32];
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&cleaned[index * 2..index * 2 + 2], 16)
                .map_err(|_| "invalid hex digit".to_owned())?;
        }
        Ok(out)
    }

    pub(super) fn hex_bytes(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExternalTextureHandle, SessionRecord};
    use pr_core::ProtocolKind;

    fn test_state() -> (Arc<Mutex<ManagerState>>, u64) {
        let inner = Arc::new(Mutex::new(ManagerState::default()));
        let id = 1;
        let rec = SessionRecord {
            config: FfiConnectConfig {
                host: "127.0.0.1".into(),
                port: 5900,
                username: None,
                protocol: ProtocolKind::Vnc,
                h264_only: true,
                width: 4,
                height: 2,
                refresh_hz: 30,
                tls_cert_sha256_pins: Vec::new(),
            },
            texture: ExternalTextureHandle::Unassigned,
            connected: true,
            events: Vec::new(),
            last_input_count: 0,
            control: None,
        };
        inner.lock().unwrap().sessions.insert(id, rec);
        (inner, id)
    }

    fn drain(inner: &Arc<Mutex<ManagerState>>, id: u64) -> Vec<SessionEvent> {
        let mut guard = inner.lock().unwrap();
        std::mem::take(&mut guard.sessions.get_mut(&id).unwrap().events)
    }

    fn set_pixel(rgba: &mut [u8], width: u16, x: u16, y: u16, value: [u8; 4]) {
        let idx = (usize::from(y) * usize::from(width) + usize::from(x)) * 4;
        rgba[idx..idx + 4].copy_from_slice(&value);
    }

    #[test]
    fn frame_emitter_sends_full_frame_then_minimal_patches() {
        let (inner, id) = test_state();
        let mut emitter = FrameEmitter::default();
        let mut frame = vec![0u8; 4 * 2 * 4];
        set_pixel(&mut frame, 4, 0, 0, [1, 2, 3, 4]);

        emitter.emit(&inner, id, 4, 2, &frame);
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::Frame {
                width: 4,
                height: 2,
                rgba: frame.clone(),
            }]
        );

        emitter.emit(&inner, id, 4, 2, &frame);
        assert!(drain(&inner, id).is_empty());

        set_pixel(&mut frame, 4, 2, 1, [9, 8, 7, 6]);
        emitter.emit(&inner, id, 4, 2, &frame);
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::FramePatch {
                x: 2,
                y: 1,
                width: 1,
                height: 1,
                rgba: vec![9, 8, 7, 6],
            }]
        );

        set_pixel(&mut frame, 4, 1, 0, [5, 5, 5, 5]);
        set_pixel(&mut frame, 4, 3, 1, [6, 6, 6, 6]);
        emitter.emit(&inner, id, 4, 2, &frame);
        let events = drain(&inner, id);
        let [SessionEvent::FramePatch {
            x,
            y,
            width,
            height,
            rgba,
        }] = events.as_slice()
        else {
            panic!("expected single patch, got {events:?}");
        };
        assert_eq!((*x, *y, *width, *height), (1, 0, 3, 2));
        let mut expected = vec![0u8; 3 * 2 * 4];
        expected[0..4].copy_from_slice(&[5, 5, 5, 5]);
        expected[16..20].copy_from_slice(&[9, 8, 7, 6]);
        expected[20..24].copy_from_slice(&[6, 6, 6, 6]);
        assert_eq!(rgba, &expected);

        let resized = vec![0u8; 2 * 2 * 4];
        emitter.emit(&inner, id, 2, 2, &resized);
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::Frame {
                width: 2,
                height: 2,
                rgba: resized,
            }]
        );
    }

    #[test]
    fn frame_emitter_limits_diff_scan_to_dirty_bounds() {
        let (inner, id) = test_state();
        let mut emitter = FrameEmitter::default();
        let mut frame = vec![0u8; 4 * 2 * 4];
        emitter.emit(&inner, id, 4, 2, &frame);
        assert_eq!(drain(&inner, id).len(), 1);

        set_pixel(&mut frame, 4, 2, 1, [7, 8, 9, 10]);
        emitter.emit_within(&inner, id, 4, 2, &frame, Some((2, 1, 3, 2)));
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::FramePatch {
                x: 2,
                y: 1,
                width: 1,
                height: 1,
                rgba: vec![7, 8, 9, 10],
            }]
        );

        emitter.emit_within(&inner, id, 4, 2, &frame, Some((4, 0, 8, 2)));
        assert!(drain(&inner, id).is_empty());
    }

    #[test]
    fn frame_emitter_keeps_single_pending_frame_and_skips_until_drained() {
        let (inner, id) = test_state();
        let mut emitter = FrameEmitter::default();
        let mut frame = vec![0u8; 4 * 2 * 4];
        assert!(emitter.emit(&inner, id, 4, 2, &frame));

        set_pixel(&mut frame, 4, 0, 0, [1, 0, 0, 255]);
        assert!(!emitter.emit(&inner, id, 4, 2, &frame));
        set_pixel(&mut frame, 4, 3, 1, [2, 0, 0, 255]);
        assert!(!emitter.emit(&inner, id, 4, 2, &frame));
        assert_eq!(
            inner
                .lock()
                .unwrap()
                .sessions
                .get(&id)
                .unwrap()
                .events
                .len(),
            1
        );
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::Frame {
                width: 4,
                height: 2,
                rgba: vec![0u8; 4 * 2 * 4],
            }]
        );

        // 消费后基于上次已发送帧一次性补发最新差分。
        assert!(emitter.emit(&inner, id, 4, 2, &frame));
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::FramePatch {
                x: 0,
                y: 0,
                width: 4,
                height: 2,
                rgba: frame.clone(),
            }]
        );

        // 未消费的增量同样阻塞下一次发布，避免事件连续堆积。
        set_pixel(&mut frame, 4, 1, 0, [3, 0, 0, 255]);
        assert!(emitter.emit(&inner, id, 4, 2, &frame));
        set_pixel(&mut frame, 4, 1, 0, [4, 0, 0, 255]);
        assert!(!emitter.emit(&inner, id, 4, 2, &frame));
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::FramePatch {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
                rgba: vec![3, 0, 0, 255],
            }]
        );
        assert!(emitter.emit(&inner, id, 4, 2, &frame));
        assert_eq!(
            drain(&inner, id),
            vec![SessionEvent::FramePatch {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
                rgba: vec![4, 0, 0, 255],
            }]
        );
    }

    #[test]
    fn frame_emitter_throttles_large_area_updates() {
        let mut emitter = FrameEmitter::default();
        assert!(!emitter.should_throttle(1920, 1080, None));
        emitter.last_emit = Some(Instant::now());
        assert!(emitter.should_throttle(1920, 1080, None));
        assert!(emitter.should_throttle(1920, 1080, Some((0, 0, 1920, 1080))));
        assert!(emitter.should_throttle(1920, 1080, Some((0, 0, 1920, 600))));
        assert!(!emitter.should_throttle(1920, 1080, Some((0, 0, 100, 100))));
        assert!(!emitter.should_throttle(800, 600, None));
    }

    #[test]
    fn audio_pcm_coalesces_consecutive_same_format_chunks() {
        let (inner, id) = test_state();
        push_audio_pcm(&inner, id, 48_000, 2, 10, vec![1, 2, 3, 4]);
        push_audio_pcm(&inner, id, 48_000, 2, 20, vec![5, 6, 7, 8]);
        push_audio_pcm(&inner, id, 44_100, 2, 30, vec![9, 10]);
        push_event(&inner, id, SessionEvent::AudioVolume { left: 3, right: 4 });
        push_audio_pcm(&inner, id, 44_100, 2, 40, vec![11, 12]);
        push_audio_pcm(&inner, id, 44_100, 2, 50, vec![13, 14]);
        assert_eq!(
            drain(&inner, id),
            vec![
                SessionEvent::AudioPcm {
                    sample_rate: 48_000,
                    channels: 2,
                    timestamp: 10,
                    pcm: vec![1, 2, 3, 4, 5, 6, 7, 8],
                },
                SessionEvent::AudioPcm {
                    sample_rate: 44_100,
                    channels: 2,
                    timestamp: 30,
                    pcm: vec![9, 10],
                },
                SessionEvent::AudioVolume { left: 3, right: 4 },
                SessionEvent::AudioPcm {
                    sample_rate: 44_100,
                    channels: 2,
                    timestamp: 40,
                    pcm: vec![11, 12, 13, 14],
                },
            ]
        );
    }

    #[test]
    fn audio_pcm_backpressure_drops_oldest_and_keeps_control_events() {
        let (inner, id) = test_state();
        push_event(&inner, id, SessionEvent::AudioVolume { left: 1, right: 2 });
        for step in 0..MAX_PENDING_AUDIO_PCM_EVENTS + 5 {
            // 交替采样率，避免相邻 PCM 被合并，确保命中事件数阈值。
            push_audio_pcm(
                &inner,
                id,
                48_000 + step as u32 % 2,
                2,
                step as u32,
                vec![step as i16; 8],
            );
            if step == 10 {
                push_event(&inner, id, SessionEvent::AudioClose);
            }
        }
        let events = drain(&inner, id);
        assert_eq!(
            events.first(),
            Some(&SessionEvent::AudioVolume { left: 1, right: 2 })
        );
        assert!(events.contains(&SessionEvent::AudioClose));
        let timestamps: Vec<u32> = events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::AudioPcm { timestamp, .. } => Some(*timestamp),
                _ => None,
            })
            .collect();
        assert_eq!(timestamps.len(), MAX_PENDING_AUDIO_PCM_EVENTS);
        assert_eq!(timestamps.first().copied(), Some(5));
        assert_eq!(
            timestamps.last().copied(),
            Some((MAX_PENDING_AUDIO_PCM_EVENTS + 4) as u32)
        );

        let large_chunk = vec![0i16; MAX_PENDING_AUDIO_PCM_BYTES / 2];
        push_audio_pcm(&inner, id, 48_000, 2, 999, large_chunk);
        let events = drain(&inner, id);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events.first(),
            Some(SessionEvent::AudioPcm { timestamp: 999, .. })
        ));

        let chunk = vec![0i16; 16_384];
        for step in 0..32 {
            push_audio_pcm(&inner, id, 48_000, 2, step, chunk.clone());
        }
        let events = drain(&inner, id);
        let timestamps: Vec<u32> = events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::AudioPcm { timestamp, .. } => Some(*timestamp),
                _ => None,
            })
            .collect();
        let chunks_per_event = MAX_PENDING_AUDIO_PCM_BYTES / (16_384 * std::mem::size_of::<i16>());
        // 32 个同格式块合并到单事件字节上限后触发淘汰，只保留最后满额的一段。
        assert_eq!(timestamps, vec![(32 - chunks_per_event) as u32]);
        assert_eq!(
            events.len(),
            1,
            "backpressured audio should keep a single merged event"
        );
        assert!(matches!(
            events.first(),
            Some(SessionEvent::AudioPcm { pcm, .. })
                if pcm.len() == chunks_per_event * 16_384
        ));
        let total_bytes: usize = events
            .iter()
            .map(|event| match event {
                SessionEvent::AudioPcm { pcm, .. } => pcm.len() * 2,
                _ => 0,
            })
            .sum();
        assert_eq!(total_bytes, MAX_PENDING_AUDIO_PCM_BYTES);
    }
}
