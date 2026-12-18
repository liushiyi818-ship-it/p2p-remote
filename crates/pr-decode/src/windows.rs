//! Windows 平台视频解码层（M2-4 骨架）。
//!
//! 目标实现：D3D11VA 硬解 + D3D11 共享纹理句柄（零拷贝交给 Flutter 外部纹理）。
//! 保守策略：AMD / 部分核显不支持 HEVC 4:4:4 硬解，默认协商 H.264 4:2:0 或 HEVC 4:2:0。

use pr_core::{CoreError, FrameMeta, Result, VideoCodec};

use crate::{DecoderCapabilities, VideoDecoder};

/// Windows D3D11 共享纹理句柄（用于 `flutter_rust_bridge` 外部纹理注册）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct D3d11TextureHandle {
    pub shared_handle: u64,
    pub width: u32,
    pub height: u32,
}

/// D3D11VA 解码器配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct D3d11DecoderConfig {
    pub prefer_hardware: bool,
    pub allow_hevc_444: bool,
}

impl Default for D3d11DecoderConfig {
    fn default() -> Self {
        Self {
            prefer_hardware: true,
            allow_hevc_444: false,
        }
    }
}

/// Windows D3D11VA 解码器骨架。
#[derive(Debug)]
pub struct D3d11Decoder {
    config: D3d11DecoderConfig,
    caps: DecoderCapabilities,
    active_texture: Option<D3d11TextureHandle>,
}

impl D3d11Decoder {
    pub fn new(config: D3d11DecoderConfig) -> Self {
        let caps = DecoderCapabilities {
            h264_420: true,
            hevc_420: config.prefer_hardware,
            hevc_444: config.allow_hevc_444,
        };
        Self {
            config,
            caps,
            active_texture: None,
        }
    }

    pub fn config(&self) -> D3d11DecoderConfig {
        self.config
    }

    pub fn active_texture(&self) -> Option<D3d11TextureHandle> {
        self.active_texture
    }

    pub fn bind_shared_texture(&mut self, handle: D3d11TextureHandle) {
        self.active_texture = Some(handle);
    }
}

impl VideoDecoder for D3d11Decoder {
    fn capabilities(&self) -> DecoderCapabilities {
        self.caps
    }

    fn decode(&mut self, access_unit: &[u8], _timestamp_us: u64) -> Result<Option<FrameMeta>> {
        if access_unit.is_empty() {
            return Ok(None);
        }
        Err(CoreError::Unimplemented(
            "Windows D3D11VA MediaFoundation/FFmpeg decode backend pending M2-4 integration"
                .to_owned(),
        ))
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// 获取推荐的视频编码格式（若未显式开启 4:4:4 则优先 H.264）。
pub fn recommended_windows_codec(caps: DecoderCapabilities) -> VideoCodec {
    if caps.hevc_444 {
        VideoCodec::Hevc
    } else {
        VideoCodec::H264
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_windows_decoder_disables_hevc_444_for_amd_compat() {
        let dec = D3d11Decoder::new(D3d11DecoderConfig::default());
        assert!(dec.capabilities().h264_420);
        assert!(!dec.capabilities().hevc_444);
        assert_eq!(
            recommended_windows_codec(dec.capabilities()),
            VideoCodec::H264
        );
    }
}
