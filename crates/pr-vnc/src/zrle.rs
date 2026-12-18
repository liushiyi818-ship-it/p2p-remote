//! RFB 3.8 ZRLE 解码（RFC 6143 §7.7.6，tile 编码复用 §7.7.5 TRLE 定义）。

use flate2::{Decompress, FlushDecompress, Status};
use pr_core::{CoreError, Result};

use crate::PixelFormat;

/// ZRLE / TRLE tile 边长（像素）。
pub const ZRLE_TILE_SIZE: u16 = 64;

/// 单个 ZRLE 矩形线缆载荷的上限（32 MiB），防止恶意长度导致超大分配。
pub const MAX_ZRLE_COMPRESSED_LEN: usize = 32 * 1024 * 1024;

/// 依据协商的 `PixelFormat` 将 CPIXEL / PIXEL 字节解析为 RGBA。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpixelCodec {
    format: PixelFormat,
    cpixel_len: usize,
    /// CPIXEL 压缩为 3 字节时，取像素值最低 3 字节（true）或最高 3 字节（false）。
    compact_low: bool,
}

impl CpixelCodec {
    pub fn new(format: PixelFormat) -> Result<Self> {
        let color_mask = validate_true_color_format(&format, "ZRLE")?;
        let bpp = format.bits_per_pixel;

        let mut cpixel_len = (bpp / 8) as usize;
        let mut compact_low = false;
        if bpp == 32 && format.depth <= 24 {
            if color_mask & 0xFF00_0000 == 0 {
                cpixel_len = 3;
                compact_low = true;
            } else if color_mask & 0x0000_00FF == 0 {
                cpixel_len = 3;
                compact_low = false;
            }
        }
        Ok(Self {
            format,
            cpixel_len,
            compact_low,
        })
    }

    pub fn cpixel_len(&self) -> usize {
        self.cpixel_len
    }

    /// 解码一个 CPIXEL，返回 `[R, G, B, 255]`。
    pub fn decode_rgba(&self, bytes: &[u8]) -> [u8; 4] {
        let value = self.pixel_value(bytes);
        let format = &self.format;
        let r = (value >> format.red_shift) & format.red_max as u32;
        let g = (value >> format.green_shift) & format.green_max as u32;
        let b = (value >> format.blue_shift) & format.blue_max as u32;
        [
            scale_channel(r, format.red_max),
            scale_channel(g, format.green_max),
            scale_channel(b, format.blue_max),
            255,
        ]
    }

    fn pixel_value(&self, bytes: &[u8]) -> u32 {
        let be = self.format.big_endian;
        match (self.cpixel_len, self.compact_low) {
            (3, true) => {
                if be {
                    u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]])
                } else {
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
                }
            }
            (3, false) => {
                if be {
                    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], 0])
                } else {
                    u32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]])
                }
            }
            _ => assemble_pixel_value(&self.format, bytes),
        }
    }
}

/// 校验 Tight / ZRLE 所需的真彩像素格式，返回红绿蓝位域并集掩码。
pub(crate) fn validate_true_color_format(format: &PixelFormat, label: &str) -> Result<u32> {
    if !format.true_color {
        return Err(CoreError::Protocol(format!(
            "{label} requires a true-color pixel format"
        )));
    }
    let bpp = format.bits_per_pixel;
    if !matches!(bpp, 8 | 16 | 32) {
        return Err(CoreError::Protocol(format!(
            "unsupported {label} bits-per-pixel: {bpp}"
        )));
    }
    for (name, max, shift) in [
        ("red", format.red_max, format.red_shift),
        ("green", format.green_max, format.green_shift),
        ("blue", format.blue_max, format.blue_shift),
    ] {
        if max == 0 {
            return Err(CoreError::Protocol(format!(
                "{label} {name}-max must be non-zero"
            )));
        }
        if shift >= bpp {
            return Err(CoreError::Protocol(format!(
                "{label} {name}-shift {shift} out of range for {bpp} bpp"
            )));
        }
    }
    let color_mask = ((format.red_max as u32) << format.red_shift)
        | ((format.green_max as u32) << format.green_shift)
        | ((format.blue_max as u32) << format.blue_shift);
    let limit = if bpp == 32 {
        u32::MAX
    } else {
        (1u32 << bpp) - 1
    };
    if color_mask & !limit != 0 {
        return Err(CoreError::Protocol(format!(
            "{label} color channels exceed bits-per-pixel"
        )));
    }
    Ok(color_mask)
}

