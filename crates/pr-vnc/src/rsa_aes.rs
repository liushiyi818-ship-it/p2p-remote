//! TigerVNC/RealVNC RSA-AES 安全类型（RA2/RA2ne/RA2_256/RA2ne_256）。
//!
//! 握手流程：服务端提供 RSA 公钥 -> 客户端生成同长度 RSA 密钥并交换随机数 ->
//! 双方用 SHA-1/SHA-256 派生 AES-128/256-EAX 双向密钥 -> 在 AES 通道上完成
//! 公钥哈希确认、子类型与凭据传输；RA2/RA2_256 之后整条连接继续走 AES-EAX，
//! RA2ne/RA2ne_256 在认证结束后恢复明文传输。

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use eax::aead::consts::U16;
use eax::aead::generic_array::GenericArray;
use eax::aead::{AeadInPlace, KeyInit};
use eax::Eax;
use pr_core::{CoreError, Result};
use rand::rngs::OsRng;
use rand::RngCore;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::{VncCredentials, VncSecurityType};

pub const RSA_AES_MIN_KEY_BITS: u32 = 1024;
pub const RSA_AES_MAX_KEY_BITS: u32 = 8192;
pub const RSA_AES_SUBTYPE_USER_PASS: u8 = 1;
pub const RSA_AES_SUBTYPE_PASS: u8 = 2;

const EAX_NONCE_LEN: usize = 16;
const EAX_TAG_LEN: usize = 16;
const RSA_AES_MAX_MESSAGE_SIZE: usize = 8192;

/// RSA-AES 安全类型的参数（AES 密钥位数与握手后是否保持加密）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsaAesParams {
    pub aes_bits: u16,
    pub all_encrypted: bool,
}

impl RsaAesParams {
    pub fn for_security_type(security: VncSecurityType) -> Option<Self> {
        match security {
            VncSecurityType::RsaAes => Some(Self {
                aes_bits: 128,
                all_encrypted: true,
            }),
            VncSecurityType::RsaAesNoEncrypt => Some(Self {
                aes_bits: 128,
                all_encrypted: false,
            }),
            VncSecurityType::RsaAes256 => Some(Self {
                aes_bits: 256,
                all_encrypted: true,
            }),
            VncSecurityType::RsaAes256NoEncrypt => Some(Self {
                aes_bits: 256,
                all_encrypted: false,
            }),
            _ => None,
        }
    }

    fn random_len(self) -> usize {
        self.aes_bits as usize / 8
    }

    fn hash_len(self) -> usize {
        if self.aes_bits == 128 {
            20
        } else {
            32
        }
    }
}

/// 服务端 RSA 公钥及指纹（TOFU 由调用方在回调中校验）。
#[derive(Debug, Clone)]
pub struct RsaAesServerKey {
    key_bits: u32,
    modulus: Vec<u8>,
    exponent: Vec<u8>,
    public_key: RsaPublicKey,
    fingerprint_sha1: [u8; 20],
    fingerprint_sha256: [u8; 32],
}

impl RsaAesServerKey {
    pub fn key_bits(&self) -> u32 {
        self.key_bits
    }

    /// 参与指纹与哈希确认的服务端公钥块（`u32 BE bits || N || E`）。
    pub fn key_bytes(&self) -> Vec<u8> {
        key_blob(self.key_bits, &self.modulus, &self.exponent)
    }

    /// 完整公钥块的小写 SHA-256 十六进制指纹（供本地 TOFU 存储）。
    pub fn fingerprint_sha256_hex(&self) -> String {
        hex_string(&self.fingerprint_sha256)
    }

    /// 完整公钥块的原始 SHA-256 指纹字节。
    pub fn fingerprint_sha256(&self) -> [u8; 32] {
        self.fingerprint_sha256
    }

    /// TigerVNC/RealVNC 展示格式：SHA-1 前 8 字节，`xx-xx-...`。
    pub fn realvnc_fingerprint(&self) -> String {
        self.fingerprint_sha1[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join("-")
    }
}

fn key_blob(key_bits: u32, modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + modulus.len() + exponent.len());
    out.extend_from_slice(&key_bits.to_be_bytes());
    out.extend_from_slice(modulus);
    out.extend_from_slice(exponent);
    out
}

fn hex_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 读取并校验服务端 RSA 公钥。
pub async fn read_rsa_aes_server_key<R>(reader: &mut R) -> Result<RsaAesServerKey>
where
    R: AsyncRead + Unpin,
{
    let key_bits = reader.read_u32().await?;
    if !(RSA_AES_MIN_KEY_BITS..=RSA_AES_MAX_KEY_BITS).contains(&key_bits) {
        return Err(CoreError::Protocol(format!(
            "RSA-AES server key length {key_bits} bits out of range"
        )));
    }
    let size = (key_bits as usize).div_ceil(8);
    let mut modulus = vec![0u8; size];
    reader.read_exact(&mut modulus).await?;
    let mut exponent = vec![0u8; size];
    reader.read_exact(&mut exponent).await?;

    let public_key = RsaPublicKey::new_with_max_size(
        BigUint::from_bytes_be(&modulus),
        BigUint::from_bytes_be(&exponent),
        RSA_AES_MAX_KEY_BITS as usize,
    )
    .map_err(|e| CoreError::Protocol(format!("invalid RSA-AES server key: {e}")))?;
    if public_key.size() != size {
        return Err(CoreError::Protocol(format!(
            "RSA-AES server modulus size {} does not match announced {} bytes",
            public_key.size(),
            size
        )));
    }

    let blob = key_blob(key_bits, &modulus, &exponent);
    let sha1_digest = Sha1::digest(&blob);
    let sha256_digest = Sha256::digest(&blob);
    let mut fingerprint_sha1 = [0u8; 20];
    fingerprint_sha1.copy_from_slice(&sha1_digest);
    let mut fingerprint_sha256 = [0u8; 32];
    fingerprint_sha256.copy_from_slice(&sha256_digest);

    Ok(RsaAesServerKey {
        key_bits,
        modulus,
        exponent,
        public_key,
        fingerprint_sha1,
        fingerprint_sha256,
    })
}

