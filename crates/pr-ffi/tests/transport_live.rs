//! 真实协议传输回环测试：最小 RFB 3.8（Security None）服务端验证
//! `SessionManager` 的 VNC 后台驱动（连接、事件、输入转发、剪贴板、桌面尺寸变化与关闭），
//! 以及 RSA-AES 主机公钥 / VeNCrypt TLS 证书的 TOFU 探测与带引脚重连。

use std::net::TcpListener as StdTcpListener;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pr_apple::compute_fingerprint_sha256;
use pr_core::{InputEvent, ProtocolKind, SessionEvent};
use pr_ffi::{FfiConnectConfig, SessionManager, SessionSnapshot};
use pr_vnc::VncSecurityType;
use rand::rngs::OsRng;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const VNC_TLS_TEST_CERT_DER: &[u8] =
    include_bytes!("../../pr-vnc/tests/fixtures/vencrypt_test_cert.der");
const VNC_TLS_TEST_KEY_DER: &[u8] =
    include_bytes!("../../pr-vnc/tests/fixtures/vencrypt_test_key.der");

#[derive(Debug, Clone, PartialEq, Eq)]
enum ServerReport {
    FramebufferRequest {
        incremental: bool,
        width: u16,
        height: u16,
    },
    Pointer {
        mask: u8,
        x: u16,
        y: u16,
    },
    Key {
        pressed: bool,
        keysym: u32,
    },
    CutText(String),
    Closed,
}

fn spawn_rfb_server() -> (u16, Receiver<ServerReport>) {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            let (mut stream, _) = listener.accept().await.unwrap();
            serve_rfb(&mut stream, &tx).await.unwrap();
        });
    });
    (port, rx)
}

fn desktop_size_update(width: u16, height: u16) -> Vec<u8> {
    let mut msg = vec![0u8, 0, 0, 1]; // FramebufferUpdate, 1 rect
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&width.to_be_bytes());
    msg.extend_from_slice(&height.to_be_bytes());
    msg.extend_from_slice(&(-223i32).to_be_bytes()); // DesktopSize pseudo-encoding
    msg
}

fn raw_pixel_update() -> Vec<u8> {
    let mut msg = vec![0u8, 0, 0, 1]; // FramebufferUpdate, 1 rect
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&0i32.to_be_bytes()); // Raw encoding
    msg.extend_from_slice(&[255, 0, 0, 255]);
    msg
}

