//! 进程内 ironrdp-server 回环集成测试：TLS 指纹固定、严格校验与 NLA/CredSSP 连接。

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use ironrdp_server::{
    Credentials, DesktopSize, DisplayContext, DisplayUpdate, RdpServer, RdpServerDisplay,
    RdpServerDisplayUpdates, RdpServerHandle, ServerResult, TlsIdentityCtx,
};
use pr_core::CoreError;
use pr_rdp::{RdpConfig, RdpSession};

const CERT_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDJzCCAg+gAwIBAgIUWyyvrjdh2/+4T7/oXBMIadO5984wDQYJKoZIhvcNAQEL
BQAwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIxODA2NDkwNFoYDzIxMjYx
MTI0MDY0OTA0WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwggEiMA0GCSqGSIb3DQEB
AQUAA4IBDwAwggEKAoIBAQCPd+YaHnKE/bvlrMAOkM3z8VDb7+mY2O1nJhd9VlTr
bZQeuLErmzUZZ4BrMexp7DrAd17OFVELgjSM4I/C/+AbEiEKztcdJj9IlyqVYSqs
JC49pP4BJNeDgHrTyxRzfWDxXvGm1GdVSFdY5g0pUyE7w1Dd5kwqOGLT90JcqGL1
a3lJ8iHNgzDWb0v3w3kXgjvn+jXKhZtAeX/36CGhE9rOvEM8YAKA+I0BEUmAQiEO
JEEGKAfOixTl6Tm2SwNC1ntv7yizAxTEsBr8kwTxfDBNvNeKM2HuvlW5CuhRaAA0
bBks0mn5K0B8dqTM8Av0BndG6ZPUL6q9cNhanZS7VS0JAgMBAAGjbzBtMB0GA1Ud
DgQWBBSi4H36/03hOxBNeA+JYpQFagOg2jAfBgNVHSMEGDAWgBSi4H36/03hOxBN
eA+JYpQFagOg2jAPBgNVHRMBAf8EBTADAQH/MBoGA1UdEQQTMBGCCWxvY2FsaG9z
dIcEfwAAATANBgkqhkiG9w0BAQsFAAOCAQEATnjlt3sbseqOmUrpmEnDglw0tFMU
vlGkd/ksqHCzLKRqaqRQU2TJQeuXYsv7SEiuw/3oQQ/G5iDYcvSauSanBayDFGe5
bRxR+PsTtZWJxLpLgWdmo21F+65u1Xwqaszs08uA2MuOweq2KsLnL7M5iWUOExX0
9cvKd/D23kRP7ya3f1q65oVUwn25D1vflmPnVJNyy7/0RNk/H3NqL2FPkExMO0BG
75v25rXyqB0fvSZJaBCmFPBZuizrpT7smSdrnfsxjXDUQeaz585Vviq/bkEUQ7+U
Ap5lu/7Nr+R89mvC8spyijuu6/5xWwPs8lGHH4ATb5j8M4hF+bpIQA5Dsg==
-----END CERTIFICATE-----
";

const KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCPd+YaHnKE/bvl
rMAOkM3z8VDb7+mY2O1nJhd9VlTrbZQeuLErmzUZZ4BrMexp7DrAd17OFVELgjSM
4I/C/+AbEiEKztcdJj9IlyqVYSqsJC49pP4BJNeDgHrTyxRzfWDxXvGm1GdVSFdY
5g0pUyE7w1Dd5kwqOGLT90JcqGL1a3lJ8iHNgzDWb0v3w3kXgjvn+jXKhZtAeX/3
6CGhE9rOvEM8YAKA+I0BEUmAQiEOJEEGKAfOixTl6Tm2SwNC1ntv7yizAxTEsBr8
kwTxfDBNvNeKM2HuvlW5CuhRaAA0bBks0mn5K0B8dqTM8Av0BndG6ZPUL6q9cNha
nZS7VS0JAgMBAAECggEACIINQMZGd1GOx4ePmi2HMSzB5VEccsaGiaPuJ64regy1
CH9ebl4Vb4y+Rl0fDocGUuyhUCpedIbDtAkLLX68HQ7dq8TpZ96hSR5B1br961h3
74rtz0aOi0tevVmhPFoWminNvd2BxUJ1f52g8S7vXRpvnMEwCh7u6XAT3OfVeoVO
4GG2SYvp6Bh7XCkNNhqe1tQ6lJJo9TXRmV5MonxtZaUUyF5nX2BUq6iylEZfWJay
CvsPjpf1Cs3h3swqpEm3PGFqWOkulVCKD3dTh7oEe63KPBBIqlzPIMgvGocpeObv
3dQhrfyUtxgV0CCrUqk6jjMj/mVFnRA6G+d5UvYW2wKBgQDBOQ8wPqn5YoItrUKH
p2dnuJeNv+lhIN3rVY/X68fXutRVhKsNlhQq6gEAj6Lmk7bi3LOfjT3cdykHHnZl
3L6aVRTE0kd7T9i8yjCKv3c0I+ltZQt6p6S43qJDzJWxM7gwm9xmx+YkP8IN+5PJ
z4Fa8VpYBuxbdG6nSrUBDn4JSwKBgQC+FJouG4gRrSQOV2MMCeuJ4143WkeM6bVp
8E68mRFlcsqwAGn7WrEAkligWZZk3hWWsuqjwfFj2ySrWiRJlV0bKX+9RgmWuRtB
FRSWYkPxJntBLyqwEeEp321cHWO/VpGr+3A7XvdF0mfsd2raA9AFvu/iN7CV+Tf+
y6E5xKhiewKBgQCYXkZ75O5kminNmzM7heclA4t/XDbNQP2+9lnYCzYsCEgop9W7
gP2mWaEwsBPlf9ZYT3HV/6soj07rLjpvWQN08GLQUoHL28suFMLypsl5dFg+y8+h
iVF79xQ+IrZoZkB5FG9ZHYl+TEjafeis29VFwc1cXRlFhSs9AMx7aNI6wQKBgDde
4wb5aCrWCAHRfP3dyepR/HkdaGhpEDq7EQSphkLKLLcWd8kLwzIKb5zOXBwoAZvz
pJxte7b9+HGeAaIZy5SFAzwMsfBhHcpYrLWeDHKsJg14AvRlUPUUq9PAj/UF78ts
pGX3JQsG3tUoeEzn/WofE9wPIvadMa2cfevJGNAPAoGAYs7tRSbNq1sZSpcEZQqJ
GMmfGmYHZS5A1c3SDB+1Muzjz2laYiEgGxIuAbRCjvhQVHuiiiBNFmbhcUBGLyYo
tN61aSeTXNVCde87k7lzPtqAxZo+Hu5G1YFMuzIU+G7lZGVORtjgeXmmFYzO4sgj
Y0+c1Qil7gfSX5eIYRFv3e8=
-----END PRIVATE KEY-----
";

const CERT_SHA256_HEX: &str = "7a4ce7045d39279d09220975f2016fdd9257bea4a037ff90f37a68c12b48c686";
const USERNAME: &str = "alice";
const PASSWORD: &str = "s3cret";

struct TestDisplay;

struct PendingUpdates;

#[async_trait]
impl RdpServerDisplayUpdates for PendingUpdates {
    async fn next_update(&mut self) -> ServerResult<Option<DisplayUpdate>> {
        std::future::pending().await
    }
}

#[async_trait]
impl RdpServerDisplay for TestDisplay {
    async fn size(&mut self) -> DesktopSize {
        DesktopSize {
            width: 1280,
            height: 720,
        }
    }

    async fn updates(
        &mut self,
        _ctx: DisplayContext,
    ) -> ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        Ok(Box::new(PendingUpdates))
    }
}

struct RunningServer {
    addr: SocketAddr,
    handle: RdpServerHandle,
    task: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    fn stop(self) {
        let _ = self.handle.quit("test finished");
        self.task.abort();
    }
}

fn temp_cert_paths() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("prdesk-rdp-test-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert_path, CERT_PEM).unwrap();
    std::fs::write(&key_path, KEY_PEM).unwrap();
    (dir, cert_path, key_path)
}

