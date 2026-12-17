//! 编码能力探测与自动回退逻辑（M1-2）。
//!
//! 规则（遵循 `docs/PLAN.md`）：
//! - 若解码器支持 HEVC 4:4:4 硬解，可协商 HEVC 4 条带路径（payload 124）。
//! - 否则（Android 多数机型 / AMD 显卡）自动回退到 H.264 4:2:0 整帧（payload 123）。

use pr_core::VideoCodec;

use crate::media_offer::{MediaStreamOffer, RTP_PAYLOAD_H264};

pub const RTP_PAYLOAD_HEVC: u8 = 124;

/// 简化的解码器能力摘要（避免 `pr-apple` 反向依赖 `pr-decode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoDecodeSupport {
    pub h264_420: bool,
    pub hevc_420: bool,
    pub hevc_444: bool,
}

impl VideoDecodeSupport {
    pub const fn safe_h264_only() -> Self {
        Self {
            h264_420: true,
            hevc_420: false,
            hevc_444: false,
        }
    }
}

/// 根据解码器能力自动生成最合适的 `0x1c` 媒体流 offer。
pub fn select_offer_from_caps(
    support: VideoDecodeSupport,
    rtp_port: u16,
    max_width: u32,
    max_height: u32,
    max_fps: u8,
) -> MediaStreamOffer {
    if support.hevc_444 {
        MediaStreamOffer {
            codec: VideoCodec::Hevc,
            payload_type: RTP_PAYLOAD_HEVC,
            tiles_per_frame: 4,
            rtp_port,
            max_width,
            max_height,
            max_fps,
        }
    } else {
        MediaStreamOffer {
            codec: VideoCodec::H264,
            payload_type: RTP_PAYLOAD_H264,
            tiles_per_frame: 1,
            rtp_port,
            max_width,
            max_height,
            max_fps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_h264_when_hevc_444_unavailable() {
        let offer = select_offer_from_caps(
            VideoDecodeSupport {
                h264_420: true,
                hevc_420: true,
                hevc_444: false,
            },
            5901,
            1920,
            1080,
            60,
        );
        assert_eq!(offer.codec, VideoCodec::H264);
        assert_eq!(offer.payload_type, RTP_PAYLOAD_H264);
        assert_eq!(offer.tiles_per_frame, 1);
    }

    #[test]
    fn selects_hevc_4_tiles_when_444_supported() {
        let offer = select_offer_from_caps(
            VideoDecodeSupport {
                h264_420: true,
                hevc_420: true,
                hevc_444: true,
            },
            5901,
            3840,
            2160,
            60,
        );
        assert_eq!(offer.codec, VideoCodec::Hevc);
        assert_eq!(offer.payload_type, RTP_PAYLOAD_HEVC);
        assert_eq!(offer.tiles_per_frame, 4);
    }
}
