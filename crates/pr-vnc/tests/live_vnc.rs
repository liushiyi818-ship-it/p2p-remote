//! 真实 VNC 服务端联调测试（需显式 `--ignored` 并提供环境变量）。
//!
//! 示例：
//! 或 `PRDESK_VNC_PASSWORD=... cargo test -p pr-vnc --test live_vnc -- --ignored --nocapture`
//!
//! 可选环境变量：`PRDESK_VNC_PORT`、`PRDESK_VNC_SECURITY`（逗号分隔）、
//! `PRDESK_VNC_USER`、`PRDESK_VNC_TLS_CERT_SHA256`、`PRDESK_VNC_RSA_HOST_KEY_SHA256`、
//! `PRDESK_VNC_TIMEOUT_SECS`、`PRDESK_VNC_FRAMES`。

use std::env;
use std::net::SocketAddr;
use std::time::Duration;

use pr_core::CoreError;
use pr_vnc::{
    RsaAesServerKey, VncAuthConfig, VncConfig, VncCredentials, VncEncoding, VncEvent,
    VncSecurityType, VncTcpClient, VncTlsConfig, DEFAULT_VNC_PORT,
};

fn parse_sha256_values(raw: &str) -> Vec<[u8; 32]> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let cleaned: String = s
                .chars()
                .filter(|c| *c != ':' && *c != '-' && !c.is_whitespace())
                .collect();
            assert_eq!(cleaned.len(), 64, "SHA-256 pin must have 64 hex chars");
            let mut out = [0u8; 32];
            for (i, byte) in out.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16)
                    .expect("SHA-256 pin must be hex");
            }
            out
        })
        .collect()
}

fn parse_security_list(raw: &str) -> Vec<VncSecurityType> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|token| {
            let normalized: String = token
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            match normalized.as_str() {
                "vencrypt" => VncSecurityType::VeNCrypt,
                "rsaaes" | "ra2" => VncSecurityType::RsaAes,
                "rsaaesnoencrypt" | "ra2ne" => VncSecurityType::RsaAesNoEncrypt,
                "rsaaes256" | "ra2256" => VncSecurityType::RsaAes256,
                "rsaaes256noencrypt" | "ra2ne256" | "ra2256ne" => {
                    VncSecurityType::RsaAes256NoEncrypt
                }
                "vncauth" => VncSecurityType::VncAuth,
                "none" => VncSecurityType::None,
                other => panic!("unsupported PRDESK_VNC_SECURITY token: {other}"),
            }
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
#[ignore = "requires a live VNC server; configure PRDESK_VNC_HOST and credentials"]
async fn live_vnc_server_connects_and_receives_frames() {
    let host = env::var("PRDESK_VNC_HOST").expect("set PRDESK_VNC_HOST to a live VNC server");
    let port: u16 = env::var("PRDESK_VNC_PORT")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| v.trim().parse().expect("PRDESK_VNC_PORT must be u16"))
        .unwrap_or(DEFAULT_VNC_PORT);
    let addr: SocketAddr = tokio::net::lookup_host((host.as_str(), port))
        .await
        .expect("resolve PRDESK_VNC_HOST")
        .next()
        .expect("PRDESK_VNC_HOST resolved to no address");

    let mut config = VncConfig::lan_default(&host);
    config.port = port;
    if let Some(raw) = env::var("PRDESK_VNC_SECURITY")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        config.preferred_security = parse_security_list(&raw);
    }

    let username = env::var("PRDESK_VNC_USER").unwrap_or_default();
    let credentials = env::var("PRDESK_VNC_PASSWORD")
        .ok()
        .map(|password| VncCredentials::new(username, password));
    let tls_pins = env::var("PRDESK_VNC_TLS_CERT_SHA256")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| parse_sha256_values(&v))
        .unwrap_or_default();
    let tls = if tls_pins.is_empty() {
        VncTlsConfig::system_roots()
    } else {
        VncTlsConfig::pinned_sha256(tls_pins)
    };
    let auth = VncAuthConfig { credentials, tls };

    let rsa_pins = env::var("PRDESK_VNC_RSA_HOST_KEY_SHA256")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| parse_sha256_values(&v))
        .unwrap_or_default();
    let verify_rsa_host_key = move |key: &RsaAesServerKey| {
        let fingerprint = key.fingerprint_sha256();
        if rsa_pins.is_empty() {
            return Err(CoreError::Auth(format!(
                "RSA-AES host key fingerprint {} (RealVNC: {}); set PRDESK_VNC_RSA_HOST_KEY_SHA256",
                key.fingerprint_sha256_hex(),
                key.realvnc_fingerprint()
            )));
        }
        if rsa_pins.contains(&fingerprint) {
            Ok(())
        } else {
            Err(CoreError::Auth(format!(
                "RSA-AES host key fingerprint mismatch: {}",
                key.fingerprint_sha256_hex()
            )))
        }
    };

    let timeout = Duration::from_secs(
        env::var("PRDESK_VNC_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(15),
    );
    let frames: u32 = env::var("PRDESK_VNC_FRAMES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1);

    let mut client =
        VncTcpClient::connect_with_timeout(addr, config, &auth, verify_rsa_host_key, timeout)
            .await
            .expect("live VNC connect/auth failed");
    let init = client.server_init();
    eprintln!(
        "VNC live connected: security={:?} encrypted={} desktop=\"{}\" {}x{}",
        client.security_type(),
        client.is_encrypted(),
        init.name,
        init.width,
        init.height
    );
    if let Some(fingerprint) = client.peer_certificate_sha256() {
        eprintln!("VeNCrypt TLS cert sha256={}", hex(&fingerprint));
    }

    let mut received = 0u32;
    while received < frames {
        let message = tokio::time::timeout(timeout, client.read_server_message())
            .await
            .expect("timed out waiting for live VNC server message")
            .expect("failed reading live VNC server message");
        match message {
            Some(VncEvent::FramebufferUpdated { rectangles }) => {
                received += 1;
                let fb = client.framebuffer();
                let (width, height) = (fb.width(), fb.height());
                assert_eq!(fb.as_bytes().len(), width as usize * height as usize * 4);
                eprintln!(
                    "frame {received}/{frames}: {width}x{height}, rectangles={}",
                    rectangles.len()
                );
                if received < frames {
                    let resized = rectangles
                        .iter()
                        .any(|r| r.encoding == VncEncoding::DesktopSize as i32);
                    client
                        .request_framebuffer_update(!resized)
                        .await
                        .expect("failed requesting next framebuffer update");
                }
            }
            Some(VncEvent::Bell) => eprintln!("server bell"),
            Some(VncEvent::ClipboardText(text)) => {
                eprintln!("clipboard text: {} bytes", text.len())
            }
            None => panic!("VNC server closed before {frames} frame(s) were received"),
        }
    }
    client.close().await.expect("failed closing VNC socket");
}
