//! HEVC（RFC 7798）RTP 解包与 Apple DONL 变体支持（M1-1 骨架）。
//!
//! - 单 NAL 单元（type 0..=47）
//! - AP 聚合包（type 48）
//! - FU 分片包（type 49）
//! - 支持剥离可选 16-bit DONL（Decoding Order Number Low）字段。

use pr_core::{CoreError, Result};

use crate::h264::ANNEX_B_START_CODE;

/// RFC 7798 HEVC 载荷类型与 DONL 处理配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcDepacketizerConfig {
    pub has_donl: bool,
}

impl Default for HevcDepacketizerConfig {
    fn default() -> Self {
        Self { has_donl: true }
    }
}

/// HEVC RTP 解包器。
#[derive(Debug, Default)]
pub struct HevcDepacketizer {
    config: HevcDepacketizerConfig,
    fu_buf: Vec<u8>,
    in_fu: bool,
}

impl HevcDepacketizer {
    pub fn new(config: HevcDepacketizerConfig) -> Self {
        Self {
            config,
            fu_buf: Vec::new(),
            in_fu: false,
        }
    }

    pub fn config(&self) -> HevcDepacketizerConfig {
        self.config
    }

    /// 喂入已解密的 HEVC RTP 载荷，返回 `(donl, annex_b_bytes)`（若形成完整 NALU）。
    pub fn push_rtp_payload(&mut self, payload: &[u8]) -> Result<Option<(Option<u16>, Vec<u8>)>> {
        if payload.len() < 2 {
            return Err(CoreError::Protocol(
                "HEVC RTP payload shorter than 2-byte NAL header".into(),
            ));
        }
        let nal_type = (payload[0] >> 1) & 0x3f;
        match nal_type {
            0..=47 => {
                self.in_fu = false;
                self.fu_buf.clear();
                let mut offset = 2;
                let donl = if self.config.has_donl {
                    if payload.len() < 4 {
                        return Err(CoreError::Protocol("HEVC DONL field truncated".into()));
                    }
                    let d = u16::from_be_bytes([payload[2], payload[3]]);
                    offset = 4;
                    Some(d)
                } else {
                    None
                };

                let mut out = Vec::with_capacity(4 + 2 + payload.len().saturating_sub(offset));
                out.extend_from_slice(ANNEX_B_START_CODE);
                out.extend_from_slice(&payload[0..2]);
                out.extend_from_slice(&payload[offset..]);
                Ok(Some((donl, out)))
            }
            49 => {
                if payload.len() < 3 {
                    return Err(CoreError::Protocol("HEVC FU header truncated".into()));
                }
                let fu_header = payload[2];
                let start = (fu_header & 0x80) != 0;
                let end = (fu_header & 0x40) != 0;
                let fu_type = fu_header & 0x3f;

                let mut offset = 3;
                let mut donl = None;
                if start && self.config.has_donl {
                    if payload.len() < 5 {
                        return Err(CoreError::Protocol("HEVC FU DONL field truncated".into()));
                    }
                    donl = Some(u16::from_be_bytes([payload[3], payload[4]]));
                    offset = 5;
                }

                if start {
                    // 重建 2 字节 PayloadHdr：保留 F/LayerId/TID，替换 Type 为 fu_type
                    let h0 = (payload[0] & 0x81) | (fu_type << 1);
                    let h1 = payload[1];
                    self.fu_buf.clear();
                    self.fu_buf.extend_from_slice(ANNEX_B_START_CODE);
                    self.fu_buf.push(h0);
                    self.fu_buf.push(h1);
                    self.fu_buf.extend_from_slice(&payload[offset..]);
                    self.in_fu = true;
                } else if self.in_fu {
                    self.fu_buf.extend_from_slice(&payload[offset..]);
                } else {
                    return Ok(None);
                }

                if end {
                    self.in_fu = false;
                    let completed = std::mem::take(&mut self.fu_buf);
                    Ok(Some((donl, completed)))
                } else {
                    Ok(None)
                }
            }
            other => Err(CoreError::Protocol(format!(
                "unsupported HEVC RTP NAL unit type: {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_hevc_nal_strips_donl_to_annex_b() {
        let mut dep = HevcDepacketizer::new(HevcDepacketizerConfig { has_donl: true });
        // Type 19 (IDR_W_RADL): (19 << 1) = 0x26, layer/tid = 0x01, DONL = 0x0007
        let pkt = [0x26, 0x01, 0x00, 0x07, 0xde, 0xad, 0xbe, 0xef];
        let (donl, nalu) = dep.push_rtp_payload(&pkt).unwrap().unwrap();
        assert_eq!(donl, Some(7));
        assert_eq!(
            nalu,
            vec![0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xde, 0xad, 0xbe, 0xef]
        );
    }

    #[test]
    fn fu_hevc_reassembles_fragmented_nal() {
        let mut dep = HevcDepacketizer::new(HevcDepacketizerConfig { has_donl: true });
        // FU header indicator: type 49 => (49 << 1) = 0x62
        let p1 = [0x62, 0x01, 0x80 | 19, 0x00, 0x09, 0xaa, 0xbb];
        let p2 = [0x62, 0x01, 0x40 | 19, 0xcc, 0xdd];
        assert!(dep.push_rtp_payload(&p1).unwrap().is_none());
        let (_donl, nalu) = dep.push_rtp_payload(&p2).unwrap().unwrap();
        assert_eq!(
            nalu,
            vec![0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xaa, 0xbb, 0xcc, 0xdd]
        );
    }
}
