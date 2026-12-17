//! M0 离线端到端集成测试：串联握手、TOFU、4096-bit SRP-6a、记录层、显示/媒体协商与加密输入。

use num_bigint::BigUint;
use pr_apple::auth::{
    compute_m2, compute_multiplier_k, compute_u, compute_x, derive_password_key, derive_wrap_key,
    pad_be,
};
use pr_apple::handshake::{RFB_VERSION_APPLE, SECURITY_TYPE_APPLE_AUTH};
use pr_apple::{
    decode_media_answer, encode_media_offer, AppleSession, AppleSessionConfig, CoordinateMapper,
    HostKeyStatus, InputCipher, KnownHostsStore, MediaStreamAnswer, RecordLayer, SessionPhase,
    Srp6aClient, Srp6aParams,
};
use pr_core::InputEvent;
use sha2::{Digest, Sha512};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

#[test]
fn end_to_end_m0_offline_pipeline() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let (mut client_io, mut server_io) = duplex(8192);

        let server_task = tokio::spawn(async move {
            server_io.write_all(RFB_VERSION_APPLE).await.unwrap();
            let mut client_ver = [0u8; 12];
            server_io.read_exact(&mut client_ver).await.unwrap();
            assert_eq!(&client_ver, RFB_VERSION_APPLE);

            server_io
                .write_all(&[2, SECURITY_TYPE_APPLE_AUTH, 2])
                .await
                .unwrap();
            let chosen = server_io.read_u8().await.unwrap();
            assert_eq!(chosen, SECURITY_TYPE_APPLE_AUTH);

            let mut preamble = [0u8; 2];
            server_io.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, [0x00, 0x02]);
            // Keep server half open until client finishes sending sealed frames
            let mut sink = Vec::new();
            let _ = server_io.read_to_end(&mut sink).await;
        });

        // 1. Handshake
        let mut session =
            AppleSession::new(AppleSessionConfig::safe_h264_1080p60("mac.local", 5900));
        session.run_handshake(&mut client_io).await.unwrap();
        assert_eq!(session.phase(), SessionPhase::Handshaked);

        // 2. TOFU host key verification
        let mut store = KnownHostsStore::default();
        let status = session
            .verify_host_key(&mut store, b"test-rsa-spki-der")
            .unwrap();
        assert!(matches!(status, HostKeyStatus::TrustedNew { .. }));

        // 3. RFC 5054 4096-bit SRP-6a authentication
        let params = Srp6aParams::rfc5054_4096(10);
        let n = &params.modulus_n;
        let g = &params.generator_g;
        let n_len = 512usize;
        let user = "tester";
        let pass = b"lan-secret";
        let salt = b"0123456789abcdef";

        let pw_key = derive_password_key(pass, salt, params.pbkdf2_iterations).unwrap();
        let x = compute_x(salt, user, &pw_key);
        let v = g.modpow(&x, n);
        let k = compute_multiplier_k(&params).unwrap();
        let b_priv = BigUint::from(0x1122_3344_5566_7788u64);
        let b_pub = (&k * &v + g.modpow(&b_priv, n)) % n;

        let srp_client =
            Srp6aClient::with_ephemeral(params.clone(), BigUint::from(0x8877_6655_4433_2211u64));
        let proof = srp_client
            .process_challenge(user, pass, salt, &b_pub)
            .unwrap();

        let u = compute_u(srp_client.public_a(), &b_pub, n_len).unwrap();
        let s_server = (srp_client.public_a() * v.modpow(&u, n) % n).modpow(&b_priv, n);
        let k_server = Sha512::digest(pad_be(&s_server, n_len).unwrap()).to_vec();
        let m2 = compute_m2(srp_client.public_a(), &proof.m1, &k_server, n_len).unwrap();
        proof.verify_server_m2(&m2).unwrap();
        assert_eq!(proof.wrap_key, derive_wrap_key(&k_server));

        // 4. Enable record layer and configure 1080p60 H.264 payload 123
        let init_iv = [0x5au8; 16];
        session
            .enable_encryption(&mut client_io, proof.wrap_key, init_iv)
            .await
            .unwrap();
        let sealed = session
            .configure_display_and_media(&mut client_io)
            .await
            .unwrap();
        assert_eq!(sealed.len(), 3);

        // Server-side record layer decrypts all 3 frames cleanly
        let mut server_rl = RecordLayer::from_shared_key(proof.wrap_key, init_iv);
        let p_display = server_rl.open(&sealed[0]).unwrap();
        let p_autofbu = server_rl.open(&sealed[1]).unwrap();
        let p_offer = server_rl.open(&sealed[2]).unwrap();
        assert_eq!(p_display[0], 0x1d);
        assert_eq!(p_autofbu, vec![0x09, 0x01]);
        assert_eq!(p_offer[0], 0x1c);

        // Verify media answer roundtrip
        let offer_encoded = encode_media_offer(
            &AppleSessionConfig::safe_h264_1080p60("mac.local", 5900).media_offer,
        )
        .unwrap();
        assert_eq!(offer_encoded, p_offer);
        let ans = MediaStreamAnswer {
            accepted: true,
            payload_type: 123,
            ssrc: 0x0a0b_0c0d,
            server_rtp_port: 5901,
        };
        let ans_json = serde_json::to_vec(&ans).unwrap();
        let mut ans_frame = vec![0x1c];
        ans_frame.extend_from_slice(&(ans_json.len() as u32).to_be_bytes());
        ans_frame.extend_from_slice(&ans_json);
        assert_eq!(decode_media_answer(&ans_frame).unwrap(), ans);

        // 5. Encrypted input + coordinate mapping
        let mapper = CoordinateMapper::new(1280, 720, 1920, 1080);
        let (rx, ry) = mapper.map_point(640, 360);
        let cipher = InputCipher::new(proof.wrap_key);
        let ev = InputEvent::PointerMove {
            x: rx as i32,
            y: ry as i32,
        };
        let enc_ev = cipher.encode_event(&ev);
        assert!(cipher.decrypt_frame(&enc_ev).is_ok());

        drop(client_io);
        server_task.await.unwrap();
    });
}
