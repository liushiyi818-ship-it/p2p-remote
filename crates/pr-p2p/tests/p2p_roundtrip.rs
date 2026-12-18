use std::time::Duration;

use pr_core::CoreError;
use pr_p2p::{
    connect_guest, connect_host, run_guest_tunnel, run_host_tunnel, GuestConfig, HostConfig,
    P2pServer, P2pServerConfig, TunnelPath,
};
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

async fn assert_echo(addr: std::net::SocketAddr, payload: &[u8]) {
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
async fn direct_udp_roundtrip_and_survives_server_shutdown() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(500)).await;
    let (echo_addr, echo_task) = spawn_echo_server().await;

    let mut host_cfg = HostConfig::new(server_addr, "room-direct", "s3cret", echo_addr);
    host_cfg.punch_window = Duration::from_millis(400);
    let host_task = tokio::spawn(async move {
        let est = connect_host(&host_cfg).await.expect("host connect");
        assert_eq!(est.path, TunnelPath::Direct);
        let _ = run_host_tunnel(est.transport, host_cfg.target).await;
    });
    tokio::time::sleep(Duration::from_millis(120)).await;

    let mut guest_cfg = GuestConfig::new(server_addr, "room-direct", "s3cret");
    guest_cfg.punch_window = Duration::from_millis(400);
    let guest = tokio::time::timeout(Duration::from_secs(5), connect_guest(&guest_cfg))
        .await
        .expect("guest connect timeout")
        .expect("guest connect");
    assert_eq!(guest.path, TunnelPath::Direct);
    assert!(guest.peer_addr.is_some());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let guest_task = tokio::spawn(async move {
        let _ = run_guest_tunnel(guest.transport, listener).await;
    });

    // 直连数据面不依赖信令服务器：把服务端停掉后隧道仍应可收发。
    server_task.abort();
    tokio::time::sleep(Duration::from_millis(80)).await;

    assert_echo(local_addr, b"hello p2p direct").await;
    assert_echo(local_addr, &vec![0x5a; 5000]).await;

    guest_task.abort();
    host_task.abort();
    echo_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_fallback_roundtrip_when_udp_punch_disabled() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(300)).await;
    let (echo_addr, echo_task) = spawn_echo_server().await;

    let mut host_cfg = HostConfig::new(server_addr, "room-relay", "s3cret", echo_addr);
    host_cfg.punch_window = Duration::from_millis(60);
    host_cfg.force_relay = true;
    let host_task = tokio::spawn(async move {
        let est = connect_host(&host_cfg).await.expect("host connect");
        assert_eq!(est.path, TunnelPath::Relay);
        let _ = run_host_tunnel(est.transport, host_cfg.target).await;
    });
    tokio::time::sleep(Duration::from_millis(120)).await;

    let mut guest_cfg = GuestConfig::new(server_addr, "room-relay", "s3cret");
    guest_cfg.punch_window = Duration::from_millis(60);
    guest_cfg.force_relay = true;
    let guest = tokio::time::timeout(Duration::from_secs(5), connect_guest(&guest_cfg))
        .await
        .expect("guest connect timeout")
        .expect("guest connect");
    assert_eq!(guest.path, TunnelPath::Relay);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let guest_task = tokio::spawn(async move {
        let _ = run_guest_tunnel(guest.transport, listener).await;
    });

    assert_echo(local_addr, b"hello p2p relay").await;
    assert_echo(local_addr, &vec![0x33; 4096]).await;

    guest_task.abort();
    host_task.abort();
    echo_task.abort();
    server_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_token_is_rejected_by_host() {
    let (server_addr, server_task) = spawn_server(Duration::from_millis(300)).await;
    let host_cfg = HostConfig::new(
        server_addr,
        "room-auth",
        "right-token",
        "127.0.0.1:1".parse().unwrap(),
    );
    let host_task = tokio::spawn(async move {
        let _ = connect_host(&host_cfg).await;
    });
    tokio::time::sleep(Duration::from_millis(120)).await;

    let guest_cfg = GuestConfig::new(server_addr, "room-auth", "wrong-token");
    let err = tokio::time::timeout(Duration::from_secs(3), connect_guest(&guest_cfg))
        .await
        .expect("guest connect timeout")
        .expect_err("guest must be rejected");
    assert!(
        matches!(err, CoreError::Auth(_)),
        "unexpected error: {err:?}"
    );

    host_task.abort();
    server_task.abort();
}
