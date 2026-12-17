//! SRTP AES-256-CM + HMAC-SHA1-80 解密与按 SSRC 维护 ROC（M0-10）。

use std::collections::HashMap;

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes256;
use hmac::{Hmac, Mac};
use pr_core::{CoreError, Result};
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

pub const SRTP_AUTH_TAG_LEN: usize = 10; // HMAC-SHA1-80
pub const RTP_HEADER_MIN_LEN: usize = 12;

/// 已解析的 RTP 头部。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtpHeader {
    pub marker: bool,
    pub payload_type: u8,
    pub sequence_number: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    pub header_len: usize,
}

/// 解析 RTP 头部（支持 CSRC 列表与 RTP header extension）。
pub fn parse_rtp_header(packet: &[u8]) -> Result<RtpHeader> {
    if packet.len() < RTP_HEADER_MIN_LEN {
        return Err(CoreError::Protocol(
            "RTP packet shorter than 12 bytes".into(),
        ));
    }
    let version = packet[0] >> 6;
    if version != 2 {
        return Err(CoreError::Protocol(format!(
            "unsupported RTP version: {version}"
        )));
    }
    let has_ext = (packet[0] & 0x10) != 0;
    let csrc_count = (packet[0] & 0x0f) as usize;
    let marker = (packet[1] & 0x80) != 0;
    let payload_type = packet[1] & 0x7f;
    let sequence_number = u16::from_be_bytes([packet[2], packet[3]]);
    let timestamp = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
    let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);

    let mut header_len = RTP_HEADER_MIN_LEN + csrc_count * 4;
    if packet.len() < header_len {
        return Err(CoreError::Protocol("RTP CSRC list truncated".into()));
    }
    if has_ext {
        if packet.len() < header_len + 4 {
            return Err(CoreError::Protocol("RTP extension header truncated".into()));
        }
        let ext_words =
            u16::from_be_bytes([packet[header_len + 2], packet[header_len + 3]]) as usize;
        header_len += 4 + ext_words * 4;
        if packet.len() < header_len {
            return Err(CoreError::Protocol(
                "RTP extension payload truncated".into(),
            ));
        }
    }

    Ok(RtpHeader {
        marker,
        payload_type,
        sequence_number,
        timestamp,
        ssrc,
        header_len,
    })
}

/// 按 SSRC 维护的 ROC（Rollover Counter）状态。
#[derive(Debug, Default, Clone)]
struct SsrcState {
    roc: u32,
    highest_seq: Option<u16>,
}

impl SsrcState {
    /// RFC 3711 §3.3.1 扩展包序号估计。
    fn estimate_index(&self, seq: u16) -> u64 {
        let Some(s_l) = self.highest_seq else {
            return seq as u64;
        };
        let v = if s_l < 32768 {
            if seq > s_l.wrapping_add(32768) {
                self.roc.wrapping_sub(1)
            } else {
                self.roc
            }
        } else if s_l.wrapping_sub(32768) > seq {
            self.roc.wrapping_add(1)
        } else {
            self.roc
        };
        ((v as u64) << 16) | (seq as u64)
    }

    fn update(&mut self, seq: u16, packet_index: u64) {
        let new_roc = (packet_index >> 16) as u32;
        if self.highest_seq.is_none()
            || new_roc > self.roc
            || (new_roc == self.roc && Some(seq) > self.highest_seq)
        {
            self.roc = new_roc;
            self.highest_seq = Some(seq);
        }
    }
}

/// SRTP 解密上下文（AES-256-CM + HMAC-SHA1-80）。
#[derive(Debug, Clone)]
pub struct SrtpDecryptor {
    cipher_key: [u8; 32],
    salt: [u8; 14],
    auth_key: [u8; 20],
    ssrcs: HashMap<u32, SsrcState>,
}

impl SrtpDecryptor {
    pub fn new(cipher_key: [u8; 32], salt: [u8; 14], auth_key: [u8; 20]) -> Self {
        Self {
            cipher_key,
            salt,
            auth_key,
            ssrcs: HashMap::new(),
        }
    }