#[derive(Clone, Copy)]
struct KeyBlockRef<'a> {
    key_bits: u32,
    modulus: &'a [u8],
    exponent: &'a [u8],
}

fn hash_key_blocks(
    params: RsaAesParams,
    first: KeyBlockRef<'_>,
    second: KeyBlockRef<'_>,
) -> Vec<u8> {
    if params.aes_bits == 128 {
        let mut hash = Sha1::new();
        for block in [first, second] {
            hash.update(block.key_bits.to_be_bytes());
            hash.update(block.modulus);
            hash.update(block.exponent);
        }
        hash.finalize().to_vec()
    } else {
        let mut hash = Sha256::new();
        for block in [first, second] {
            hash.update(block.key_bits.to_be_bytes());
            hash.update(block.modulus);
            hash.update(block.exponent);
        }
        hash.finalize().to_vec()
    }
}

/// 返回 `(客户端读密钥, 客户端写密钥)`。
fn derive_aes_keys(
    params: RsaAesParams,
    client_random: &[u8],
    server_random: &[u8],
) -> Result<(Vec<u8>, Vec<u8>)> {
    let expected = params.random_len();
    if client_random.len() != expected || server_random.len() != expected {
        return Err(CoreError::Protocol(format!(
            "RSA-AES random length mismatch: client={} server={} expected={expected}",
            client_random.len(),
            server_random.len()
        )));
    }
    if params.aes_bits == 128 {
        let mut in_hash = Sha1::new();
        in_hash.update(client_random);
        in_hash.update(server_random);
        let in_digest = in_hash.finalize();
        let mut out_hash = Sha1::new();
        out_hash.update(server_random);
        out_hash.update(client_random);
        let out_digest = out_hash.finalize();
        Ok((in_digest[..16].to_vec(), out_digest[..16].to_vec()))
    } else {
        let mut in_hash = Sha256::new();
        in_hash.update(client_random);
        in_hash.update(server_random);
        let in_digest = in_hash.finalize();
        let mut out_hash = Sha256::new();
        out_hash.update(server_random);
        out_hash.update(client_random);
        let out_digest = out_hash.finalize();
        Ok((in_digest.to_vec(), out_digest.to_vec()))
    }
}

fn pad_be(value: &[u8], size: usize, what: &str) -> Result<Vec<u8>> {
    if value.len() > size {
        return Err(CoreError::Protocol(format!(
            "RSA-AES {what} too large: {} > {size} bytes",
            value.len()
        )));
    }
    let mut out = vec![0u8; size];
    out[size - value.len()..].copy_from_slice(value);
    Ok(out)
}

fn encrypt_pkcs1v15(public_key: &RsaPublicKey, size: usize, plaintext: &[u8]) -> Result<Vec<u8>> {
    let mut rng = OsRng;
    let encrypted = public_key
        .encrypt(&mut rng, Pkcs1v15Encrypt, plaintext)
        .map_err(|e| CoreError::Protocol(format!("RSA-AES encryption failed: {e}")))?;
    pad_be(&encrypted, size, "ciphertext")
}

fn decrypt_pkcs1v15(private_key: &RsaPrivateKey, ciphertext: &[u8]) -> Result<Vec<u8>> {
    private_key
        .decrypt(Pkcs1v15Encrypt, ciphertext)
        .map_err(|e| CoreError::Protocol(format!("RSA-AES decryption failed: {e}")))
}

enum AesEaxCipher {
    Aes128(Eax<aes::Aes128>),
    Aes256(Eax<aes::Aes256>),
}

impl AesEaxCipher {
    fn new(key: &[u8], aes_bits: u16) -> Result<Self> {
        match aes_bits {
            128 => Eax::<aes::Aes128>::new_from_slice(key)
                .map(Self::Aes128)
                .map_err(|_| {
                    CoreError::Protocol(format!(
                        "invalid RSA-AES-128 key length: {} bytes",
                        key.len()
                    ))
                }),
            256 => Eax::<aes::Aes256>::new_from_slice(key)
                .map(Self::Aes256)
                .map_err(|_| {
                    CoreError::Protocol(format!(
                        "invalid RSA-AES-256 key length: {} bytes",
                        key.len()
                    ))
                }),
            other => Err(CoreError::Protocol(format!(
                "unsupported RSA-AES key length: {other} bits"
            ))),
        }
    }

    fn encrypt(
        &self,
        nonce: &[u8; EAX_NONCE_LEN],
        ad: &[u8],
        buf: &mut [u8],
    ) -> io::Result<GenericArray<u8, U16>> {
        let nonce = GenericArray::from_slice(nonce);
        let result = match self {
            Self::Aes128(cipher) => cipher.encrypt_in_place_detached(nonce, ad, buf),
            Self::Aes256(cipher) => cipher.encrypt_in_place_detached(nonce, ad, buf),
        };
        result.map_err(|_| io::Error::other("RSA-AES encryption failed"))
    }

