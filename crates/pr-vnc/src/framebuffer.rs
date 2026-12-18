//! RFB 帧缓冲（RGBA32）及 `Raw` / `CopyRect` / `DesktopSize` 矩形解码器。
//!
//! 后续 M2-2 可在此模块上继续扩展 Tight / ZRLE 解压（均使用 MIT/Apache-2.0 纯 Rust 依赖）。

use pr_core::{CoreError, Result};

use crate::{RectangleHeader, VncEncoding};

/// 客户端本地 RGBA32 帧缓冲（每像素 4 字节：`R, G, B, A`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framebuffer {
    width: u16,
    height: u16,
    pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u16, height: u16) -> Self {
        let len = (width as usize) * (height as usize) * 4;
        Self {
            width,
            height,
            pixels: vec![0u8; len],
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    /// 响应 `DesktopSize` 伪编码，重置画布尺寸并清零。
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels
            .resize((width as usize) * (height as usize) * 4, 0);
    }

    pub fn pixel_at(&self, x: u16, y: u16) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        Some([
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ])
    }

    /// 应用一个 `Raw` 编码矩形（假定服务端已按 `PixelFormat::rgba32_le()` 协商，每像素 4 字节）。
    pub fn apply_raw_rect(&mut self, rect: RectangleHeader, data: &[u8]) -> Result<()> {
        self.validate_rect(rect)?;
        let expected = (rect.width as usize) * (rect.height as usize) * 4;
        if data.len() != expected {
            return Err(CoreError::Protocol(format!(
                "VNC Raw rect size mismatch: expected {expected}, got {}",
                data.len()
            )));
        }
        let row_bytes = (rect.width as usize) * 4;
        let stride = (self.width as usize) * 4;
        for row in 0..(rect.height as usize) {
            let src_start = row * row_bytes;
            let dst_start = ((rect.y as usize) + row) * stride + (rect.x as usize) * 4;
            self.pixels[dst_start..dst_start + row_bytes]
                .copy_from_slice(&data[src_start..src_start + row_bytes]);
        }
        Ok(())
    }

    /// 应用一个 `CopyRect` 编码矩形（支持源/目标区域重叠的安全拷贝）。
    pub fn apply_copy_rect(&mut self, rect: RectangleHeader, src_x: u16, src_y: u16) -> Result<()> {
        self.validate_rect(rect)?;
        self.validate_rect(RectangleHeader {
            x: src_x,
            y: src_y,
            width: rect.width,
            height: rect.height,
            encoding: VncEncoding::CopyRect as i32,
        })?;

        let row_bytes = (rect.width as usize) * 4;
        let stride = (self.width as usize) * 4;
        let mut scratch = vec![0u8; row_bytes * (rect.height as usize)];
        for row in 0..(rect.height as usize) {
            let s = ((src_y as usize) + row) * stride + (src_x as usize) * 4;
            let t = row * row_bytes;
            scratch[t..t + row_bytes].copy_from_slice(&self.pixels[s..s + row_bytes]);
        }
        for row in 0..(rect.height as usize) {
            let t = row * row_bytes;
            let d = ((rect.y as usize) + row) * stride + (rect.x as usize) * 4;
            self.pixels[d..d + row_bytes].copy_from_slice(&scratch[t..t + row_bytes]);
        }
        Ok(())
    }

    /// 使用纯色 RGBA 填充指定矩形（用于 Tight `Fill` 子编码）。
    pub fn fill_rect(&mut self, rect: RectangleHeader, rgba: [u8; 4]) -> Result<()> {
        self.validate_rect(rect)?;
        let stride = (self.width as usize) * 4;
        for row in 0..(rect.height as usize) {
            let row_start = ((rect.y as usize) + row) * stride + (rect.x as usize) * 4;
            for col in 0..(rect.width as usize) {
                let idx = row_start + col * 4;
                self.pixels[idx..idx + 4].copy_from_slice(&rgba);
            }
        }
        Ok(())
    }

    fn validate_rect(&self, rect: RectangleHeader) -> Result<()> {
        let end_x = rect.x as u32 + rect.width as u32;
        let end_y = rect.y as u32 + rect.height as u32;
        if end_x > self.width as u32 || end_y > self.height as u32 {
            return Err(CoreError::Protocol(format!(
                "VNC rect ({},{} {}x{}) out of bounds ({}x{})",
                rect.x, rect.y, rect.width, rect.height, self.width, self.height
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_copy_rect_and_resize_work_correctly() {
        let mut fb = Framebuffer::new(8, 8);
        let rect = RectangleHeader {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
            encoding: VncEncoding::Raw as i32,
        };
        let red = [255u8, 0, 0, 255];
        let green = [0u8, 255, 0, 255];
        let blue = [0u8, 0, 255, 255];
        let white = [255u8, 255, 255, 255];
        let mut data = Vec::new();
        for px in [red, green, blue, white] {
            data.extend_from_slice(&px);
        }
        fb.apply_raw_rect(rect, &data).unwrap();
        assert_eq!(fb.pixel_at(1, 1), Some(red));
        assert_eq!(fb.pixel_at(2, 2), Some(white));

        // 重叠 CopyRect：把 (1,1 2x2) 复制到 (2,1 2x2)
        fb.apply_copy_rect(
            RectangleHeader {
                x: 2,
                y: 1,
                width: 2,
                height: 2,
                encoding: VncEncoding::CopyRect as i32,
            },
            1,
            1,
        )
        .unwrap();
        assert_eq!(fb.pixel_at(2, 1), Some(red));
        assert_eq!(fb.pixel_at(3, 1), Some(green));
        assert_eq!(fb.pixel_at(3, 2), Some(white));

        // 越界保护
        assert!(fb
            .apply_raw_rect(
                RectangleHeader {
                    x: 7,
                    y: 7,
                    width: 2,
                    height: 2,
                    encoding: VncEncoding::Raw as i32,
                },
                &data,
            )
            .is_err());

        // Tight Fill 纯色填充
        fb.fill_rect(
            RectangleHeader {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
                encoding: VncEncoding::Tight as i32,
            },
            [10, 20, 30, 255],
        )
        .unwrap();
        assert_eq!(fb.pixel_at(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(fb.pixel_at(1, 1), Some([10, 20, 30, 255]));

        // DesktopSize 重置
        fb.resize(4, 3);
        assert_eq!((fb.width(), fb.height()), (4, 3));
        assert_eq!(fb.as_bytes().len(), 4 * 3 * 4);
    }
}
