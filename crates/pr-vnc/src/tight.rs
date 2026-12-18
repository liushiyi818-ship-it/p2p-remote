//! RFB Tight 编码辅助与 VNC 认证密钥位序规整（RFC 6143 §7.2.2）。

use flate2::{Decompress, FlushDecompress, Status};
use pr_core::{CoreError, Result};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::zrle::{assemble_pixel_value, scale_channel, validate_true_color_format};
use crate::PixelFormat;

/// VNC 认证（Security Type 2）将密码截断/补零到 8 字节，并反转每个字节的 bit 序。
pub fn normalize_vnc_auth_key(password: &str) -> [u8; 8] {
    let mut key = [0u8; 8];
    let bytes = password.as_bytes();
    let len = bytes.len().min(8);
    for i in 0..len {
        key[i] = bytes[i].reverse_bits();
    }
    key
}

/// Tight 编码子类型（控制字节高 4 位）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TightSubEncoding {
    /// Basic 压缩（含 zlib 流索引 0..=3）。
    Basic {
        stream_id: u8,
        explicit_filter: bool,
    },
    /// 纯色填充矩形（Fill）。
    Fill,
    /// JPEG 图像矩形。
    Jpeg,
}

/// 解析 Tight 控制字节及其低 4 位需要重置的 zlib 流掩码。
pub fn parse_tight_control(control: u8) -> Result<(u8, TightSubEncoding)> {
    let reset_mask = control & 0x0F;
    let kind = control >> 4;
    let sub = match kind {
        0x00..=0x07 => TightSubEncoding::Basic {
            stream_id: kind & 0x03,
            explicit_filter: (kind & 0x04) != 0,
        },
        0x08 => TightSubEncoding::Fill,
        0x09 => TightSubEncoding::Jpeg,
        _ => {
            return Err(CoreError::Protocol(format!(
                "invalid Tight control byte: 0x{control:02x}"
            )));
        }
    };
    Ok((reset_mask, sub))
}

/// 编码 Tight 紧凑长度（1–3 字节，最大 4,194,303）。
pub fn encode_compact_length(len: usize) -> Result<Vec<u8>> {
    if len > 0x3F_FFFF {
        return Err(CoreError::Protocol(format!(
            "Tight compact length out of range: {len}"
        )));
    }
    let mut out = Vec::with_capacity(3);
    let mut v = len;
    if v < 0x80 {
        out.push(v as u8);
    } else {
        out.push(((v & 0x7F) as u8) | 0x80);
        v >>= 7;
        if v < 0x80 {
            out.push(v as u8);
        } else {
            out.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
            out.push(v as u8);
        }
    }
    Ok(out)
}

/// 从切片头部解码 Tight 紧凑长度，返回 `(长度值, 消耗字节数)`。
pub fn decode_compact_length(input: &[u8]) -> Result<(usize, usize)> {
    let &b0 = input
        .first()
        .ok_or_else(|| CoreError::Protocol("truncated Tight compact length".into()))?;
    let mut len = (b0 & 0x7F) as usize;
    if (b0 & 0x80) == 0 {
        return Ok((len, 1));
    }

    let &b1 = input
        .get(1)
        .ok_or_else(|| CoreError::Protocol("truncated Tight compact length byte 2".into()))?;
    len |= ((b1 & 0x7F) as usize) << 7;
    if (b1 & 0x80) == 0 {
        return Ok((len, 2));
    }

    let &b2 = input
        .get(2)
        .ok_or_else(|| CoreError::Protocol("truncated Tight compact length byte 3".into()))?;
    len |= (b2 as usize) << 14;
    Ok((len, 3))
}

/// Tight `TPIXEL` 编解码器（按协商的 `PixelFormat` 解析）。
///
/// 规范：32bpp、depth=24 且红绿蓝均为 8-bit 时，TPIXEL 固定为 3 字节 `[R, G, B]`
/// （与像素格式端序无关）；其他真彩格式下 TPIXEL 即完整 `PIXEL`（遵守端序与 shift/max）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TpixelCodec {
    format: PixelFormat,
    compact_rgb: bool,
}