    fn decrypt(
        &self,
        nonce: &[u8; EAX_NONCE_LEN],
        ad: &[u8],
        buf: &mut [u8],
        tag: &GenericArray<u8, U16>,
    ) -> io::Result<()> {
        let nonce = GenericArray::from_slice(nonce);
        let result = match self {
            Self::Aes128(cipher) => cipher.decrypt_in_place_detached(nonce, ad, buf, tag),
            Self::Aes256(cipher) => cipher.decrypt_in_place_detached(nonce, ad, buf, tag),
        };
        result.map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "RSA-AES message authentication failed",
            )
        })
    }
}

fn increment_counter(counter: &mut [u8; EAX_NONCE_LEN]) {
    for byte in counter.iter_mut() {
        *byte = byte.wrapping_add(1);
        if *byte != 0 {
            break;
        }
    }
}

/// AES-EAX 分帧流：`u16 BE length || ciphertext || 16-byte tag`，计数器 128 位小端递增。
pub struct VncRsaAesStream<S> {
    inner: S,
    read_cipher: AesEaxCipher,
    write_cipher: AesEaxCipher,
    read_counter: [u8; EAX_NONCE_LEN],
    write_counter: [u8; EAX_NONCE_LEN],
    raw_buf: Vec<u8>,
    plain_buf: Vec<u8>,
    plain_pos: usize,
    write_plain: Vec<u8>,
    pending_write: Vec<u8>,
    pending_pos: usize,
}

impl<S> VncRsaAesStream<S> {
    fn new(inner: S, read_key: &[u8], write_key: &[u8], aes_bits: u16) -> Result<Self> {
        Ok(Self {
            inner,
            read_cipher: AesEaxCipher::new(read_key, aes_bits)?,
            write_cipher: AesEaxCipher::new(write_key, aes_bits)?,
            read_counter: [0u8; EAX_NONCE_LEN],
            write_counter: [0u8; EAX_NONCE_LEN],
            raw_buf: Vec::new(),
            plain_buf: Vec::new(),
            plain_pos: 0,
            write_plain: Vec::new(),
            pending_write: Vec::new(),
            pending_pos: 0,
        })
    }

    fn into_inner(self) -> Result<S> {
        if !self.raw_buf.is_empty()
            || self.plain_pos < self.plain_buf.len()
            || !self.write_plain.is_empty()
            || !self.pending_write.is_empty()
        {
            return Err(CoreError::Protocol(
                "RSA-AES stream still has buffered data".into(),
            ));
        }
        Ok(self.inner)
    }

