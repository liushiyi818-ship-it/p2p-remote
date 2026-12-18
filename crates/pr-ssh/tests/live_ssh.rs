//! 真实 SSH 服务端联调（按需运行，凭据只从环境变量或私钥文件读取）。
//!
//! ```bash
//! PRDESK_SSH_HOST=192.168.1.30 PRDESK_SSH_USER=alice PRDESK_SSH_PASSWORD=... \
//! PRDESK_SSH_HOST_KEY_SHA256=<64hex> \
//! cargo test -p pr-ssh --test live_ssh -- --ignored --nocapture
//! ```
//!
//! 可选环境变量：`PRDESK_SSH_PORT`（默认 22）、`PRDESK_SSH_KEY_FILE`（配合可选
//! `PRDESK_SSH_KEY_PASSPHRASE` 使用公钥认证）、`PRDESK_SSH_COMMAND`（默认 `uname -a`）、
//! `PRDESK_SSH_SFTP_PATH`（设置后额外打开 SFTP 子系统并列举该远端目录）。

use std::net::ToSocketAddrs;
use std::time::Duration;

use pr_ssh::{SshAuth, SshClient, SshConfig, DEFAULT_SSH_PORT};

#[tokio::test]
#[ignore = "requires a real SSH server and PRDESK_SSH_* environment variables"]
async fn ssh_live_connect_and_run_command() {
    let host = std::env::var("PRDESK_SSH_HOST").expect("PRDESK_SSH_HOST is required");
    let user = std::env::var("PRDESK_SSH_USER").expect("PRDESK_SSH_USER is required");
    let port: u16 = std::env::var("PRDESK_SSH_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_SSH_PORT);
    let expected_hex = std::env::var("PRDESK_SSH_HOST_KEY_SHA256")
        .expect("PRDESK_SSH_HOST_KEY_SHA256 is required for host key pinning")
        .trim()
        .to_ascii_lowercase();
    let command = std::env::var("PRDESK_SSH_COMMAND").unwrap_or_else(|_| "uname -a".to_string());

    let auth = match std::env::var("PRDESK_SSH_KEY_FILE") {
        Ok(key_file) => match std::env::var("PRDESK_SSH_KEY_PASSPHRASE") {
            Ok(passphrase) => SshAuth::public_key_file_with_passphrase(key_file, passphrase),
            Err(_) => SshAuth::public_key_file(key_file),
        },
        Err(_) => {
            let password = std::env::var("PRDESK_SSH_PASSWORD")
                .expect("PRDESK_SSH_PASSWORD or PRDESK_SSH_KEY_FILE is required");
            SshAuth::password(password)
        }
    };

    let addr = format!("{host}:{port}")
        .to_socket_addrs()
        .expect("failed to resolve PRDESK_SSH_HOST")
        .next()
        .expect("no socket address resolved");

    let client = SshClient::connect_with_timeout(
        addr,
        {
            let mut config = SshConfig::default_terminal(&host, &user);
            config.port = port;
            config
        },
        auth,
        move |key| {
            let actual = key.fingerprint_sha256_hex();
            if actual == expected_hex {
                Ok(())
            } else {
                Err(pr_core::CoreError::Auth(format!(
                    "SSH host key fingerprint mismatch: expected {expected_hex}, got {actual}"
                )))
            }
        },
        Duration::from_secs(10),
    )
    .await
    .expect("SSH connect/auth failed");

    println!(
        "SSH live OK -> {host}:{port}, host_key={}, OpenSSH={}",
        client.server_key().algorithm(),
        client.server_key().openssh_fingerprint()
    );

    let output = client
        .run_command(&command)
        .await
        .expect("run_command failed");
    println!("stdout: {}", String::from_utf8_lossy(&output.stdout));
    eprintln!("stderr: {}", String::from_utf8_lossy(&output.stderr));
    println!("exit_status: {:?}", output.exit_status);
    assert_eq!(output.exit_status, Some(0));

    if let Ok(sftp_path) = std::env::var("PRDESK_SSH_SFTP_PATH") {
        let mut sftp = client
            .open_sftp()
            .await
            .expect("open SFTP subsystem failed");
        let canonical = sftp
            .canonicalize(&sftp_path)
            .await
            .expect("SFTP canonicalize failed");
        let mut entries = sftp
            .list_dir(&canonical)
            .await
            .expect("SFTP list_dir failed");
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        println!("SFTP list {canonical}: {} entries", entries.len());
        for entry in entries {
            println!(
                "{}\t{}\t{}",
                if entry.is_dir { "d" } else { "-" },
                entry.size_bytes,
                entry.name
            );
        }
        sftp.close().await.expect("SFTP close failed");
    }

    client.disconnect().await.expect("SSH disconnect failed");
}
