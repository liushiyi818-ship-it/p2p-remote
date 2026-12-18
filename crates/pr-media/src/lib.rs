//! 媒体层（M0-10 / M0-11 / M1-1 / M1-4）：
//! - [`srtp`]：SRTP AES-256-CM + HMAC-SHA1-80 解密（按 SSRC 维护 ROC）
//! - [`h264`]：H.264 FU-A / STAP-A 重组与 `avcC` SPS/PPS 参数集提取
//! - [`hevc`]：HEVC RFC 7798 DONL 变体解包（供支持 HEVC 4:4:4/4:2:0 的平台）
//! - [`rtcp`]：RTCP RR、PLI/FIR 关键帧请求
//! - [`audio`]：音频输出 trait、音量缩放、音画同步偏差估算与平台播放后端
//!   （Windows WASAPI / Android AudioTrack；JNI 绑定见 [`audio::jni`]）

pub mod audio;
pub mod h264;
pub mod hevc;
pub mod rtcp;
pub mod srtp;

#[cfg(target_os = "windows")]
pub use audio::wasapi::WasapiSink;
pub use audio::{
    open_default_sink, platform_audio_backend, AudioCodec, AudioFrame, AudioSink, AudioTrackSink,
    AudioVolume, AvSyncTracker,
};
pub use h264::{parse_avcc, AvccParameterSets, H264Depacketizer, ANNEX_B_START_CODE};
pub use hevc::{HevcDepacketizer, HevcDepacketizerConfig};
pub use rtcp::{build_fir, build_pli, build_receiver_report};
pub use srtp::{parse_rtp_header, RtpHeader, SrtpDecryptor, SRTP_AUTH_TAG_LEN};