impl TpixelCodec {
    pub fn new(format: PixelFormat) -> Result<Self> {
        validate_true_color_format(&format, "Tight")?;
        let compact_rgb = format.bits_per_pixel == 32
            && format.depth == 24
            && format.red_max == 255
            && format.green_max == 255
            && format.blue_max == 255;
        Ok(Self {
            format,
            compact_rgb,
        })
    }

    pub fn tpixel_len(&self) -> usize {
        if self.compact_rgb {
            3
        } else {
            (self.format.bits_per_pixel / 8) as usize
        }
    }

    /// 是否使用 3 字节 `[R, G, B]` 紧凑 TPIXEL。
    pub fn is_compact_rgb(&self) -> bool {
        self.compact_rgb
    }

    /// 解码一个 TPIXEL 为 `[R, G, B, 255]`。
    pub fn decode_rgba(&self, bytes: &[u8]) -> [u8; 4] {
        if self.compact_rgb {
            return [bytes[0], bytes[1], bytes[2], 255];
        }
        let format = &self.format;
        let value = assemble_pixel_value(format, bytes);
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
}

/// Tight Basic 过滤器类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TightFilter {
    /// 直接像素值（TPIXEL 序列）。
    Copy,
    /// 调色板索引（2 色为 1-bit 紧缩，其他为 1 字节索引）；调色板项已解码为 RGBA。
    Palette(Vec<[u8; 4]>),
    /// 梯度预测差分滤波（仅支持 3 字节 `[R, G, B]` 紧凑 TPIXEL）。
    Gradient,
}

impl TightFilter {
    /// 计算给定矩形尺寸与 TPIXEL 宽度下解压后的预期字节数。
    pub fn uncompressed_len(&self, tpixel_len: usize, width: u16, height: u16) -> usize {
        let w = width as usize;
        let h = height as usize;
        let row_bytes = match self {
            TightFilter::Copy | TightFilter::Gradient => w * tpixel_len,
            TightFilter::Palette(colors) if colors.len() == 2 => w.div_ceil(8),
            TightFilter::Palette(_) => w,
        };
        row_bytes * h
    }
}

/// 维护 Tight 编码所需的 4 条持久化 zlib 解压流（`stream_id` 0..=3）。
pub struct TightDecoderState {
    streams: [Decompress; 4],
}

impl Default for TightDecoderState {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for TightDecoderState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TightDecoderState").finish_non_exhaustive()
    }
}

impl TightDecoderState {
    pub fn new() -> Self {
        Self {
            streams: [
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
            ],
        }
    }

    /// 重置指定的 zlib 流。
    pub fn reset_stream(&mut self, stream_id: u8) {
        if let Some(s) = self.streams.get_mut(stream_id as usize) {
            s.reset(true);
        }
    }

    /// 按控制字节低 4 位掩码重置对应的 zlib 流。
    pub fn apply_reset_mask(&mut self, reset_mask: u8) {
        for i in 0..4u8 {
            if (reset_mask & (1 << i)) != 0 {
                self.streams[i as usize].reset(true);
            }
        }
    }

