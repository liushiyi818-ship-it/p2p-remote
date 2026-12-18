use std::collections::{HashMap, HashSet};
use std::future::Future;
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
                        let handler = TestSshServer {
                            targets,
                            sftp_channel: None,
                            sftp: None,
                        };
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
    sftp_channel: Option<ChannelId>,
    sftp: Option<TestSftpServer>,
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

    fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        let result = if name == "sftp" {
            self.sftp_channel = Some(channel);
            self.sftp = Some(TestSftpServer::new());
            session.channel_success(channel)
        } else {
            session.channel_failure(channel)
        };
        async move { result }
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.sftp_channel == Some(channel) {
            if let Some(sftp) = self.sftp.as_mut() {
                for response in sftp.handle_bytes(data) {
                    session.data(channel, response)?;
                }
            }
            return Ok(());
        }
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

#[tokio::test]
async fn ssh_client_sftp_file_and_directory_operations() {
    let (addr, fp_hex, _targets, _shutdown) = spawn_test_ssh_server().await;
    let mut config = SshConfig::default_terminal("127.0.0.1", TEST_USER);
    config.port = addr.port();

    let client = SshClient::connect_with_timeout(
        addr,
        config,
        SshAuth::password(TEST_PASSWORD),
        accept_host_key(fp_hex),
        Duration::from_secs(3),
    )
    .await
    .unwrap();
    let mut sftp = client.open_sftp().await.unwrap();

    assert_eq!(sftp.canonicalize("/subdir").await.unwrap(), "/subdir");

    let root = sftp.list_dir("/").await.unwrap();
    let hello = root.iter().find(|e| e.name == "hello.txt").unwrap();
    assert!(!hello.is_dir);
    assert_eq!(hello.size_bytes, 10);
    let subdir = root.iter().find(|e| e.name == "subdir").unwrap();
    assert!(subdir.is_dir);

    let sub_entries = sftp.list_dir("/subdir").await.unwrap();
    assert_eq!(sub_entries.len(), 1);
    assert_eq!(sub_entries[0].name, "note.txt");
    assert_eq!(sub_entries[0].size_bytes, 4);

    assert_eq!(sftp.read_file("/hello.txt").await.unwrap(), b"hello sftp");
    let attrs = sftp.stat("/hello.txt").await.unwrap();
    assert_eq!(attrs.size_bytes, 10);
    assert!(!attrs.is_dir);
    assert_eq!(attrs.permissions, Some(0o100644));
    assert!(sftp.stat("/subdir").await.unwrap().is_dir);

    sftp.write_file("/upload.txt", b"uploaded data")
        .await
        .unwrap();
    assert_eq!(
        sftp.read_file("/upload.txt").await.unwrap(),
        b"uploaded data"
    );
    assert_eq!(sftp.stat("/upload.txt").await.unwrap().size_bytes, 13);

    sftp.create_dir("/newdir").await.unwrap();
    assert!(sftp
        .list_dir("/")
        .await
        .unwrap()
        .iter()
        .any(|e| e.name == "newdir" && e.is_dir));
    sftp.remove_dir("/newdir").await.unwrap();

    sftp.remove_file("/upload.txt").await.unwrap();
    let missing = sftp.read_file("/upload.txt").await.unwrap_err();
    assert!(
        matches!(&missing, CoreError::Protocol(msg) if msg.contains("SFTP error 2")),
        "unexpected error: {missing:?}"
    );

    sftp.close().await.unwrap();
    client.disconnect().await.unwrap();
}

const T_INIT: u8 = 1;
const T_VERSION: u8 = 2;
const T_OPEN: u8 = 3;
const T_CLOSE: u8 = 4;
const T_READ: u8 = 5;
const T_WRITE: u8 = 6;
const T_OPENDIR: u8 = 11;
const T_READDIR: u8 = 12;
const T_REMOVE: u8 = 13;
const T_MKDIR: u8 = 14;
const T_RMDIR: u8 = 15;
const T_REALPATH: u8 = 16;
const T_STAT: u8 = 17;
const T_STATUS: u8 = 101;
const T_HANDLE: u8 = 102;
const T_DATA: u8 = 103;
const T_NAME: u8 = 104;
const T_ATTRS: u8 = 105;

enum TestSftpHandle {
    File { path: String, writable: bool },
    Dir { path: String, sent: bool },
}

struct TestSftpServer {
    buf: Vec<u8>,
    files: HashMap<String, Vec<u8>>,
    dirs: HashSet<String>,
    handles: HashMap<u32, TestSftpHandle>,
    next_handle: u32,
}

impl TestSftpServer {
    fn new() -> Self {
        let mut files = HashMap::new();
        files.insert("/hello.txt".to_string(), b"hello sftp".to_vec());
        files.insert("/subdir/note.txt".to_string(), b"note".to_vec());
        let mut dirs = HashSet::new();
        dirs.insert("/".to_string());
        dirs.insert("/subdir".to_string());
        Self {
            buf: Vec::new(),
            files,
            dirs,
            handles: HashMap::new(),
            next_handle: 0,
        }
    }

