use std::time::Duration;

use pr_core::CoreError;
use pr_ffi::{
    p2p_guest_config_from_json, p2p_host_config_from_json, p2p_tunnel_state_to_json,
    start_p2p_guest, start_p2p_host, FfiP2pGuestConfig, FfiP2pHostConfig, FfiP2pTunnelState,
    FfiTunnelPath, DEFAULT_FFI_PUNCH_WINDOW_MS,
};
use pr_p2p::{P2pServer, P2pServerConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

async fn spawn_server(punch_timeout: Duration) -> (std::net::SocketAddr, JoinHandle<()>) {
    let server = P2pServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        P2pServerConfig { punch_timeout },
    )
    .await
    .expect("bind P2P server");
    let addr = server.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, handle)
}

async fn spawn_echo_server() -> (std::net::SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let (mut reader, mut writer) = stream.into_split();
                let _ = tokio::io::copy(&mut reader, &mut writer).await;
            });
        }
    });
    (addr, handle)
}

async fn assert_echo(addr: &str, payload: &[u8]) {
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(addr))
        .await
        .expect("connect local tunnel timeout")
        .expect("connect local tunnel");
    stream.write_all(payload).await.unwrap();
    let mut buf = vec![0u8; payload.len()];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut buf))
        .await
        .expect("echo read timeout")
        .expect("echo read");
    assert_eq!(buf, payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ffi_direct_p2p_tunnel_roundtrip_and_stop() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(500)).await;
    let (echo_addr, echo_task) = spawn_echo_server().await;

    let mut host_cfg = FfiP2pHostConfig::new(
        server_addr.to_string(),
        "ffi-direct",
        "s3cret",
        echo_addr.to_string(),
    );
    host_cfg.punch_window_ms = 400;
    let host_task = tokio::spawn(start_p2p_host(host_cfg));
    tokio::time::sleep(Duration::from_millis(120)).await;

    let mut guest_cfg = FfiP2pGuestConfig::new(
        server_addr.to_string(),
        "ffi-direct",
        "s3cret",
        "127.0.0.1:0",
    );
    guest_cfg.punch_window_ms = 400;
    let guest = tokio::time::timeout(Duration::from_secs(5), start_p2p_guest(guest_cfg))
        .await
        .expect("guest start timeout")
        .expect("guest start");
    let host = tokio::time::timeout(Duration::from_secs(5), host_task)
        .await
        .expect("host task timeout")
        .expect("host task join")
        .expect("host start");

    let guest_state = guest.state();
    assert!(guest_state.active);
    assert_eq!(guest_state.path, FfiTunnelPath::Direct);
    assert_eq!(guest_state.room, "ffi-direct");
    assert!(guest_state.peer_addr.is_some());
    assert!(guest_state.target_addr.is_none());
    let listen_addr = guest_state.local_listen_addr.expect("guest listen addr");

    let host_state = host.state();
    assert!(host_state.active);
    assert_eq!(host_state.path, FfiTunnelPath::Direct);
    assert!(host_state.peer_addr.is_some());
    assert_eq!(host_state.target_addr, Some(echo_addr.to_string()));
    assert!(host_state.local_listen_addr.is_none());

    assert_echo(&listen_addr, b"hello p2p ffi").await;
    assert_echo(&listen_addr, &vec![0x5a; 8192]).await;

    assert!(guest.stop());
    assert!(!guest.stop());
    assert!(!guest.state().active);
    assert!(host.stop());
    assert!(!host.state().active);

    server_task.abort();
    echo_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ffi_relay_fallback_tunnel_roundtrip() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(300)).await;
    let (echo_addr, echo_task) = spawn_echo_server().await;

    let mut host_cfg = FfiP2pHostConfig::new(
        server_addr.to_string(),
        "ffi-relay",
        "s3cret",
        echo_addr.to_string(),
    );
    host_cfg.punch_window_ms = 60;
    host_cfg.force_relay = true;
    let host_task = tokio::spawn(start_p2p_host(host_cfg));
    tokio::time::sleep(Duration::from_millis(120)).await;

    let mut guest_cfg = FfiP2pGuestConfig::new(
        server_addr.to_string(),
        "ffi-relay",
        "s3cret",
        "127.0.0.1:0",
    );
    guest_cfg.punch_window_ms = 60;
    guest_cfg.force_relay = true;
    let guest = tokio::time::timeout(Duration::from_secs(5), start_p2p_guest(guest_cfg))
        .await
        .expect("guest start timeout")
        .expect("guest start");
    let host = tokio::time::timeout(Duration::from_secs(5), host_task)
        .await
        .expect("host task timeout")
        .expect("host task join")
        .expect("host start");

    let guest_state = guest.state();
    assert_eq!(guest_state.path, FfiTunnelPath::Relay);
    assert!(guest_state.peer_addr.is_none());
    let listen_addr = guest_state.local_listen_addr.expect("guest listen addr");
    let host_state = host.state();
    assert_eq!(host_state.path, FfiTunnelPath::Relay);
    assert!(host_state.peer_addr.is_none());

    assert_echo(&listen_addr, b"hello p2p relay ffi").await;
    assert_echo(&listen_addr, &vec![0x33; 4096]).await;

    guest.stop();
    host.stop();
    server_task.abort();
    echo_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ffi_wrong_token_is_rejected_with_auth_error() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(300)).await;
    let host_cfg = FfiP2pHostConfig::new(
        server_addr.to_string(),
        "ffi-auth",
        "right-token",
        "127.0.0.1:1",
    );
    let host_task = tokio::spawn(start_p2p_host(host_cfg));
    tokio::time::sleep(Duration::from_millis(120)).await;

    let guest_cfg = FfiP2pGuestConfig::new(
        server_addr.to_string(),
        "ffi-auth",
        "wrong-token",
        "127.0.0.1:0",
    );
    let err = tokio::time::timeout(Duration::from_secs(3), start_p2p_guest(guest_cfg))
        .await
        .expect("guest start timeout")
        .expect_err("guest must be rejected");
    assert!(
        matches!(err, CoreError::Auth(_)),
        "unexpected error: {err:?}"
    );

    host_task.abort();
    server_task.abort();
}

