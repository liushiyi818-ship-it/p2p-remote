//! 视频解码抽象 trait；具体硬解由平台层注入：
//! - Windows: [`windows::D3d11Decoder`] (D3D11VA + 共享纹理句柄)
//! - Android: [`android::MediaCodecDecoder`] (JNI MediaCodec + SurfaceTexture)
//! - macOS/iOS: VideoToolbox（由 Apple 团队在 `apps/apple` 中实现）

pub mod android;
pub mod windows;

use pr_core::{FrameMeta, Result, VideoCodec};

pub use android::{AndroidSurfaceTarget, MediaCodecConfig, MediaCodecDecoder};
pub use windows::{D3d11Decoder, D3d11DecoderConfig, D3d11TextureHandle};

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

/// 平台解码器统一接口。
pub trait VideoDecoder: Send {
    fn capabilities(&self) -> DecoderCapabilities;
    fn decode(&mut self, access_unit: &[u8], timestamp_us: u64) -> Result<Option<FrameMeta>>;
    fn flush(&mut self) -> Result<()>;
}