async fn spawn_rdp_server(hybrid: bool) -> RunningServer {
    let (dir, cert_path, key_path) = temp_cert_paths();
    let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let acceptor = identity.make_acceptor().unwrap();

    let builder = RdpServer::builder().with_addr(SocketAddr::from(([127, 0, 0, 1], 0)));
    let builder = if hybrid {
        builder.with_hybrid(acceptor, identity.pub_key)
    } else {
        builder.with_tls(acceptor)
    };
    let mut server = builder
        .with_no_input()
        .with_display_handler(TestDisplay)
        .build();

    let handle = server.handle().clone();
    handle
        .set_credentials(Credentials {
            username: USERNAME.to_string(),
            password: PASSWORD.to_string(),
            domain: None,
        })
        .unwrap();
    let task = tokio::task::spawn_local(async move {
        let _ = server.run().await;
    });
    let addr = handle
        .local_addr()
        .await
        .unwrap()
        .expect("server should bind an address");
    RunningServer { addr, handle, task }
}

fn default_config(addr: SocketAddr) -> RdpConfig {
    let mut cfg =
        RdpConfig::win11_default("127.0.0.1", USERNAME).with_tls_cert_sha256_pin(CERT_SHA256_HEX);
    cfg.port = addr.port();
    cfg.width = 1280;
    cfg.height = 720;
    cfg
}

async fn run_local(fut: impl std::future::Future<Output = ()>) {
    tokio::task::LocalSet::new().run_until(fut).await;
}

#[tokio::test]
async fn tls_pinned_connect_succeeds_and_reports_certificate() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);

        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS connect should succeed");
        assert_eq!(info.tls_server_cert_sha256, CERT_SHA256_HEX);
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        assert!(!info.kerberos_authenticated);
        assert!(session.is_connected());
        assert_eq!(session.negotiated_protocol(), Some(info.selected_protocol));

        // 已连接会话重复 connect 应被拒绝。
        let err = RdpSession::connect(&mut session, PASSWORD)
            .await
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Protocol(_)),
            "unexpected error: {err:?}"
        );
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn tls_pin_mismatch_is_rejected_before_auth() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.tls_cert_sha256_pins = vec!["00".repeat(32)];
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect_err("wrong certificate pin must fail");
        match err {
            CoreError::Auth(message) => {
                assert!(
                    message.contains("certificate SHA-256 mismatch"),
                    "unexpected auth error: {message}"
                );
                assert!(
                    message.contains(CERT_SHA256_HEX),
                    "error should include actual fingerprint"
                );
            }
            other => panic!("expected CoreError::Auth, got {other:?}"),
        }
        assert!(!session.is_connected());
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn tls_without_pin_rejects_untrusted_self_signed_certificate() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.tls_cert_sha256_pins.clear();
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect_err("strict TLS validation must reject self-signed cert without pin");
        match err {
            CoreError::Protocol(message) => {
                assert!(
                    message.contains(CERT_SHA256_HEX),
                    "strict TLS error should suggest TOFU fingerprint: {message}"
                );
            }
            other => panic!("expected CoreError::Protocol, got {other:?}"),
        }
        assert!(!session.is_connected());
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn hybrid_nla_connect_succeeds_with_pinned_certificate() {
    run_local(async {
        let server = spawn_rdp_server(true).await;
        let cfg = default_config(server.addr);
        assert!(cfg.enable_nla);
        let mut session = RdpSession::new(cfg);

        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(20))
            .await
            .expect("pinned hybrid NLA connect should succeed");
        assert_eq!(info.tls_server_cert_sha256, CERT_SHA256_HEX);
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        use pr_rdp::ironrdp::pdu::nego::SecurityProtocol;
        assert!(
            info.selected_protocol
                .intersects(SecurityProtocol::HYBRID | SecurityProtocol::HYBRID_EX),
            "server should select HYBRID/HYBRID_EX, got {:?}",
            info.selected_protocol
        );
        assert!(!info.kerberos_authenticated);
        assert_eq!(
            session
                .connection_info()
                .map(|i| i.tls_server_cert_sha256.as_str()),
            Some(CERT_SHA256_HEX)
        );
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn hybrid_nla_wrong_password_is_rejected() {
    run_local(async {
        let server = spawn_rdp_server(true).await;
        let cfg = default_config(server.addr);
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout("definitely-wrong", Duration::from_secs(20))
            .await
            .expect_err("wrong password must be rejected by CredSSP");
        assert!(
            matches!(err, CoreError::Auth(_)),
            "expected CoreError::Auth, got {err:?}"
        );
        assert!(!session.is_connected());
        server.stop();
    })
    .await;
}
