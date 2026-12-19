//! 真实 RDP 传输回环测试：进程内 ironrdp-server（TLS + NLA）验证
//! `SessionManager` 的 RDP 后台驱动（证书固定/凭据、进度事件、已连接快照、输入转发与关闭）。

use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayContext, DisplayUpdate, KeyboardEvent,
    MouseEvent, PixelFormat, RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerHandle,
    RdpServerInputHandler, ServerResult, TlsIdentityCtx,
};
use pr_core::{InputEvent, ProtocolKind, SessionEvent};
use pr_ffi::{FfiConnectConfig, SessionManager, SessionSnapshot};
use pr_rdp::ironrdp::pdu::rdp::capability_sets::BitmapCodecs;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

const CERT_PEM: &str = include_str!("fixtures/rdp-cert.pem");
const KEY_PEM: &str = include_str!("fixtures/rdp-key.pem");
const CERT_SHA256_HEX: &str = "7a4ce7045d39279d09220975f2016fdd9257bea4a037ff90f37a68c12b48c686";
const USERNAME: &str = "alice";
const PASSWORD: &str = "s3cret";

struct FixedDisplay {
    width: u16,
    height: u16,
}

#[async_trait]
impl RdpServerDisplay for FixedDisplay {
    async fn size(&mut self) -> DesktopSize {
        DesktopSize {
            width: self.width,
            height: self.height,
        }
    }

    async fn updates(
        &mut self,
        _ctx: DisplayContext,
    ) -> ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        Ok(Box::new(PendingUpdates { sent: false }))
    }
}

struct PendingUpdates {
    sent: bool,
}

#[async_trait]
impl RdpServerDisplayUpdates for PendingUpdates {
    async fn next_update(&mut self) -> ServerResult<Option<DisplayUpdate>> {
        if !self.sent {
            self.sent = true;
            let width = NonZeroU16::new(64).unwrap();
            let height = NonZeroU16::new(64).unwrap();
            return Ok(Some(DisplayUpdate::Bitmap(BitmapUpdate {
                x: 0,
                y: 0,
                width,
                height,
                format: PixelFormat::ARgb32,
                data: Bytes::from(vec![0x20u8; 64 * 64 * 4]),
                stride: NonZeroUsize::new(64 * 4).unwrap(),
            })));
        }
        std::future::pending().await
    }
}

#[derive(Debug)]
enum RecordedInput {
    Key(KeyboardEvent),
    Mouse(MouseEvent),
}

struct RecordingInput {
    tx: UnboundedSender<RecordedInput>,
}

impl RdpServerInputHandler for RecordingInput {
    fn keyboard(&mut self, event: KeyboardEvent) {
        let _ = self.tx.send(RecordedInput::Key(event));
    }

    fn mouse(&mut self, event: MouseEvent) {
        let _ = self.tx.send(RecordedInput::Mouse(event));
    }
}

struct LoopbackRdpServer {
    port: u16,
    handle: RdpServerHandle,
    inputs: UnboundedReceiver<RecordedInput>,
    _thread: JoinHandle<()>,
}

impl LoopbackRdpServer {
    fn stop(self) {
        let _ = self.handle.quit("loopback test finished");
    }
}

fn temp_cert_paths() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "prffi-rdp-loopback-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert_path, CERT_PEM).unwrap();
    std::fs::write(&key_path, KEY_PEM).unwrap();
    (dir, cert_path, key_path)
}