    fn handle_bytes(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let mut responses = Vec::new();
        loop {
            if self.buf.len() < 4 {
                break;
            }
            let len =
                u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
            if len == 0 || len > 4 * 1024 * 1024 || self.buf.len() < 4 + len {
                if len == 0 || len > 4 * 1024 * 1024 {
                    self.buf.clear();
                }
                break;
            }
            let payload = self.buf[4..4 + len].to_vec();
            self.buf.drain(..4 + len);
            if let Some(packet) = self.process(&payload) {
                let mut framed = Vec::with_capacity(packet.len() + 4);
                test_put_u32(&mut framed, packet.len() as u32);
                framed.extend_from_slice(&packet);
                responses.push(framed);
            }
        }
        responses
    }

    fn alloc_handle(&mut self) -> u32 {
        self.next_handle += 1;
        self.next_handle
    }

    fn process(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let mut r = TestReader::new(payload);
        let kind = r.u8()?;
        if kind == T_INIT {
            let _version = r.u32()?;
            let mut p = vec![T_VERSION];
            test_put_u32(&mut p, 3);
            return Some(p);
        }
        let id = r.u32()?;
        match kind {
            T_OPEN => {
                let path = test_path(r.string()?);
                let pflags = r.u32()?;
                let _attrs = r.u32()?;
                let writable = pflags & 0x2 != 0;
                if writable {
                    if pflags & 0x8 != 0 && !self.files.contains_key(&path) {
                        self.files.insert(path.clone(), Vec::new());
                    }
                    if pflags & 0x10 != 0 && self.files.contains_key(&path) {
                        self.files.insert(path.clone(), Vec::new());
                    }
                }
                if !self.files.contains_key(&path) {
                    return Some(test_status(id, 2, "no such file"));
                }
                let hid = self.alloc_handle();
                self.handles
                    .insert(hid, TestSftpHandle::File { path, writable });
                Some(test_handle(id, hid))
            }
            T_CLOSE => {
                let hid = test_handle_id(&mut r)?;
                self.handles.remove(&hid);
                Some(test_status(id, 0, "OK"))
            }
            T_READ => {
                let hid = test_handle_id(&mut r)?;
                let offset = r.u64()? as usize;
                let len = r.u32()? as usize;
                let path = match self.handles.get(&hid) {
                    Some(TestSftpHandle::File { path, .. }) => path.clone(),
                    _ => return Some(test_status(id, 4, "bad handle")),
                };
                let Some(file) = self.files.get(&path) else {
                    return Some(test_status(id, 2, "no such file"));
                };
                if offset >= file.len() {
                    return Some(test_status(id, 1, "EOF"));
                }
                let end = file.len().min(offset.saturating_add(len));
                Some(test_data(id, &file[offset..end]))
            }
            T_WRITE => {
                let hid = test_handle_id(&mut r)?;
                let offset = r.u64()? as usize;
                let data = r.string()?.to_vec();
                let path = match self.handles.get(&hid) {
                    Some(TestSftpHandle::File {
                        path,
                        writable: true,
                        ..
                    }) => path.clone(),
                    _ => return Some(test_status(id, 4, "not writable")),
                };
                let file = self.files.entry(path).or_default();
                if offset > file.len() {
                    file.resize(offset, 0);
                }
                let end = offset + data.len();
                if end > file.len() {
                    file.resize(end, 0);
                }
                file[offset..end].copy_from_slice(&data);
                Some(test_status(id, 0, "OK"))
            }
            T_STAT => {
                let path = test_path(r.string()?);
                if let Some(file) = self.files.get(&path) {
                    Some(test_attrs(id, file.len() as u64, 0o100644))
                } else if self.dirs.contains(&path) {
                    Some(test_attrs(id, 0, 0o040755))
                } else {
                    Some(test_status(id, 2, "no such file"))
                }
            }
            T_REALPATH => {
                let path = test_path(r.string()?);
                Some(test_name_single(id, &path))
            }
            T_OPENDIR => {
                let path = test_path(r.string()?);
                if !self.dirs.contains(&path) {
                    return Some(test_status(id, 2, "no such directory"));
                }
                let hid = self.alloc_handle();
                self.handles
                    .insert(hid, TestSftpHandle::Dir { path, sent: false });
                Some(test_handle(id, hid))
            }
            T_READDIR => {
                let hid = test_handle_id(&mut r)?;
                let dir_path = match self.handles.get_mut(&hid) {
                    Some(TestSftpHandle::Dir { path, sent }) => {
                        if *sent {
                            return Some(test_status(id, 1, "EOF"));
                        }
                        *sent = true;
                        path.clone()
                    }
                    _ => return Some(test_status(id, 4, "bad handle")),
                };
                let mut entries: Vec<(String, u64, u32)> = Vec::new();
                for (path, data) in &self.files {
                    if parent_path(path) == dir_path {
                        entries.push((path_name(path).to_string(), data.len() as u64, 0o100644));
                    }
                }
                for dir in &self.dirs {
                    if dir != &dir_path && parent_path(dir) == dir_path {
                        entries.push((path_name(dir).to_string(), 0, 0o040755));
                    }
                }
                let mut p = vec![T_NAME];
                test_put_u32(&mut p, id);
                test_put_u32(&mut p, entries.len() as u32);
                for (name, size, perms) in entries {
                    test_put_string(&mut p, name.as_bytes());
                    test_put_string(&mut p, name.as_bytes());
                    test_put_u32(&mut p, 0x5);
                    test_put_u64(&mut p, size);
                    test_put_u32(&mut p, perms);
                }
                Some(p)
            }
            T_MKDIR => {
                let path = test_path(r.string()?);
                let _attrs = r.u32()?;
                self.dirs.insert(path);
                Some(test_status(id, 0, "OK"))
            }
            T_RMDIR => {
                let path = test_path(r.string()?);
                if self.dirs.remove(&path) {
                    Some(test_status(id, 0, "OK"))
                } else {
                    Some(test_status(id, 2, "no such directory"))
                }
            }
            T_REMOVE => {
                let path = test_path(r.string()?);
                if self.files.remove(&path).is_some() {
                    Some(test_status(id, 0, "OK"))
                } else {
                    Some(test_status(id, 2, "no such file"))
                }
            }
            _ => Some(test_status(id, 8, "unsupported operation")),
        }
    }
}

