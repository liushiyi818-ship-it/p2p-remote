//! 核心会话管理、统一事件/帧模型与配置定义。

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("not implemented: {0}")]
    Unimplemented(&'static str),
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionEvent {
    Connecting,
    Authenticating,
    Connected { width: u32, height: u32 },
    Disconnected { reason: String },
    ClipboardText(String),
}
