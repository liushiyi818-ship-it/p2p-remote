//! 媒体层（M0-10 / M0-11）：
//! - [`srtp`]：SRTP AES-256-CM + HMAC-SHA1-80 解密（按 SSRC 维护 ROC）
//! - [`h264`]：H.264 FU-A / STAP-A 重组与 `avcC` SPS/PPS 参数集提取
//! - [`rtcp`]：RTCP RR、PLI/FIR 关键帧请求
//! - M1 规划：HEVC 4:4:4（Apple RFC7798 DONL 变体）与 AAC-ELD 音频抽象

pub mod h264;
pub mod rtcp;
pub mod srtp;

pub use h264::{parse_avcc, AvccParameterSets, H264Depacketizer, ANNEX_B_START_CODE};
pub use rtcp::{build_fir, build_pli, build_receiver_report};
pub use srtp::{parse_rtp_header, RtpHeader, SrtpDecryptor, SRTP_AUTH_TAG_LEN};