/// 按协商像素格式的端序把完整 PIXEL 字节拼装为像素值。
pub(crate) fn assemble_pixel_value(format: &PixelFormat, bytes: &[u8]) -> u32 {
    let mut value = 0u32;
    if format.big_endian {
        for &b in bytes {
            value = (value << 8) | b as u32;
        }
    } else {
        for (i, &b) in bytes.iter().enumerate() {
            value |= (b as u32) << (8 * i);
        }
    }
    value
}

pub(crate) fn scale_channel(value: u32, max: u16) -> u8 {
    if max == 255 {
        value as u8
    } else {
        ((value * 255 + u32::from(max) / 2) / u32::from(max)) as u8
    }
}

fn truncated_error() -> CoreError {
    CoreError::Protocol("truncated ZRLE tile data".into())
}

struct TileReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> TileReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn read_u8(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).ok_or_else(truncated_error)?;
        self.pos += 1;
        Ok(b)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|&end| end <= self.data.len())
            .ok_or_else(truncated_error)?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_cpixel(&mut self, codec: &CpixelCodec) -> Result<[u8; 4]> {
        let bytes = self.read_slice(codec.cpixel_len())?;
        Ok(codec.decode_rgba(bytes))
    }

    /// 读取 RLE 长度：1 + 所有字节之和，255 表示继续，其余字节为终止字节。
    fn read_run_length(&mut self) -> Result<usize> {
        let mut len = 1usize;
        loop {
            let b = self.read_u8()?;
            len = len.saturating_add(b as usize);
            if b != 255 {
                return Ok(len);
            }
        }
    }
}

fn read_palette(
    codec: &CpixelCodec,
    reader: &mut TileReader<'_>,
    palette_size: usize,
) -> Result<Vec<[u8; 4]>> {
    let mut palette = Vec::with_capacity(palette_size);
    for _ in 0..palette_size {
        palette.push(reader.read_cpixel(codec)?);
    }
    Ok(palette)
}

fn palette_index_error(index: usize, palette_size: usize) -> CoreError {
    CoreError::Protocol(format!(
        "ZRLE palette index {index} out of range ({palette_size})"
    ))
}

fn put_tile_pixel(
    rgba: &mut [u8],
    fb_width: usize,
    tile_x: usize,
    tile_y: usize,
    tile_w: usize,
    index: usize,
    px: [u8; 4],
) {
    let row = tile_y + index / tile_w;
    let col = tile_x + index % tile_w;
    let off = (row * fb_width + col) * 4;
    rgba[off..off + 4].copy_from_slice(&px);
}

#[allow(clippy::too_many_arguments)]
fn fill_run(
    rgba: &mut [u8],
    fb_width: usize,
    tile_x: usize,
    tile_y: usize,
    tile_w: usize,
    total: usize,
    produced: &mut usize,
    run: usize,
    px: [u8; 4],
) -> Result<()> {
    if produced.saturating_add(run) > total {
        return Err(CoreError::Protocol(format!(
            "ZRLE run length {run} exceeds tile size ({total} pixels)"
        )));
    }
    for _ in 0..run {
        put_tile_pixel(rgba, fb_width, tile_x, tile_y, tile_w, *produced, px);
        *produced += 1;
    }
    Ok(())
}

/// 将 ZRLE 解压后的 tile 数据解码为 RGBA32（每像素 4 字节）。
pub fn decode_zrle_tiles(
    codec: &CpixelCodec,
    width: u16,
    height: u16,
    data: &[u8],
) -> Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    let mut reader = TileReader::new(data);
    let tile = ZRLE_TILE_SIZE as usize;

    let mut ty = 0usize;
    while ty < h {
        let tile_h = (h - ty).min(tile);
        let mut tx = 0usize;
        while tx < w {
            let tile_w = (w - tx).min(tile);
            decode_tile(codec, &mut reader, &mut rgba, w, tx, ty, tile_w, tile_h)?;
            tx += tile;
        }
        ty += tile;
    }

    if reader.remaining() != 0 {
        return Err(CoreError::Protocol(format!(
            "ZRLE trailing tile data: {} bytes",
            reader.remaining()
        )));
    }
    Ok(rgba)
}

