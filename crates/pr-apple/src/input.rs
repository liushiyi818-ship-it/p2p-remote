//! `0x17` 加密键鼠输入事件与窗口坐标映射（M0-13）。
//!
//! 遵循 `docs/PLAN.md`：
//! - 键鼠事件载荷使用 AES-128-ECB 加密，并随 `0x44f` 重新密钥同步换钥。
//! - 提供窗口逻辑坐标 -> 远端虚拟显示器物理坐标映射工具 [`CoordinateMapper`]。

use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;
use pr_core::{CoreError, InputEvent, Result};

pub const MSG_ENCRYPTED_INPUT: u8 = 0x17;
pub const AES_BLOCK_SIZE: usize = 16;

/// 窗口到远端虚拟显示器的坐标映射器。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoordinateMapper {
    pub local_width: u32,
    pub local_height: u32,
    pub remote_width: u32,
    pub remote_height: u32,
}

impl CoordinateMapper {
    pub fn new(local_width: u32, local_height: u32, remote_width: u32, remote_height: u32) -> Self {
        Self {
            local_width: local_width.max(1),
            local_height: local_height.max(1),
            remote_width: remote_width.max(1),
            remote_height: remote_height.max(1),
        }
    }

    /// 将本地窗口坐标等比映射并钳制到远端显示器范围 `[0, remote - 1]`。
    pub fn map_point(&self, x: i32, y: i32) -> (u16, u16) {
        let clamped_x = x.clamp(0, self.local_width as i32 - 1) as u64;
        let clamped_y = y.clamp(0, self.local_height as i32 - 1) as u64;

        let rx =
            (clamped_x * (self.remote_width as u64 - 1)) / (self.local_width as u64 - 1).max(1);
        let ry =
            (clamped_y * (self.remote_height as u64 - 1)) / (self.local_height as u64 - 1).max(1);
        (rx as u16, ry as u16)
    }
}

/// 编码单条 `InputEvent` 为 16 字节对齐明文块（供 AES-128-ECB 加密）。
pub fn encode_input_block(event: &InputEvent) -> [u8; AES_BLOCK_SIZE] {
    let mut b = [0u8; AES_BLOCK_SIZE];
    match *event {
        InputEvent::PointerMove { x, y } => {
            b[0] = 0x01;
            b[2..6].copy_from_slice(&x.to_be_bytes());
            b[6..10].copy_from_slice(&y.to_be_bytes());
        }
        InputEvent::PointerButton {
            button,
            pressed,
            x,
            y,
        } => {
            b[0] = 0x02;
            b[1] = button;
            b[2] = u8::from(pressed);
            b[4..8].copy_from_slice(&x.to_be_bytes());
            b[8..12].copy_from_slice(&y.to_be_bytes());
        }
        InputEvent::Scroll { dx, dy } => {
            b[0] = 0x03;
            b[2..6].copy_from_slice(&dx.to_be_bytes());
            b[6..10].copy_from_slice(&dy.to_be_bytes());
        }
        InputEvent::Key {
            keysym,
            keycode,
            pressed,
        } => {
            b[0] = 0x04;
            b[1] = u8::from(pressed);
            b[4..8].copy_from_slice(&keysym.to_be_bytes());
            b[8..12].copy_from_slice(&keycode.to_be_bytes());
        }
    }
    b
}

/// `0x17` AES-128-ECB 输入事件加密器。
#[derive(Debug, Clone)]
pub struct InputCipher {
    key: [u8; 16],
}

impl InputCipher {
    pub fn new(key: [u8; 16]) -> Self {
        Self { key }
    }

    /// 随 `0x44f` 重新密钥更换加密钥。
    pub fn rekey(&mut self, new_key: [u8; 16]) {
        self.key = new_key;
    }

    /// 加密事件并打包为 `[0x17, ciphertext(16 bytes)]`。
    pub fn encode_event(&self, event: &InputEvent) -> [u8; 1 + AES_BLOCK_SIZE] {
        let mut block = encode_input_block(event);
        let cipher = Aes128::new(GenericArray::from_slice(&self.key));
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut block));

        let mut out = [0u8; 1 + AES_BLOCK_SIZE];
        out[0] = MSG_ENCRYPTED_INPUT;
        out[1..].copy_from_slice(&block);
        out
    }

    /// 解密 `0x17` 报文并返回原始 16 字节明文块（供单测与 pcap 工具校验）。
    pub fn decrypt_frame(&self, frame: &[u8]) -> Result<[u8; AES_BLOCK_SIZE]> {
        if frame.len() != 1 + AES_BLOCK_SIZE || frame[0] != MSG_ENCRYPTED_INPUT {
            return Err(CoreError::Protocol(
                "invalid 0x17 encrypted input frame".into(),
            ));
        }
        let mut block = [0u8; AES_BLOCK_SIZE];
        block.copy_from_slice(&frame[1..]);
        let cipher = Aes128::new(GenericArray::from_slice(&self.key));
        cipher.decrypt_block(GenericArray::from_mut_slice(&mut block));
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinate_mapper_scales_and_clamps() {
        let mapper = CoordinateMapper::new(1280, 720, 1920, 1080);
        assert_eq!(mapper.map_point(-10, -5), (0, 0));
        assert_eq!(mapper.map_point(1279, 719), (1919, 1079));
        let (mid_x, mid_y) = mapper.map_point(640, 360);
        assert!((mid_x as i32 - 960).abs() <= 2);
        assert!((mid_y as i32 - 540).abs() <= 2);
    }

    #[test]
    fn encrypted_input_roundtrip_and_rekey() {
        let mut cipher = InputCipher::new([0x10u8; 16]);
        let ev = InputEvent::Key {
            keysym: 0x0041,
            keycode: 0x00,
            pressed: true,
        };
        let frame = cipher.encode_event(&ev);
        assert_eq!(frame[0], MSG_ENCRYPTED_INPUT);
        let plain = cipher.decrypt_frame(&frame).unwrap();
        assert_eq!(plain, encode_input_block(&ev));

        cipher.rekey([0x20u8; 16]);
        let plain_wrong = cipher.decrypt_frame(&frame).unwrap();
        assert_ne!(plain_wrong, encode_input_block(&ev));
    }
}
