//! Android `AudioTrack` 音频输出后端（JNI 流模式，16-bit 交织 PCM）。
//!
//! 平台层（Android embedding / `JNI_OnLoad` 或任意 Java native 方法）需要先把 `JNIEnv*`
//! 通过 [`set_java_vm_from_jni_env`] 注册为进程级 `JavaVM*`（FFI 侧提供
//! `prdesk_android_bind_jni_env`），或者直接调用 [`AudioTrackSink::from_jni_env`] /
//! [`AudioTrackSink::from_java_vm`]。采样格式变化时会释放旧 `AudioTrack` 并按新格式重建。

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::ThreadId;

use pr_core::{CoreError, Result};

use super::jni::{
    JClass, JMethodId, JObject, JValue, JavaVm, JniEnv, JniError, JNI_EDETACHED, JNI_OK,
    JNI_VERSION_1_6,
};
use super::{AudioFrame, AudioSink};

pub const STREAM_MUSIC: i32 = 3;
pub const ENCODING_PCM_16BIT: i32 = 2;
pub const CHANNEL_OUT_MONO: i32 = 4;
pub const CHANNEL_OUT_STEREO: i32 = 12;
pub const MODE_STREAM: i32 = 1;
pub const WRITE_BLOCKING: i32 = 0;
pub const DEFAULT_MIN_BUFFER_MS: u32 = 100;

const CLASS_AUDIO_TRACK: &[u8] = b"android/media/AudioTrack\0";
const NAME_CTOR: &[u8] = b"<init>\0";
const SIG_CTOR: &[u8] = b"(IIIIII)V\0";
const NAME_GET_MIN_BUFFER_SIZE: &[u8] = b"getMinBufferSize\0";
const SIG_GET_MIN_BUFFER_SIZE: &[u8] = b"(III)I\0";
const NAME_PLAY: &[u8] = b"play\0";
const NAME_WRITE: &[u8] = b"write\0";
const SIG_WRITE: &[u8] = b"(Ljava/nio/ByteBuffer;II)I\0";
const NAME_FLUSH: &[u8] = b"flush\0";
const NAME_STOP: &[u8] = b"stop\0";
const NAME_RELEASE: &[u8] = b"release\0";
const SIG_VOID: &[u8] = b"()V\0";

static REGISTERED_JAVA_VM: AtomicUsize = AtomicUsize::new(0);

/// 从 Java native 方法收到的 `JNIEnv*` 中提取并注册进程级 `JavaVM*`。
///
/// # Safety
/// `jni_env` 必须是当前线程上由 JVM 传入的有效 `JNIEnv*`（JNI C ABI）。
pub unsafe fn set_java_vm_from_jni_env(jni_env: *mut c_void) -> Result<()> {
    if jni_env.is_null() {
        return Err(CoreError::Protocol("null JNIEnv pointer".into()));
    }
    let env = unsafe { JniEnv::from_raw(jni_env) };
    let vm = unsafe { env.get_java_vm() }.map_err(jni_error)?;
    REGISTERED_JAVA_VM.store(vm.as_raw() as usize, Ordering::Release);
    Ok(())
}

/// 返回已注册的 `JavaVM*`（未注册时为 `None`）。
pub fn registered_java_vm() -> Option<*mut c_void> {
    let raw = REGISTERED_JAVA_VM.load(Ordering::Acquire);
    if raw == 0 {
        None
    } else {
        Some(raw as *mut c_void)
    }
}

/// 将声道数映射为 Android `AudioTrack` 的 `channelConfig`（仅支持单声道/立体声）。
pub const fn channel_config_for(channels: u16) -> Option<i32> {
    match channels {
        1 => Some(CHANNEL_OUT_MONO),
        2 => Some(CHANNEL_OUT_STEREO),
        _ => None,
    }
}

/// 估算流模式缓冲字节数：取 `min_buffer_ms` 对应字节数并按帧大小对齐。
pub fn buffer_size_bytes(sample_rate: u32, channels: u16, min_buffer_ms: u32) -> usize {
    let frame_bytes = usize::from(channels) * 2;
    if sample_rate == 0 || frame_bytes == 0 {
        return 0;
    }
    let desired = (sample_rate as usize * frame_bytes * min_buffer_ms.max(1) as usize) / 1000;
    if desired == 0 {
        return frame_bytes;
    }
    desired.div_ceil(frame_bytes) * frame_bytes
}

fn jni_error(err: JniError) -> CoreError {
    CoreError::Protocol(format!("Android AudioTrack JNI failure: {err}"))
}

