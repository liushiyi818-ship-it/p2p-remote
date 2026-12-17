//! Apple RFB 003.889 加密记录层（M0-5 / M0-6）。
//!
//! 遵循 `docs/PLAN.md`：
//! - AES-128-CBC 持续上下文（每条记录以上一条密文的最后 16 字节作为下一条 IV）
//! - `SHA-1(seq_be64 || plaintext)` 完整性校验
//! - 支持 `0x44f` 重新密钥（rekey）切换密钥/IV 并重置序号
//! - 内置跨记录重组缓冲 [`RecordReassembler`]

use aes::cipher::{generic_array::GenericArray, BlockDecryptMut, BlockEncryptMut, KeyInit};
use aes::Aes128;
use bytes::{Buf, BytesMut};
use pr_core::{CoreError, Result};
use sha1::{Digest, Sha1};

/// 服务端触发重新密钥的消息标识（M0-5）。
pub const MSG_REKEY: u16 = 0x044f;

/// AES-128 块大小。
pub const AES_BLOCK_SIZE: usize = 16;

/// SHA-1 摘要长度。
pub const SHA1_TAG_SIZE: usize = 20;

/// 明文前导消息类型（用于 M0-5 建立加密上下文前的协商）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncryptionMode {
    SetEncryption1 = 1,
    SetEncryption2 = 2,
}

/// 持续 CBC 状态 + 序号计数器。
#[derive(Debug, Clone)]
struct CbcStreamState {
    key: [u8; 16],
    iv: [u8; 16],
    seq: u64,
}

impl CbcStreamState {
    fn new(key: [u8; 16], iv: [u8; 16]) -> Self {
        Self { key, iv, seq: 0 }
    }

    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        s
    }

    fn encrypt_blocks(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        if plaintext.len() % AES_BLOCK_SIZE != 0 {
            return Err(CoreError::Protocol(format!(
                "record plaintext length {} is not aligned to {AES_BLOCK_SIZE} bytes",
                plaintext.len()
            )));
        }
        let mut cipher = Aes128::new(GenericArray::from_slice(&self.key));
        let mut out = Vec::with_capacity(plaintext.len());
        let mut prev = self.iv;

        for chunk in plaintext.chunks_exact(AES_BLOCK_SIZE) {
            let mut block = [0u8; AES_BLOCK_SIZE];
            for i in 0..AES_BLOCK_SIZE {
                block[i] = chunk[i] ^ prev[i];
            }
            let ga = GenericArray::from_mut_slice(&mut block);
            cipher.encrypt_block_mut(ga);
            prev = block;
            out.extend_from_slice(&block);
        }

        self.iv = prev;
        Ok(out)
    }

    fn decrypt_blocks(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        if ciphertext.len() % AES_BLOCK_SIZE != 0 {
            return Err(CoreError::Protocol(format!(
                "record ciphertext length {} is not aligned to {AES_BLOCK_SIZE} bytes",
                ciphertext.len()
            )));
        }
        let mut cipher = Aes128::new(GenericArray::from_slice(&self.key));
        let mut out = Vec::with_capacity(ciphertext.len());
        let mut prev = self.iv;

        for chunk in ciphertext.chunks_exact(AES_BLOCK_SIZE) {
            let mut block = [0u8; AES_BLOCK_SIZE];
            block.copy_from_slice(chunk);
            let next_prev = block;
            let ga = GenericArray::from_mut_slice(&mut block);
            cipher.decrypt_block_mut(ga);
            for i in 0..AES_BLOCK_SIZE {
                block[i] ^= prev[i];
            }
            prev = next_prev;
            out.extend_from_slice(&block);
        }

        self.iv = prev;
        Ok(out)
    }
}

/// 双向记录层编解码器。
#[derive(Debug, Clone)]
pub struct RecordLayer {
    tx: CbcStreamState,
    rx: CbcStreamState,
}

impl RecordLayer {
    /// 使用相同/独立的收发密钥与 IV 初始化记录层。
    pub fn new(tx_key: [u8; 16], tx_iv: [u8; 16], rx_key: [u8; 16], rx_iv: [u8; 16]) -> Self {
        Self {
            tx: CbcStreamState::new(tx_key, tx_iv),
            rx: CbcStreamState::new(rx_key, rx_iv),
        }
    }

    /// 以同一组 wrap_key 初始化收发双方（M0 调试 / 对称向量默认入口）。
    pub fn from_shared_key(key: [u8; 16], iv: [u8; 16]) -> Self {
        Self::new(key, iv, key, iv)
    }

    /// 响应服务端 `0x44f` 重新密钥，切换收发密钥并重置序号。
    pub fn rekey(
        &mut self,
        new_tx_key: [u8; 16],
        new_tx_iv: [u8; 16],
        new_rx_key: [u8; 16],
        new_rx_iv: [u8; 16],
    ) {
        self.tx = CbcStreamState::new(new_tx_key, new_tx_iv);
        self.rx = CbcStreamState::new(new_rx_key, new_rx_iv);
    }

    pub fn tx_seq(&self) -> u64 {
        self.tx.seq
    }

    pub fn rx_seq(&self) -> u64 {
        self.rx.seq
    }

    /// 将明文封包为：`u32_be(orig_len) || ciphertext || sha1_tag(seq_be64 || plaintext)`。
    /// 明文按 16 字节零填充以满足持续 CBC 对齐。
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let seq = self.tx.next_seq();
        let tag = compute_record_mac(seq, plaintext);

        let padded_len = align_up(plaintext.len(), AES_BLOCK_SIZE);
        let mut padded = Vec::with_capacity(padded_len);
        padded.extend_from_slice(plaintext);
        padded.resize(padded_len, 0);

