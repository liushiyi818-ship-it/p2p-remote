//! Windows WASAPI 共享模式音频输出（`IAudioClient` + `IAudioRenderClient`）。
//!
//! 以 16-bit 交织 PCM 打开默认渲染端点，并启用
//! `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`
//! 交由音频引擎完成重采样/混音；当 RDPSND 帧的采样率或声道数变化时自动重建流。

use std::time::{Duration, Instant};

use pr_core::{CoreError, Result};
use windows::core::IUnknown;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

use super::{AudioFrame, AudioSink};

/// 默认播放缓冲时长（毫秒）。
pub const DEFAULT_BUFFER_MS: u32 = 100;

/// Windows WASAPI 默认渲染端点输出。
pub struct WasapiSink {
    _com: ComApartment,
    device: IMMDevice,
    stream: Option<RenderStream>,
    buffer_ms: u32,
}

// SAFETY: 对象在 COM MTA 中创建，WASAPI 客户端接口可跨 MTA 线程使用；
// `AudioSink` 方法均要求 `&mut self`，内部不共享可变状态。
unsafe impl Send for WasapiSink {}

struct ComApartment {
    uninit: bool,
}

impl ComApartment {
    fn init() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self { uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { uninit: false })
        } else {
            Err(wasapi_error("CoInitializeEx", hr.into()))
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.uninit {
            unsafe { CoUninitialize() };
        }
    }
}

struct RenderStream {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
    block_align: u32,
    sample_rate: u32,
    channels: u16,
    started: bool,
}

impl RenderStream {
    fn open(device: &IMMDevice, sample_rate: u32, channels: u16, buffer_ms: u32) -> Result<Self> {
        let channel_config = match channels {
            1 | 2 => channels,
            _ => {
                return Err(CoreError::Protocol(format!(
                    "WASAPI sink supports mono/stereo PCM, got {channels} channels"
                )));
            }
        };
        let block_align = u32::from(channel_config) * 2;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: channel_config,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * block_align,
            nBlockAlign: block_align as u16,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let client: IAudioClient = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }
            .map_err(|err| wasapi_error("activate IAudioClient", err))?;
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let buffer_duration = i64::from(buffer_ms) * 10_000;
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_duration,
                0,
                &format,
                None,
            )
        }
        .map_err(|err| wasapi_error("IAudioClient::Initialize", err))?;
        let buffer_frames = unsafe { client.GetBufferSize() }
            .map_err(|err| wasapi_error("IAudioClient::GetBufferSize", err))?;
        let render: IAudioRenderClient = unsafe { client.GetService::<IAudioRenderClient>() }
            .map_err(|err| wasapi_error("IAudioClient::GetService(IAudioRenderClient)", err))?;
        Ok(Self {
            client,
            render,
            buffer_frames,
            block_align,
            sample_rate,
            channels,
            started: false,
        })
    }

    fn write_samples(&mut self, samples: &[i16], deadline: Instant) -> Result<()> {
        let channels = usize::from(self.channels);
        let total_frames = samples.len() / channels;
        let mut written_frames = 0usize;
        while written_frames < total_frames {
            let padding = unsafe { self.client.GetCurrentPadding() }
                .map_err(|err| wasapi_error("IAudioClient::GetCurrentPadding", err))?;
            let available = self.buffer_frames.saturating_sub(padding);
            if available == 0 {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let remaining = (total_frames - written_frames) as u32;
            let frames = available.min(remaining);
            let buffer = unsafe { self.render.GetBuffer(frames) }
                .map_err(|err| wasapi_error("IAudioRenderClient::GetBuffer", err))?;
            let byte_len = frames as usize * self.block_align as usize;
            let src = unsafe { samples.as_ptr().add(written_frames * channels) }.cast::<u8>();
            unsafe {
                std::ptr::copy_nonoverlapping(src, buffer, byte_len);
                self.render
                    .ReleaseBuffer(frames, 0)
                    .map_err(|err| wasapi_error("IAudioRenderClient::ReleaseBuffer", err))?;
            }
            if !self.started {
                unsafe { self.client.Start() }
                    .map_err(|err| wasapi_error("IAudioClient::Start", err))?;
                self.started = true;
            }
            written_frames += frames as usize;
        }
        Ok(())
    }
}

impl Drop for RenderStream {
    fn drop(&mut self) {
        if self.started {
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}

impl WasapiSink {
    /// 打开默认渲染端点（默认 100ms 共享模式缓冲）。
    pub fn new() -> Result<Self> {
        Self::with_buffer_ms(DEFAULT_BUFFER_MS)
    }

    /// 以指定缓冲时长（毫秒，最小 20ms）打开默认渲染端点。
    pub fn with_buffer_ms(buffer_ms: u32) -> Result<Self> {
        let com = ComApartment::init()?;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_ALL) }
                .map_err(|err| wasapi_error("create MMDeviceEnumerator", err))?;
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|err| wasapi_error("open default render endpoint", err))?;
        Ok(Self {
            _com: com,
            device,
            stream: None,
            buffer_ms: buffer_ms.max(20),
        })
    }

    pub fn buffer_ms(&self) -> u32 {
        self.buffer_ms
    }
}

