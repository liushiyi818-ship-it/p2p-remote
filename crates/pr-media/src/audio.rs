//! 音频解码与音画同步抽象（M1-4）。
//!
//! 许可说明：不使用 `libfdk-aac`；平台层可接入宽松许可解码器或系统 API
//! （Windows / Android 优先评估系统 MediaCodec / FFmpeg 原生 `aac`，Apple 团队用 AudioToolbox）。

use pr_core::Result;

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
}