fn attach_to_vm(vm: JavaVm) -> Result<(JniEnv, ThreadId, bool)> {
    let mut env_raw: *mut c_void = null_mut();
    let rc = unsafe { vm.get_env(JNI_VERSION_1_6, &mut env_raw) };
    if rc == JNI_OK && !env_raw.is_null() {
        let env = unsafe { JniEnv::from_raw(env_raw) };
        return Ok((env, std::thread::current().id(), false));
    }
    if rc == JNI_EDETACHED {
        let rc = unsafe { vm.attach_current_thread(&mut env_raw) };
        if rc == JNI_OK && !env_raw.is_null() {
            let env = unsafe { JniEnv::from_raw(env_raw) };
            return Ok((env, std::thread::current().id(), true));
        }
        return Err(CoreError::Protocol(format!(
            "JNI AttachCurrentThread failed with status {rc}"
        )));
    }
    Err(CoreError::Protocol(format!(
        "JNI GetEnv failed with status {rc}"
    )))
}

/// Android `AudioTrack` 音频输出。
pub struct AudioTrackSink {
    vm: JavaVm,
    env: JniEnv,
    thread: Option<ThreadId>,
    attached: bool,
    min_buffer_ms: u32,
    class: Option<JClass>,
    ctor: JMethodId,
    get_min_buffer_size: JMethodId,
    play: JMethodId,
    write: JMethodId,
    flush_id: JMethodId,
    stop: JMethodId,
    release: JMethodId,
    track: Option<JObject>,
    format: Option<(u32, u16)>,
    buffer_size: usize,
    scratch: Vec<u8>,
}

// SAFETY: 所有 JNI 调用都通过缓存的 `JavaVM*` 在当前线程重新获取/绑定 `JNIEnv*`
// （见 `ensure_env`），全局引用与 `jmethodID` 可跨线程使用；`AudioTrackSink` 的方法均为 `&mut self`。
unsafe impl Send for AudioTrackSink {}

impl AudioTrackSink {
    /// 使用已通过 [`set_java_vm_from_jni_env`] 注册的 `JavaVM*` 创建播放器。
    pub fn new() -> Result<Self> {
        let vm = registered_java_vm().ok_or(CoreError::Unimplemented(
            "Android AudioTrack requires a registered JavaVM; call set_java_vm_from_jni_env (or prdesk_android_bind_jni_env) from a Java native method first".to_owned(),
        ))?;
        // SAFETY: `registered_java_vm` 只保存由 `set_java_vm_from_jni_env` 从有效 `JNIEnv` 提取的 `JavaVM*`。
        unsafe { Self::from_java_vm(vm) }
    }

    /// 直接从 native 方法收到的 `JNIEnv*` 创建播放器。
    ///
    /// # Safety
    /// `jni_env` 必须是当前线程上有效的 `JNIEnv*`（JNI C ABI）。
    pub unsafe fn from_jni_env(jni_env: *mut c_void) -> Result<Self> {
        if jni_env.is_null() {
            return Err(CoreError::Protocol("null JNIEnv pointer".into()));
        }
        let env = JniEnv::from_raw(jni_env);
        let vm = env.get_java_vm().map_err(jni_error)?;
        Self::from_java_vm(vm.as_raw())
    }

    /// 使用进程级 `JavaVM*` 创建播放器（默认缓冲目标 100ms）。
    ///
    /// # Safety
    /// `java_vm` 必须是有效且进程生命周期内保持存活的 `JavaVM*`（JNI C ABI）。
    pub unsafe fn from_java_vm(java_vm: *mut c_void) -> Result<Self> {
        Self::from_java_vm_with_buffer_ms(java_vm, DEFAULT_MIN_BUFFER_MS)
    }

    /// 使用进程级 `JavaVM*` 创建播放器并指定目标缓冲时长。
    ///
    /// # Safety
    /// 同 [`AudioTrackSink::from_java_vm`]。
    pub unsafe fn from_java_vm_with_buffer_ms(
        java_vm: *mut c_void,
        min_buffer_ms: u32,
    ) -> Result<Self> {
        if java_vm.is_null() {
            return Err(CoreError::Protocol("null JavaVM pointer".into()));
        }
        let vm = JavaVm::from_raw(java_vm);
        let (env, thread, attached) = attach_to_vm(vm)?;
        let mut sink = Self {
            vm,
            env,
            thread: Some(thread),
            attached,
            min_buffer_ms: min_buffer_ms.max(10),
            class: None,
            ctor: null_mut(),
            get_min_buffer_size: null_mut(),
            play: null_mut(),
            write: null_mut(),
            flush_id: null_mut(),
            stop: null_mut(),
            release: null_mut(),
            track: None,
            format: None,
            buffer_size: 0,
            scratch: Vec::new(),
        };
        sink.cache_class()?;
        Ok(sink)
    }