#[allow(clippy::too_many_arguments)]
fn decode_tile(
    codec: &CpixelCodec,
    reader: &mut TileReader<'_>,
    rgba: &mut [u8],
    fb_width: usize,
    tile_x: usize,
    tile_y: usize,
    tile_w: usize,
    tile_h: usize,
) -> Result<()> {
    let subencoding = reader.read_u8()?;
    let total = tile_w * tile_h;

    match subencoding {
        // Raw：width*height 个 CPIXEL
        0 => {
            for index in 0..total {
                let px = reader.read_cpixel(codec)?;
                put_tile_pixel(rgba, fb_width, tile_x, tile_y, tile_w, index, px);
            }
        }
        // Solid：单个 CPIXEL 填满 tile
        1 => {
            let px = reader.read_cpixel(codec)?;
            for index in 0..total {
                put_tile_pixel(rgba, fb_width, tile_x, tile_y, tile_w, index, px);
            }
        }
        // Packed palette（paletteSize 2..=16）
        2..=16 => {
            let palette = read_palette(codec, reader, subencoding as usize)?;
            let bits: usize = if palette.len() == 2 {
                1
            } else if palette.len() <= 4 {
                2
            } else {
                4
            };
            let row_bytes = (tile_w * bits).div_ceil(8);
            let index_mask = (1u8 << bits) - 1;
            for row in 0..tile_h {
                let packed = reader.read_slice(row_bytes)?;
                for col in 0..tile_w {
                    let bit_pos = col * bits;
                    let shift = 8 - bits - (bit_pos % 8);
                    let index = ((packed[bit_pos / 8] >> shift) & index_mask) as usize;
                    let px = *palette
                        .get(index)
                        .ok_or_else(|| palette_index_error(index, palette.len()))?;
                    put_tile_pixel(
                        rgba,
                        fb_width,
                        tile_x,
                        tile_y,
                        tile_w,
                        row * tile_w + col,
                        px,
                    );
                }
            }
        }
        // ZRLE 禁止复用上一 tile 的调色板，且 17..=126 未定义
        127 | 129 => {
            return Err(CoreError::Protocol(format!(
                "ZRLE forbids palette reuse subencoding {subencoding}"
            )));
        }
        17..=126 => {
            return Err(CoreError::Protocol(format!(
                "unsupported ZRLE packed palette size: {subencoding}"
            )));
        }
        // Plain RLE：CPIXEL + 长度字节，run 可跨行
        128 => {
            let mut produced = 0usize;
            while produced < total {
                let px = reader.read_cpixel(codec)?;
                let run = reader.read_run_length()?;
                fill_run(
                    rgba,
                    fb_width,
                    tile_x,
                    tile_y,
                    tile_w,
                    total,
                    &mut produced,
                    run,
                    px,
                )?;
            }
        }
        // Palette RLE：paletteSize = subencoding - 128（2..=127）
        130..=255 => {
            let palette = read_palette(codec, reader, (subencoding - 128) as usize)?;
            let mut produced = 0usize;
            while produced < total {
                let b = reader.read_u8()?;
                let (index, run) = if b & 0x80 == 0 {
                    (b as usize, 1)
                } else {
                    ((b & 0x7F) as usize, reader.read_run_length()?)
                };
                let px = *palette
                    .get(index)
                    .ok_or_else(|| palette_index_error(index, palette.len()))?;
                fill_run(
                    rgba,
                    fb_width,
                    tile_x,
                    tile_y,
                    tile_w,
                    total,
                    &mut produced,
                    run,
                    px,
                )?;
            }
        }
    }
    Ok(())
}

/// ZRLE 解码状态：维护每条 RFB 连接唯一的持久化 zlib 流。
pub struct ZrleDecoderState {
    codec: CpixelCodec,
    stream: Decompress,
}

impl std::fmt::Debug for ZrleDecoderState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZrleDecoderState")
            .field("codec", &self.codec)
            .finish_non_exhaustive()
    }
}

impl ZrleDecoderState {
    pub fn new(pixel_format: PixelFormat) -> Result<Self> {
        Ok(Self {
            codec: CpixelCodec::new(pixel_format)?,
            stream: Decompress::new(true),
        })
    }