async fn serve_rfb(
    stream: &mut TcpStream,
    reports: &mpsc::Sender<ServerReport>,
) -> std::io::Result<()> {
    stream.write_all(b"RFB 003.008\n").await?;
    let mut client_version = [0u8; 12];
    stream.read_exact(&mut client_version).await?;
    assert_eq!(&client_version, b"RFB 003.008\n");
    stream.write_all(&[1, 1]).await?; // 1 种安全类型：None(1)
    let mut chosen = [0u8; 1];
    stream.read_exact(&mut chosen).await?;
    assert_eq!(chosen[0], 1);
    stream.write_all(&0u32.to_be_bytes()).await?;
    let mut client_init = [0u8; 1];
    stream.read_exact(&mut client_init).await?;

    let name = b"loopback-vnc";
    let mut init = Vec::new();
    init.extend_from_slice(&320u16.to_be_bytes());
    init.extend_from_slice(&200u16.to_be_bytes());
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&(name.len() as u32).to_be_bytes());
    init.extend_from_slice(name);
    stream.write_all(&init).await?;

    let mut sent_clipboard = false;
    let mut sent_resize = false;
    let mut sent_raw = false;
    loop {
        let mut msg_type = [0u8; 1];
        if stream.read_exact(&mut msg_type).await.is_err() {
            let _ = reports.send(ServerReport::Closed);
            return Ok(());
        }
        match msg_type[0] {
            0 => {
                let mut rest = [0u8; 19];
                stream.read_exact(&mut rest).await?;
            }
            2 => {
                let mut head = [0u8; 3];
                stream.read_exact(&mut head).await?;
                let count = u16::from_be_bytes([head[1], head[2]]) as usize;
                let mut rest = vec![0u8; count * 4];
                stream.read_exact(&mut rest).await?;
            }
            3 => {
                let mut rest = [0u8; 9];
                stream.read_exact(&mut rest).await?;
                let incremental = rest[0] != 0;
                let width = u16::from_be_bytes([rest[5], rest[6]]);
                let height = u16::from_be_bytes([rest[7], rest[8]]);
                let _ = reports.send(ServerReport::FramebufferRequest {
                    incremental,
                    width,
                    height,
                });
                if !sent_clipboard {
                    sent_clipboard = true;
                    let text = b"hello from vnc";
                    let mut cut = vec![3u8, 0, 0, 0];
                    cut.extend_from_slice(&(text.len() as u32).to_be_bytes());
                    cut.extend_from_slice(text);
                    stream.write_all(&cut).await?;
                } else if !sent_raw && sent_resize {
                    sent_raw = true;
                    stream.write_all(&raw_pixel_update()).await?;
                }
            }
            4 => {
                let mut rest = [0u8; 7];
                stream.read_exact(&mut rest).await?;
                let pressed = rest[0] != 0;
                let keysym = u32::from_be_bytes([rest[3], rest[4], rest[5], rest[6]]);
                let _ = reports.send(ServerReport::Key { pressed, keysym });
                if !sent_resize {
                    sent_resize = true;
                    stream.write_all(&desktop_size_update(640, 480)).await?;
                }
            }
            5 => {
                let mut rest = [0u8; 5];
                stream.read_exact(&mut rest).await?;
                let _ = reports.send(ServerReport::Pointer {
                    mask: rest[0],
                    x: u16::from_be_bytes([rest[1], rest[2]]),
                    y: u16::from_be_bytes([rest[3], rest[4]]),
                });
            }
            6 => {
                let mut head = [0u8; 7];
                stream.read_exact(&mut head).await?;
                let len = u32::from_be_bytes([head[3], head[4], head[5], head[6]]) as usize;
                let mut rest = vec![0u8; len];
                stream.read_exact(&mut rest).await?;
                let _ = reports.send(ServerReport::CutText(
                    String::from_utf8_lossy(&rest).into_owned(),
                ));
            }
            other => panic!("unexpected RFB client message type {other}"),
        }
        stream.flush().await?;
    }
}