    /// 当前流缓冲字节数（`AudioTrack` 创建后有效）。
    pub fn buffer_size(&self) -> usize {
        self.buffer_size
    }

    fn cache_class(&mut self) -> Result<()> {
        unsafe {
            let local_class = self.env.find_class(CLASS_AUDIO_TRACK).map_err(jni_error)?;
            let global_class = match self.env.new_global_ref(local_class) {
                Ok(global) => {
                    self.env.delete_local_ref(local_class);
                    global
                }
                Err(err) => {
                    self.env.delete_local_ref(local_class);
                    return Err(jni_error(err));
                }
            };
            self.class = Some(global_class);
            let class = global_class;
            self.ctor = self
                .env
                .get_method_id(class, NAME_CTOR, SIG_CTOR)
                .map_err(jni_error)?;
            self.get_min_buffer_size = self
                .env
                .get_static_method_id(class, NAME_GET_MIN_BUFFER_SIZE, SIG_GET_MIN_BUFFER_SIZE)
                .map_err(jni_error)?;
            self.play = self
                .env
                .get_method_id(class, NAME_PLAY, SIG_VOID)
                .map_err(jni_error)?;
            self.write = self
                .env
                .get_method_id(class, NAME_WRITE, SIG_WRITE)
                .map_err(jni_error)?;
            self.flush_id = self
                .env
                .get_method_id(class, NAME_FLUSH, SIG_VOID)
                .map_err(jni_error)?;
            self.stop = self
                .env
                .get_method_id(class, NAME_STOP, SIG_VOID)
                .map_err(jni_error)?;
            self.release = self
                .env
                .get_method_id(class, NAME_RELEASE, SIG_VOID)
                .map_err(jni_error)?;
        }
        Ok(())
    }

    fn ensure_env(&mut self) -> Result<()> {
        let current = std::thread::current().id();
        if self.thread == Some(current) && !self.env.is_null() {
            return Ok(());
        }
        let (env, thread, attached) = attach_to_vm(self.vm)?;
        self.env = env;
        self.thread = Some(thread);
        self.attached = attached;
        Ok(())
    }

    fn release_track(&mut self) {
        if let Some(track) = self.track.take() {
            unsafe {
                let _ = self.env.call_void_method(track, self.stop, &mut []);
                let _ = self.env.call_void_method(track, self.release, &mut []);
                self.env.delete_global_ref(track);
            }
        }
        self.format = None;
        self.buffer_size = 0;
    }

    fn ensure_track(&mut self, sample_rate: u32, channels: u16) -> Result<()> {
        if self.format == Some((sample_rate, channels)) && self.track.is_some() {
            return Ok(());
        }
        self.release_track();
        if sample_rate == 0 {
            return Err(CoreError::Protocol("invalid audio sample rate 0".into()));
        }
        let channel_config = channel_config_for(channels).ok_or_else(|| {
            CoreError::Protocol(format!(
                "Android AudioTrack sink supports mono/stereo PCM, got {channels} channels"
            ))
        })?;
        let class = self
            .class
            .ok_or_else(|| CoreError::Protocol("AudioTrack class not cached".into()))?;
        let desired_bytes = buffer_size_bytes(sample_rate, channels, self.min_buffer_ms);
        let mut min_args = [
            JValue::int(sample_rate as i32),
            JValue::int(channel_config),
            JValue::int(ENCODING_PCM_16BIT),
        ];
        let min_bytes = unsafe {
            self.env
                .call_static_int_method(class, self.get_min_buffer_size, &mut min_args)
        }
        .map_err(jni_error)?;
        if min_bytes <= 0 {
            return Err(CoreError::Protocol(format!(
                "AudioTrack.getMinBufferSize failed with {min_bytes}"
            )));
        }
        let buffer_bytes = desired_bytes.max(min_bytes as usize);
        if buffer_bytes > i32::MAX as usize {
            return Err(CoreError::Protocol(
                "AudioTrack buffer size overflows i32".into(),
            ));
        }
        let mut ctor_args = [
            JValue::int(STREAM_MUSIC),
            JValue::int(sample_rate as i32),
            JValue::int(channel_config),
            JValue::int(ENCODING_PCM_16BIT),
            JValue::int(buffer_bytes as i32),
            JValue::int(MODE_STREAM),
        ];
        let local_track =
            unsafe { self.env.new_object(class, self.ctor, &mut ctor_args) }.map_err(jni_error)?;
        let global_track = match unsafe { self.env.new_global_ref(local_track) } {
            Ok(global) => {
                unsafe { self.env.delete_local_ref(local_track) };
                global
            }
            Err(err) => {
                unsafe { self.env.delete_local_ref(local_track) };
                return Err(jni_error(err));
            }
        };
        if let Err(err) = unsafe { self.env.call_void_method(global_track, self.play, &mut []) } {
            unsafe { self.env.delete_global_ref(global_track) };
            return Err(jni_error(err));
        }
        self.track = Some(global_track);
        self.format = Some((sample_rate, channels));
        self.buffer_size = buffer_bytes;
        Ok(())
    }
}

