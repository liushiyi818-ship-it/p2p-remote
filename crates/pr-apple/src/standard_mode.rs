//! 标准模式回退（Intel Mac / 无 UDP 直连，M1-6）。
//!
//! 当高性能 UDP/SRTP 模式不可用时（如旧版 Intel Mac 或 M4 中继降级），
//! 回退至标准 RFB FramebufferUpdateRequest（`0x03`）与 SetEncodings（`0x02`）。

pub const MSG_SET_ENCODINGS: u8 = 0x02;
pub const MSG_FRAMEBUFFER_UPDATE_REQUEST: u8 = 0x03;

/// Apple 扩展标准编码与通用回退编码。
pub const ENC_RAW: i32 = 0;
pub const ENC_COPY_RECT: i32 = 1;
pub const ENC_ZLIB: i32 = 6;
pub const ENC_APPLE_3EA: i32 = 0x03ea;
pub const ENC_APPLE_3F3: i32 = 0x03f3;

/// 构造 `0x02` SetEncodings 报文（默认包含 Apple 编码 + zlib + CopyRect + Raw）。
pub fn build_set_encodings(encodings: &[i32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + encodings.len() * 4);
    out.push(MSG_SET_ENCODINGS);
    out.push(0); // padding
    out.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for &enc in encodings {
        out.extend_from_slice(&enc.to_be_bytes());
    }
    out
}

/// 标准模式默认编码优先级。
pub fn default_standard_encodings() -> Vec<i32> {
    vec![
        ENC_APPLE_3F3,
        ENC_APPLE_3EA,
        ENC_ZLIB,
        ENC_COPY_RECT,
        ENC_RAW,
    ]
}

/// 构造 `0x03` FramebufferUpdateRequest 报文。
pub fn build_framebuffer_update_request(
    incremental: bool,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
) -> [u8; 10] {
    let mut out = [0u8; 10];
    out[0] = MSG_FRAMEBUFFER_UPDATE_REQUEST;
    out[1] = u8::from(incremental);
    out[2..4].copy_from_slice(&x.to_be_bytes());
    out[4..6].copy_from_slice(&y.to_be_bytes());
    out[6..8].copy_from_slice(&width.to_be_bytes());
    out[8..10].copy_from_slice(&height.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_standard_encodings_and_fbu_request() {
        let encs = default_standard_encodings();
        let pkt = build_set_encodings(&encs);
        assert_eq!(pkt[0], MSG_SET_ENCODINGS);
        assert_eq!(u16::from_be_bytes([pkt[2], pkt[3]]) as usize, encs.len());
        assert_eq!(pkt.len(), 4 + encs.len() * 4);

        let fbu = build_framebuffer_update_request(true, 0, 0, 1920, 1080);
        assert_eq!(fbu[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
        assert_eq!(fbu[1], 1);
        assert_eq!(u16::from_be_bytes([fbu[6], fbu[7]]), 1920);
        assert_eq!(u16::from_be_bytes([fbu[8], fbu[9]]), 1080);
    }
}
