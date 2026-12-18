//! RFB Tight 编码辅助与 VNC 认证密钥位序规整（RFC 6143 §7.2.2）。

use pr_core::{CoreError, Result};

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
