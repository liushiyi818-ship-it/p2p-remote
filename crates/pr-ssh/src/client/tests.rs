use std::sync::{Arc, Mutex};
use std::time::Duration;

use pr_core::CoreError;
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, ChannelOpenHandle, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::{SshAuth, SshClient, SshShellEvent};
use crate::{SshConfig, TunnelSpec};

const TEST_PASSWORD: &str = "s3cret";
const TEST_USER: &str = "alice";

async fn spawn_test_ssh_server() -> (
    std::net::SocketAddr,
    String,
    Arc<Mutex<Vec<(String, u32)>>>,
    oneshot::Sender<()>,
) {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let server_fp: [u8; 32] = Sha256::digest(key.public_key().to_bytes().unwrap()).into();
    let server_fp_hex: String = server_fp.iter().map(|b| format!("{b:02x}")).collect();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(10)),
        auth_rejection_time: Duration::from_millis(5),
        auth_rejection_time_initial: Some(Duration::from_millis(0)),
        keys: vec![key],
        ..Default::default()
    });
    let targets: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(Vec::new()));
    let targets_for_task = Arc::clone(&targets);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((socket, _)) = accepted else { break };
                    let config = Arc::clone(&config);
                    let targets = Arc::clone(&targets_for_task);
                    tokio::spawn(async move {
                        let handler = TestSshServer { targets };
                        let _ = server::run_stream(config, socket, handler).await;
                    });
                }
            }
        }
    });
    (addr, server_fp_hex, targets, shutdown_tx)
}

fn accept_host_key(
    expected_hex: String,
) -> impl Fn(&super::SshServerKey) -> pr_core::Result<()> + Send {
    move |key: &super::SshServerKey| {
        if key.fingerprint_sha256_hex() == expected_hex {
            Ok(())
        } else {
            Err(CoreError::Auth(format!(
                "SSH host key fingerprint mismatch: {}",
                key.fingerprint_sha256_hex()
            )))
        }
    }
}

struct TestSshServer {
    targets: Arc<Mutex<Vec<(String, u32)>>>,
}

impl server::Handler for TestSshServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user == TEST_USER && password == TEST_PASSWORD {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if user == TEST_USER {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data);
        if command == "reject" {
            session.channel_failure(channel)?;
            session.eof(channel)?;
            session.close(channel)?;
            return Ok(());
        }
        session.channel_success(channel)?;
        let status = if command == "status7" {
            session.data(channel, b"partial".to_vec())?;
            7
        } else {
            session.data(channel, format!("ran:{command}").into_bytes())?;
            session.extended_data(channel, 1, b"stderr-line".to_vec())?;
            0
        };
        session.exit_status_request(channel, status)?;
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let mut echoed = b"echo:".to_vec();
        echoed.extend_from_slice(data);
        session.data(channel, echoed)?;
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        _channel: Channel<server::Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if port_to_connect == 0 {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        }
        if let Ok(mut targets) = self.targets.lock() {
            targets.push((host_to_connect.to_string(), port_to_connect));
        }
        reply.accept().await;
        Ok(())
    }
}