        let ciphertext = self.tx.encrypt_blocks(&padded)?;
        let mut frame = Vec::with_capacity(4 + ciphertext.len() + SHA1_TAG_SIZE);
        frame.extend_from_slice(&(plaintext.len() as u32).to_be_bytes());
        frame.extend_from_slice(&ciphertext);
        frame.extend_from_slice(&tag);
        Ok(frame)
    }

    /// 解包并校验记录完整性；校验失败立即返回错误。
    pub fn open(&mut self, frame: &[u8]) -> Result<Vec<u8>> {
        if frame.len() < 4 + SHA1_TAG_SIZE {
            return Err(CoreError::Protocol("record frame too short".into()));
        }
        let orig_len = u32::from_be_bytes(frame[0..4].try_into().unwrap()) as usize;
        let expected_ct_len = align_up(orig_len, AES_BLOCK_SIZE);
        let expected_total = 4 + expected_ct_len + SHA1_TAG_SIZE;
        if frame.len() != expected_total {
            return Err(CoreError::Protocol(format!(
                "record frame size mismatch: expected {expected_total}, got {}",
                frame.len()
            )));
        }

        let ct = &frame[4..4 + expected_ct_len];
        let recv_tag = &frame[4 + expected_ct_len..];

        let mut plaintext = self.rx.decrypt_blocks(ct)?;
        plaintext.truncate(orig_len);

        let seq = self.rx.next_seq();
        let calc_tag = compute_record_mac(seq, &plaintext);
        if !constant_time_eq(&calc_tag, recv_tag) {
            return Err(CoreError::Protocol(format!(
                "record SHA-1 integrity mismatch at seq={seq}"
            )));
        }
        Ok(plaintext)
    }
}

/// 跨记录消息重组缓冲。
#[derive(Debug, Default)]
pub struct RecordReassembler {
    buf: BytesMut,
}

impl RecordReassembler {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
    }

    pub fn buffered_len(&self) -> usize {
        self.buf.len()
    }

    /// 若已累计至少 `exact_len` 字节，弹出并返回；否则返回 `None`。
    pub fn take_exact(&mut self, exact_len: usize) -> Option<Vec<u8>> {
        if self.buf.len() < exact_len {
            return None;
        }
        let out = self.buf[..exact_len].to_vec();
        self.buf.advance(exact_len);
        Some(out)
    }
}

/// 计算 `SHA-1(seq_be64 || plaintext)`。
pub fn compute_record_mac(seq: u64, plaintext: &[u8]) -> [u8; SHA1_TAG_SIZE] {
    let mut hasher = Sha1::new();
    hasher.update(seq.to_be_bytes());
    hasher.update(plaintext);
    let mut tag = [0u8; SHA1_TAG_SIZE];
    tag.copy_from_slice(&hasher.finalize());
    tag
}

/// 构造明文前导 SetEncryption 消息（M0-5）。
pub fn build_set_encryption(mode: EncryptionMode) -> [u8; 2] {
    [0x00, mode as u8]
}

fn align_up(len: usize, block: usize) -> usize {
    if len == 0 {
        0
    } else {
        len.div_ceil(block) * block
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
    fn roundtrip_1000_records_with_zero_mac_failures() {
        let key = [0x42u8; 16];
        let iv = [0x11u8; 16];
        let mut sender = RecordLayer::from_shared_key(key, iv);
        let mut receiver = RecordLayer::from_shared_key(key, iv);

        for i in 0u32..1000 {
            let msg = format!("rfb-record-payload-{i}-hello-world");
            let frame = sender.seal(msg.as_bytes()).unwrap();
            let opened = receiver.open(&frame).unwrap();
            assert_eq!(opened, msg.as_bytes());
        }
        assert_eq!(sender.tx_seq(), 1000);
        assert_eq!(receiver.rx_seq(), 1000);
    }

    #[test]
    fn tampered_record_fails_integrity_check() {
        let key = [0xAAu8; 16];
        let iv = [0x55u8; 16];
        let mut sender = RecordLayer::from_shared_key(key, iv);
        let mut receiver = RecordLayer::from_shared_key(key, iv);

        let mut frame = sender.seal(b"critical display command").unwrap();
        let last = frame.len() - 1;
        frame[last] ^= 0x01;

        assert!(receiver.open(&frame).is_err());
    }

    #[test]
    fn rekey_resets_seq_and_switches_context() {
        let key1 = [0x01u8; 16];
        let iv1 = [0x02u8; 16];
        let key2 = [0x03u8; 16];
        let iv2 = [0x04u8; 16];

        let mut sender = RecordLayer::from_shared_key(key1, iv1);
        let mut receiver = RecordLayer::from_shared_key(key1, iv1);

        let f1 = sender.seal(b"before-rekey").unwrap();
        assert_eq!(receiver.open(&f1).unwrap(), b"before-rekey");

        sender.rekey(key2, iv2, key2, iv2);
        receiver.rekey(key2, iv2, key2, iv2);
        assert_eq!(sender.tx_seq(), 0);
        assert_eq!(receiver.rx_seq(), 0);

        let f2 = sender.seal(b"after-rekey").unwrap();
        assert_eq!(receiver.open(&f2).unwrap(), b"after-rekey");
    }

    #[test]
    fn reassembler_joins_split_chunks() {
        let mut r = RecordReassembler::new();
        r.push(b"abc");
        assert!(r.take_exact(5).is_none());
        r.push(b"defg");
        assert_eq!(r.take_exact(5).unwrap(), b"abcde");
        assert_eq!(r.buffered_len(), 2);
        assert_eq!(r.take_exact(2).unwrap(), b"fg");
    }
}