    /// 校验 HMAC-SHA1-80 并使用 AES-256-CM 原地解密 SRTP 载荷。
    pub fn decrypt_rtp(&mut self, packet: &[u8]) -> Result<(RtpHeader, Vec<u8>)> {
        if packet.len() < RTP_HEADER_MIN_LEN + SRTP_AUTH_TAG_LEN {
            return Err(CoreError::Protocol("SRTP packet too short".into()));
        }
        let tag_start = packet.len() - SRTP_AUTH_TAG_LEN;
        let auth_portion = &packet[..tag_start];
        let recv_tag = &packet[tag_start..];

        let header = parse_rtp_header(auth_portion)?;
        let state = self.ssrcs.entry(header.ssrc).or_default();
        let packet_index = state.estimate_index(header.sequence_number);
        let roc = (packet_index >> 16) as u32;

        // 校验 HMAC-SHA1-80(auth_portion || ROC_be32)
        let mut mac = <HmacSha1 as Mac>::new_from_slice(&self.auth_key)
            .map_err(|e| CoreError::Protocol(format!("invalid SRTP auth key: {e}")))?;
        mac.update(auth_portion);
        mac.update(&roc.to_be_bytes());
        let expected = mac.finalize().into_bytes();
        if !constant_time_eq(&expected[..SRTP_AUTH_TAG_LEN], recv_tag) {
            return Err(CoreError::Protocol(format!(
                "SRTP auth tag mismatch for ssrc={:#x} seq={}",
                header.ssrc, header.sequence_number
            )));
        }

        // AES-256-CM 密钥流解密
        let encrypted_payload = &auth_portion[header.header_len..];
        let mut payload = encrypted_payload.to_vec();
        apply_aes256_cm(
            &self.cipher_key,
            &self.salt,
            header.ssrc,
            packet_index,
            &mut payload,
        );

        state.update(header.sequence_number, packet_index);
        Ok((header, payload))
    }

    /// 供离线单元测试与回放工具加密构造 SRTP 包。
    pub fn encrypt_for_test(
        &self,
        header_bytes: &[u8],
        payload: &[u8],
        roc: u32,
    ) -> Result<Vec<u8>> {
        let header = parse_rtp_header(header_bytes)?;
        let packet_index = ((roc as u64) << 16) | (header.sequence_number as u64);
        let mut ct = payload.to_vec();
        apply_aes256_cm(
            &self.cipher_key,
            &self.salt,
            header.ssrc,
            packet_index,
            &mut ct,
        );

        let mut out = Vec::with_capacity(header_bytes.len() + ct.len() + SRTP_AUTH_TAG_LEN);
        out.extend_from_slice(header_bytes);
        out.extend_from_slice(&ct);

        let mut mac = <HmacSha1 as Mac>::new_from_slice(&self.auth_key)
            .map_err(|e| CoreError::Protocol(format!("invalid SRTP auth key: {e}")))?;
        mac.update(&out);
        mac.update(&roc.to_be_bytes());
        let tag = mac.finalize().into_bytes();
        out.extend_from_slice(&tag[..SRTP_AUTH_TAG_LEN]);
        Ok(out)
    }
}

/// RFC 3711 §4.1.1 AES-CM 计数器生成与异或。
fn apply_aes256_cm(key: &[u8; 32], salt: &[u8; 14], ssrc: u32, packet_index: u64, data: &mut [u8]) {
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut iv = [0u8; 16];
    iv[..14].copy_from_slice(salt);

    // ssrc XOR at bytes 4..8, packet_index (48-bit) XOR at bytes 8..14
    let ssrc_bytes = ssrc.to_be_bytes();
    for i in 0..4 {
        iv[4 + i] ^= ssrc_bytes[i];
    }
    let idx_bytes = packet_index.to_be_bytes();
    for i in 0..6 {
        iv[8 + i] ^= idx_bytes[2 + i];
    }

    for (block_idx, chunk) in data.chunks_mut(16).enumerate() {
        let mut counter_block = iv;
        let ctr = (block_idx as u16).to_be_bytes();
        counter_block[14] = ctr[0];
        counter_block[15] = ctr[1];
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut counter_block));
        for (b, k) in chunk.iter_mut().zip(counter_block.iter()) {
            *b ^= *k;
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srtp_aes256_cm_roundtrip_and_tamper_detection() {
        let dec = SrtpDecryptor::new([0x11u8; 32], [0x22u8; 14], [0x33u8; 20]);
        let mut dec_rx = dec.clone();

        // v=2, PT=123, seq=1, ts=90000, ssrc=0x01020304
        let hdr = [
            0x80, 123, 0x00, 0x01, 0x00, 0x01, 0x5f, 0x90, 0x01, 0x02, 0x03, 0x04,
        ];
        let payload = b"synthetic-h264-rtp-payload-data";
        let mut packet = dec.encrypt_for_test(&hdr, payload, 0).unwrap();

        let (parsed_hdr, plain) = dec_rx.decrypt_rtp(&packet).unwrap();
        assert_eq!(parsed_hdr.payload_type, 123);
        assert_eq!(parsed_hdr.ssrc, 0x0102_0304);
        assert_eq!(plain, payload);

        // Tamper auth tag
        let last = packet.len() - 1;
        packet[last] ^= 0xff;
        assert!(dec_rx.decrypt_rtp(&packet).is_err());
    }
}
