//! 键盘模式、修饰键掩码与输入法源同步 `0x1a`（M1-7）。

use pr_core::{CoreError, Result};

pub const MSG_INPUT_SOURCE_SYNC: u8 = 0x1a;

/// 键盘编码模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInputMode {
    Keysym,
    KeyCode,
}

/// 跨平台修饰键位掩码（Windows / Android 映射到 macOS 快捷键用）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ModifierState {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl ModifierState {
    pub fn to_bitmask(self) -> u8 {
        (u8::from(self.shift))
            | (u8::from(self.ctrl) << 1)
            | (u8::from(self.alt) << 2)
            | (u8::from(self.meta) << 3)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// 构造 `0x1a` 输入法源同步报文（例如 `"com.apple.keylayout.US"`）。
pub fn build_input_source_sync(source_id: &str) -> Result<Vec<u8>> {
    let bytes = source_id.as_bytes();
    if bytes.is_empty() || bytes.len() > 255 {
        return Err(CoreError::Protocol(
            "input source id length must be in 1..=255".into(),
        ));
    }
    let mut out = Vec::with_capacity(2 + bytes.len());
    out.push(MSG_INPUT_SOURCE_SYNC);
    out.push(bytes.len() as u8);
    out.extend_from_slice(bytes);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_and_input_source_sync() {
        let mut mods = ModifierState {
            shift: true,
            ctrl: false,
            alt: true,
            meta: true,
        };
        assert_eq!(mods.to_bitmask(), 0b1101);
        mods.clear();
        assert_eq!(mods.to_bitmask(), 0);

        let pkt = build_input_source_sync("com.apple.keylayout.US").unwrap();
        assert_eq!(pkt[0], MSG_INPUT_SOURCE_SYNC);
        assert_eq!(pkt[1] as usize, "com.apple.keylayout.US".len());
        assert!(build_input_source_sync("").is_err());
    }
}