fn spawn_rdp_server() -> LoopbackRdpServer {
    let (ready_tx, ready_rx) = mpsc::channel::<(u16, RdpServerHandle)>();
    let (input_tx, input_rx) = tokio::sync::mpsc::unbounded_channel();
    let thread = std::thread::Builder::new()
        .name("pr-ffi-rdp-loopback".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, async move {
                let (dir, cert_path, key_path) = temp_cert_paths();
                let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
                let _ = std::fs::remove_dir_all(&dir);
                let acceptor = identity.make_acceptor().unwrap();
                let mut server = RdpServer::builder()
                    .with_addr(SocketAddr::from(([127, 0, 0, 1], 0)))
                    .with_hybrid(acceptor, identity.pub_key)
                    .with_input_handler(RecordingInput { tx: input_tx })
                    .with_display_handler(FixedDisplay {
                        width: 1280,
                        height: 720,
                    })
                    .with_bitmap_codecs(BitmapCodecs(Vec::new()))
                    .build();
                let handle = server.handle().clone();
                handle
                    .set_credentials(Credentials {
                        username: USERNAME.to_owned(),
                        password: PASSWORD.to_owned(),
                        domain: None,
                    })
                    .unwrap();
                let task = tokio::task::spawn_local(async move {
                    let _ = server.run().await;
                });
                let addr = handle.local_addr().await.unwrap().unwrap();
                let _ = ready_tx.send((addr.port(), handle));
                let _ = task.await;
            });
        })
        .unwrap();
    let (port, handle) = ready_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("RDP loopback server did not start");
    LoopbackRdpServer {
        port,
        handle,
        inputs: input_rx,
        _thread: thread,
    }
}

fn rdp_config(port: u16, pins: Vec<String>) -> FfiConnectConfig {
    FfiConnectConfig {
        host: "127.0.0.1".into(),
        port,
        username: Some(USERNAME.into()),
        protocol: ProtocolKind::Rdp,
        h264_only: false,
        width: 1280,
        height: 720,
        refresh_hz: 60,
        tls_cert_sha256_pins: pins,
    }
}

