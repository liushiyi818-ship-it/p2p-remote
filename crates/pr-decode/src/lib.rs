//! 视频解码抽象 trait；具体硬解由平台层注入：
//! - Windows: [`windows::D3d11Decoder`] (D3D11VA + 共享纹理句柄)
//! - Android: [`android::MediaCodecDecoder`] (JNI MediaCodec + SurfaceTexture)
//! - macOS/iOS: VideoToolbox（由 Apple 团队在 `apps/apple` 中实现）

pub mod android;
pub mod windows;

use pr_core::{FrameMeta, Result, VideoCodec};

pub use android::{AndroidSurfaceTarget, MediaCodecConfig, MediaCodecDecoder};
pub use windows::{D3d11Decoder, D3d11DecoderConfig, D3d11TextureHandle};

pub const DEFAULT_H264_PAYLOAD_TYPE: u8 = 123;
pub const DEFAULT_HEVC_PAYLOAD_TYPE: u8 = 122;

/// 运行时解码后端标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoderBackend {
    D3d11Va,
    MediaCodec,
    SoftwareFallback,
}

/// 解码器能力声明，用于协商 Apple 屏幕共享编码（例如不支持 4:4:4 时回退 H.264）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoderCapabilities {
    pub h264_420: bool,
    pub hevc_420: bool,
    pub hevc_444: bool,
}

impl DecoderCapabilities {
    /// 保守默认配置：Android 与多数 AMD 显卡均稳定支持 H.264 4:2:0。
    pub const fn safe_h264_only() -> Self {
        Self {
            h264_420: true,
            hevc_420: false,
            hevc_444: false,
        }
    }

    pub fn preferred_codec(&self) -> VideoCodec {
        if self.hevc_444 || self.hevc_420 {
            VideoCodec::Hevc
        } else {
            VideoCodec::H264
        }
    }
}

/// 协商后的视频流核心参数（供 `pr-apple` `0x1c` MediaStreamOptions 与 `pr-ffi` 复用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NegotiatedStreamParams {
    pub codec: VideoCodec,
    pub payload_type: u8,
    pub tiles_per_frame: u8,
}

/// 根据平台解码器能力生成安全回退参数；若不支持 HEVC 4:4:4，则默认回退 H.264 4:2:0 (`payload 123`, `tiles_per_frame=1`)。
pub fn negotiate_stream_params(
    caps: DecoderCapabilities,
    allow_hevc_444: bool,
) -> NegotiatedStreamParams {
    if allow_hevc_444 && caps.hevc_444 {
        NegotiatedStreamParams {
            codec: VideoCodec::Hevc,
            payload_type: DEFAULT_HEVC_PAYLOAD_TYPE,
            tiles_per_frame: 1,
        }
    } else {
        NegotiatedStreamParams {
            codec: VideoCodec::H264,
            payload_type: DEFAULT_H264_PAYLOAD_TYPE,
            tiles_per_frame: 1,
        }
    }
}

/// 平台解码器统一接口。
pub trait VideoDecoder: Send {
    fn capabilities(&self) -> DecoderCapabilities;
    fn decode(&mut self, access_unit: &[u8], timestamp_us: u64) -> Result<Option<FrameMeta>>;
    fn flush(&mut self) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiator_falls_back_to_h264_without_hevc_444() {
        let safe = DecoderCapabilities::safe_h264_only();
        let params = negotiate_stream_params(safe, true);
        assert_eq!(params.codec, VideoCodec::H264);
        assert_eq!(params.payload_type, DEFAULT_H264_PAYLOAD_TYPE);
        assert_eq!(params.tiles_per_frame, 1);

        let full = DecoderCapabilities {
            h264_420: true,
            hevc_420: true,
            hevc_444: true,
        };
        let hevc = negotiate_stream_params(full, true);
        assert_eq!(hevc.codec, VideoCodec::Hevc);
        assert_eq!(hevc.payload_type, DEFAULT_HEVC_PAYLOAD_TYPE);

        let forced = negotiate_stream_params(full, false);
        assert_eq!(forced.codec, VideoCodec::H264);
    }
}