fn vnc_config(port: u16) -> FfiConnectConfig {
    FfiConnectConfig {
        host: "127.0.0.1".into(),
        port,
        username: None,
        protocol: ProtocolKind::Vnc,
        h264_only: false,
        width: 800,
        height: 600,
        refresh_hz: 60,
        tls_cert_sha256_pins: Vec::new(),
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

fn recv_report<T: Send + 'static>(rx: &Receiver<T>, timeout: Duration) -> T {
    match rx.recv_timeout(timeout) {
        Ok(report) => report,
        Err(RecvTimeoutError::Timeout) => panic!("timed out waiting for RFB server report"),
        Err(RecvTimeoutError::Disconnected) => panic!("RFB server thread ended unexpectedly"),
    }
}

#[test]
fn vnc_session_manager_connects_forwards_input_and_clipboard() {
    let (port, reports) = spawn_rfb_server();
    let mgr = SessionManager::new();
    let id = mgr.create_session(vnc_config(port), None);
    assert_eq!(id, 1);

    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(5), |events, snap| {
        snap.connected
            && events
                .iter()
                .any(|event| matches!(event, SessionEvent::Connected { .. }))
    });
    assert_eq!(events.first(), Some(&SessionEvent::Connecting));
    assert!(events.contains(&SessionEvent::Connected {
        width: 320,
        height: 200
    }));
    assert_eq!((snapshot.width, snapshot.height), (320, 200));
    assert_eq!(snapshot.protocol, ProtocolKind::Vnc);

    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::FramebufferRequest {
            incremental: false,
            width: 320,
            height: 200
        }
    );

    let clipboard_seen = events.iter().any(
        |event| matches!(event, SessionEvent::ClipboardText(text) if text == "hello from vnc"),
    );
    if !clipboard_seen {
        wait_until(&mgr, id, Duration::from_secs(5), |events, _| {
            events.iter().any(
                |event| matches!(event, SessionEvent::ClipboardText(text) if text == "hello from vnc"),
            )
        });
    }

    assert_eq!(
        mgr.send_input(id, InputEvent::PointerMove { x: 12, y: 34 })
            .unwrap(),
        1
    );
    assert_eq!(
        mgr.send_input(
            id,
            InputEvent::Key {
                keysym: 0x61,
                keycode: 0x1e,
                pressed: true,
            }
        )
        .unwrap(),
        2
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::Pointer {
            mask: 0,
            x: 12,
            y: 34
        }
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::Key {
            pressed: true,
            keysym: 0x61
        }
    );

    let (resize_events, snapshot) = wait_until(&mgr, id, Duration::from_secs(5), |_, snap| {
        (snap.width, snap.height) == (640, 480)
    });
    assert_eq!((snapshot.width, snapshot.height), (640, 480));
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::FramebufferRequest {
            incremental: false,
            width: 640,
            height: 480
        }
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::FramebufferRequest {
            incremental: true,
            width: 640,
            height: 480
        }
    );

    let (frame_events, _) = wait_until(&mgr, id, Duration::from_secs(5), |events, _| {
        events.iter().any(|event| match event {
            SessionEvent::Frame {
                width: 640,
                height: 480,
                rgba,
            } => rgba.len() == 640 * 480 * 4 && rgba[..4] == [255, 0, 0, 255],
            SessionEvent::FramePatch {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                rgba,
            } => rgba.as_slice() == [255, 0, 0, 255],
            _ => false,
        })
    });
    let mut frame_events = frame_events;
    frame_events.extend(resize_events);
    let frame = frame_events
        .iter()
        .rev()
        .find_map(|event| match event {
            SessionEvent::Frame {
                width: 640,
                height: 480,
                rgba,
            } => Some(rgba),
            _ => None,
        })
        .expect("full framebuffer frame event");
    assert_eq!(frame.len(), 640 * 480 * 4);
    let red_full = frame[..4] == [255, 0, 0, 255];
    let red_patch = frame_events.iter().any(|event| {
        matches!(
            event,
            SessionEvent::FramePatch {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                rgba,
            } if rgba.as_slice() == [255, 0, 0, 255]
        )
    });
    assert!(
        red_full || red_patch,
        "expected red pixel update, events={frame_events:?}"
    );

    assert!(mgr.send_clipboard_text(id, "from phone".into()).is_ok());
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::CutText("from phone".into())
    );
    assert!(mgr.send_clipboard_text(999, "missing".into()).is_err());

    assert!(mgr.close_session(id));
    assert!(!mgr.close_session(id));
    assert!(mgr.snapshot(id).is_err());
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::Closed
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RsaKeyServerReport {
    ClientStartedKeyExchange(u32),
    ClientRejectedHostKey,
}

fn pad_be(bytes: &[u8], size: usize) -> Vec<u8> {
    assert!(bytes.len() <= size);
    let mut out = vec![0u8; size];
    out[size - bytes.len()..].copy_from_slice(bytes);
    out
}

fn spawn_rsa_aes_key_server(
    modulus: Vec<u8>,
    exponent: Vec<u8>,
) -> (u16, Receiver<RsaKeyServerReport>) {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().await.unwrap();
                serve_rsa_aes_key_peer(&mut stream, &modulus, &exponent, &tx)
                    .await
                    .unwrap();
            }
        });
    });
    (port, rx)
}

async fn serve_rsa_aes_key_peer(
    stream: &mut TcpStream,
    modulus: &[u8],
    exponent: &[u8],
    reports: &mpsc::Sender<RsaKeyServerReport>,
) -> std::io::Result<()> {
    stream.write_all(b"RFB 003.008\n").await?;
    let mut client_version = [0u8; 12];
    stream.read_exact(&mut client_version).await?;
    stream
        .write_all(&[1, VncSecurityType::RsaAesNoEncrypt as u8])
        .await?;
    let mut chosen = [0u8; 1];
    stream.read_exact(&mut chosen).await?;
    assert_eq!(chosen[0], VncSecurityType::RsaAesNoEncrypt as u8);
    stream.write_all(&1024u32.to_be_bytes()).await?;
    stream.write_all(modulus).await?;
    stream.write_all(exponent).await?;
    stream.flush().await?;

    let mut header = [0u8; 4];
    let mut filled = 0usize;
    while filled < header.len() {
        match stream.read(&mut header[filled..]).await {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(_) => break,
        }
    }
    if filled == header.len() {
        let _ = reports.send(RsaKeyServerReport::ClientStartedKeyExchange(
            u32::from_be_bytes(header),
        ));
    } else {
        let _ = reports.send(RsaKeyServerReport::ClientRejectedHostKey);
    }
    Ok(())
}