    /// 解压并解码一个 ZRLE 矩形：`compressed` 为线缆上 4 字节长度字段之后的 zlib 数据。
    pub fn decode_rect(&mut self, width: u16, height: u16, compressed: &[u8]) -> Result<Vec<u8>> {
        let max_len = self.max_uncompressed_len(width, height);
        let raw = self.inflate(compressed, max_len)?;
        decode_zrle_tiles(&self.codec, width, height, &raw)
    }

    fn max_uncompressed_len(&self, width: u16, height: u16) -> usize {
        let w = width as usize;
        let h = height as usize;
        let tile = ZRLE_TILE_SIZE as usize;
        let tiles = w.div_ceil(tile).saturating_mul(h.div_ceil(tile));
        let cpixel = self.codec.cpixel_len();
        // 每个 tile：1 字节 subencoding + 至多 127 色 RLE 调色板 + 每像素最坏 (cpixel + 1) 字节
        tiles
            .saturating_mul(1 + 127 * cpixel)
            .saturating_add(w.saturating_mul(h).saturating_mul(cpixel + 1))
    }

    fn inflate(&mut self, compressed: &[u8], max_len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        let mut in_off = 0usize;
        loop {
            let before_in = self.stream.total_in();
            let before_out = self.stream.total_out();
            let status = self
                .stream
                .decompress(&compressed[in_off..], &mut chunk, FlushDecompress::Sync)
                .map_err(|e| CoreError::Protocol(format!("ZRLE zlib decompress failed: {e}")))?;
            let consumed = (self.stream.total_in() - before_in) as usize;
            let produced = (self.stream.total_out() - before_out) as usize;
            in_off += consumed;
            if out.len() + produced > max_len {
                return Err(CoreError::Protocol(format!(
                    "ZRLE decompressed data exceeds limit of {max_len} bytes"
                )));
            }
            out.extend_from_slice(&chunk[..produced]);

            if status == Status::StreamEnd {
                break;
            }
            if consumed == 0 && produced == 0 {
                if in_off == compressed.len() {
                    break;
                }
                return Err(CoreError::Protocol(
                    "ZRLE zlib stream stalled before consuming input".into(),
                ));
            }
        }
        if in_off != compressed.len() {
            return Err(CoreError::Protocol(format!(
                "ZRLE zlib trailing input: {} bytes",
                compressed.len() - in_off
            )));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};

    /// `rgba32_le()` 协商格式下 3 字节 CPIXEL 的线缆字节序为 `[B, G, R]`。
    fn cpixel(r: u8, g: u8, b: u8) -> [u8; 3] {
        [b, g, r]
    }

    fn codec_rgba32_le() -> CpixelCodec {
        CpixelCodec::new(PixelFormat::rgba32_le()).unwrap()
    }

    fn zlib_compress_sync(comp: &mut Compress, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; data.len() + 64];
        let before_in = comp.total_in();
        let before_out = comp.total_out();
        let mut in_off = 0usize;
        let mut out_off = 0usize;
        loop {
            let status = comp
                .compress(&data[in_off..], &mut out[out_off..], FlushCompress::Sync)
                .unwrap();
            in_off = (comp.total_in() - before_in) as usize;
            out_off = (comp.total_out() - before_out) as usize;
            if in_off == data.len() && matches!(status, Status::Ok | Status::StreamEnd) {
                break;
            }
            if out_off == out.len() {
                out.resize(out.len() * 2, 0);
            }
        }
        out.truncate(out_off);
        out
    }