    /// 按控制字节低 4 位掩码重置流，并解压 `stream_id` 对应的 zlib 数据到定长输出。
    pub fn decompress(
        &mut self,
        stream_id: u8,
        reset_mask: u8,
        input: &[u8],
        expected_len: usize,
    ) -> Result<Vec<u8>> {
        if stream_id >= 4 {
            return Err(CoreError::Protocol(format!(
                "invalid Tight zlib stream_id: {stream_id}"
            )));
        }
        self.apply_reset_mask(reset_mask);
        let stream = &mut self.streams[stream_id as usize];
        let mut out = vec![0u8; expected_len];
        let mut total_in = 0usize;
        let mut total_out = 0usize;
        while total_out < expected_len && total_in < input.len() {
            let before_in = stream.total_in();
            let before_out = stream.total_out();
            let status = stream
                .decompress(
                    &input[total_in..],
                    &mut out[total_out..],
                    FlushDecompress::Sync,
                )
                .map_err(|e| CoreError::Protocol(format!("Tight zlib decompress failed: {e}")))?;
            let delta_in = (stream.total_in() - before_in) as usize;
            let delta_out = (stream.total_out() - before_out) as usize;
            total_in += delta_in;
            total_out += delta_out;
            if status == Status::StreamEnd || (delta_in == 0 && delta_out == 0) {
                break;
            }
        }
        if total_out != expected_len {
            return Err(CoreError::Protocol(format!(
                "Tight zlib output size mismatch: expected {expected_len}, got {total_out}"
            )));
        }
        Ok(out)
    }
}

/// 从异步流读取 Tight 紧凑长度（1–3 字节）。
pub async fn read_compact_length<R: AsyncRead + Unpin>(reader: &mut R) -> Result<usize> {
    let b0 = reader.read_u8().await?;
    let mut len = (b0 & 0x7F) as usize;
    if (b0 & 0x80) == 0 {
        return Ok(len);
    }
    let b1 = reader.read_u8().await?;
    len |= ((b1 & 0x7F) as usize) << 7;
    if (b1 & 0x80) == 0 {
        return Ok(len);
    }
    let b2 = reader.read_u8().await?;
    len |= (b2 as usize) << 14;
    Ok(len)
}

/// 读取 Tight Basic 过滤器头部（`explicit_filter == false` 时默认为 `Copy`）。
pub async fn read_tight_filter<R: AsyncRead + Unpin>(
    reader: &mut R,
    explicit_filter: bool,
    codec: &TpixelCodec,
) -> Result<TightFilter> {
    if !explicit_filter {
        return Ok(TightFilter::Copy);
    }
    let filter_id = reader.read_u8().await?;
    match filter_id {
        0 => Ok(TightFilter::Copy),
        1 => {
            let num_colors = (reader.read_u8().await? as usize) + 1;
            let tpixel_len = codec.tpixel_len();
            let mut px = vec![0u8; tpixel_len];
            let mut colors = Vec::with_capacity(num_colors);
            for _ in 0..num_colors {
                reader.read_exact(&mut px).await?;
                colors.push(codec.decode_rgba(&px));
            }
            Ok(TightFilter::Palette(colors))
        }
        2 => Ok(TightFilter::Gradient),
        other => Err(CoreError::Protocol(format!(
            "unsupported Tight filter id: {other}"
        ))),
    }
}

