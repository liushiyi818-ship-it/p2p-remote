use super::*;
use std::sync::Arc;

use pr_core::InputEvent;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::{
    vnc_auth_response, PixelFormat, VncEncoding, MSG_BELL, MSG_CLIENT_CUT_TEXT,
    MSG_FRAMEBUFFER_UPDATE, MSG_FRAMEBUFFER_UPDATE_REQUEST, MSG_KEY_EVENT, MSG_POINTER_EVENT,
    MSG_SET_ENCODINGS, MSG_SET_PIXEL_FORMAT, RFB_VERSION_3_8,
};

const TEST_CERT_DER: &[u8] = include_bytes!("../../tests/fixtures/vencrypt_test_cert.der");
const TEST_KEY_DER: &[u8] = include_bytes!("../../tests/fixtures/vencrypt_test_key.der");

#[allow(deprecated)]
fn test_tls_acceptor() -> tokio_rustls::TlsAcceptor {
    let cert = CertificateDer::from(TEST_CERT_DER.to_vec());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_KEY_DER.to_vec()));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

async fn read_client_init_messages<S: AsyncRead + Unpin>(stream: &mut S) -> [u8; 10] {
    let mut pf_msg = [0u8; 20];
    stream.read_exact(&mut pf_msg).await.unwrap();
    assert_eq!(pf_msg[0], MSG_SET_PIXEL_FORMAT);
    let mut enc_hdr = [0u8; 4];
    stream.read_exact(&mut enc_hdr).await.unwrap();
    assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
    let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
    let mut enc_body = vec![0u8; enc_count * 4];
    stream.read_exact(&mut enc_body).await.unwrap();
    let mut req = [0u8; 10];
    stream.read_exact(&mut req).await.unwrap();
    assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
    req
}

async fn write_server_init<S: AsyncWrite + Unpin>(
    stream: &mut S,
    width: u16,
    height: u16,
    name: &str,
) {
    stream.write_u16(width).await.unwrap();
    stream.write_u16(height).await.unwrap();
    stream
        .write_all(&PixelFormat::rgba32_le().to_bytes())
        .await
        .unwrap();
    stream.write_u32(name.len() as u32).await.unwrap();
    stream.write_all(name.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
}

#[test]
fn tcp_client_none_auth_exchanges_frames_and_input() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(RFB_VERSION_3_8).await.unwrap();
            let mut cver = [0u8; 12];
            stream.read_exact(&mut cver).await.unwrap();
            assert_eq!(&cver, RFB_VERSION_3_8);
            stream
                .write_all(&[1, VncSecurityType::None as u8])
                .await
                .unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), VncSecurityType::None as u8);
            stream.write_u32(0).await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), 1);
            write_server_init(&mut stream, 320, 200, "Loopback VNC").await;
            let req = read_client_init_messages(&mut stream).await;
            assert_eq!(req[1], 0);
            assert_eq!(u16::from_be_bytes([req[6], req[7]]), 320);
            assert_eq!(u16::from_be_bytes([req[8], req[9]]), 200);

            stream.write_u8(MSG_BELL).await.unwrap();
            stream
                .write_all(&[MSG_FRAMEBUFFER_UPDATE, 0])
                .await
                .unwrap();
            stream.write_u16(1).await.unwrap();
            stream.write_u16(5).await.unwrap();
            stream.write_u16(6).await.unwrap();
            stream.write_u16(1).await.unwrap();
            stream.write_u16(1).await.unwrap();
            stream.write_i32(VncEncoding::Raw as i32).await.unwrap();
            stream.write_all(&[255, 0, 0, 255]).await.unwrap();
            stream.flush().await.unwrap();

            let mut req = [0u8; 10];
            stream.read_exact(&mut req).await.unwrap();
            assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
            assert_eq!(req[1], 1);

            let mut pointer = [0u8; 6];
            stream.read_exact(&mut pointer).await.unwrap();
            assert_eq!(pointer[0], MSG_POINTER_EVENT);
            assert_eq!(pointer[1], 0);
            assert_eq!(u16::from_be_bytes([pointer[2], pointer[3]]), 40);
            assert_eq!(u16::from_be_bytes([pointer[4], pointer[5]]), 50);

            let mut key = [0u8; 8];
            stream.read_exact(&mut key).await.unwrap();
            assert_eq!(key[0], MSG_KEY_EVENT);
            assert_eq!(key[1], 1);
            assert_eq!(&key[4..], &0x0061u32.to_be_bytes());

            let mut cut = [0u8; 10];
            stream.read_exact(&mut cut).await.unwrap();
            assert_eq!(cut[0], MSG_CLIENT_CUT_TEXT);
            assert_eq!(u32::from_be_bytes([cut[4], cut[5], cut[6], cut[7]]), 2);
            assert_eq!(&cut[8..], b"hi");
        });

        let mut cfg = VncConfig::lan_default("127.0.0.1");
        cfg.preferred_security = vec![VncSecurityType::None];
        let auth = VncAuthConfig::no_credentials();
        let mut client = VncTcpClient::connect_with_timeout(
            addr,
            cfg,
            &auth,
            |_| Err(CoreError::Auth("RSA host key verifier must not run".into())),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(client.security_type(), VncSecurityType::None);
        assert!(!client.is_encrypted());
        assert_eq!(client.peer_certificate_sha256(), None);
        assert_eq!(client.server_init().width, 320);
        assert_eq!(client.server_init().height, 200);
        assert_eq!(client.server_init().name, "Loopback VNC");

        assert_eq!(
            client.read_server_message().await.unwrap(),
            Some(VncEvent::Bell)
        );
        let event = client.read_server_message().await.unwrap().unwrap();
        assert!(
            matches!(&event, VncEvent::FramebufferUpdated { rectangles } if rectangles.len() == 1)
        );
        assert_eq!(client.framebuffer().pixel_at(5, 6), Some([255, 0, 0, 255]));
        client.request_framebuffer_update(true).await.unwrap();
        client
            .send_input(&InputEvent::PointerMove { x: 40, y: 50 })
            .await
            .unwrap();
        client.send_key_event(0x0061, true).await.unwrap();
        client.send_client_cut_text("hi").await.unwrap();
        client.close().await.unwrap();
        srv.await.unwrap();
    });
}

