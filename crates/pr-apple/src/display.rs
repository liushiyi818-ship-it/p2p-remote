//! 虚拟显示器配置与元数据解析（M0-7 / M0-8）。
//!
//! - `0x1d` SetDisplayConfiguration（固定尺寸版）
//! - `0x09` AutoFBU 开关
//! - `0x450` 光标缓存、`0x451` 布局、`0x453/0x455/0x456` 容错跳过

use pr_core::{CoreError, Result};

pub const MSG_AUTO_FBU: u8 = 0x09;
pub const MSG_SET_DISPLAY_CONFIG: u8 = 0x1d;

pub const META_CURSOR_CACHE: u16 = 0x0450;
pub const META_DISPLAY_LAYOUT: u16 = 0x0451;
pub const META_COMPAT_453: u16 = 0x0453;
pub const META_COMPAT_455: u16 = 0x0455;
pub const META_COMPAT_456: u16 = 0x0456;

/// 固定尺寸虚拟显示器配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: u32,
    pub height: u32,
    pub scale_factor: u16,
    pub refresh_hz: u16,
}

impl DisplayConfig {
    /// 适合 M0 验收与 Android/Windows 常用屏幕的 1080p60 配置。
    pub const fn hd_1080p60() -> Self {
        Self {
            width: 1920,
            height: 1080,
            scale_factor: 1,
            refresh_hz: 60,
        }
    }
}

/// 构造 `0x1d` SetDisplayConfiguration 消息体（固定尺寸版）。
pub fn build_set_display_configuration(cfg: DisplayConfig) -> [u8; 13] {
    let mut buf = [0u8; 13];
    buf[0] = MSG_SET_DISPLAY_CONFIG;
    buf[1..5].copy_from_slice(&cfg.width.to_be_bytes());
    buf[5..9].copy_from_slice(&cfg.height.to_be_bytes());
    buf[9..11].copy_from_slice(&cfg.scale_factor.to_be_bytes());
    buf[11..13].copy_from_slice(&cfg.refresh_hz.to_be_bytes());
    buf
}

/// 构造 `0x09` AutoFBU 请求。
pub fn build_auto_fbu(enabled: bool) -> [u8; 2] {
    [MSG_AUTO_FBU, u8::from(enabled)]
}

/// 已解析的服务端元数据事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataEvent {
    CursorCache {
        cursor_id: u32,
        width: u16,
        height: u16,
    },
    DisplayLayout {
        width: u32,
        height: u32,
        rearm_needed: bool,
    },
    IgnoredCompat {
        tag: u16,
        payload_len: usize,
    },
}

/// 解析 `0x450` / `0x451` / `0x453` / `0x455` / `0x456` 元数据帧。
/// 帧格式：`tag: u16_be | len: u32_be | payload[len]`。
pub fn parse_metadata_message(frame: &[u8]) -> Result<MetadataEvent> {
    if frame.len() < 6 {
        return Err(CoreError::Protocol(
            "metadata frame shorter than 6 bytes".into(),
        ));
    }
    let tag = u16::from_be_bytes(frame[0..2].try_into().unwrap());
    let len = u32::from_be_bytes(frame[2..6].try_into().unwrap()) as usize;
    if frame.len() < 6 + len {
        return Err(CoreError::Protocol(format!(
            "metadata frame truncated: tag={tag:#x}, expected={len}, got={}",
            frame.len() - 6
        )));
    }
    let payload = &frame[6..6 + len];

    match tag {
        META_CURSOR_CACHE => {
            if payload.len() < 8 {
                return Err(CoreError::Protocol("0x450 cursor payload too short".into()));
            }
            let cursor_id = u32::from_be_bytes(payload[0..4].try_into().unwrap());
            let width = u16::from_be_bytes(payload[4..6].try_into().unwrap());
            let height = u16::from_be_bytes(payload[6..8].try_into().unwrap());
            Ok(MetadataEvent::CursorCache {
                cursor_id,
                width,
                height,
            })
        }
        META_DISPLAY_LAYOUT => {
            if payload.len() < 8 {
                return Err(CoreError::Protocol("0x451 layout payload too short".into()));
            }
            let width = u32::from_be_bytes(payload[0..4].try_into().unwrap());
            let height = u32::from_be_bytes(payload[4..8].try_into().unwrap());
            Ok(MetadataEvent::DisplayLayout {
                width,
                height,
                rearm_needed: true,
            })
        }
        META_COMPAT_453 | META_COMPAT_455 | META_COMPAT_456 => Ok(MetadataEvent::IgnoredCompat {
            tag,
            payload_len: payload.len(),
        }),
        other => Ok(MetadataEvent::IgnoredCompat {
            tag: other,
            payload_len: payload.len(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_1080p60_display_config() {
        let msg = build_set_display_configuration(DisplayConfig::hd_1080p60());
        assert_eq!(msg[0], MSG_SET_DISPLAY_CONFIG);
        assert_eq!(u32::from_be_bytes(msg[1..5].try_into().unwrap()), 1920);
        assert_eq!(u32::from_be_bytes(msg[5..9].try_into().unwrap()), 1080);
        assert_eq!(u16::from_be_bytes(msg[9..11].try_into().unwrap()), 1);
        assert_eq!(u16::from_be_bytes(msg[11..13].try_into().unwrap()), 60);
    }

    #[test]
    fn parse_layout_and_compat_metadata() {
        let mut frame = Vec::new();
        frame.extend_from_slice(&META_DISPLAY_LAYOUT.to_be_bytes());
        frame.extend_from_slice(&8u32.to_be_bytes());
        frame.extend_from_slice(&2560u32.to_be_bytes());
        frame.extend_from_slice(&1440u32.to_be_bytes());

        let evt = parse_metadata_message(&frame).unwrap();
        assert_eq!(
            evt,
            MetadataEvent::DisplayLayout {
                width: 2560,
                height: 1440,
                rearm_needed: true,
            }
        );

        let mut compat = Vec::new();
        compat.extend_from_slice(&META_COMPAT_453.to_be_bytes());
        compat.extend_from_slice(&4u32.to_be_bytes());
        compat.extend_from_slice(&[1, 2, 3, 4]);
        assert_eq!(
            parse_metadata_message(&compat).unwrap(),
            MetadataEvent::IgnoredCompat {
                tag: META_COMPAT_453,
                payload_len: 4,
            }
        );
    }
}
