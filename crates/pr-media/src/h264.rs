//! H.264 RTP（单 NALU / STAP-A / FU-A）重组与 `avcC` SPS/PPS 提取（M0-10）。
//!
//! 输出标准 Annex-B 起始码（`00 00 00 01`）格式，便于直接写入 `.h264` 供 `ffplay`
//! 验证或送入 Windows D3D11VA / Android MediaCodec。

use pr_core::{CoreError, Result};

pub const ANNEX_B_START_CODE: &[u8; 4] = &[0x00, 0x00, 0x00, 0x01];

/// 从 `avcC` 配置记录中提取的 SPS 与 PPS 参数集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvccParameterSets {
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
}

impl AvccParameterSets {
    /// 序列化为 Annex-B 参数集字节流（通常拼在首个 IDR 关键帧前）。
    pub fn to_annex_b(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for s in &self.sps {
            out.extend_from_slice(ANNEX_B_START_CODE);
            out.extend_from_slice(s);
        }
        for p in &self.pps {
            out.extend_from_slice(ANNEX_B_START_CODE);
            out.extend_from_slice(p);
        }
        out
    }
}

/// 解析 ISO/IEC 14496-15 `avcC` 记录，提取 SPS / PPS。
pub fn parse_avcc(data: &[u8]) -> Result<AvccParameterSets> {
    if data.len() < 7 {
        return Err(CoreError::Protocol("avcC record too short".into()));
    }
    if data[0] != 1 {
        return Err(CoreError::Protocol(format!(
            "unsupported avcC configurationVersion: {}",
            data[0]
        )));
    }
    let mut pos = 5;
    let num_sps = (data[pos] & 0x1f) as usize;
    pos += 1;

    let mut sps = Vec::with_capacity(num_sps);
    for _ in 0..num_sps {
        if pos + 2 > data.len() {
            return Err(CoreError::Protocol("avcC SPS length truncated".into()));
        }
        let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        if pos + len > data.len() {
            return Err(CoreError::Protocol("avcC SPS payload truncated".into()));
        }
        sps.push(data[pos..pos + len].to_vec());
        pos += len;
    }

    if pos >= data.len() {
        return Err(CoreError::Protocol(
            "avcC numOfPictureParameterSets missing".into(),
        ));
    }
    let num_pps = data[pos] as usize;
    pos += 1;

    let mut pps = Vec::with_capacity(num_pps);
    for _ in 0..num_pps {
        if pos + 2 > data.len() {
            return Err(CoreError::Protocol("avcC PPS length truncated".into()));
        }
        let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        if pos + len > data.len() {
            return Err(CoreError::Protocol("avcC PPS payload truncated".into()));
        }
        pps.push(data[pos..pos + len].to_vec());
        pos += len;
    }

    Ok(AvccParameterSets { sps, pps })
}

/// RFC 6184 H.264 RTP 分片重组器。
#[derive(Debug, Default)]
pub struct H264Depacketizer {
    fu_buf: Vec<u8>,
    in_fu: bool,
}

impl H264Depacketizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入一个已解密的 RTP 载荷；若完成一个或多个完整 Annex-B NALU，则返回字节流。
    pub fn push_rtp_payload(&mut self, payload: &[u8]) -> Result<Option<Vec<u8>>> {
        if payload.is_empty() {
            return Ok(None);
        }
        let nal_header = payload[0];
        let nal_type = nal_header & 0x1f;

        match nal_type {
            // 1..=23: Single NAL unit packet
            1..=23 => {
                self.in_fu = false;
                self.fu_buf.clear();
                let mut out = Vec::with_capacity(4 + payload.len());
                out.extend_from_slice(ANNEX_B_START_CODE);
                out.extend_from_slice(payload);
                Ok(Some(out))
            }
            // 24: STAP-A aggregation packet
            24 => {
                let mut pos = 1;
                let mut out = Vec::new();
                while pos + 2 <= payload.len() {
                    let len = u16::from_be_bytes([payload[pos], payload[pos + 1]]) as usize;
                    pos += 2;
                    if pos + len > payload.len() {
                        return Err(CoreError::Protocol("STAP-A NALU truncated".into()));
                    }
                    out.extend_from_slice(ANNEX_B_START_CODE);
                    out.extend_from_slice(&payload[pos..pos + len]);
                    pos += len;
                }
                Ok(if out.is_empty() { None } else { Some(out) })
            }
            // 28: FU-A fragmented unit
            28 => {
                if payload.len() < 2 {
                    return Err(CoreError::Protocol(
                        "FU-A payload shorter than 2 bytes".into(),
                    ));
                }
                let fu_header = payload[1];
                let start = (fu_header & 0x80) != 0;
                let end = (fu_header & 0x40) != 0;
                let orig_type = fu_header & 0x1f;
                let reconstructed_header = (nal_header & 0xe0) | orig_type;

                if start {
                    self.fu_buf.clear();
                    self.fu_buf.extend_from_slice(ANNEX_B_START_CODE);
                    self.fu_buf.push(reconstructed_header);
                    self.fu_buf.extend_from_slice(&payload[2..]);
                    self.in_fu = true;
                } else if self.in_fu {
                    self.fu_buf.extend_from_slice(&payload[2..]);
                } else {
                    // 丢包导致中间分片无头，丢弃等待下一帧或 PLI
                    return Ok(None);
                }

                if end {
                    self.in_fu = false;
                    let completed = std::mem::take(&mut self.fu_buf);
                    Ok(Some(completed))
                } else {
                    Ok(None)
                }
            }
            other => Err(CoreError::Protocol(format!(
                "unsupported H.264 RTP NAL unit type: {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reassemble_fu_a_into_annex_b_idr() {
        let mut dep = H264Depacketizer::new();
        // FU indicator: F=0, NRI=3 (0x60), Type=28 (FU-A) => 0x7c
        // Start fragment for IDR (type=5): S=1, E=0, Type=5 => 0x85
        let p1 = [0x7c, 0x85, 0xaa, 0xbb];
        let p2 = [0x7c, 0x05, 0xcc];
        let p3 = [0x7c, 0x45, 0xdd, 0xee];

        assert!(dep.push_rtp_payload(&p1).unwrap().is_none());
        assert!(dep.push_rtp_payload(&p2).unwrap().is_none());
        let nalu = dep.push_rtp_payload(&p3).unwrap().unwrap();
        // Reconstructed header = 0x60 | 0x05 = 0x65
        assert_eq!(
            nalu,
            vec![0x00, 0x00, 0x00, 0x01, 0x65, 0xaa, 0xbb, 0xcc, 0xdd, 0xee]
        );
    }

    #[test]
    fn parse_avcc_extracts_sps_and_pps() {
        let avcc = [
            0x01, 0x42, 0xc0, 0x1f, 0xff, // header
            0xe1, 0x00, 0x04, 0x67, 0x42, 0xc0, 0x1f, // 1 SPS (4 bytes)
            0x01, 0x00, 0x02, 0x68, 0xce, // 1 PPS (2 bytes)
        ];
        let parsed = parse_avcc(&avcc).unwrap();
        assert_eq!(parsed.sps, vec![vec![0x67, 0x42, 0xc0, 0x1f]]);
        assert_eq!(parsed.pps, vec![vec![0x68, 0xce]]);
    }
}