impl AudioSink for WasapiSink {
    fn write_frame(&mut self, frame: &AudioFrame) -> Result<()> {
        if frame.samples.is_empty() {
            return Ok(());
        }
        if frame.sample_rate == 0 || frame.channels == 0 {
            return Err(CoreError::Protocol(
                "invalid PCM frame format (sample rate/channels must be non-zero)".into(),
            ));
        }
        let channels = usize::from(frame.channels);
        if frame.samples.len() % channels != 0 {
            return Err(CoreError::Protocol(format!(
                "PCM sample count {} is not divisible by {channels} channels",
                frame.samples.len()
            )));
        }
        let format_changed = self.stream.as_ref().is_none_or(|stream| {
            stream.sample_rate != frame.sample_rate || stream.channels != frame.channels
        });
        if format_changed {
            self.stream = None;
            self.stream = Some(RenderStream::open(
                &self.device,
                frame.sample_rate,
                frame.channels,
                self.buffer_ms,
            )?);
        }
        let total_frames = frame.samples.len() / channels;
        let play_time =
            Duration::from_micros(total_frames as u64 * 1_000_000 / u64::from(frame.sample_rate));
        let timeout = play_time + Duration::from_millis(u64::from(self.buffer_ms) + 1000);
        self.stream
            .as_mut()
            .expect("render stream opened for current format")
            .write_samples(&frame.samples, Instant::now() + timeout)
    }

    fn flush(&mut self) -> Result<()> {
        if let Some(stream) = self.stream.as_mut() {
            if stream.started {
                unsafe { stream.client.Stop() }
                    .map_err(|err| wasapi_error("IAudioClient::Stop", err))?;
                unsafe { stream.client.Reset() }
                    .map_err(|err| wasapi_error("IAudioClient::Reset", err))?;
                stream.started = false;
            }
        }
        Ok(())
    }
}

fn wasapi_error(action: &str, err: windows::core::Error) -> CoreError {
    CoreError::Protocol(format!("WASAPI {action} failed: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_sink_or_skip() -> Option<WasapiSink> {
        match WasapiSink::new() {
            Ok(sink) => Some(sink),
            Err(err) => {
                eprintln!("skipping WASAPI playback test (no default render endpoint): {err}");
                None
            }
        }
    }

    #[test]
    fn wasapi_sink_plays_pcm_and_reopens_on_format_change() {
        let Some(mut sink) = default_sink_or_skip() else {
            return;
        };
        assert_eq!(sink.buffer_ms(), DEFAULT_BUFFER_MS);

        // 48 kHz stereo, silent 20 ms frame.
        let stereo = vec![0i16; 48_000 / 50 * 2];
        sink.write_frame(&AudioFrame {
            sample_rate: 48_000,
            channels: 2,
            timestamp_us: 0,
            samples: stereo,
        })
        .expect("48 kHz stereo PCM write");
        sink.flush().expect("flush 48 kHz stream");

        // Format change to 44.1 kHz stereo, then 8 kHz mono (server format switch).
        let stereo_44k = vec![0i16; 44_100 / 50 * 2];
        sink.write_frame(&AudioFrame {
            sample_rate: 44_100,
            channels: 2,
            timestamp_us: 20_000,
            samples: stereo_44k,
        })
        .expect("44.1 kHz stereo PCM write");
        let mono_8k = vec![0i16; 8_000 / 50];
        sink.write_frame(&AudioFrame {
            sample_rate: 8_000,
            channels: 1,
            timestamp_us: 40_000,
            samples: mono_8k,
        })
        .expect("8 kHz mono PCM write");
        sink.flush().expect("flush final stream");
    }

    #[test]
    fn wasapi_sink_rejects_invalid_frames_without_touching_device() {
        let Some(mut sink) = default_sink_or_skip() else {
            return;
        };
        assert!(sink
            .write_frame(&AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                timestamp_us: 0,
                samples: vec![0; 3],
            })
            .is_err());
        assert!(sink
            .write_frame(&AudioFrame {
                sample_rate: 48_000,
                channels: 6,
                timestamp_us: 0,
                samples: vec![0; 6],
            })
            .is_err());
        assert!(sink
            .write_frame(&AudioFrame {
                sample_rate: 0,
                channels: 2,
                timestamp_us: 0,
                samples: vec![0; 4],
            })
            .is_err());
        assert!(sink
            .write_frame(&AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                timestamp_us: 0,
                samples: Vec::new(),
            })
            .is_ok());
    }
}