#[tokio::test]
async fn ffi_p2p_config_json_defaults_redaction_and_validation() {
    let host = p2p_host_config_from_json(
        r#"{"server":"127.0.0.1:7000","room":"demo","token":"secret-token","target":"127.0.0.1:3389"}"#,
    )
    .unwrap();
    assert_eq!(host.punch_window_ms, DEFAULT_FFI_PUNCH_WINDOW_MS);
    assert!(!host.force_relay);
    let debug = format!("{host:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("secret-token"));

    let guest = p2p_guest_config_from_json(
        r#"{"server":"127.0.0.1:7000","room":"demo","token":"secret-token","listen":"127.0.0.1:13389","punch_window_ms":800,"force_relay":true}"#,
    )
    .unwrap();
    assert_eq!(guest.punch_window_ms, 800);
    assert!(guest.force_relay);
    assert!(!format!("{guest:?}").contains("secret-token"));
    assert!(p2p_guest_config_from_json("{not json").is_err());

    let state = FfiP2pTunnelState {
        active: true,
        path: FfiTunnelPath::Direct,
        room: "demo".into(),
        peer_addr: Some("203.0.113.5:40000".into()),
        local_listen_addr: Some("127.0.0.1:13389".into()),
        target_addr: None,
    };
    let json = p2p_tunnel_state_to_json(&state).unwrap();
    assert!(json.contains("\"Direct\""));

    let bad_room = FfiP2pHostConfig::new("127.0.0.1:1", "", "tok", "127.0.0.1:1");
    assert!(matches!(
        start_p2p_host(bad_room).await,
        Err(CoreError::Protocol(_))
    ));
    let bad_token = FfiP2pHostConfig::new("127.0.0.1:1", "room", "", "127.0.0.1:1");
    assert!(matches!(
        start_p2p_host(bad_token).await,
        Err(CoreError::Protocol(_))
    ));
    let bad_listen = FfiP2pGuestConfig::new("127.0.0.1:1", "room", "tok", "");
    assert!(matches!(
        start_p2p_guest(bad_listen).await,
        Err(CoreError::Protocol(_))
    ));
}