fn test_status(id: u32, code: u32, message: &str) -> Vec<u8> {
    let mut p = vec![T_STATUS];
    test_put_u32(&mut p, id);
    test_put_u32(&mut p, code);
    test_put_string(&mut p, message.as_bytes());
    test_put_string(&mut p, b"");
    p
}

fn test_handle(id: u32, hid: u32) -> Vec<u8> {
    let mut p = vec![T_HANDLE];
    test_put_u32(&mut p, id);
    test_put_string(&mut p, &hid.to_be_bytes());
    p
}

fn test_data(id: u32, data: &[u8]) -> Vec<u8> {
    let mut p = vec![T_DATA];
    test_put_u32(&mut p, id);
    test_put_string(&mut p, data);
    p
}

fn test_attrs(id: u32, size: u64, perms: u32) -> Vec<u8> {
    let mut p = vec![T_ATTRS];
    test_put_u32(&mut p, id);
    test_put_u32(&mut p, 0x5);
    test_put_u64(&mut p, size);
    test_put_u32(&mut p, perms);
    p
}

fn test_name_single(id: u32, name: &str) -> Vec<u8> {
    let mut p = vec![T_NAME];
    test_put_u32(&mut p, id);
    test_put_u32(&mut p, 1);
    test_put_string(&mut p, name.as_bytes());
    test_put_string(&mut p, name.as_bytes());
    test_put_u32(&mut p, 0);
    p
}

fn test_handle_id(r: &mut TestReader<'_>) -> Option<u32> {
    let handle = r.string()?;
    if handle.len() != 4 {
        return None;
    }
    Some(u32::from_be_bytes([
        handle[0], handle[1], handle[2], handle[3],
    ]))
}

fn test_path(raw: &[u8]) -> String {
    let raw = String::from_utf8_lossy(raw);
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return "/".to_string();
    }
    let mut path = if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    };
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    path
}

fn parent_path(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(idx) => &path[..idx],
        None => "/",
    }
}

fn path_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

struct TestReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> TestReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn u8(&mut self) -> Option<u8> {
        if self.remaining() < 1 {
            return None;
        }
        let value = self.buf[self.pos];
        self.pos += 1;
        Some(value)
    }

    fn u32(&mut self) -> Option<u32> {
        if self.remaining() < 4 {
            return None;
        }
        let data = &self.buf[self.pos..self.pos + 4];
        self.pos += 4;
        Some(u32::from_be_bytes([data[0], data[1], data[2], data[3]]))
    }

    fn u64(&mut self) -> Option<u64> {
        if self.remaining() < 8 {
            return None;
        }
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&self.buf[self.pos..self.pos + 8]);
        self.pos += 8;
        Some(u64::from_be_bytes(bytes))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let len = self.u32()? as usize;
        if self.remaining() < len {
            return None;
        }
        let data = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Some(data)
    }
}

fn test_put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn test_put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn test_put_string(out: &mut Vec<u8>, data: &[u8]) {
    test_put_u32(out, data.len() as u32);
    out.extend_from_slice(data);
}