#[tokio::test]
async fn ssh_client_password_exec_and_host_key_pin() {
    let (addr, fp_hex, _targets, _shutdown) = spawn_test_ssh_server().await;
    let mut config = SshConfig::default_terminal("127.0.0.1", TEST_USER);
    config.port = addr.port();

    let bad = SshClient::connect_with_timeout(
        addr,
        config.clone(),
        SshAuth::password(TEST_PASSWORD),
        accept_host_key("00".repeat(32)),
        Duration::from_secs(3),
    )
    .await;
    let err = match bad {
        Ok(_) => panic!("mismatched host key must be rejected"),
        Err(err) => err,
    };
    assert!(
        matches!(&err, CoreError::Auth(msg) if msg.contains("mismatch")),
        "unexpected error: {err:?}"
    );

    let wrong = SshClient::connect_with_timeout(
        addr,
        config.clone(),
        SshAuth::password("wrong"),
        accept_host_key(fp_hex.clone()),
        Duration::from_secs(3),
    )
    .await;
    let err = match wrong {
        Ok(_) => panic!("wrong password must fail"),
        Err(err) => err,
    };
    assert!(
        matches!(&err, CoreError::Auth(msg) if msg.contains("using password")),
        "unexpected error: {err:?}"
    );

    let client = SshClient::connect_with_timeout(
        addr,
        config,
        SshAuth::password(TEST_PASSWORD),
        accept_host_key(fp_hex.clone()),
        Duration::from_secs(3),
    )
    .await
    .unwrap();
    assert_eq!(client.server_key().fingerprint_sha256_hex(), fp_hex);
    assert_eq!(client.server_key().algorithm(), "ssh-ed25519");
    assert!(client
        .server_key()
        .openssh_fingerprint()
        .starts_with("SHA256:"));
    assert!(!client.is_closed());

    let out = client.run_command("whoami").await.unwrap();
    assert_eq!(out.stdout, b"ran:whoami");
    assert_eq!(out.stderr, b"stderr-line");
    assert_eq!(out.exit_status, Some(0));

    let out = client.run_command("status7").await.unwrap();
    assert_eq!(out.stdout, b"partial");
    assert_eq!(out.exit_status, Some(7));

    let rejected = client.run_command("reject").await;
    assert!(
        matches!(&rejected, Err(CoreError::Protocol(msg)) if msg.contains("rejected")),
        "unexpected error: {rejected:?}"
    );

    client.disconnect().await.unwrap();
}

#[tokio::test]
async fn ssh_client_public_key_shell_and_tunnel_forwarding() {
    let (addr, fp_hex, targets, _shutdown) = spawn_test_ssh_server().await;
    let mut config = SshConfig::default_terminal("127.0.0.1", TEST_USER);
    config.port = addr.port();

    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let pem = key.to_openssh(LineEnding::LF).unwrap();
    let key_path = std::env::temp_dir().join(format!(
        "prdesk_test_ssh_key_{}_{}",
        std::process::id(),
        addr.port()
    ));
    std::fs::write(&key_path, pem.as_bytes()).unwrap();

    let client = SshClient::connect_with_timeout(
        addr,
        config,
        SshAuth::public_key_file(&key_path),
        accept_host_key(fp_hex),
        Duration::from_secs(3),
    )
    .await
    .unwrap();
    let _ = std::fs::remove_file(&key_path);

    let mut shell = client.open_shell("xterm-256color", 100, 30).await.unwrap();
    assert_eq!(shell.term(), "xterm-256color");
    assert_eq!(shell.size(), (100, 30));
    shell.write(b"hi").await.unwrap();
    let event = shell.read_event().await.unwrap().unwrap();
    assert_eq!(event, SshShellEvent::Data(b"echo:hi".to_vec()));
    shell.resize(132, 40).await.unwrap();
    assert_eq!(shell.size(), (132, 40));
    shell.close().await.unwrap();

    let forward = client
        .serve_local_forward(&TunnelSpec::vnc_default(0))
        .await;
    // TunnelSpec::vnc_default(0) binds 127.0.0.1:0 (ephemeral port).
    let forward = forward.unwrap();
    let local_addr = forward.local_addr();
    assert_ne!(local_addr.port(), 0);

    let mut local = TcpStream::connect(local_addr).await.unwrap();
    local.write_all(b"ping").await.unwrap();
    let mut buf = vec![0u8; 64];
    let n = local.read(&mut buf).await.unwrap();
    assert_eq!(&buf[..n], b"echo:ping");
    assert_eq!(
        targets.lock().unwrap().as_slice(),
        &[("127.0.0.1".to_string(), 5900)]
    );
    local.shutdown().await.unwrap();
    forward.close().await;

    client.disconnect().await.unwrap();
}
