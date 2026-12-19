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
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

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

/// 队列中只保留最新一帧，避免解码/UI 消费较慢时帧缓冲事件无限堆积。
fn push_frame(inner: &Arc<Mutex<ManagerState>>, id: u64, width: u16, height: u16, rgba: Vec<u8>) {
    if width == 0 || height == 0 {
        return;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(rgba.len()) {
        return;
    }
    let width = u32::from(width);
    let height = u32::from(height);
    update_record(inner, id, |rec| {
        rec.events
            .retain(|event| !matches!(event, SessionEvent::Frame { .. }));
        rec.events.push(SessionEvent::Frame {
            width,
            height,
            rgba,
        });
    });
}

fn capture_frame(buffer: Option<&[u8]>, dimensions: Option<(u16, u16)>) -> Option<Vec<u8>> {
    let (width, height) = dimensions?;
    let bytes = buffer?;
    let expected = (usize::from(width))
        .checked_mul(usize::from(height))
        .and_then(|pixels| pixels.checked_mul(4))?;
    if width == 0 || height == 0 || bytes.len() != expected {
        return None;
    }
    Some(bytes.to_vec())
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
    let mut frame_tick = tokio::time::interval(FRAME_INTERVAL);
    frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    frame_tick.tick().await;

    loop {
        tokio::select! {
            biased;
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
                                }
                                RdpSessionEvent::GraphicsUpdate { .. }
                                | RdpSessionEvent::EgfxFrameComplete { .. } => {
                                    frame_dirty = true;
                                }
                                RdpSessionEvent::AudioPcm {
                                    sample_rate,
                                    channels,
                                    timestamp,
                                    pcm,
                                } => {
                                    push_event(
                                        &inner,
                                        id,
                                        SessionEvent::AudioPcm {
                                            sample_rate,
                                            channels,
                                            timestamp,
                                            pcm,
                                        },
                                    );
                                }
                                RdpSessionEvent::AudioVolume { left, right } => {
                                    push_event(
                                        &inner,
                                        id,
                                        SessionEvent::AudioVolume { left, right },
                                    );
                                }
                                RdpSessionEvent::AudioClose => {
                                    push_event(&inner, id, SessionEvent::AudioClose);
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
                    let dimensions = session.framebuffer_dimensions();
                    if let (Some((width, height)), Some(rgba)) =
                        (dimensions, capture_frame(session.framebuffer(), dimensions))
                    {
                        push_frame(&inner, id, width, height, rgba);
                    }
                    frame_dirty = false;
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
    Resized {
        width: u16,
        height: u16,
    },
    Frame {
        width: u16,
        height: u16,
        rgba: Vec<u8>,
    },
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
    let update_tx = write_tx.clone();
    let reader_task = tokio::task::spawn_local(async move {
        let mut frame_pending = false;
        let mut last_frame_emit: Option<Instant> = None;
        loop {
            if frame_pending {
                let due = last_frame_emit
                    .map(|last| last.elapsed() >= FRAME_INTERVAL)
                    .unwrap_or(true);
                if due {
                    if let Some(fb) = session.framebuffer() {
                        let (width, height) = (fb.width(), fb.height());
                        let rgba = fb.as_bytes();
                        if width > 0
                            && height > 0
                            && rgba.len() == usize::from(width) * usize::from(height) * 4
                        {
                            let sent = reader_events
                                .send(VncDriverEvent::Frame {
                                    width,
                                    height,
                                    rgba: rgba.to_vec(),
                                })
                                .is_ok();
                            if !sent {
                                break;
                            }
                            last_frame_emit = Some(Instant::now());
                        }
                    }
                    frame_pending = false;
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
                    Some(VncDriverEvent::Frame { width, height, rgba }) => {
                        push_frame(&inner, id, width, height, rgba);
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
