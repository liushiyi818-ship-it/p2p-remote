//! 双向剪贴板协议骨架（M1-5）。
//!
//! 根据 `docs/PLAN.md`：
//! - 远端→本地：`0x14 cmd=2` 通知 → `0x0b` 拉取 → `0x1f` 数据回包
//! - 本地→远端：`0x15` / `0x06` 推送文本或图片数据

use pr_core::{CoreError, Result};

pub const MSG_CLIPBOARD_NOTIFY: u8 = 0x14;
pub const MSG_CLIPBOARD_PULL: u8 = 0x0b;
pub const MSG_CLIPBOARD_DATA: u8 = 0x1f;
pub const MSG_CLIPBOARD_PUSH_META: u8 = 0x15;
pub const MSG_CLIPBOARD_PUSH_TEXT: u8 = 0x06;
pub const CLIPBOARD_CMD_PULL_AVAILABLE: u8 = 2;

/// 构造 `0x14 cmd=2` 远端剪贴板拉取通知请求。
pub fn build_clipboard_notify_pull() -> [u8; 2] {
    [MSG_CLIPBOARD_NOTIFY, CLIPBOARD_CMD_PULL_AVAILABLE]
}

/// 构造 `0x0b` 拉取请求。
pub fn build_clipboard_pull_request(slot: u32) -> [u8; 5] {
    let mut out = [0u8; 5];
    out[0] = MSG_CLIPBOARD_PULL;
    out[1..5].copy_from_slice(&slot.to_be_bytes());
    out
}

/// 构造 `0x06` 客户端向远端推送 UTF-8 文本的 ClientCutText 报文。
pub fn build_client_cut_text(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.push(MSG_CLIPBOARD_PUSH_TEXT);
    out.extend_from_slice(&[0u8; 3]); // padding
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// 解析 `0x06` 文本剪贴板报文。
pub fn parse_client_cut_text(frame: &[u8]) -> Result<String> {
    if frame.len() < 8 || frame[0] != MSG_CLIPBOARD_PUSH_TEXT {
        return Err(CoreError::Protocol(
            "invalid 0x06 ClientCutText frame".into(),
        ));
    }
    let len = u32::from_be_bytes(frame[4..8].try_into().unwrap()) as usize;
    if frame.len() != 8 + len {
        return Err(CoreError::Protocol(format!(
            "ClientCutText length mismatch: header={len}, actual={}",
            frame.len() - 8
        )));
    }
    String::from_utf8(frame[8..].to_vec())
        .map_err(|e| CoreError::Protocol(format!("invalid UTF-8 clipboard text: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_cut_text_roundtrip_utf8() {
        let text = "你好，p2p-remote 剪贴板测试！";
        let frame = build_client_cut_text(text);
        assert_eq!(frame[0], MSG_CLIPBOARD_PUSH_TEXT);
        assert_eq!(parse_client_cut_text(&frame).unwrap(), text);
        assert_eq!(build_clipboard_notify_pull(), [0x14, 0x02]);
        assert_eq!(build_clipboard_pull_request(3)[0], 0x0b);
    }
}
