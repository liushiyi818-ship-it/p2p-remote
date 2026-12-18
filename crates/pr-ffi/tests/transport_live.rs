//! 真实协议传输回环测试：最小 RFB 3.8（Security None）服务端验证
//! `SessionManager` 的 VNC 后台驱动（连接、事件、输入转发、剪贴板、桌面尺寸变化与关闭）。

use std::net::TcpListener as StdTcpListener;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use pr_core::{InputEvent, ProtocolKind, SessionEvent};
use pr_ffi::{FfiConnectConfig, SessionManager, SessionSnapshot};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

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

fn recv_report(rx: &Receiver<ServerReport>, timeout: Duration) -> ServerReport {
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

    let (_, snapshot) = wait_until(&mgr, id, Duration::from_secs(5), |_, snap| {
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

    assert!(mgr.close_session(id));
    assert!(!mgr.close_session(id));
    assert!(mgr.snapshot(id).is_err());
    assert_eq!(
        recv_report(&reports, Duration::from_secs(5)),
        ServerReport::Closed
    );
}
