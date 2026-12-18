//! Android 平台视频解码层（M2-5 骨架）。
//!
//! 目标实现：通过 JNI 调用 `MediaCodec` 硬解并直出 `SurfaceTexture`。
//! 兼容性策略：多数骁龙/天玑机型不支持 HEVC 4:4:4 硬解，默认强制回退 H.264 4:2:0（payload 123）。

use pr_core::{CoreError, FrameMeta, Result, VideoCodec};

use crate::{DecoderCapabilities, VideoDecoder};

/// Android `SurfaceTexture` 标识（用于 Flutter 外部纹理零拷贝显示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AndroidSurfaceTarget {
    pub texture_id: i64,
    pub width: u32,
    pub height: u32,
}

/// MediaCodec 运行参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaCodecConfig {
    pub codec: VideoCodec,
    pub low_latency: bool,
    pub supports_hevc_444: bool,
}

impl MediaCodecConfig {
    /// 主流 Android 设备默认安全配置：H.264 4:2:0 + 低延迟模式。
    pub const fn safe_default() -> Self {
        Self {
            codec: VideoCodec::H264,
            low_latency: true,
            supports_hevc_444: false,
        }
    }
}

/// Android MediaCodec 解码器骨架。
#[derive(Debug)]
pub struct MediaCodecDecoder {
    config: MediaCodecConfig,
    caps: DecoderCapabilities,
    surface: Option<AndroidSurfaceTarget>,
}

impl MediaCodecDecoder {
    pub fn new(config: MediaCodecConfig) -> Self {
        let caps = DecoderCapabilities {
            h264_420: true,
            hevc_420: matches!(config.codec, VideoCodec::Hevc),
            hevc_444: config.supports_hevc_444,
        };
        Self {
            config,
            caps,
            surface: None,
        }
    }

    pub fn config(&self) -> MediaCodecConfig {
        self.config
    }

    pub fn surface_target(&self) -> Option<AndroidSurfaceTarget> {
        self.surface
    }

    pub fn attach_surface(&mut self, target: AndroidSurfaceTarget) {
        self.surface = Some(target);
    }

    /// 4:4:4 不支持时强制回退 H.264。
    pub fn negotiated_codec(&self) -> VideoCodec {
        if self.caps.hevc_444 {
            VideoCodec::Hevc
        } else {
            VideoCodec::H264
        }
    }
}

impl VideoDecoder for MediaCodecDecoder {
    fn capabilities(&self) -> DecoderCapabilities {
        self.caps
    }

    fn decode(&mut self, access_unit: &[u8], _timestamp_us: u64) -> Result<Option<FrameMeta>> {
        if access_unit.is_empty() {
            return Ok(None);
        }
        Err(CoreError::Unimplemented(
            "Android JNI MediaCodec decode backend pending M2-5 integration".to_owned(),
        ))
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_falls_back_to_h264_without_hevc_444() {
        let dec = MediaCodecDecoder::new(MediaCodecConfig::safe_default());
        assert_eq!(dec.negotiated_codec(), VideoCodec::H264);
        assert!(dec.config().low_latency);
        assert!(!dec.capabilities().hevc_444);
    }
}