    #[test]
    fn cpixel_codec_handles_compact_and_wide_formats() {
        let codec = codec_rgba32_le();
        assert_eq!(codec.cpixel_len(), 3);
        assert_eq!(codec.decode_rgba(&cpixel(10, 20, 30)), [10, 20, 30, 255]);

        // 大端 rgba32：颜色仍在低 3 字节，CPIXEL 按大端序为 [R, G, B]
        let be = PixelFormat {
            big_endian: true,
            ..PixelFormat::rgba32_le()
        };
        let be_codec = CpixelCodec::new(be).unwrap();
        assert_eq!(be_codec.cpixel_len(), 3);
        assert_eq!(be_codec.decode_rgba(&[10, 20, 30]), [10, 20, 30, 255]);

        // 16bpp RGB565 小端：CPIXEL 与 PIXEL 相同为 2 字节
        let rgb565 = PixelFormat {
            bits_per_pixel: 16,
            depth: 16,
            big_endian: false,
            true_color: true,
            red_max: 31,
            green_max: 63,
            blue_max: 31,
            red_shift: 11,
            green_shift: 5,
            blue_shift: 0,
        };
        let c565 = CpixelCodec::new(rgb565).unwrap();
        assert_eq!(c565.cpixel_len(), 2);
        assert_eq!(
            c565.decode_rgba(&0xF81Fu16.to_le_bytes()),
            [255, 0, 255, 255]
        );

        // 非真彩（colormap）格式不支持
        let mut indexed = PixelFormat::rgba32_le();
        indexed.true_color = false;
        assert!(CpixelCodec::new(indexed).is_err());
    }

    #[test]
    fn decode_zrle_tiles_covers_packed_solid_and_raw() {
        let codec = codec_rgba32_le();

        // Solid 2x2
        let mut data = vec![1];
        data.extend_from_slice(&cpixel(10, 20, 30));
        let rgba = decode_zrle_tiles(&codec, 2, 2, &data).unwrap();
        assert_eq!(rgba, [10, 20, 30, 255].repeat(4));

        // Raw 2x1
        let mut data = vec![0];
        data.extend_from_slice(&cpixel(1, 2, 3));
        data.extend_from_slice(&cpixel(4, 5, 6));
        let rgba = decode_zrle_tiles(&codec, 2, 1, &data).unwrap();
        assert_eq!(rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);

        // 2 色 1-bit packed palette 3x1（MSB 在左）
        let mut data = vec![2];
        data.extend_from_slice(&cpixel(0, 0, 0));
        data.extend_from_slice(&cpixel(255, 255, 255));
        data.push(0b1010_0000);
        let rgba = decode_zrle_tiles(&codec, 3, 1, &data).unwrap();
        assert_eq!(
            rgba,
            vec![255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255]
        );

        // 4 色 2-bit packed palette 3x1
        let palette4: [[u8; 3]; 4] = [[1, 0, 0], [0, 2, 0], [0, 0, 3], [9, 9, 9]];
        let mut data = vec![4];
        for c in palette4 {
            data.extend_from_slice(&cpixel(c[0], c[1], c[2]));
        }
        data.push((1 << 4) | (2 << 2)); // 索引 0, 1, 2（低 2 位为行对齐填充）
        let rgba = decode_zrle_tiles(&codec, 3, 1, &data).unwrap();
        assert_eq!(rgba, vec![1, 0, 0, 255, 0, 2, 0, 255, 0, 0, 3, 255]);

        // 16 色 4-bit packed palette 2x2
        let mut data = vec![16];
        for i in 0..16u8 {
            data.extend_from_slice(&cpixel(i, i, i));
        }
        data.push(0x0F);
        data.push(0x12);
        let rgba = decode_zrle_tiles(&codec, 2, 2, &data).unwrap();
        assert_eq!(
            rgba,
            vec![0, 0, 0, 255, 15, 15, 15, 255, 1, 1, 1, 255, 2, 2, 2, 255]
        );
    }

    #[test]
    fn decode_zrle_tiles_covers_plain_and_palette_rle() {
        let codec = codec_rgba32_le();

        // Plain RLE：3x2 tile，先 4 像素 A 再 2 像素 B（run 跨行）
        let mut data = vec![128];
        data.extend_from_slice(&cpixel(10, 0, 0));
        data.push(3);
        data.extend_from_slice(&cpixel(0, 20, 0));
        data.push(1);
        let rgba = decode_zrle_tiles(&codec, 3, 2, &data).unwrap();
        assert_eq!(
            rgba,
            vec![
                10, 0, 0, 255, 10, 0, 0, 255, 10, 0, 0, 255, 10, 0, 0, 255, 0, 20, 0, 255, 0, 20,
                0, 255
            ]
        );

        // 多字节 run length：320 像素中前 257 个 A（[255, 1] => 257），其余 63 个 B（[62]）
        let mut data = vec![128];
        data.extend_from_slice(&cpixel(1, 2, 3));
        data.extend_from_slice(&[255, 1]);
        data.extend_from_slice(&cpixel(4, 5, 6));
        data.push(62);
        let rgba = decode_zrle_tiles(&codec, 64, 5, &data).unwrap();
        assert_eq!(&rgba[..4], &[1, 2, 3, 255]);
        assert_eq!(&rgba[256 * 4..257 * 4], &[1, 2, 3, 255]);
        assert_eq!(&rgba[257 * 4..258 * 4], &[4, 5, 6, 255]);
        assert_eq!(&rgba[319 * 4..320 * 4], &[4, 5, 6, 255]);

        // Palette RLE（paletteSize = 130 - 128 = 2）：[idx0 单像素][idx1 run=3]
        let mut data = vec![130];
        data.extend_from_slice(&cpixel(255, 0, 0));
        data.extend_from_slice(&cpixel(0, 0, 255));
        data.extend_from_slice(&[0x00, 0x81, 0x02]);
        let rgba = decode_zrle_tiles(&codec, 2, 2, &data).unwrap();
        assert_eq!(
            rgba,
            vec![255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255]
        );
    }