#[test]
fn tcp_client_vnc_auth_authenticates_and_requires_credentials() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let challenge: [u8; 16] = std::array::from_fn(|i| (i as u8) * 3);
        let expected = vnc_auth_response("s3cret", &challenge).unwrap();
        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(RFB_VERSION_3_8).await.unwrap();
            let mut cver = [0u8; 12];
            stream.read_exact(&mut cver).await.unwrap();
            stream
                .write_all(&[
                    2,
                    VncSecurityType::VncAuth as u8,
                    VncSecurityType::None as u8,
                ])
                .await
                .unwrap();
            assert_eq!(
                stream.read_u8().await.unwrap(),
                VncSecurityType::VncAuth as u8
            );
            stream.write_all(&challenge).await.unwrap();
            let mut response = [0u8; 16];
            stream.read_exact(&mut response).await.unwrap();
            assert_eq!(response, expected);
            stream.write_u32(0).await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), 1);
            write_server_init(&mut stream, 64, 48, "Auth VNC").await;
            let req = read_client_init_messages(&mut stream).await;
            assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
            stream.write_u8(MSG_BELL).await.unwrap();
            stream.flush().await.unwrap();
        });

        let mut cfg = VncConfig::lan_default("127.0.0.1");
        cfg.preferred_security = vec![VncSecurityType::VncAuth];
        let auth = VncAuthConfig::password("s3cret");
        let mut client = VncTcpClient::connect_with_timeout(
            addr,
            cfg.clone(),
            &auth,
            |_| Err(CoreError::Auth("RSA host key verifier must not run".into())),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(client.security_type(), VncSecurityType::VncAuth);
        assert!(!client.is_encrypted());
        assert_eq!(client.server_init().name, "Auth VNC");
        assert_eq!(
            client.read_server_message().await.unwrap(),
            Some(VncEvent::Bell)
        );
        assert_eq!(client.read_server_message().await.unwrap(), None);
        srv.await.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(RFB_VERSION_3_8).await.unwrap();
            let mut cver = [0u8; 12];
            stream.read_exact(&mut cver).await.unwrap();
            stream
                .write_all(&[1, VncSecurityType::VncAuth as u8])
                .await
                .unwrap();
            assert_eq!(
                stream.read_u8().await.unwrap(),
                VncSecurityType::VncAuth as u8
            );
        });
        let auth = VncAuthConfig::no_credentials();
        let err = match VncTcpClient::connect_with_timeout(
            addr,
            cfg,
            &auth,
            |_| Ok(()),
            Duration::from_secs(2),
        )
        .await
        {
            Ok(_) => panic!("VncAuth without credentials must fail"),
            Err(err) => err,
        };
        assert!(
            matches!(&err, CoreError::Auth(msg) if msg.contains("requires a password/credential")),
            "unexpected error: {err:?}"
        );
        srv.await.unwrap();
    });
}