#[test]
fn vnc_session_manager_probes_rsa_host_key_for_tofu_then_connects_with_pin() {
    let mut rng = OsRng;
    let private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
    let public = RsaPublicKey::from(&private);
    let modulus = pad_be(&public.n().to_bytes_be(), 128);
    let exponent = pad_be(&public.e().to_bytes_be(), 128);
    let mut key_blob = Vec::new();
    key_blob.extend_from_slice(&1024u32.to_be_bytes());
    key_blob.extend_from_slice(&modulus);
    key_blob.extend_from_slice(&exponent);
    let expected_fingerprint = compute_fingerprint_sha256(&key_blob);

    let (port, reports) = spawn_rsa_aes_key_server(modulus, exponent);
    let mgr = SessionManager::new();

    let id = mgr.create_session(vnc_config(port), Some("secret".into()));
    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(10), |events, _| {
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
    assert_eq!(certificate_der, &key_blob);
    assert_eq!(fingerprint_sha256, &expected_fingerprint);
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Disconnected { reason } if reason.contains("confirm host fingerprint")
        )),
        "events={events:?}"
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        RsaKeyServerReport::ClientRejectedHostKey
    );
    assert!(mgr.close_session(id));

    let mut mismatch = vnc_config(port);
    mismatch.tls_cert_sha256_pins = vec!["00".repeat(32)];
    let id2 = mgr.create_session(mismatch, Some("secret".into()));
    let (events, snapshot) = wait_until(&mgr, id2, Duration::from_secs(10), |events, _| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::Disconnected { .. }))
    });
    assert!(!snapshot.connected);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SessionEvent::HostCertificate { .. })),
        "events={events:?}"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Disconnected { reason } if reason.contains("fingerprint mismatch")
        )),
        "events={events:?}"
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        RsaKeyServerReport::ClientRejectedHostKey
    );
    assert!(mgr.close_session(id2));

    let mut pinned = vnc_config(port);
    pinned.tls_cert_sha256_pins = vec![expected_fingerprint];
    let id3 = mgr.create_session(pinned, Some("secret".into()));
    let (events, snapshot) = wait_until(&mgr, id3, Duration::from_secs(10), |events, _| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::Disconnected { .. }))
    });
    assert!(!snapshot.connected);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SessionEvent::HostCertificate { .. })),
        "events={events:?}"
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            SessionEvent::Disconnected { reason }
                if reason.contains("confirm host fingerprint")
                    || reason.contains("fingerprint mismatch")
        )),
        "events={events:?}"
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        RsaKeyServerReport::ClientStartedKeyExchange(1024)
    );
    assert!(mgr.close_session(id3));
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VenCryptServerReport {
    TlsRejected,
    TlsUnexpectedlyAccepted,
    TlsProbeCompleted,
    SessionInitialized,
}

#[allow(deprecated)]
fn vnc_tls_acceptor() -> tokio_rustls::TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(VNC_TLS_TEST_CERT_DER.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(VNC_TLS_TEST_KEY_DER.to_vec())),
        )
        .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

fn spawn_vencrypt_tls_server() -> (u16, Receiver<VenCryptServerReport>) {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let (tx, rx) = mpsc::channel();
    let acceptor = vnc_tls_acceptor();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            for index in 0..3 {
                let (stream, _) = listener.accept().await.unwrap();
                serve_vencrypt_tls_peer(stream, &acceptor, index, &tx).await;
            }
        });
    });
    (port, rx)
}

