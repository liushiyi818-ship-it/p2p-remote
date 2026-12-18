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

struct TunnelFixture {
    local_addr: std::net::SocketAddr,
    tasks: Vec<JoinHandle<()>>,
}

impl TunnelFixture {
    fn shutdown(self) {
        for task in self.tasks {
            task.abort();
        }
    }
}

async fn spawn_tunnel_fixture(room: &'static str, force_relay: bool) -> TunnelFixture {
    let server_timeout = if force_relay {
        Duration::from_millis(300)
    } else {
        Duration::from_millis(500)
    };
    let punch_window = if force_relay {
        Duration::from_millis(60)
    } else {
        Duration::from_millis(400)
    };
    let expected_path = if force_relay {
        TunnelPath::Relay
    } else {
        TunnelPath::Direct
    };
    let (server_addr, server_task) = spawn_server(server_timeout).await;
    let (echo_addr, echo_task) = spawn_echo_server().await;

    let mut host_cfg = HostConfig::new(server_addr, room, "s3cret", echo_addr);
    host_cfg.punch_window = punch_window;
    host_cfg.force_relay = force_relay;
    let host_task = tokio::spawn(async move {
        let est = connect_host(&host_cfg).await.expect("host connect");
        assert_eq!(est.path, expected_path);
        let _ = run_host_tunnel(est.transport, host_cfg.target).await;
    });
    tokio::time::sleep(Duration::from_millis(120)).await;

    let mut guest_cfg = GuestConfig::new(server_addr, room, "s3cret");
    guest_cfg.punch_window = punch_window;
    guest_cfg.force_relay = force_relay;
    let guest = tokio::time::timeout(Duration::from_secs(5), connect_guest(&guest_cfg))
        .await
        .expect("guest connect timeout")
        .expect("guest connect");
    assert_eq!(guest.path, expected_path);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let guest_task = tokio::spawn(async move {
        let _ = run_guest_tunnel(guest.transport, listener).await;
    });

    TunnelFixture {
        local_addr,
        tasks: vec![server_task, echo_task, host_task, guest_task],
    }
}

async fn echo_payload(addr: std::net::SocketAddr, size: usize, seed: u8) {
    let payload: Vec<u8> = (0..size)
        .map(|i| {
            ((i as u32)
                .wrapping_mul(31)
                .wrapping_add(u32::from(seed) * 17)
                & 0xff) as u8
        })
        .collect();
    let stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .expect("connect local tunnel timeout")
        .expect("connect local tunnel");
    stream.set_nodelay(true).unwrap();
    let (mut reader, mut writer) = stream.into_split();
    let expected = payload.clone();
    let write_task = tokio::spawn(async move {
        writer.write_all(&expected).await.unwrap();
        let _ = writer.shutdown().await;
    });
    let mut received = vec![0u8; size];
    tokio::time::timeout(Duration::from_secs(20), reader.read_exact(&mut received))
        .await
        .expect("echo read timeout")
        .expect("echo read");
    tokio::time::timeout(Duration::from_secs(5), write_task)
        .await
        .expect("echo write timeout")
        .expect("echo write task");
    assert_eq!(received, payload, "payload mismatch for seed {seed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_tunnel_multiplexes_concurrent_streams_with_half_close() {
    let fixture = spawn_tunnel_fixture("room-stress-direct", false).await;
    let mut tasks = Vec::new();
    for seed in 0..4u8 {
        let addr = fixture.local_addr;
        tasks.push(tokio::spawn(async move {
            echo_payload(addr, 32 * 1024, seed).await;
        }));
    }
    for task in tasks {
        tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("concurrent direct stream timed out")
            .expect("concurrent direct stream failed");
    }
    for seed in 0..6u8 {
        echo_payload(fixture.local_addr, 300, 100 + seed).await;
    }
    fixture.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_tunnel_multiplexes_concurrent_streams_with_half_close() {
    let fixture = spawn_tunnel_fixture("room-stress-relay", true).await;
    let mut tasks = Vec::new();
    for seed in 0..4u8 {
        let addr = fixture.local_addr;
        tasks.push(tokio::spawn(async move {
            echo_payload(addr, 16 * 1024, 50 + seed).await;
        }));
    }
    for task in tasks {
        tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("concurrent relay stream timed out")
            .expect("concurrent relay stream failed");
    }
    for seed in 0..4u8 {
        echo_payload(fixture.local_addr, 512, 200 + seed).await;
    }
    fixture.shutdown();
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
