//! 音频解码与音画同步抽象（M1-4）。
//!
//! 许可说明：不使用 `libfdk-aac`；平台层可接入宽松许可解码器或系统 API
//! （Windows / Android 优先评估系统 MediaCodec / FFmpeg 原生 `aac`，Apple 团队用 AudioToolbox）。

use pr_core::Result;

pub mod audiotrack;
pub mod jni;
#[cfg(target_os = "windows")]
pub mod wasapi;

pub use audiotrack::AudioTrackSink;

/// 音频编码格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    AacEld,
    Opus,
    PcmI16,
}

/// 解码后的 PCM 音频帧（交错 i16 采样）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFrame {
    pub sample_rate: u32,
    pub channels: u16,
    pub timestamp_us: u64,
    pub samples: Vec<i16>,
}

/// 平台音频输出抽象。
pub trait AudioSink: Send {
    fn write_frame(&mut self, frame: &AudioFrame) -> Result<()>;
    fn flush(&mut self) -> Result<()>;
}

/// 左右声道音量（0..=65535，对应 RDPSND `SNDVOL`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioVolume {
    pub left: u16,
    pub right: u16,
}

impl AudioVolume {
    pub const FULL: Self = Self {
        left: u16::MAX,
        right: u16::MAX,
    };

    pub const fn new(left: u16, right: u16) -> Self {
        Self { left, right }
    }

    pub const fn is_full(&self) -> bool {
        self.left == u16::MAX && self.right == u16::MAX
    }

    /// 按声道增益就地缩放交错 PCM；单声道取左右平均值。
    pub fn apply_to(&self, pcm: &mut [i16], channels: u16) {
        if self.is_full() || channels == 0 || pcm.is_empty() {
            return;
        }
        let ch = usize::from(channels);
        for (index, sample) in pcm.iter_mut().enumerate() {
            let gain = match channels {
                1 => (u32::from(self.left) + u32::from(self.right)) / 2,
                _ => match index % ch {
                    0 => u32::from(self.left),
                    1 => u32::from(self.right),
                    _ => continue,
                },
            };
            let scaled = (i32::from(*sample) * gain as i32) / i32::from(u16::MAX);
            *sample = scaled as i16;
        }
    }
}

/// 打开当前平台的默认音频输出后端（Windows WASAPI / Android AudioTrack）。
#[cfg(target_os = "windows")]
pub fn open_default_sink() -> Result<Box<dyn AudioSink>> {
    Ok(Box::new(wasapi::WasapiSink::new()?))
}

/// 打开当前平台的默认音频输出后端（Windows WASAPI / Android AudioTrack）。
#[cfg(target_os = "android")]
pub fn open_default_sink() -> Result<Box<dyn AudioSink>> {
    Ok(Box::new(audiotrack::AudioTrackSink::new()?))
}

/// 打开当前平台的默认音频输出后端（Windows WASAPI / Android AudioTrack）。
#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub fn open_default_sink() -> Result<Box<dyn AudioSink>> {
    Err(pr_core::CoreError::Unimplemented(
        "no platform audio sink backend for this target (Windows WASAPI / Android AudioTrack only)"
            .to_owned(),
    ))
}

/// 当前平台音频输出后端名称。
pub const fn platform_audio_backend() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "wasapi"
    }
    #[cfg(target_os = "android")]
    {
        "audiotrack"
    }
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        "unsupported"
    }
}

/// 简易音画同步偏差估算器（返回 `video_pts - audio_pts`，正值表示视频超前）。
#[derive(Debug, Default, Clone, Copy)]
pub struct AvSyncTracker {
    last_audio_us: Option<u64>,
    last_video_us: Option<u64>,
}

impl AvSyncTracker {
    pub fn update_audio(&mut self, timestamp_us: u64) {
        self.last_audio_us = Some(timestamp_us);
    }

    pub fn update_video(&mut self, timestamp_us: u64) {
        self.last_video_us = Some(timestamp_us);
    }

    pub fn drift_us(&self) -> Option<i64> {
        let a = self.last_audio_us? as i128;
        let v = self.last_video_us? as i128;
        Some((v - a).clamp(i64::MIN as i128, i64::MAX as i128) as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn av_sync_tracker_reports_signed_drift() {
        let mut t = AvSyncTracker::default();
        assert_eq!(t.drift_us(), None);
        t.update_audio(100_000);
        t.update_video(125_000);
        assert_eq!(t.drift_us(), Some(25_000));
        t.update_audio(140_000);
        assert_eq!(t.drift_us(), Some(-15_000));
    }

    #[test]
    fn audio_volume_scales_interleaved_stereo_and_mono() {
        let mut stereo = [10_000i16, -20_000, 32_767, -32_768];
        AudioVolume::new(32_768, 16_384).apply_to(&mut stereo, 2);
        assert_eq!(stereo[0], 5_000);
        assert_eq!(stereo[1], -5_000);
        assert_eq!(stereo[2], 16_383);
        assert_eq!(stereo[3], -8_192);

        let mut mono = [10_000i16, -20_000];
        AudioVolume::new(65_535, 0).apply_to(&mut mono, 1);
        assert_eq!(mono[0], 4_999);
        assert_eq!(mono[1], -9_999);

        let untouched = [12_345i16, -12_345];
        let mut copy = untouched;
        AudioVolume::FULL.apply_to(&mut copy, 2);
        assert_eq!(copy, untouched);
    }

    #[test]
    fn platform_audio_backend_matches_target() {
        #[cfg(target_os = "windows")]
        assert_eq!(platform_audio_backend(), "wasapi");
        #[cfg(target_os = "android")]
        assert_eq!(platform_audio_backend(), "audiotrack");
    }
}
