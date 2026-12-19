//! 核心会话管理、统一事件/帧模型与配置定义。

#![allow(unexpected_cfgs)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[flutter_rust_bridge_macros::frb(non_opaque)]
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("not implemented: {0}")]
    Unimplemented(String),
}

impl From<std::io::Error> for CoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

/// 目标平台支持的视频编码格式（Android/AMD 优先 H.264 4:2:0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    H264,
    Hevc,
}

/// 统一的解码视频帧元数据（像素/纹理句柄由平台层管理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub width: u32,
    pub height: u32,
    pub codec: VideoCodec,
    pub timestamp_us: u64,
    pub keyframe: bool,
}

/// 会话连接协议类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtocolKind {
    AppleScreenSharing,
    Rdp,
    Vnc,
    Ssh,
}

/// 统一输入事件（UI 层采集后发往内核）。
#[flutter_rust_bridge_macros::frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    PointerMove {
        x: i32,
        y: i32,
    },
    PointerButton {
        button: u8,
        pressed: bool,
        x: i32,
        y: i32,
    },
    Scroll {
        dx: i32,
        dy: i32,
    },
    Key {
        keysym: u32,
        keycode: u32,
        pressed: bool,
    },
}

/// 会话状态事件（内核发往 UI 层）。
#[flutter_rust_bridge_macros::frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionEvent {
    Connecting,
    Authenticating,
    Connected {
        width: u32,
        height: u32,
    },
    Disconnected {
        reason: String,
    },
    ClipboardText(String),
    /// 服务端主机证书/公钥（RDP TLS 叶子证书 DER 或 VNC RSA-AES 主机公钥块；
    /// 未通过系统信任或尚未固定）：UI 走 TOFU 确认后以 pin 重连。
    HostCertificate {
        certificate_der: Vec<u8>,
        fingerprint_sha256: String,
    },
    /// 服务端音频输出解码后的交织 i16 PCM。
    AudioPcm {
        sample_rate: u32,
        channels: u16,
        timestamp: u32,
        pcm: Vec<i16>,
    },
    /// 服务端调整音频输出音量（0..=65535）。
    AudioVolume {
        left: u16,
        right: u16,
    },
    /// 服务端调整音频输出音调（16.16 定点数，0x10000 为原始音调）。
    AudioPitch {
        pitch: u32,
    },
    /// 服务端关闭音频输出流。
    AudioClose,
    /// 远端帧缓冲快照（RGBA8，每像素 4 字节 `R, G, B, A`，按行紧密排列）。
    Frame {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// 相对当前帧缓冲的增量区域（RGBA8，按行紧密排列），坐标单位为像素。
    FramePatch {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// 服务端恢复系统默认指针（标准箭头）。
    PointerDefault,
    /// 服务端隐藏指针。
    PointerHidden,
    /// 服务端设置指针位置（桌面像素坐标）。
    PointerPosition {
        x: u16,
        y: u16,
    },
    /// 服务端下发的指针位图（非预乘 RGBA8，按行紧密排列）。
    PointerBitmap {
        width: u16,
        height: u16,
        hotspot_x: u16,
        hotspot_y: u16,
        rgba: Vec<u8>,
    },
}
