//! Apple 屏幕共享高性能模式协议（RFB 003.889）。
//!
//! 已实现里程碑模块：
//! - M0-2: [`handshake`] 版本 `003.889` 与安全类型协商
//! - M0-3: [`auth`] type 33（RSA1 信封 + SRP-6a / PBKDF2-HMAC-SHA512 / `SHA256(K)[0:16]`）
//! - M0-3: [`srp_groups`] 经核验的 RFC 5054 4096-bit SRP-6a 安全素数群（`g = 5`）
//! - M0-4: [`known_hosts`] 首次连接 RSA 公钥 TOFU 固定
//! - M0-5/M0-6: [`record`] AES-128-CBC 持续记录层、`SHA-1(seq || plaintext)` 校验、`0x44f` 重新密钥
//! - M0-7/M0-8: [`display`] `0x1d` SetDisplayConfiguration、`0x09` AutoFBU、`0x450/0x451` 元数据解析
//! - M0-9: [`media_offer`] `0x1c` MediaStreamOptions（默认 H.264 payload 123，`tilesPerFrame=1`）
//! - M0-13: [`input`] `0x17` AES-ECB 加密键鼠事件与窗口坐标映射
//! - M1-2: [`capability`] 解码能力探测与自动回退 H.264 逻辑
//! - M1-5: [`clipboard`] 双向剪贴板（`0x14`/`0x0b`/`0x06`）
//! - M1-6: [`standard_mode`] 标准模式回退（`0x02` SetEncodings / `0x03` FBU）
//! - M1-7: [`keyboard`] 修饰键状态与 `0x1a` 输入法源同步
//! - M1-8: [`reconnect`] 断线指数退避重连、心跳超时与粘键清理
//! - [`session`]: M0 端到端会话状态机编排

pub mod auth;
pub mod capability;
pub mod clipboard;
pub mod display;
pub mod handshake;
pub mod input;
pub mod keyboard;
pub mod known_hosts;
pub mod media_offer;
pub mod reconnect;
pub mod record;
pub mod session;
pub mod srp_groups;
pub mod standard_mode;

pub use auth::{
    derive_wrap_key, frame_rsa1_envelope, parse_rsa1_envelope, Srp6aClient, Srp6aParams,
    Srp6aSessionProof,
};
pub use capability::{select_offer_from_caps, VideoDecodeSupport, RTP_PAYLOAD_HEVC};
pub use clipboard::{
    build_client_cut_text, build_clipboard_notify_pull, build_clipboard_pull_request,
    parse_client_cut_text,
};
pub use display::{
    build_auto_fbu, build_set_display_configuration, parse_metadata_message, DisplayConfig,
    MetadataEvent,
};
pub use handshake::{
    perform_handshake, read_security_result, HandshakeResult, RfbVersion, SelectedSecurityType,
    RFB_VERSION_APPLE, SECURITY_TYPE_APPLE_AUTH,
};
pub use input::{CoordinateMapper, InputCipher, MSG_ENCRYPTED_INPUT};
pub use keyboard::{build_input_source_sync, KeyInputMode, ModifierState, MSG_INPUT_SOURCE_SYNC};
pub use known_hosts::{compute_fingerprint_sha256, HostKeyStatus, KnownHostsStore};
pub use media_offer::{
    decode_media_answer, encode_media_offer, MediaStreamAnswer, MediaStreamOffer,
    DEFAULT_MEDIA_UDP_PORT, RTP_PAYLOAD_H264,
};
pub use reconnect::{cleanup_session_keys, HeartbeatMonitor, ReconnectPolicy};
pub use record::{
    build_set_encryption, compute_record_mac, EncryptionMode, RecordLayer, RecordReassembler,
    MSG_REKEY,
};
pub use session::{AppleSession, AppleSessionConfig, SessionPhase};
pub use srp_groups::{rfc5054_4096_modulus, RFC5054_4096_GENERATOR_G};
pub use standard_mode::{
    build_framebuffer_update_request, build_set_encodings, default_standard_encodings,
    ENC_APPLE_3EA, ENC_APPLE_3F3, ENC_ZLIB,
};