/// 将解压后的 Tight Basic 载荷转换为 RGBA32 像素字节数组（每像素 4 字节）。
pub fn decode_tight_basic_to_rgba(
    filter: &TightFilter,
    codec: &TpixelCodec,
    width: u16,
    height: u16,
    raw: &[u8],
) -> Result<Vec<u8>> {
    let tpixel_len = codec.tpixel_len();
    let expected = filter.uncompressed_len(tpixel_len, width, height);
    if raw.len() != expected {
        return Err(CoreError::Protocol(format!(
            "Tight Basic raw size mismatch: expected {expected}, got {}",
            raw.len()
        )));
    }
    let w = width as usize;
    let h = height as usize;
    let mut rgba = Vec::with_capacity(w * h * 4);

    match filter {
        TightFilter::Copy => {
            for px in raw.chunks_exact(tpixel_len) {
                rgba.extend_from_slice(&codec.decode_rgba(px));
            }
        }
        TightFilter::Palette(colors) => {
            if colors.is_empty() {
                return Err(CoreError::Protocol("Tight palette is empty".into()));
            }
            if colors.len() == 2 {
                let row_bytes = w.div_ceil(8);
                for y in 0..h {
                    let row = &raw[y * row_bytes..(y + 1) * row_bytes];
                    for x in 0..w {
                        let bit = (row[x / 8] >> (7 - (x % 8))) & 1;
                        rgba.extend_from_slice(&colors[bit as usize]);
                    }
                }
            } else {
                for &idx in raw {
                    let c = colors.get(idx as usize).ok_or_else(|| {
                        CoreError::Protocol(format!(
                            "Tight palette index {idx} out of range ({})",
                            colors.len()
                        ))
                    })?;
                    rgba.extend_from_slice(c);
                }
            }
        }
        TightFilter::Gradient => {
            if !codec.is_compact_rgb() {
                return Err(CoreError::Unimplemented(
                    "Tight Gradient filter requires 32bpp depth-24 8-bit true-color format"
                        .to_owned(),
                ));
            }
            let mut prev_row = vec![0u8; w * 3];
            let mut curr_row = vec![0u8; w * 3];
            for y in 0..h {
                let row_in = &raw[y * w * 3..(y + 1) * w * 3];
                for x in 0..w {
                    let mut rgb = [0u8; 3];
                    for ch in 0..3 {
                        let left = if x > 0 { curr_row[(x - 1) * 3 + ch] } else { 0 };
                        let up = if y > 0 { prev_row[x * 3 + ch] } else { 0 };
                        let up_left = if x > 0 && y > 0 {
                            prev_row[(x - 1) * 3 + ch]
                        } else {
                            0
                        };
                        let pred = (left as i32 + up as i32 - up_left as i32).clamp(0, 255) as u8;
                        let val = pred.wrapping_add(row_in[x * 3 + ch]);
                        curr_row[x * 3 + ch] = val;
                        rgb[ch] = val;
                    }
                    rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
                std::mem::swap(&mut prev_row, &mut curr_row);
            }
        }
    }

    Ok(rgba)
}

/// 将 Tight JPEG 子编码的 JFIF 数据解码为 RGBA32，要求 JPEG 尺寸与矩形一致。
pub fn decode_tight_jpeg(jpeg: &[u8], width: u16, height: u16) -> Result<Vec<u8>> {
    use jpeg_decoder::{Decoder, PixelFormat as JpegPixelFormat};

    let w = width as usize;
    let h = height as usize;
    let pixels = w.checked_mul(h).filter(|&n| n > 0).ok_or_else(|| {
        CoreError::Protocol(format!("invalid Tight JPEG rect size: {width}x{height}"))
    })?;
    let map_err =
        |e: jpeg_decoder::Error| CoreError::Protocol(format!("Tight JPEG decode failed: {e}"));

    let mut decoder = Decoder::new(jpeg);
    decoder.set_max_decoding_buffer_size(pixels.saturating_mul(4));
    decoder.read_info().map_err(map_err)?;
    let info = decoder
        .info()
        .ok_or_else(|| CoreError::Protocol("Tight JPEG missing header".into()))?;
    if info.width != width || info.height != height {
        return Err(CoreError::Protocol(format!(
            "Tight JPEG size mismatch: expected {width}x{height}, got {}x{}",
            info.width, info.height
        )));
    }

    let data = decoder.decode().map_err(map_err)?;
    let mut rgba = Vec::with_capacity(pixels * 4);
    match info.pixel_format {
        JpegPixelFormat::RGB24 => {
            if data.len() != pixels * 3 {
                return Err(CoreError::Protocol(format!(
                    "Tight JPEG RGB payload size mismatch: expected {}, got {}",
                    pixels * 3,
                    data.len()
                )));
            }
            for px in data.chunks_exact(3) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        JpegPixelFormat::L8 => {
            if data.len() != pixels {
                return Err(CoreError::Protocol(format!(
                    "Tight JPEG grayscale payload size mismatch: expected {pixels}, got {}",
                    data.len()
                )));
            }
            for &v in &data {
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        JpegPixelFormat::L16 | JpegPixelFormat::CMYK32 => {
            return Err(CoreError::Unimplemented(
                "unsupported Tight JPEG pixel format".to_owned(),
            ));
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};

    fn zlib_compress_sync(comp: &mut Compress, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; data.len() + 64];
        let before_out = comp.total_out();
        let before_in = comp.total_in();
        let mut in_off = 0usize;
        let mut out_off = 0usize;
        loop {
            let status = comp
                .compress(&data[in_off..], &mut out[out_off..], FlushCompress::Sync)
                .unwrap();
            in_off = (comp.total_in() - before_in) as usize;
            out_off = (comp.total_out() - before_out) as usize;
            if in_off == data.len() && (status == Status::Ok || status == Status::StreamEnd) {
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
    fn vnc_key_bit_reversal_matches_rfc6143() {
        let key = normalize_vnc_auth_key("A");
        // 'A' = 0x41 = 0b0100_0001 -> reversed = 0b1000_0010 = 0x82
        assert_eq!(key[0], 0x82);
        assert_eq!(&key[1..], &[0u8; 7]);

        let long_key = normalize_vnc_auth_key("1234567890");
        assert_eq!(long_key[7], b'8'.reverse_bits());
    }

    #[test]
    fn tight_control_and_compact_length_roundtrip() {
        let (mask, sub) = parse_tight_control(0x93).unwrap();
        assert_eq!(mask, 0x03);
        assert_eq!(sub, TightSubEncoding::Jpeg);

        let (mask2, sub2) = parse_tight_control(0x80).unwrap();
        assert_eq!(mask2, 0);
        assert_eq!(sub2, TightSubEncoding::Fill);

        let (_, sub3) = parse_tight_control(0x50).unwrap();
        assert_eq!(
            sub3,
            TightSubEncoding::Basic {
                stream_id: 1,
                explicit_filter: true
            }
        );
        assert!(parse_tight_control(0xA0).is_err());

        for value in [0usize, 127, 128, 16_383, 16_384, 250_000, 0x3F_FFFF] {
            let enc = encode_compact_length(value).unwrap();
            let (dec, consumed) = decode_compact_length(&enc).unwrap();
            assert_eq!(dec, value);
            assert_eq!(consumed, enc.len());
        }
        assert!(encode_compact_length(0x40_0000).is_err());
    }

    #[test]
    fn tight_decoder_persistent_stream_and_reset_work() {
        let mut comp = Compress::new(Compression::default(), true);
        let mut dec = TightDecoderState::new();

        let payload1: Vec<u8> = [10u8, 20, 30].repeat(8); // 24 bytes
        let z1 = zlib_compress_sync(&mut comp, &payload1);
        let out1 = dec.decompress(1, 0, &z1, payload1.len()).unwrap();
        assert_eq!(out1, payload1);

        // 复用同一条 zlib 流（无 reset_mask）
        let payload2: Vec<u8> = [10u8, 20, 30].repeat(6); // 18 bytes
        let z2 = zlib_compress_sync(&mut comp, &payload2);
        let out2 = dec.decompress(1, 0, &z2, payload2.len()).unwrap();
        assert_eq!(out2, payload2);

        // 重置流后使用新压缩器验证 reset_mask 生效
        let mut fresh_comp = Compress::new(Compression::default(), true);
        let payload3: Vec<u8> = [99u8, 88, 77].repeat(5); // 15 bytes
        let z3 = zlib_compress_sync(&mut fresh_comp, &payload3);
        let out3 = dec.decompress(1, 1 << 1, &z3, payload3.len()).unwrap();
        assert_eq!(out3, payload3);
    }

    fn rgb565_le() -> PixelFormat {
        PixelFormat {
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
        }
    }

    #[test]
    fn tpixel_codec_follows_pixel_format() {
        // 32bpp depth-24 8-bit：紧凑 3 字节 [R,G,B]，与端序无关
        let le = TpixelCodec::new(PixelFormat::rgba32_le()).unwrap();
        assert!(le.is_compact_rgb());
        assert_eq!(le.tpixel_len(), 3);
        assert_eq!(le.decode_rgba(&[10, 20, 30]), [10, 20, 30, 255]);

        let mut be_format = PixelFormat::rgba32_le();
        be_format.big_endian = true;
        let be = TpixelCodec::new(be_format).unwrap();
        assert!(be.is_compact_rgb());
        assert_eq!(be.tpixel_len(), 3);
        assert_eq!(be.decode_rgba(&[10, 20, 30]), [10, 20, 30, 255]);

        // 16bpp RGB565：非紧凑，按端序与 shift 解码完整 PIXEL
        let le565 = TpixelCodec::new(rgb565_le()).unwrap();
        assert!(!le565.is_compact_rgb());
        assert_eq!(le565.tpixel_len(), 2);
        assert_eq!(le565.decode_rgba(&[0x1F, 0xF8]), [255, 0, 255, 255]);
        assert_eq!(le565.decode_rgba(&[0x00, 0xF8]), [255, 0, 0, 255]);

        let mut be565_format = rgb565_le();
        be565_format.big_endian = true;
        let be565 = TpixelCodec::new(be565_format).unwrap();
        assert_eq!(be565.tpixel_len(), 2);
        assert_eq!(be565.decode_rgba(&[0xF8, 0x1F]), [255, 0, 255, 255]);

        // 32bpp depth-30（RGB 10-bit）：不是紧凑 3 字节，回落到完整 4 字节 PIXEL
        let depth30 = PixelFormat {
            bits_per_pixel: 32,
            depth: 30,
            big_endian: false,
            true_color: true,
            red_max: 1023,
            green_max: 1023,
            blue_max: 1023,
            red_shift: 20,
            green_shift: 10,
            blue_shift: 0,
        };
        let codec30 = TpixelCodec::new(depth30).unwrap();
        assert!(!codec30.is_compact_rgb());
        assert_eq!(codec30.tpixel_len(), 4);
        assert_eq!(
            codec30.decode_rgba(&[0xFF, 0xFF, 0xFF, 0x3F]),
            [255, 255, 255, 255]
        );
        assert_eq!(
            codec30.decode_rgba(&[0x00, 0x00, 0xF0, 0x3F]),
            [255, 0, 0, 255]
        );

        // 非真彩格式被拒绝
        let mut indexed = rgb565_le();
        indexed.true_color = false;
        assert!(TpixelCodec::new(indexed).is_err());
    }

    #[test]
    fn tight_basic_filters_decode_to_rgba() {
        let codec = TpixelCodec::new(PixelFormat::rgba32_le()).unwrap();

        // Copy
        let copy =
            decode_tight_basic_to_rgba(&TightFilter::Copy, &codec, 2, 1, &[1, 2, 3, 4, 5, 6])
                .unwrap();
        assert_eq!(copy, vec![1, 2, 3, 255, 4, 5, 6, 255]);

        // 2 色 1-bit 调色板（每行 1 字节，MSB 在左）
        let pal2 = TightFilter::Palette(vec![[0, 0, 0, 255], [255, 0, 0, 255]]);
        let p2 = decode_tight_basic_to_rgba(&pal2, &codec, 3, 1, &[0b1010_0000]).unwrap();
        assert_eq!(p2, vec![255, 0, 0, 255, 0, 0, 0, 255, 255, 0, 0, 255]);

        // 3 色 8-bit 索引调色板
        let pal3 = TightFilter::Palette(vec![[1, 0, 0, 255], [0, 2, 0, 255], [0, 0, 3, 255]]);
        let p3 = decode_tight_basic_to_rgba(&pal3, &codec, 3, 1, &[2, 0, 1]).unwrap();
        assert_eq!(p3, vec![0, 0, 3, 255, 1, 0, 0, 255, 0, 2, 0, 255]);

        // Gradient：原图 2x1 为 (10,20,30) 和 (15,25,35)，差分应为 (10,20,30) 和 (5,5,5)
        let grad = decode_tight_basic_to_rgba(
            &TightFilter::Gradient,
            &codec,
            2,
            1,
            &[10, 20, 30, 5, 5, 5],
        )
        .unwrap();
        assert_eq!(grad, vec![10, 20, 30, 255, 15, 25, 35, 255]);
    }

    #[test]
    fn tight_basic_non_compact_tpixel_and_gradient_rejection() {
        let codec = TpixelCodec::new(rgb565_le()).unwrap();

        // RGB565 Copy：红 0xF800 -> [0x00,0xF8]，蓝 0x001F -> [0x1F,0x00]
        let copy =
            decode_tight_basic_to_rgba(&TightFilter::Copy, &codec, 2, 1, &[0x00, 0xF8, 0x1F, 0x00])
                .unwrap();
        assert_eq!(copy, vec![255, 0, 0, 255, 0, 0, 255, 255]);

        // 非紧凑格式下 Gradient 返回 Unimplemented
        let err = decode_tight_basic_to_rgba(&TightFilter::Gradient, &codec, 1, 1, &[0x00, 0xF8])
            .unwrap_err();
        assert!(matches!(err, CoreError::Unimplemented(_)));
    }

    const JPEG_SOLID: &[u8] = include_bytes!("../tests/fixtures/tight_jpeg_solid.jpg");
    const JPEG_SPLIT: &[u8] = include_bytes!("../tests/fixtures/tight_jpeg_split.jpg");
    const JPEG_GRAY: &[u8] = include_bytes!("../tests/fixtures/tight_jpeg_gray.jpg");

    fn assert_pixel_near(actual: [u8; 4], expected: [u8; 3], tolerance: i32) {
        assert_eq!(actual[3], 255);
        for ch in 0..3 {
            let diff = (actual[ch] as i32 - expected[ch] as i32).abs();
            assert!(
                diff <= tolerance,
                "channel {ch}: actual {} vs expected {} (tolerance {tolerance})",
                actual[ch],
                expected[ch]
            );
        }
    }

    #[test]
    fn tight_jpeg_decodes_rgb_and_grayscale_to_rgba() {
        // 16x16 纯色 (200, 50, 100)
        let solid = decode_tight_jpeg(JPEG_SOLID, 16, 16).unwrap();
        assert_eq!(solid.len(), 16 * 16 * 4);
        for y in 0..16usize {
            for x in 0..16usize {
                let idx = (y * 16 + x) * 4;
                assert_pixel_near(
                    [solid[idx], solid[idx + 1], solid[idx + 2], solid[idx + 3]],
                    [200, 50, 100],
                    12,
                );
            }
        }

        // 16x16 左黑右蓝
        let split = decode_tight_jpeg(JPEG_SPLIT, 16, 16).unwrap();
        assert_eq!(split.len(), 16 * 16 * 4);
        let px = |x: usize, y: usize| {
            let idx = (y * 16 + x) * 4;
            [split[idx], split[idx + 1], split[idx + 2], split[idx + 3]]
        };
        assert_pixel_near(px(1, 8), [0, 0, 0], 16);
        assert_pixel_near(px(14, 8), [0, 0, 255], 20);

        // 8x8 灰度
        let gray = decode_tight_jpeg(JPEG_GRAY, 8, 8).unwrap();
        assert_eq!(gray.len(), 8 * 8 * 4);
        for px in gray.chunks_exact(4) {
            assert_pixel_near([px[0], px[1], px[2], px[3]], [128, 128, 128], 4);
        }
    }

    #[test]
    fn tight_jpeg_rejects_bad_size_and_malformed_data() {
        // 尺寸与矩形不一致
        let err = decode_tight_jpeg(JPEG_SOLID, 8, 8).unwrap_err();
        assert!(matches!(err, CoreError::Protocol(_)));

        // 零尺寸矩形
        assert!(decode_tight_jpeg(JPEG_SOLID, 0, 16).is_err());

        // 截断/非 JPEG 数据
        assert!(decode_tight_jpeg(&[0xFF, 0xD8, 0xFF, 0xD9], 1, 1).is_err());
        assert!(decode_tight_jpeg(b"not a jpeg", 16, 16).is_err());
    }
}