fn wait_until(
    mgr: &SessionManager,
    id: u64,
    timeout: Duration,
    mut pred: impl FnMut(&[SessionEvent], &SessionSnapshot) -> bool,
) -> (Vec<SessionEvent>, SessionSnapshot) {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    loop {
        if let Ok(events) = mgr.drain_events(id) {
            collected.extend(events);
        }
        let snapshot = mgr.snapshot(id).unwrap();
        if pred(&collected, &snapshot) {
            return (collected, snapshot);
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for session state; events={collected:?} snapshot={snapshot:?}"
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_input(rx: &mut UnboundedReceiver<RecordedInput>, timeout: Duration) -> RecordedInput {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(record) => return record,
            Err(TryRecvError::Empty) => {
                if Instant::now() >= deadline {
                    panic!("timed out waiting for RDP input forwarding");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryRecvError::Disconnected) => panic!("RDP input channel closed"),
        }
    }
}

#[test]
fn rdp_session_manager_connects_with_pin_and_forwards_input() {
    let mut server = spawn_rdp_server();
    let mgr = SessionManager::new();
    let id = mgr.create_session(
        rdp_config(server.port, vec![CERT_SHA256_HEX.into()]),
        Some(PASSWORD.into()),
    );
    assert_eq!(id, 1);

    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(20), |events, snap| {
        snap.connected
            && events
                .iter()
                .any(|event| matches!(event, SessionEvent::Connected { .. }))
    });
    assert_eq!(events.first(), Some(&SessionEvent::Connecting));
    assert!(
        events.contains(&SessionEvent::Authenticating),
        "events={events:?}"
    );
    assert!(
        events.contains(&SessionEvent::Connected {
            width: 1280,
            height: 720
        }),
        "events={events:?}"
    );
    assert_eq!((snapshot.width, snapshot.height), (1280, 720));
    assert_eq!(snapshot.protocol, ProtocolKind::Rdp);

    let has_frame = |events: &[SessionEvent]| {
        events.iter().any(|event| {
            matches!(
                event,
                SessionEvent::Frame { width: 1280, height: 720, rgba }
                    if rgba.len() == 1280 * 720 * 4
            )
        })
    };
    let events = if has_frame(&events) {
        events
    } else {
        wait_until(&mgr, id, Duration::from_secs(10), |events, _| {
            has_frame(events)
        })
        .0
    };
    let frame = events
        .iter()
        .rev()
        .find_map(|event| match event {
            SessionEvent::Frame {
                width,
                height,
                rgba,
            } => Some((*width, *height, rgba)),
            _ => None,
        })
        .expect("RDP framebuffer frame event");
    assert_eq!((frame.0, frame.1), (1280, 720));
    assert_eq!(frame.2.len(), 1280 * 720 * 4);
    assert!(frame.2.iter().any(|byte| *byte != 0));

    assert_eq!(
        mgr.send_input(id, InputEvent::PointerMove { x: 100, y: 200 })
            .unwrap(),
        1
    );
    assert_eq!(
        mgr.send_input(
            id,
            InputEvent::Key {
                keysym: 0x41,
                keycode: 0,
                pressed: true,
            }
        )
        .unwrap(),
        2
    );
    match wait_input(&mut server.inputs, Duration::from_secs(5)) {
        RecordedInput::Mouse(MouseEvent::Move { x, y }) => assert_eq!((x, y), (100, 200)),
        other => panic!("expected mouse move, got {other:?}"),
    }
    match wait_input(&mut server.inputs, Duration::from_secs(5)) {
        RecordedInput::Key(KeyboardEvent::Pressed { code, extended, .. }) => {
            assert_eq!((code, extended), (0x1E, false));
        }
        other => panic!("expected key press, got {other:?}"),
    }

    assert!(mgr.close_session(id));
    assert!(!mgr.close_session(id));
    assert!(mgr.snapshot(id).is_err());
    server.stop();
}

#[test]
fn rdp_session_manager_probes_certificate_for_tofu_then_connects_with_pin() {
    let server = spawn_rdp_server();
    let mgr = SessionManager::new();
    let id = mgr.create_session(rdp_config(server.port, Vec::new()), Some(PASSWORD.into()));
    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(20), |events, _| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::Disconnected { .. }))
    });
    assert!(!snapshot.connected);
    let Some(SessionEvent::HostCertificate {
        certificate_der,
        fingerprint_sha256,
    }) = events
        .iter()
        .find(|event| matches!(event, SessionEvent::HostCertificate { .. }))
    else {
        panic!("expected HostCertificate event, events={events:?}");
    };
    assert_eq!(fingerprint_sha256, CERT_SHA256_HEX);
    assert!(!certificate_der.is_empty());
    assert_eq!(certificate_der[0], 0x30);
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Disconnected { reason } if reason.contains("confirm host fingerprint")
        )),
        "events={events:?}"
    );
    assert!(mgr.close_session(id));

    let id2 = mgr.create_session(
        rdp_config(server.port, vec![fingerprint_sha256.clone()]),
        Some(PASSWORD.into()),
    );
    let (events, snapshot) = wait_until(&mgr, id2, Duration::from_secs(20), |events, snap| {
        snap.connected
            && events
                .iter()
                .any(|event| matches!(event, SessionEvent::Connected { .. }))
    });
    assert!(snapshot.connected);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SessionEvent::HostCertificate { .. })),
        "events={events:?}"
    );
    assert!(mgr.close_session(id2));
    server.stop();
}

#[test]
fn rdp_session_manager_reports_disconnect_on_pin_mismatch() {
    let server = spawn_rdp_server();
    let mgr = SessionManager::new();
    let id = mgr.create_session(
        rdp_config(server.port, vec!["00".repeat(32)]),
        Some(PASSWORD.into()),
    );
    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(15), |events, _| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::Disconnected { .. }))
    });
    assert!(!snapshot.connected);
    let Some(SessionEvent::Disconnected { reason }) = events
        .iter()
        .find(|event| matches!(event, SessionEvent::Disconnected { .. }))
    else {
        unreachable!("predicate guarantees a Disconnected event");
    };
    assert!(
        reason.contains("certificate SHA-256 mismatch"),
        "unexpected reason: {reason}"
    );
    server.stop();
}