    #[test]
    fn decode_zrle_splits_rectangles_into_64px_tiles() {
        let codec = codec_rgba32_le();
        let mut data = Vec::new();
        // Tile 1：64x1 纯色红
        data.push(1);
        data.extend_from_slice(&cpixel(200, 0, 0));
        // Tile 2：1x1 Raw 蓝
        data.push(0);
        data.extend_from_slice(&cpixel(0, 0, 200));

        let rgba = decode_zrle_tiles(&codec, 65, 1, &data).unwrap();
        assert_eq!(&rgba[..4], &[200, 0, 0, 255]);
        assert_eq!(&rgba[63 * 4..64 * 4], &[200, 0, 0, 255]);
        assert_eq!(&rgba[64 * 4..65 * 4], &[0, 0, 200, 255]);
    }

    #[test]
    fn decode_zrle_rejects_malformed_streams() {
        let codec = codec_rgba32_le();
        // ZRLE 禁止复用调色板（127 / 129）
        assert!(decode_zrle_tiles(&codec, 1, 1, &[127]).is_err());
        assert!(decode_zrle_tiles(&codec, 1, 1, &[129]).is_err());
        // 17..=126 为未使用的 packed palette 大小
        assert!(decode_zrle_tiles(&codec, 1, 1, &[17]).is_err());
        // 截断的 raw 数据
        assert!(decode_zrle_tiles(&codec, 2, 2, &[0, 1, 2]).is_err());
        // 调色板索引越界：3 色 2-bit palette 索引 3
        let mut data = vec![3];
        for i in 0..3u8 {
            data.extend_from_slice(&cpixel(i, i, i));
        }
        data.push(0b1100_0000);
        assert!(decode_zrle_tiles(&codec, 1, 1, &data).is_err());
        // run 超出 tile 像素数
        let mut data = vec![128];
        data.extend_from_slice(&cpixel(1, 1, 1));
        data.push(10);
        assert!(decode_zrle_tiles(&codec, 2, 2, &data).is_err());
        // tile 之后的多余数据
        let mut data = vec![1];
        data.extend_from_slice(&cpixel(1, 1, 1));
        data.push(0);
        assert!(decode_zrle_tiles(&codec, 1, 1, &data).is_err());
    }

    #[test]
    fn zrle_decoder_persistent_stream_decodes_multiple_rects() {
        let mut comp = Compress::new(Compression::default(), true);
        let mut dec = ZrleDecoderState::new(PixelFormat::rgba32_le()).unwrap();

        let mut tile1 = vec![1];
        tile1.extend_from_slice(&cpixel(10, 20, 30));
        let z1 = zlib_compress_sync(&mut comp, &tile1);
        let rgba1 = dec.decode_rect(2, 2, &z1).unwrap();
        assert_eq!(rgba1, [10, 20, 30, 255].repeat(4));

        // 复用同一条 zlib 流继续解码第二个矩形
        let mut tile2 = vec![1];
        tile2.extend_from_slice(&cpixel(40, 50, 60));
        let z2 = zlib_compress_sync(&mut comp, &tile2);
        let rgba2 = dec.decode_rect(1, 1, &z2).unwrap();
        assert_eq!(rgba2, vec![40, 50, 60, 255]);
    }
}
