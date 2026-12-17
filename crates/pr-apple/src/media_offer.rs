//! `0x1c` MediaStreamOptions 协商（M0-9）。
//!
//! 根据 `docs/PLAN.md`：
//! - M0 阶段以及 Android / AMD 等不支持 HEVC 4:4:4 硬解的设备，默认只报 **H.264 payload 123**、`tilesPerFrame=1`。
//! - 后续 M1-1 / M1-2 再扩展 HEVC 4:4:4（4 条带）能力探测与自动回退。

use pr_core::{CoreError, Result, VideoCodec};
use serde::{Deserialize, Serialize};

pub const MSG_MEDIA_STREAM_OPTIONS: u8 = 0x1c;
pub const RTP_PAYLOAD_H264: u8 = 123;
pub const DEFAULT_MEDIA_UDP_PORT: u16 = 5901;

/// 客户端发出的视频流能力 offer。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaStreamOffer {
    pub codec: VideoCodec,
    pub payload_type: u8,
    pub tiles_per_frame: u8,
    pub rtp_port: u16,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u8,
}

impl MediaStreamOffer {
    /// 保守默认配置：H.264 4:2:0 整帧，兼容 Windows (AMD/Intel/NVIDIA) 与 Android MediaCodec。
    pub fn safe_h264_1080p60(rtp_port: u16) -> Self {
        Self {
            codec: VideoCodec::H264,
            payload_type: RTP_PAYLOAD_H264,
            tiles_per_frame: 1,
            rtp_port,
            max_width: 1920,
            max_height: 1080,
            max_fps: 60,
        }
    }
}

/// 服务端返回的 MediaStreamAnswer 关键信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaStreamAnswer {
    pub accepted: bool,
    pub payload_type: u8,
    pub ssrc: u32,
    pub server_rtp_port: u16,
}

/// 将 `MediaStreamOffer` 序列化为 `0x1c` 报文。
pub fn encode_media_offer(offer: &MediaStreamOffer) -> Result<Vec<u8>> {
    let json = serde_json::to_vec(offer)
        .map_err(|e| CoreError::Protocol(format!("failed to encode media offer: {e}")))?;
    let mut buf = Vec::with_capacity(5 + json.len());
    buf.push(MSG_MEDIA_STREAM_OPTIONS);
    buf.extend_from_slice(&(json.len() as u32).to_be_bytes());
    buf.extend_from_slice(&json);
    Ok(buf)
}

/// 解析服务端 `0x1c` answer 报文。
pub fn decode_media_answer(frame: &[u8]) -> Result<MediaStreamAnswer> {
    if frame.len() < 5 {
        return Err(CoreError::Protocol("media answer frame too short".into()));
    }
    if frame[0] != MSG_MEDIA_STREAM_OPTIONS {
        return Err(CoreError::Protocol(format!(
            "unexpected media answer message id: {:#x}",
            frame[0]
        )));
    }
    let len = u32::from_be_bytes(frame[1..5].try_into().unwrap()) as usize;
    if frame.len() != 5 + len {
        return Err(CoreError::Protocol("media answer length mismatch".into()));
    }
    serde_json::from_slice(&frame[5..])
        .map_err(|e| CoreError::Protocol(format!("invalid media answer payload: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_h264_offer_uses_payload_123_and_single_tile() {
        let offer = MediaStreamOffer::safe_h264_1080p60(DEFAULT_MEDIA_UDP_PORT);
        assert_eq!(offer.codec, VideoCodec::H264);
        assert_eq!(offer.payload_type, 123);
        assert_eq!(offer.tiles_per_frame, 1);

        let encoded = encode_media_offer(&offer).unwrap();
        assert_eq!(encoded[0], MSG_MEDIA_STREAM_OPTIONS);
    }

    #[test]
    fn decode_valid_media_answer() {
        let ans = MediaStreamAnswer {
            accepted: true,
            payload_type: 123,
            ssrc: 0x1234_5678,
            server_rtp_port: 5901,
        };
        let payload = serde_json::to_vec(&ans).unwrap();
        let mut frame = Vec::with_capacity(5 + payload.len());
        frame.push(MSG_MEDIA_STREAM_OPTIONS);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&payload);

        assert_eq!(decode_media_answer(&frame).unwrap(), ans);
    }
}