    fn encrypt_frame(&mut self, plaintext: &[u8]) -> io::Result<Vec<u8>> {
        let len = u16::try_from(plaintext.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "RSA-AES frame exceeds 65535 bytes",
            )
        })?;
        let mut frame = vec![0u8; 2 + plaintext.len() + EAX_TAG_LEN];
        frame[..2].copy_from_slice(&len.to_be_bytes());
        frame[2..2 + plaintext.len()].copy_from_slice(plaintext);
        let nonce = self.write_counter;
        let (ad, rest) = frame.split_at_mut(2);
        let (ciphertext, tag_slot) = rest.split_at_mut(plaintext.len());
        let tag = self.write_cipher.encrypt(&nonce, ad, ciphertext)?;
        tag_slot.copy_from_slice(&tag);
        increment_counter(&mut self.write_counter);
        Ok(frame)
    }

    fn decrypt_frame(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        let len = u16::from_be_bytes([frame[0], frame[1]]) as usize;
        let mut ciphertext = frame[2..2 + len].to_vec();
        let mut tag = GenericArray::<u8, U16>::default();
        tag.copy_from_slice(&frame[2 + len..2 + len + EAX_TAG_LEN]);
        let nonce = self.read_counter;
        let ad = &frame[..2];
        self.read_cipher
            .decrypt(&nonce, ad, &mut ciphertext, &tag)?;
        increment_counter(&mut self.read_counter);
        Ok(ciphertext)
    }

    fn frame_write_buffer(&mut self) -> io::Result<()> {
        let plain = std::mem::take(&mut self.write_plain);
        let mut offset = 0;
        while offset < plain.len() {
            let end = (offset + RSA_AES_MAX_MESSAGE_SIZE).min(plain.len());
            let frame = self.encrypt_frame(&plain[offset..end])?;
            if self.pending_write.is_empty() {
                self.pending_pos = 0;
            }
            self.pending_write.extend_from_slice(&frame);
            offset = end;
        }
        Ok(())
    }

    fn poll_drain_pending(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>>
    where
        S: AsyncWrite + Unpin,
    {
        while self.pending_pos < self.pending_write.len() {
            match Pin::new(&mut self.inner).poll_write(cx, &self.pending_write[self.pending_pos..])
            {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "RSA-AES inner stream write returned 0",
                    )));
                }
                Poll::Ready(Ok(n)) => self.pending_pos += n,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            }
        }
        self.pending_write.clear();
        self.pending_pos = 0;
        Poll::Ready(Ok(()))
    }

    fn poll_flush_inner(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>>
    where
        S: AsyncWrite + Unpin,
    {
        loop {
            match self.poll_drain_pending(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(())) => {}
            }
            if self.write_plain.is_empty() {
                return Pin::new(&mut self.inner).poll_flush(cx);
            }
            if let Err(e) = self.frame_write_buffer() {
                return Poll::Ready(Err(e));
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for VncRsaAesStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            if this.plain_pos < this.plain_buf.len() {
                let available = &this.plain_buf[this.plain_pos..];
                let n = available.len().min(buf.remaining());
                if n == 0 {
                    return Poll::Ready(Ok(()));
                }
                buf.put_slice(&available[..n]);
                this.plain_pos += n;
                if this.plain_pos == this.plain_buf.len() {
                    this.plain_buf.clear();
                    this.plain_pos = 0;
                }
                return Poll::Ready(Ok(()));
            }
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if this.raw_buf.len() >= 2 {
                let len = u16::from_be_bytes([this.raw_buf[0], this.raw_buf[1]]) as usize;
                let total = 2 + len + EAX_TAG_LEN;
                if this.raw_buf.len() >= total {
                    let frame: Vec<u8> = this.raw_buf.drain(..total).collect();
                    let plain = this.decrypt_frame(&frame)?;
                    this.plain_buf = plain;
                    this.plain_pos = 0;
                    continue;
                }
            }
            let mut tmp = [0u8; 4096];
            let mut read_buf = ReadBuf::new(&mut tmp);
            match Pin::new(&mut this.inner).poll_read(cx, &mut read_buf) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(())) => {
                    if read_buf.filled().is_empty() {
                        if this.raw_buf.is_empty() {
                            return Poll::Ready(Ok(()));
                        }
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "truncated RSA-AES frame",
                        )));
                    }
                    this.raw_buf.extend_from_slice(read_buf.filled());
                }
            }
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for VncRsaAesStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match this.poll_drain_pending(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {}
        }
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        this.write_plain.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().poll_flush_inner(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match this.poll_flush_inner(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {}
        }
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

/// RSA-AES 握手完成后的传输层：RA2/RA2_256 保持 AES-EAX 加密，RA2ne/RA2ne_256 为明文。
pub enum VncRsaAesTransport<S> {
    Plain(S),
    Encrypted(Box<VncRsaAesStream<S>>),
}

impl<S> VncRsaAesTransport<S> {
    pub fn is_encrypted(&self) -> bool {
        matches!(self, Self::Encrypted(_))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for VncRsaAesTransport<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Encrypted(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for VncRsaAesTransport<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Encrypted(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Encrypted(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Encrypted(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

/// 在已完成安全类型协商的流上执行 RSA-AES 密钥交换、哈希确认与凭据发送。
///
/// 返回的传输层已就绪，但尚未读取 `SecurityResult`；RA2ne 会在此处剥离认证用
/// AES 层并返回明文流。
pub(crate) async fn authenticate_rsa_aes<S, F>(
    mut stream: S,
    params: RsaAesParams,
    credentials: Option<&VncCredentials>,
    verify_host_key: F,
) -> Result<VncRsaAesTransport<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: FnOnce(&RsaAesServerKey) -> Result<()>,
{
    let server_key = read_rsa_aes_server_key(&mut stream).await?;
    verify_host_key(&server_key)?;
    let credentials = credentials
        .ok_or_else(|| CoreError::Auth("RSA-AES authentication requires credentials".into()))?;

    let key_bytes_len = server_key.modulus.len();
    let key_bits = server_key.key_bits;
    let mut rng = OsRng;
    let client_private = RsaPrivateKey::new(&mut rng, key_bits as usize)
        .map_err(|e| CoreError::Protocol(format!("failed to generate RSA-AES client key: {e}")))?;
    let client_public = RsaPublicKey::from(&client_private);
    let client_n = pad_be(
        client_public.n().to_bytes_be().as_slice(),
        key_bytes_len,
        "N",
    )?;
    let client_e = pad_be(
        client_public.e().to_bytes_be().as_slice(),
        key_bytes_len,
        "E",
    )?;

    stream.write_u32(key_bits).await?;
    stream.write_all(&client_n).await?;
    stream.write_all(&client_e).await?;
    stream.flush().await?;

    let mut client_random = vec![0u8; params.random_len()];
    rng.fill_bytes(&mut client_random);
    let encrypted_random = encrypt_pkcs1v15(&server_key.public_key, key_bytes_len, &client_random)?;
    stream.write_u16(encrypted_random.len() as u16).await?;
    stream.write_all(&encrypted_random).await?;
    stream.flush().await?;

    let server_random_len = stream.read_u16().await? as usize;
    if server_random_len != key_bytes_len {
        return Err(CoreError::Protocol(format!(
            "RSA-AES server random size {server_random_len} does not match client key size {key_bytes_len}"
        )));
    }
    let mut encrypted_server_random = vec![0u8; server_random_len];
    stream.read_exact(&mut encrypted_server_random).await?;
    let server_random = decrypt_pkcs1v15(&client_private, &encrypted_server_random)?;
    if server_random.len() != params.random_len() {
        return Err(CoreError::Protocol(format!(
            "RSA-AES server random length {} does not match expected {}",
            server_random.len(),
            params.random_len()
        )));
    }

    let (read_key, write_key) = derive_aes_keys(params, &client_random, &server_random)?;
    let mut encrypted = VncRsaAesStream::new(stream, &read_key, &write_key, params.aes_bits)?;

    let server_block = KeyBlockRef {
        key_bits: server_key.key_bits,
        modulus: &server_key.modulus,
        exponent: &server_key.exponent,
    };
    let client_block = KeyBlockRef {
        key_bits,
        modulus: &client_n,
        exponent: &client_e,
    };
    let client_hash = hash_key_blocks(params, client_block, server_block);
    encrypted.write_all(&client_hash).await?;
    encrypted.flush().await?;

    let mut server_hash = vec![0u8; params.hash_len()];
    encrypted.read_exact(&mut server_hash).await?;
    let expected_server_hash = hash_key_blocks(params, server_block, client_block);
    if server_hash != expected_server_hash {
        return Err(CoreError::Protocol(
            "RSA-AES server key hash mismatch".into(),
        ));
    }

    let subtype = encrypted.read_u8().await?;
    if subtype != RSA_AES_SUBTYPE_USER_PASS && subtype != RSA_AES_SUBTYPE_PASS {
        return Err(CoreError::Protocol(format!(
            "unknown RSA-AES auth subtype: {subtype}"
        )));
    }
    let username: &[u8] = if subtype == RSA_AES_SUBTYPE_USER_PASS {
        credentials.username.as_bytes()
    } else {
        &[]
    };
    let password = credentials.password.as_bytes();
    if username.len() > 255 || password.len() > 255 {
        return Err(CoreError::Protocol(
            "RSA-AES username or password exceeds 255 bytes".into(),
        ));
    }
    encrypted.write_u8(username.len() as u8).await?;
    encrypted.write_all(username).await?;
    encrypted.write_u8(password.len() as u8).await?;
    encrypted.write_all(password).await?;
    encrypted.flush().await?;

    if params.all_encrypted {
        Ok(VncRsaAesTransport::Encrypted(Box::new(encrypted)))
    } else {
        let raw = encrypted.into_inner()?;
        Ok(VncRsaAesTransport::Plain(raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelFormat;
    use crate::{
        VncConfig, VncSecurityType, VncSession, MSG_FRAMEBUFFER_UPDATE_REQUEST, MSG_SET_ENCODINGS,
        MSG_SET_PIXEL_FORMAT, RFB_VERSION_3_8,
    };
    use tokio::io::duplex;

    fn server_pub_wire(public_key: &RsaPublicKey, size: usize) -> (Vec<u8>, Vec<u8>) {
        let n = pad_be(public_key.n().to_bytes_be().as_slice(), size, "N").unwrap();
        let e = pad_be(public_key.e().to_bytes_be().as_slice(), size, "E").unwrap();
        (n, e)
    }

    fn config_for(security: VncSecurityType) -> VncConfig {
        let mut cfg = VncConfig::lan_default("rsa-aes.local");
        cfg.preferred_security = vec![security];
        cfg
    }

    fn assert_client_init_messages(body: &[u8]) {
        assert_eq!(body[0], MSG_SET_PIXEL_FORMAT);
        let enc_pos = 20;
        assert_eq!(body[enc_pos], MSG_SET_ENCODINGS);
        let enc_count = u16::from_be_bytes([body[enc_pos + 2], body[enc_pos + 3]]) as usize;
        let req_pos = enc_pos + 4 + enc_count * 4;
        assert_eq!(body[req_pos], MSG_FRAMEBUFFER_UPDATE_REQUEST);
    }

    #[test]
    fn rsa_aes_params_cover_all_variants() {
        let ra2 = RsaAesParams::for_security_type(VncSecurityType::RsaAes).unwrap();
        assert_eq!((ra2.aes_bits, ra2.all_encrypted), (128, true));
        let ra2ne = RsaAesParams::for_security_type(VncSecurityType::RsaAesNoEncrypt).unwrap();
        assert_eq!((ra2ne.aes_bits, ra2ne.all_encrypted), (128, false));
        let ra256 = RsaAesParams::for_security_type(VncSecurityType::RsaAes256).unwrap();
        assert_eq!((ra256.aes_bits, ra256.all_encrypted), (256, true));
        let rane256 = RsaAesParams::for_security_type(VncSecurityType::RsaAes256NoEncrypt).unwrap();
        assert_eq!((rane256.aes_bits, rane256.all_encrypted), (256, false));
        assert!(RsaAesParams::for_security_type(VncSecurityType::VncAuth).is_none());
    }

    #[test]
    fn read_rsa_aes_server_key_rejects_bad_inputs() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(512);
            let srv = tokio::spawn(async move {
                server.write_u32(1023).await.unwrap();
                server.write_u32(1024).await.unwrap();
                server.write_all(&[0u8; 128]).await.unwrap();
                server.write_all(&[0u8; 128]).await.unwrap();
            });
            let err = read_rsa_aes_server_key(&mut client).await.unwrap_err();
            assert!(matches!(err, CoreError::Protocol(_)), "{err:?}");
            let err = read_rsa_aes_server_key(&mut client).await.unwrap_err();
            assert!(matches!(err, CoreError::Protocol(_)), "{err:?}");
            srv.await.unwrap();
        });
    }

    #[test]
    fn rsa_aes_ra2_handshake_encrypts_whole_session() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut rng = OsRng;
            let server_private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
            let server_public = RsaPublicKey::from(&server_private);
            let key_bits = 1024u32;
            let key_bytes_len = 128usize;
            let (server_n, server_e) = server_pub_wire(&server_public, key_bytes_len);
            let params = RsaAesParams::for_security_type(VncSecurityType::RsaAes).unwrap();
            let server_blob = key_blob(key_bits, &server_n, &server_e);
            let expected_sha1 = Sha1::digest(&server_blob);
            let expected_sha256 = Sha256::digest(&server_blob);
            let expected_realvnc = expected_sha1[..8]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join("-");

            let (mut client, mut server) = duplex(8192);
            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                assert_eq!(&cver, RFB_VERSION_3_8);
                server
                    .write_all(&[1, VncSecurityType::RsaAes as u8])
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::RsaAes as u8
                );
                server.write_u32(key_bits).await.unwrap();
                server.write_all(&server_n).await.unwrap();
                server.write_all(&server_e).await.unwrap();

                let client_bits = server.read_u32().await.unwrap();
                assert_eq!(client_bits, key_bits);
                let mut client_n = vec![0u8; key_bytes_len];
                let mut client_e = vec![0u8; key_bytes_len];
                server.read_exact(&mut client_n).await.unwrap();
                server.read_exact(&mut client_e).await.unwrap();
                let client_public = RsaPublicKey::new_with_max_size(
                    BigUint::from_bytes_be(&client_n),
                    BigUint::from_bytes_be(&client_e),
                    8192,
                )
                .unwrap();
                assert_eq!(client_public.e(), &BigUint::from(65537u64));

                let enc_random_len = server.read_u16().await.unwrap() as usize;
                assert_eq!(enc_random_len, key_bytes_len);
                let mut client_random_enc = vec![0u8; enc_random_len];
                server.read_exact(&mut client_random_enc).await.unwrap();
                let client_random = decrypt_pkcs1v15(&server_private, &client_random_enc).unwrap();
                assert_eq!(client_random.len(), 16);

                let mut rng = OsRng;
                let mut server_random = vec![0u8; 16];
                rng.fill_bytes(&mut server_random);
                let server_random_enc =
                    encrypt_pkcs1v15(&client_public, key_bytes_len, &server_random).unwrap();
                server
                    .write_u16(server_random_enc.len() as u16)
                    .await
                    .unwrap();
                server.write_all(&server_random_enc).await.unwrap();
                server.flush().await.unwrap();

                let (client_read_key, client_write_key) =
                    derive_aes_keys(params, &client_random, &server_random).unwrap();
                let mut enc = VncRsaAesStream::new(
                    server,
                    &client_write_key,
                    &client_read_key,
                    params.aes_bits,
                )
                .unwrap();
                let server_block = KeyBlockRef {
                    key_bits,
                    modulus: &server_n,
                    exponent: &server_e,
                };
                let client_block = KeyBlockRef {
                    key_bits: client_bits,
                    modulus: &client_n,
                    exponent: &client_e,
                };
                let mut client_hash = vec![0u8; 20];
                enc.read_exact(&mut client_hash).await.unwrap();
                assert_eq!(
                    client_hash,
                    hash_key_blocks(params, client_block, server_block)
                );
                let server_hash = hash_key_blocks(params, server_block, client_block);
                enc.write_all(&server_hash).await.unwrap();
                enc.write_u8(RSA_AES_SUBTYPE_USER_PASS).await.unwrap();
                enc.flush().await.unwrap();

                let user_len = enc.read_u8().await.unwrap() as usize;
                let mut user = vec![0u8; user_len];
                enc.read_exact(&mut user).await.unwrap();
                let pass_len = enc.read_u8().await.unwrap() as usize;
                let mut pass = vec![0u8; pass_len];
                enc.read_exact(&mut pass).await.unwrap();
                assert_eq!(&user, b"alice");
                assert_eq!(&pass, b"secret");

                enc.write_u32(0).await.unwrap(); // SecurityResult OK
                enc.flush().await.unwrap();
                assert_eq!(enc.read_u8().await.unwrap(), 1); // shared=true
                enc.write_u16(1280).await.unwrap();
                enc.write_u16(720).await.unwrap();
                enc.write_all(&PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"TigerVNC RSA-AES";
                enc.write_u32(name.len() as u32).await.unwrap();
                enc.write_all(name).await.unwrap();
                enc.flush().await.unwrap();

                let mut init_msgs = Vec::new();
                let mut pf = [0u8; 20];
                enc.read_exact(&mut pf).await.unwrap();
                init_msgs.extend_from_slice(&pf);
                let mut enc_hdr = [0u8; 4];
                enc.read_exact(&mut enc_hdr).await.unwrap();
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                enc.read_exact(&mut enc_body).await.unwrap();
                init_msgs.extend_from_slice(&enc_hdr);
                init_msgs.extend_from_slice(&enc_body);
                let mut req = [0u8; 10];
                enc.read_exact(&mut req).await.unwrap();
                init_msgs.extend_from_slice(&req);
                assert_client_init_messages(&init_msgs);

                enc.write_all(b"hello").await.unwrap();
                enc.flush().await.unwrap();
                let mut reply = [0u8; 5];
                enc.read_exact(&mut reply).await.unwrap();
                assert_eq!(&reply, b"world");
            });

            let mut session = VncSession::new(config_for(VncSecurityType::RsaAes));
            let credentials = VncCredentials::new("alice", "secret");
            let mut transport = session
                .handshake_rsa_aes(&mut client, &credentials, |key| {
                    assert_eq!(key.key_bits(), key_bits);
                    assert_eq!(key.realvnc_fingerprint(), expected_realvnc);
                    assert_eq!(key.fingerprint_sha256_hex(), hex_string(&expected_sha256));
                    Ok(())
                })
                .await
                .unwrap();
            assert!(transport.is_encrypted());
            let init = session.server_init().unwrap();
            assert_eq!(
                (init.width, init.height, init.name.as_str()),
                (1280, 720, "TigerVNC RSA-AES")
            );

            let mut hello = [0u8; 5];
            transport.read_exact(&mut hello).await.unwrap();
            assert_eq!(&hello, b"hello");
            transport.write_all(b"world").await.unwrap();
            transport.flush().await.unwrap();
            srv.await.unwrap();
        });
    }

    #[test]
    fn rsa_aes_ra2ne_256_uses_raw_transport_after_auth() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut rng = OsRng;
            let server_private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
            let server_public = RsaPublicKey::from(&server_private);
            let key_bits = 1024u32;
            let key_bytes_len = 128usize;
            let (server_n, server_e) = server_pub_wire(&server_public, key_bytes_len);
            let params =
                RsaAesParams::for_security_type(VncSecurityType::RsaAes256NoEncrypt).unwrap();

            let (mut client, mut server) = duplex(8192);
            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                server
                    .write_all(&[1, VncSecurityType::RsaAes256NoEncrypt as u8])
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::RsaAes256NoEncrypt as u8
                );
                server.write_u32(key_bits).await.unwrap();
                server.write_all(&server_n).await.unwrap();
                server.write_all(&server_e).await.unwrap();

                let client_bits = server.read_u32().await.unwrap();
                let mut client_n = vec![0u8; key_bytes_len];
                let mut client_e = vec![0u8; key_bytes_len];
                server.read_exact(&mut client_n).await.unwrap();
                server.read_exact(&mut client_e).await.unwrap();
                let client_public = RsaPublicKey::new_with_max_size(
                    BigUint::from_bytes_be(&client_n),
                    BigUint::from_bytes_be(&client_e),
                    8192,
                )
                .unwrap();
                let enc_random_len = server.read_u16().await.unwrap() as usize;
                let mut client_random_enc = vec![0u8; enc_random_len];
                server.read_exact(&mut client_random_enc).await.unwrap();
                let client_random = decrypt_pkcs1v15(&server_private, &client_random_enc).unwrap();
                assert_eq!(client_random.len(), 32);

                let mut rng = OsRng;
                let mut server_random = vec![0u8; 32];
                rng.fill_bytes(&mut server_random);
                let server_random_enc =
                    encrypt_pkcs1v15(&client_public, key_bytes_len, &server_random).unwrap();
                server
                    .write_u16(server_random_enc.len() as u16)
                    .await
                    .unwrap();
                server.write_all(&server_random_enc).await.unwrap();
                server.flush().await.unwrap();

                let (client_read_key, client_write_key) =
                    derive_aes_keys(params, &client_random, &server_random).unwrap();
                let mut enc = VncRsaAesStream::new(
                    server,
                    &client_write_key,
                    &client_read_key,
                    params.aes_bits,
                )
                .unwrap();
                let server_block = KeyBlockRef {
                    key_bits,
                    modulus: &server_n,
                    exponent: &server_e,
                };
                let client_block = KeyBlockRef {
                    key_bits: client_bits,
                    modulus: &client_n,
                    exponent: &client_e,
                };
                let mut client_hash = vec![0u8; 32];
                enc.read_exact(&mut client_hash).await.unwrap();
                assert_eq!(
                    client_hash,
                    hash_key_blocks(params, client_block, server_block)
                );
                let server_hash = hash_key_blocks(params, server_block, client_block);
                enc.write_all(&server_hash).await.unwrap();
                enc.write_u8(RSA_AES_SUBTYPE_PASS).await.unwrap();
                enc.flush().await.unwrap();

                let user_len = enc.read_u8().await.unwrap();
                assert_eq!(user_len, 0);
                let pass_len = enc.read_u8().await.unwrap() as usize;
                let mut pass = vec![0u8; pass_len];
                enc.read_exact(&mut pass).await.unwrap();
                assert_eq!(&pass, b"secret");

                // RA2ne: credentials 之后的 SecurityResult/ServerInit/会话数据恢复明文。
                let mut raw = enc.into_inner().unwrap();
                raw.write_u32(0).await.unwrap();
                raw.flush().await.unwrap();
                assert_eq!(raw.read_u8().await.unwrap(), 1);
                raw.write_u16(640).await.unwrap();
                raw.write_u16(480).await.unwrap();
                raw.write_all(&PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"Plain after RA2ne";
                raw.write_u32(name.len() as u32).await.unwrap();
                raw.write_all(name).await.unwrap();
                raw.flush().await.unwrap();

                let mut pf = [0u8; 20];
                raw.read_exact(&mut pf).await.unwrap();
                assert_eq!(pf[0], MSG_SET_PIXEL_FORMAT);
                let mut enc_hdr = [0u8; 4];
                raw.read_exact(&mut enc_hdr).await.unwrap();
                assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                raw.read_exact(&mut enc_body).await.unwrap();
                let mut req = [0u8; 10];
                raw.read_exact(&mut req).await.unwrap();
                assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);

                raw.write_all(b"raw-hello").await.unwrap();
                raw.flush().await.unwrap();
                let mut reply = [0u8; 9];
                raw.read_exact(&mut reply).await.unwrap();
                assert_eq!(&reply, b"raw-world");
            });

            let mut session = VncSession::new(config_for(VncSecurityType::RsaAes256NoEncrypt));
            let credentials = VncCredentials::new("ignored", "secret");
            let mut transport = session
                .handshake_rsa_aes(&mut client, &credentials, |_| Ok(()))
                .await
                .unwrap();
            assert!(!transport.is_encrypted());
            let init = session.server_init().unwrap();
            assert_eq!((init.width, init.height), (640, 480));

            let mut hello = [0u8; 9];
            transport.read_exact(&mut hello).await.unwrap();
            assert_eq!(&hello, b"raw-hello");
            transport.write_all(b"raw-world").await.unwrap();
            transport.flush().await.unwrap();
            srv.await.unwrap();
        });
    }

    #[test]
    fn rsa_aes_aborts_before_sending_client_key_when_host_key_rejected() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut rng = OsRng;
            let server_private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
            let server_public = RsaPublicKey::from(&server_private);
            let (server_n, server_e) = server_pub_wire(&server_public, 128);
            let (mut client, mut server) = duplex(4096);
            let srv = tokio::spawn(async move {
                server.write_u32(1024).await.unwrap();
                server.write_all(&server_n).await.unwrap();
                server.write_all(&server_e).await.unwrap();
                server.flush().await.unwrap();
                let mut unexpected = [0u8; 4];
                let read = server.read(&mut unexpected).await.unwrap();
                assert_eq!(read, 0);
            });

            let params = RsaAesParams::for_security_type(VncSecurityType::RsaAes).unwrap();
            let credentials = VncCredentials::new("alice", "secret");
            let err = match authenticate_rsa_aes(&mut client, params, Some(&credentials), |key| {
                assert_eq!(key.key_bits(), 1024);
                Err(CoreError::Protocol("host key not trusted".into()))
            })
            .await
            {
                Ok(_) => panic!("host key rejection must fail the handshake"),
                Err(err) => err,
            };
            assert!(
                matches!(err, CoreError::Protocol(ref m) if m.contains("host key not trusted")),
                "{err:?}"
            );
            drop(client);
            srv.await.unwrap();
        });
    }

    #[test]
    fn rsa_aes_rejects_server_hash_mismatch() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut rng = OsRng;
            let server_private = RsaPrivateKey::new(&mut rng, 1024).unwrap();
            let server_public = RsaPublicKey::from(&server_private);
            let (server_n, server_e) = server_pub_wire(&server_public, 128);
            let params = RsaAesParams::for_security_type(VncSecurityType::RsaAes).unwrap();
            let (mut client, mut server) = duplex(8192);
            let srv = tokio::spawn(async move {
                server.write_u32(1024).await.unwrap();
                server.write_all(&server_n).await.unwrap();
                server.write_all(&server_e).await.unwrap();
                server.flush().await.unwrap();

                assert_eq!(server.read_u32().await.unwrap(), 1024);
                let mut client_n = vec![0u8; 128];
                let mut client_e = vec![0u8; 128];
                server.read_exact(&mut client_n).await.unwrap();
                server.read_exact(&mut client_e).await.unwrap();
                let client_public = RsaPublicKey::new_with_max_size(
                    BigUint::from_bytes_be(&client_n),
                    BigUint::from_bytes_be(&client_e),
                    8192,
                )
                .unwrap();

                let enc_len = server.read_u16().await.unwrap() as usize;
                let mut encrypted_client_random = vec![0u8; enc_len];
                server
                    .read_exact(&mut encrypted_client_random)
                    .await
                    .unwrap();
                let client_random =
                    decrypt_pkcs1v15(&server_private, &encrypted_client_random).unwrap();

                let mut server_random = vec![0u8; 16];
                rng.fill_bytes(&mut server_random);
                let encrypted_server_random =
                    encrypt_pkcs1v15(&client_public, 128, &server_random).unwrap();
                server
                    .write_u16(encrypted_server_random.len() as u16)
                    .await
                    .unwrap();
                server.write_all(&encrypted_server_random).await.unwrap();
                server.flush().await.unwrap();

                let (client_read_key, client_write_key) =
                    derive_aes_keys(params, &client_random, &server_random).unwrap();
                let mut enc = VncRsaAesStream::new(
                    server,
                    &client_write_key,
                    &client_read_key,
                    params.aes_bits,
                )
                .unwrap();
                let mut client_hash = [0u8; 20];
                enc.read_exact(&mut client_hash).await.unwrap();
                enc.write_all(&[0x5au8; 20]).await.unwrap();
                enc.flush().await.unwrap();
            });

            let credentials = VncCredentials::new("alice", "secret");
            let err =
                match authenticate_rsa_aes(&mut client, params, Some(&credentials), |_| Ok(()))
                    .await
                {
                    Ok(_) => panic!("server hash mismatch must fail the handshake"),
                    Err(err) => err,
                };
            assert!(
                matches!(err, CoreError::Protocol(ref m) if m.contains("server key hash mismatch")),
                "{err:?}"
            );
            srv.await.unwrap();
        });
    }

    #[test]
    fn rsa_aes_eax_stream_rejects_tampered_ciphertext_and_tag() {
        let params = RsaAesParams::for_security_type(VncSecurityType::RsaAes).unwrap();
        let mut rng = OsRng;
        let mut client_random = [0u8; 16];
        let mut server_random = [0u8; 16];
        rng.fill_bytes(&mut client_random);
        rng.fill_bytes(&mut server_random);
        let (read_key, write_key) =
            derive_aes_keys(params, &client_random, &server_random).unwrap();
        let mut sender = VncRsaAesStream::new((), &read_key, &write_key, 128).unwrap();
        let frame = sender.encrypt_frame(b"authenticated payload").unwrap();
        let mut receiver = VncRsaAesStream::new((), &write_key, &read_key, 128).unwrap();

        let mut bad_ciphertext = frame.clone();
        bad_ciphertext[2] ^= 0x01;
        assert!(receiver.decrypt_frame(&bad_ciphertext).is_err());
        let mut bad_tag = frame.clone();
        *bad_tag.last_mut().unwrap() ^= 0x80;
        assert!(receiver.decrypt_frame(&bad_tag).is_err());
        assert_eq!(
            receiver.decrypt_frame(&frame).unwrap(),
            b"authenticated payload"
        );
    }
}