async fn serve_vencrypt_tls_peer(
    mut stream: TcpStream,
    acceptor: &tokio_rustls::TlsAcceptor,
    index: usize,
    reports: &mpsc::Sender<VenCryptServerReport>,
) {
    stream.write_all(b"RFB 003.008\n").await.unwrap();
    let mut client_version = [0u8; 12];
    stream.read_exact(&mut client_version).await.unwrap();
    stream
        .write_all(&[1, VncSecurityType::VeNCrypt as u8])
        .await
        .unwrap();
    assert_eq!(
        stream.read_u8().await.unwrap(),
        VncSecurityType::VeNCrypt as u8
    );
    stream.write_all(&[0, 2]).await.unwrap();
    let mut version = [0u8; 2];
    stream.read_exact(&mut version).await.unwrap();
    assert_eq!(version, [0, 2]);
    stream.write_u8(0).await.unwrap();
    stream.write_u8(1).await.unwrap();
    let subtype = pr_vnc::VncVeNCryptSubtype::X509None.as_u32();
    stream.write_u32(subtype).await.unwrap();
    assert_eq!(stream.read_u32().await.unwrap(), subtype);
    stream.write_u8(1).await.unwrap();
    stream.flush().await.unwrap();

    if index == 0 {
        match acceptor.accept(stream).await {
            Ok(mut tls) => {
                let _ = tls.shutdown().await;
                let _ = reports.send(VenCryptServerReport::TlsUnexpectedlyAccepted);
            }
            Err(_) => {
                let _ = reports.send(VenCryptServerReport::TlsRejected);
            }
        }
        return;
    }
    if index == 1 {
        let _ = acceptor.accept(stream).await;
        let _ = reports.send(VenCryptServerReport::TlsProbeCompleted);
        return;
    }

    let mut tls = acceptor.accept(stream).await.unwrap();
    tls.write_u32(0).await.unwrap();
    tls.flush().await.unwrap();
    let mut client_init = [0u8; 1];
    tls.read_exact(&mut client_init).await.unwrap();
    let name = b"loopback-vencrypt";
    let mut init = Vec::new();
    init.extend_from_slice(&1024u16.to_be_bytes());
    init.extend_from_slice(&768u16.to_be_bytes());
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&(name.len() as u32).to_be_bytes());
    init.extend_from_slice(name);
    tls.write_all(&init).await.unwrap();
    tls.flush().await.unwrap();
    let _ = reports.send(VenCryptServerReport::SessionInitialized);
    let mut buf = [0u8; 256];
    loop {
        match tls.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

#[test]
fn vnc_session_manager_probes_tls_certificate_for_tofu_then_connects_with_pin() {
    let expected_fingerprint = compute_fingerprint_sha256(VNC_TLS_TEST_CERT_DER);
    let (port, reports) = spawn_vencrypt_tls_server();
    let mgr = SessionManager::new();

    let id = mgr.create_session(vnc_config(port), None);
    let (events, snapshot) = wait_until(&mgr, id, Duration::from_secs(10), |events, _| {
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
    assert_eq!(certificate_der.as_slice(), VNC_TLS_TEST_CERT_DER);
    assert_eq!(fingerprint_sha256, &expected_fingerprint);
    assert!(
        events.iter().any(|event| matches!(
            event,
            SessionEvent::Disconnected { reason } if reason.contains("confirm host fingerprint")
        )),
        "events={events:?}"
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        VenCryptServerReport::TlsRejected
    );
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        VenCryptServerReport::TlsProbeCompleted
    );
    assert!(mgr.close_session(id));

    let mut pinned = vnc_config(port);
    pinned.tls_cert_sha256_pins = vec![expected_fingerprint];
    let id2 = mgr.create_session(pinned, None);
    let (events, snapshot) = wait_until(&mgr, id2, Duration::from_secs(10), |events, snap| {
        snap.connected
            && events.iter().any(|event| {
                matches!(
                    event,
                    SessionEvent::Connected {
                        width: 1024,
                        height: 768
                    }
                )
            })
    });
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SessionEvent::HostCertificate { .. })),
        "events={events:?}"
    );
    assert_eq!((snapshot.width, snapshot.height), (1024, 768));
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        VenCryptServerReport::SessionInitialized
    );
    assert!(mgr.close_session(id2));
}