#[test]
fn tcp_client_vencrypt_x509_pinned_tls_authenticates() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let challenge: [u8; 16] = std::array::from_fn(|i| (i as u8) + 10);
        let expected = vnc_auth_response("tls-secret", &challenge).unwrap();
        let acceptor = test_tls_acceptor();
        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(RFB_VERSION_3_8).await.unwrap();
            let mut cver = [0u8; 12];
            stream.read_exact(&mut cver).await.unwrap();
            stream
                .write_all(&[1, VncSecurityType::VeNCrypt as u8])
                .await
                .unwrap();
            assert_eq!(
                stream.read_u8().await.unwrap(),
                VncSecurityType::VeNCrypt as u8
            );

            stream.write_all(&[0, 2]).await.unwrap();
            let mut client_ver = [0u8; 2];
            stream.read_exact(&mut client_ver).await.unwrap();
            assert_eq!(client_ver, [0, 2]);
            stream.write_u8(0).await.unwrap();
            stream.write_u8(1).await.unwrap();
            stream
                .write_u32(VncVeNCryptSubtype::X509Vnc.as_u32())
                .await
                .unwrap();
            assert_eq!(
                stream.read_u32().await.unwrap(),
                VncVeNCryptSubtype::X509Vnc.as_u32()
            );
            stream.write_u8(1).await.unwrap();
            stream.flush().await.unwrap();

            let mut tls = acceptor.accept(stream).await.unwrap();
            tls.write_all(&challenge).await.unwrap();
            let mut response = [0u8; 16];
            tls.read_exact(&mut response).await.unwrap();
            assert_eq!(response, expected);
            tls.write_u32(0).await.unwrap();
            assert_eq!(tls.read_u8().await.unwrap(), 1);
            write_server_init(&mut tls, 16, 12, "TLS VNC").await;
            let req = read_client_init_messages(&mut tls).await;
            assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
            tls.write_u8(MSG_BELL).await.unwrap();
            tls.flush().await.unwrap();
        });

        let expected_fp = certificate_sha256(TEST_CERT_DER);
        let mut cfg = VncConfig::lan_default("127.0.0.1");
        cfg.preferred_security = vec![VncSecurityType::VeNCrypt];
        cfg.preferred_vencrypt_subtypes = vec![VncVeNCryptSubtype::X509Vnc];
        let auth = VncAuthConfig::password("tls-secret")
            .with_tls(VncTlsConfig::pinned_sha256(vec![expected_fp]));
        let mut client = VncTcpClient::connect_with_timeout(
            addr,
            cfg,
            &auth,
            |_| Err(CoreError::Auth("RSA host key verifier must not run".into())),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(client.security_type(), VncSecurityType::VeNCrypt);
        assert!(client.is_encrypted());
        assert_eq!(client.peer_certificate_sha256(), Some(expected_fp));
        assert_eq!(client.server_init().name, "TLS VNC");
        assert_eq!(
            client.read_server_message().await.unwrap(),
            Some(VncEvent::Bell)
        );
        srv.await.unwrap();
    });
}

#[test]
fn tcp_client_connect_timeout_covers_stalled_handshake() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let cfg = VncConfig::lan_default("127.0.0.1");
        let auth = VncAuthConfig::no_credentials();
        let err = match VncTcpClient::connect_with_timeout(
            addr,
            cfg,
            &auth,
            |_| Ok(()),
            Duration::from_millis(100),
        )
        .await
        {
            Ok(_) => panic!("stalled handshake must time out"),
            Err(err) => err,
        };
        assert!(
            matches!(&err, CoreError::Protocol(msg) if msg.contains("timed out")),
            "unexpected error: {err:?}"
        );
        srv.abort();
    });
}