impl AudioSink for AudioTrackSink {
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
        self.ensure_env()?;
        self.ensure_track(frame.sample_rate, frame.channels)?;
        let track = self
            .track
            .ok_or_else(|| CoreError::Protocol("AudioTrack not initialized".into()))?;

        self.scratch.clear();
        self.scratch.reserve(frame.samples.len() * 2);
        for sample in &frame.samples {
            self.scratch.extend_from_slice(&sample.to_le_bytes());
        }

        let mut offset = 0usize;
        while offset < self.scratch.len() {
            let remaining = self.scratch.len() - offset;
            let addr = unsafe { self.scratch.as_mut_ptr().add(offset) }.cast::<c_void>();
            let buffer = unsafe { self.env.new_direct_byte_buffer(addr, remaining as i64) }
                .map_err(jni_error)?;
            let mut args = [
                JValue::object(buffer),
                JValue::int(remaining as i32),
                JValue::int(WRITE_BLOCKING),
            ];
            let written = unsafe { self.env.call_int_method(track, self.write, &mut args) };
            unsafe { self.env.delete_local_ref(buffer) };
            let written = written.map_err(jni_error)?;
            if written < 0 {
                return Err(CoreError::Protocol(format!(
                    "AudioTrack.write failed with error {written}"
                )));
            }
            if written == 0 {
                return Err(CoreError::Protocol("AudioTrack.write wrote 0 bytes".into()));
            }
            offset += written as usize;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.ensure_env()?;
        if let Some(track) = self.track {
            unsafe { self.env.call_void_method(track, self.flush_id, &mut []) }
                .map_err(jni_error)?;
        }
        Ok(())
    }
}

impl Drop for AudioTrackSink {
    fn drop(&mut self) {
        let current = std::thread::current().id();
        if self.thread == Some(current) || self.ensure_env().is_ok() {
            self.release_track();
            if let Some(class) = self.class.take() {
                unsafe { self.env.delete_global_ref(class) };
            }
        }
        if self.attached && self.thread == Some(current) {
            unsafe { self.vm.detach_current_thread() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_channel_configs_and_aligns_buffer_size() {
        assert_eq!(channel_config_for(1), Some(CHANNEL_OUT_MONO));
        assert_eq!(channel_config_for(2), Some(CHANNEL_OUT_STEREO));
        assert_eq!(channel_config_for(3), None);
        assert_eq!(channel_config_for(0), None);

        // 48000 Hz stereo, 100 ms -> 19200 bytes (already frame aligned).
        assert_eq!(buffer_size_bytes(48_000, 2, 100), 19_200);
        // 8000 Hz mono, 1 ms -> 16 bytes.
        assert_eq!(buffer_size_bytes(8_000, 1, 1), 16);
        // 1 ms at 44.1 kHz stereo truncates to 176 bytes, already whole frames.
        assert_eq!(buffer_size_bytes(44_100, 2, 1), 176);
        assert_eq!(buffer_size_bytes(0, 2, 100), 0);
        assert_eq!(buffer_size_bytes(48_000, 0, 100), 0);
    }

    #[test]
    fn new_without_registered_vm_reports_unimplemented() {
        let err = AudioTrackSink::new().err().expect("no JavaVM registered");
        assert!(matches!(err, CoreError::Unimplemented(_)));
    }

    #[test]
    fn null_jni_handles_are_rejected() {
        assert!(unsafe { set_java_vm_from_jni_env(null_mut()) }.is_err());
        assert!(unsafe { AudioTrackSink::from_java_vm(null_mut()) }.is_err());
        assert!(unsafe { AudioTrackSink::from_jni_env(null_mut()) }.is_err());
    }
}
